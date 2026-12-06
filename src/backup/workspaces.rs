//! Snapshot and restore the immutable files in the saved-workspace tree.
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Snapshot {
    format: String,
    directories: Vec<String>,
    files: BTreeMap<String, String>,
}

fn error(detail: impl std::fmt::Display) -> Error {
    Error::Endpoint(format!("workspace backup: {detail}"))
}

fn hash_name(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn valid_dir(s: &str) -> bool {
    let parts: Vec<_> = s.split('/').collect();
    (parts.len() == 1 || parts.len() == 2) && parts.iter().all(|s| hash_name(s))
}

fn valid_file(s: &str) -> bool {
    let Some((dir, file)) = s.rsplit_once('/') else {
        return false;
    };
    if dir.split('/').count() != 2 || !valid_dir(dir) {
        return false;
    }
    let Some(n) = file
        .strip_suffix(".json")
        .and_then(|n| n.parse::<u64>().ok())
    else {
        return false;
    };
    n > 0 && file == format!("{n}.json")
}

fn entries(path: &Path) -> Result<Vec<std::fs::DirEntry>> {
    let mut entries = std::fs::read_dir(path)
        .map_err(error)?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(error)?;
    entries.sort_by_key(|entry| entry.file_name());
    Ok(entries)
}

/// Ignore temporary files left by concurrent saves, but never follow a link as a version.
pub(super) fn snapshot(root: &Path) -> Result<Snapshot> {
    let mut snapshot = Snapshot {
        format: "gonk-workspaces/1".into(),
        directories: Vec::new(),
        files: BTreeMap::new(),
    };
    match std::fs::symlink_metadata(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(snapshot),
        Err(e) => return Err(error(e)),
        Ok(m) if !m.is_dir() => {
            return Err(error(format!("{} is not a directory", root.display())))
        }
        Ok(_) => {}
    }
    let mut encoded_bytes = 0u64;
    for person in entries(root)? {
        let name = person
            .file_name()
            .into_string()
            .map_err(|_| error("invalid person directory name"))?;
        if !hash_name(&name) {
            return Err(error(format!(
                "unexpected entry {}",
                person.path().display()
            )));
        }
        if !person.file_type().map_err(error)?.is_dir() {
            return Err(error(format!(
                "{} is not a directory",
                person.path().display()
            )));
        }
        snapshot.directories.push(name.clone());
        for workspace in entries(&person.path())? {
            let leaf = workspace
                .file_name()
                .into_string()
                .map_err(|_| error("invalid workspace directory name"))?;
            let dir = format!("{name}/{leaf}");
            if !valid_dir(&dir) || !workspace.file_type().map_err(error)?.is_dir() {
                return Err(error(format!(
                    "unexpected entry {}",
                    workspace.path().display()
                )));
            }
            snapshot.directories.push(dir.clone());
            for file in entries(&workspace.path())? {
                let leaf = file
                    .file_name()
                    .into_string()
                    .map_err(|_| error("invalid version name"))?;
                let relative = format!("{dir}/{leaf}");
                if !valid_file(&relative) {
                    // A save writes a temporary file before linking its immutable version.
                    continue;
                }
                if !file.file_type().map_err(error)?.is_file() {
                    return Err(error(format!(
                        "{} is not a regular file",
                        file.path().display()
                    )));
                }
                // Refuse instead of exhausting memory or writing a snapshot the restore
                // cannot read. Include base64 expansion and path overhead in the bound.
                let len = file.metadata().map_err(error)?.len();
                let estimated = len
                    .saturating_add(2)
                    .saturating_div(3)
                    .saturating_mul(4)
                    .saturating_add(relative.len() as u64)
                    .saturating_add(8);
                check_bytes(encoded_bytes.saturating_add(estimated), RESTORE_MAX_BYTES)?;
                let bytes = read_archive_bytes(&file.path(), RESTORE_MAX_BYTES)?;
                let encoded = STANDARD.encode(bytes);
                encoded_bytes = encoded_bytes
                    .saturating_add(encoded.len() as u64)
                    .saturating_add(relative.len() as u64)
                    .saturating_add(8);
                check_bytes(encoded_bytes, RESTORE_MAX_BYTES)?;
                snapshot.files.insert(relative, encoded);
            }
        }
    }
    Ok(snapshot)
}

pub(super) fn encode(snapshot: &Snapshot) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(snapshot).map_err(error)?;
    check_bytes(bytes.len() as u64, RESTORE_MAX_BYTES)?;
    Ok(bytes)
}

pub(super) fn decode(bytes: &[u8]) -> Result<Snapshot> {
    let snapshot: Snapshot = serde_json::from_slice(bytes).map_err(error)?;
    if snapshot.format != "gonk-workspaces/1"
        || snapshot.directories.iter().any(|s| !valid_dir(s))
        || snapshot.files.keys().any(|s| !valid_file(s))
    {
        return Err(error("invalid workspace archive layout"));
    }
    let dirs: std::collections::BTreeSet<_> =
        snapshot.directories.iter().map(String::as_str).collect();
    if dirs.len() != snapshot.directories.len()
        || snapshot.directories.iter().any(|d| {
            d.rsplit_once('/')
                .is_some_and(|(parent, _)| !dirs.contains(parent))
        })
        || snapshot
            .files
            .keys()
            .any(|name| !dirs.contains(name.rsplit_once('/').expect("validated file").0))
    {
        return Err(error(
            "workspace archive omits or repeats a parent directory",
        ));
    }
    for data in snapshot.files.values() {
        STANDARD.decode(data).map_err(error)?;
    }
    Ok(snapshot)
}

fn directory(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => return Err(error(format!("{} is not a directory", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let missing: Vec<_> = path
                .ancestors()
                .take_while(|d| !d.as_os_str().is_empty() && !d.exists())
                .map(Path::to_path_buf)
                .collect();
            create_private_dir(path).map_err(error)?;
            for created in missing {
                if let Some(parent) = created.parent().filter(|p| !p.as_os_str().is_empty()) {
                    std::fs::File::open(parent)
                        .and_then(|f| f.sync_all())
                        .map_err(error)?;
                }
            }
        }
        Err(e) => return Err(error(e)),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(error)?;
    }
    Ok(())
}

fn conflict(path: &Path) -> Error {
    error(format!("{} already contains a different version; restore into an empty data home or reconcile the existing version before retrying", path.display()))
}

fn check_existing(path: &Path, bytes: &[u8]) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(error(e)),
        Ok(m) if !m.is_file() => Err(conflict(path)),
        Ok(_) if std::fs::read(path).map_err(error)? == bytes => Ok(true),
        Ok(_) => Err(conflict(path)),
    }
}

/// Check every existing version before publishing any; hard links never replace a racing save.
pub(super) fn restore(snapshot: &Snapshot, root: &Path) -> Result<usize> {
    // Check parents without following symlinks before examining any file.
    for dir in
        std::iter::once(root.to_path_buf()).chain(snapshot.directories.iter().map(|d| root.join(d)))
    {
        match std::fs::symlink_metadata(&dir) {
            Ok(m) if !m.is_dir() => {
                return Err(error(format!("{} is not a directory", dir.display())))
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(error(e)),
        }
    }
    for (name, data) in &snapshot.files {
        let bytes = STANDARD.decode(data).map_err(error)?;
        check_existing(&root.join(name), &bytes)?;
    }
    directory(root)?;
    let mut dirs = snapshot.directories.clone();
    dirs.sort();
    for dir in dirs {
        directory(&root.join(dir))?;
    }
    for (index, (name, data)) in snapshot.files.iter().enumerate() {
        let path = root.join(name);
        let bytes = STANDARD.decode(data).map_err(error)?;
        if check_existing(&path, &bytes)? {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                    .map_err(error)?;
            }
            continue;
        }
        let parent = path.parent().expect("validated path");
        let mut attempt = 0u64;
        let (temp, mut file) = loop {
            let temp = parent.join(format!(
                ".restore-{}-{index}-{attempt}.tmp",
                std::process::id()
            ));
            match private_file(&temp) {
                Ok(file) => break (temp, file),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => attempt += 1,
                Err(e) => return Err(error(e)),
            }
        };
        let result = (|| -> Result<()> {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(std::fs::Permissions::from_mode(0o600))
                    .map_err(error)?;
            }
            file.write_all(&bytes).map_err(error)?;
            file.sync_all().map_err(error)?;
            match std::fs::hard_link(&temp, &path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if !check_existing(&path, &bytes)? {
                        return Err(error(format!(
                            "{} changed while restoring; retry the restore",
                            path.display()
                        )));
                    }
                }
                Err(e) => return Err(error(e)),
            }
            Ok(())
        })();
        let _ = std::fs::remove_file(&temp);
        result?;
        std::fs::File::open(parent)
            .and_then(|f| f.sync_all())
            .map_err(error)?;
    }
    Ok(snapshot.files.len())
}

fn private_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_paths_must_have_all_safe_parents() {
        let person = "a".repeat(64);
        let workspace = "b".repeat(64);
        let file = format!("{person}/{workspace}/1.json");
        let document = serde_json::json!({
            "format": "gonk-workspaces/1",
            "directories": [format!("{person}/{workspace}")],
            "files": {file: STANDARD.encode(b"saved")}
        });
        assert!(decode(&serde_json::to_vec(&document).unwrap()).is_err());
        let traversal = serde_json::json!({
            "format": "gonk-workspaces/1",
            "directories": ["../outside"],
            "files": {}
        });
        assert!(decode(&serde_json::to_vec(&traversal).unwrap()).is_err());
    }
}
