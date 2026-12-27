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
    #[serde(skip)]
    skipped: usize,
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Summary {
    pub versions: usize,
    pub people: usize,
    pub skipped: usize,
}

impl std::fmt::Display for Summary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} version(s) for {} {}, {} {} left out",
            self.versions,
            self.people,
            if self.people == 1 { "person" } else { "people" },
            self.skipped,
            if self.skipped == 1 {
                "entry"
            } else {
                "entries"
            }
        )
    }
}

pub(super) fn capture(
    root: Option<&Path>,
    single_file: bool,
) -> Result<(Option<Snapshot>, Summary)> {
    let Some(root) = root else {
        return Ok((None, Summary::default()));
    };
    let snapshot = snapshot(root, single_file)?;
    let summary = Summary {
        versions: snapshot.files.len(),
        people: snapshot
            .files
            .keys()
            .filter_map(|name| name.split_once('/').map(|(person, _)| person))
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        skipped: snapshot.skipped,
    };
    Ok(((summary.versions > 0).then_some(snapshot), summary))
}

fn error(detail: impl std::fmt::Display) -> Error {
    Error::Endpoint(format!("workspaces: {detail}"))
}

fn backup_io(detail: impl std::fmt::Display) -> Error {
    error(format!(
        "{detail}; check access to the workspaces tree before retrying the backup"
    ))
}

fn archive_error(detail: impl std::fmt::Display) -> Error {
    error(format!("{detail}; restore from an intact backup"))
}

fn restore_io(detail: impl std::fmt::Display) -> Error {
    error(format!(
        "{detail}; check access to the workspaces destination before retrying"
    ))
}

fn unsafe_entry(path: &Path) -> Error {
    error(format!("{} is a symlink; move the workspace data to real directories and files before retrying the backup", path.display()))
}

fn fits_document(bytes: u64) -> Result<()> {
    if bytes > RESTORE_MAX_BYTES {
        return Err(error("the workspaces document exceeds 1 GiB; move older workspace versions to a separate archive before retrying"));
    }
    Ok(())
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
        .map_err(backup_io)?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(backup_io)?;
    entries.sort_by_key(|entry| entry.file_name());
    Ok(entries)
}

// An unexpected shape is stray data. A symlink at an expected path is different:
// proceeding would silently omit (or follow) what looks like an actual workspace.
fn entry_kind(entry: &std::fs::DirEntry, directory: bool) -> Result<bool> {
    let kind = entry.file_type().map_err(backup_io)?;
    if kind.is_symlink() {
        return Err(unsafe_entry(&entry.path()));
    }
    Ok(if directory {
        kind.is_dir()
    } else {
        kind.is_file()
    })
}

// Open from the workspace root so a directory replaced after enumeration cannot
// turn a version read into a read through a symlink. The name has already been validated.
#[cfg(unix)]
fn open_version(root: &Path, name: &str) -> std::io::Result<std::fs::File> {
    use rustix::fs::{open, openat, Mode, OFlags};
    let (person, rest) = name.split_once('/').expect("validated person");
    let (workspace, version) = rest.split_once('/').expect("validated workspace");
    let dir = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let root = open(root, dir, Mode::empty())?;
    let person = openat(root, person, dir, Mode::empty())?;
    let workspace = openat(person, workspace, dir, Mode::empty())?;
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    Ok(openat(workspace, version, flags, Mode::empty())?.into())
}

#[cfg(not(unix))]
fn open_version(root: &Path, name: &str) -> std::io::Result<std::fs::File> {
    std::fs::File::open(root.join(name))
}

/// Ignore temporary files left by concurrent saves, but never follow a link as a version.
fn snapshot(root: &Path, single_file: bool) -> Result<Snapshot> {
    let mut snapshot = Snapshot {
        format: "gonk-workspaces/1".into(),
        directories: Vec::new(),
        files: BTreeMap::new(),
        skipped: 0,
    };
    match std::fs::symlink_metadata(root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(snapshot),
        Err(e) => return Err(backup_io(e)),
        Ok(m) if m.is_symlink() => return Err(unsafe_entry(root)),
        Ok(m) if !m.is_dir() => {
            return Err(error(format!(
                "{} is not a directory; move it aside before retrying the backup",
                root.display()
            )))
        }
        Ok(_) => {}
    }
    let mut encoded_bytes = 0u64;
    for person in entries(root)? {
        let Ok(name) = person.file_name().into_string() else {
            snapshot.skipped += 1;
            continue;
        };
        if !hash_name(&name) || !entry_kind(&person, true)? {
            snapshot.skipped += 1;
            continue;
        }
        snapshot.directories.push(name.clone());
        for workspace in entries(&person.path())? {
            let Ok(leaf) = workspace.file_name().into_string() else {
                snapshot.skipped += 1;
                continue;
            };
            let dir = format!("{name}/{leaf}");
            if !valid_dir(&dir) || !entry_kind(&workspace, true)? {
                snapshot.skipped += 1;
                continue;
            }
            snapshot.directories.push(dir.clone());
            for file in entries(&workspace.path())? {
                let Ok(leaf) = file.file_name().into_string() else {
                    snapshot.skipped += 1;
                    continue;
                };
                let relative = format!("{dir}/{leaf}");
                if !valid_file(&relative) || !entry_kind(&file, false)? {
                    // A save writes a temporary file before linking its immutable version.
                    snapshot.skipped += 1;
                    continue;
                }
                // Refuse instead of exhausting memory or writing a snapshot the restore
                // cannot read. Include base64 expansion and path overhead in the bound.
                let failed = |e| backup_io(format!("reading version {relative}: {e}"));
                let source = open_version(root, &relative).map_err(failed)?;
                let metadata = source.metadata().map_err(failed)?;
                if !metadata.is_file() {
                    return Err(backup_io(format!(
                        "version {relative} is not a regular file"
                    )));
                }
                let len = metadata.len();
                let base64_len = len.saturating_add(2).saturating_div(3).saturating_mul(4);
                if single_file {
                    check_comment_size(&relative, base64_len)?;
                }
                let estimated = base64_len.saturating_add(relative.len() as u64 + 8);
                fits_document(encoded_bytes.saturating_add(estimated))?;
                let bytes = read_archive_input(source, RESTORE_MAX_BYTES).map_err(backup_io)?;
                let encoded = STANDARD.encode(bytes);
                if single_file {
                    check_comment_size(&relative, encoded.len() as u64)?;
                }
                encoded_bytes = encoded_bytes
                    .saturating_add(encoded.len() as u64)
                    .saturating_add(relative.len() as u64)
                    .saturating_add(8);
                fits_document(encoded_bytes)?;
                snapshot.files.insert(relative, encoded);
            }
        }
    }
    Ok(snapshot)
}

// Keep generated lines smaller than oxttl's reader buffer (16 MiB in oxttl 0.2).
// Everything is inside the gzip checksum and ordinary N-Quads byte bound.
const COMMENT: &str = "# gonk-workspaces/2";
const OLD_COMMENT: &[u8] = b"# gonk-workspaces/1 ";
const COMMENT_MAX: u64 = 16 << 20;

fn check_comment_size(name: &str, base64_len: u64) -> Result<()> {
    if base64_len.saturating_add((COMMENT.len() + " file ".len() + name.len() + 2) as u64)
        >= COMMENT_MAX
    {
        return Err(error(format!(
            "version {name} is too large for a single-file backup; use urn:iki:gonk:backup:chunks"
        )));
    }
    Ok(())
}

impl Snapshot {
    pub(super) fn write_comments(&self, mut out: impl Write) -> std::io::Result<()> {
        writeln!(out, "{COMMENT}")?;
        for dir in &self.directories {
            writeln!(out, "{COMMENT} dir {dir}")?;
        }
        for (name, bytes) in &self.files {
            writeln!(out, "{COMMENT} file {name} {bytes}")?;
        }
        Ok(())
    }
}

pub(super) fn from_comments(nquads: &[u8]) -> Result<Option<Snapshot>> {
    let mut snapshot: Option<Snapshot> = None;
    for line in nquads.split(|b| *b == b'\n') {
        if let Some(json) = line.strip_prefix(OLD_COMMENT) {
            if snapshot.is_some() {
                return Err(archive_error("repeated workspace archive"));
            }
            snapshot = Some(decode(json)?);
        } else if line == COMMENT.as_bytes() {
            if snapshot.is_some() {
                return Err(archive_error("repeated workspace archive"));
            }
            snapshot = Some(Snapshot {
                format: "gonk-workspaces/1".into(),
                directories: Vec::new(),
                files: BTreeMap::new(),
                skipped: 0,
            });
        } else if let Some(record) = line.strip_prefix(COMMENT.as_bytes()) {
            let record = std::str::from_utf8(record).map_err(archive_error)?;
            let snapshot = snapshot
                .as_mut()
                .ok_or_else(|| archive_error("missing workspace archive header"))?;
            if let Some(dir) = record.strip_prefix(" dir ") {
                snapshot.directories.push(dir.into());
            } else if let Some((name, data)) = record
                .strip_prefix(" file ")
                .and_then(|s| s.split_once(' '))
            {
                if snapshot.files.insert(name.into(), data.into()).is_some() {
                    return Err(archive_error("repeated workspace version"));
                }
            } else {
                return Err(archive_error("invalid workspace archive record"));
            }
        }
    }
    snapshot.map(validate).transpose()
}

pub(super) fn encode(snapshot: &Snapshot) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(snapshot).map_err(backup_io)?;
    fits_document(bytes.len() as u64)?;
    Ok(bytes)
}

pub(super) fn read_document(path: &Path) -> Result<Vec<u8>> {
    read_archive_bytes(path, RESTORE_MAX_BYTES).map_err(|e| match e {
        Error::OverBudget { .. } => {
            error("the workspaces document exceeds 1 GiB; restore from a smaller intact backup")
        }
        other => error(format!("{other}; restore from an intact backup")),
    })
}

pub(super) fn decode(bytes: &[u8]) -> Result<Snapshot> {
    validate(serde_json::from_slice(bytes).map_err(archive_error)?)
}

fn validate(snapshot: Snapshot) -> Result<Snapshot> {
    if snapshot.format != "gonk-workspaces/1"
        || snapshot.directories.iter().any(|s| !valid_dir(s))
        || snapshot.files.keys().any(|s| !valid_file(s))
    {
        return Err(archive_error("invalid workspace archive layout"));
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
        return Err(archive_error(
            "workspace archive omits or repeats a parent directory",
        ));
    }
    for data in snapshot.files.values() {
        STANDARD.decode(data).map_err(archive_error)?;
    }
    Ok(snapshot)
}

fn directory(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => return Ok(()),
        Ok(_) => return Err(restore_directory_error(path)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(restore_io(e)),
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if !parent.exists() {
        directory(parent)?;
    }
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => {
            // Apply the exact mode even under a restrictive umask, only to our new directory.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
                    .map_err(restore_io)?;
            }
            std::fs::File::open(parent)
                .and_then(|f| f.sync_all())
                .map_err(restore_io)?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if !std::fs::symlink_metadata(path)
                .map_err(restore_io)?
                .is_dir()
            {
                return Err(restore_directory_error(path));
            }
        }
        Err(e) => return Err(restore_io(e)),
    }
    Ok(())
}

fn restore_directory_error(path: &Path) -> Error {
    error(format!("{} is not a real directory; choose an empty workspaces-into directory and retry the restore", path.display()))
}

fn conflict(path: &Path) -> Error {
    error(format!("{} already contains a different version; restore into an empty data home or reconcile the existing version before retrying", path.display()))
}

fn check_existing(root: &Path, name: &str, bytes: &[u8]) -> Result<bool> {
    let path = root.join(name);
    match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(restore_io(e)),
        Ok(m) if !m.is_file() || m.len() != bytes.len() as u64 => return Err(conflict(&path)),
        Ok(_) => {}
    }
    let file = open_version(root, name).map_err(restore_io)?;
    if file.metadata().map_err(restore_io)?.is_file()
        && read_archive_input(file, bytes.len() as u64).is_ok_and(|existing| existing == bytes)
    {
        Ok(true)
    } else {
        Err(conflict(&path))
    }
}

/// Check every existing version before publishing any; hard links never replace a racing save.
fn restore(snapshot: &Snapshot, root: &Path) -> Result<(usize, usize)> {
    if snapshot.files.is_empty() {
        return Ok((0, 0));
    }
    // Check parents without following symlinks before examining any file.
    for dir in
        std::iter::once(root.to_path_buf()).chain(snapshot.directories.iter().map(|d| root.join(d)))
    {
        match std::fs::symlink_metadata(&dir) {
            Ok(m) if !m.is_dir() => return Err(restore_directory_error(&dir)),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(restore_io(e)),
        }
    }
    for (name, data) in &snapshot.files {
        let bytes = STANDARD.decode(data).map_err(restore_io)?;
        check_existing(root, name, &bytes)?;
    }
    directory(root)?;
    let mut dirs = snapshot.directories.clone();
    dirs.sort();
    for dir in dirs {
        directory(&root.join(dir))?;
    }
    let mut written = 0;
    let mut kept = 0;
    for (index, (name, data)) in snapshot.files.iter().enumerate() {
        let path = root.join(name);
        let bytes = STANDARD.decode(data).map_err(restore_io)?;
        if check_existing(root, name, &bytes)? {
            kept += 1;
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
                Err(e) => return Err(restore_io(e)),
            }
        };
        let result = (|| -> Result<()> {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                file.set_permissions(std::fs::Permissions::from_mode(0o600))
                    .map_err(restore_io)?;
            }
            file.write_all(&bytes).map_err(restore_io)?;
            file.sync_all().map_err(restore_io)?;
            match std::fs::hard_link(&temp, &path) {
                Ok(()) => written += 1,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if !check_existing(root, name, &bytes)? {
                        return Err(error(format!(
                            "{} changed while restoring workspaces; retry the restore",
                            path.display()
                        )));
                    }
                    kept += 1;
                }
                Err(e) => return Err(restore_io(e)),
            }
            Ok(())
        })();
        let _ = std::fs::remove_file(&temp);
        result?;
        std::fs::File::open(parent)
            .and_then(|f| f.sync_all())
            .map_err(restore_io)?;
    }
    Ok((written, kept))
}

/// Resolve existing ancestors as well as the leaf (which may not exist yet).
fn location(path: &Path) -> std::io::Result<PathBuf> {
    let path = std::path::absolute(path)?;
    let mut missing = Vec::new();
    for ancestor in path.ancestors() {
        match std::fs::canonicalize(ancestor) {
            Ok(mut base) => {
                for component in missing.into_iter().rev() {
                    if component == std::ffi::OsStr::new("..") {
                        base.pop();
                    } else {
                        base.push(component);
                    }
                }
                return Ok(base);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if let Some(component) = ancestor.components().next_back() {
                    missing.push(component.as_os_str());
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::NotFound.into())
}

pub(super) struct Target {
    path: PathBuf,
    store: PathBuf,
    live_if_default: Option<PathBuf>,
}

impl Target {
    pub(super) fn beside(into: &Path, live: Option<PathBuf>) -> Self {
        Self {
            path: into.parent().unwrap_or(Path::new(".")).join("workspaces"),
            live_if_default: live,
            store: into.to_path_buf(),
        }
    }

    pub(super) fn from_invocation(
        inv: &Invocation<'_>,
        into: &Path,
        settings: &Settings,
    ) -> Result<Self> {
        if !inv.request.args.contains_key("workspaces-into") {
            return Ok(Self::beside(into, settings.workspaces.clone()));
        }
        let path = inv.inline_str("workspaces-into")?;
        if path.is_empty() {
            return Err(Error::InvalidArgument {
                name: "workspaces-into".into(),
                detail: "Name a directory to restore workspaces into.".into(),
            });
        }
        Ok(Self {
            // Avoid following a symlink named with a trailing slash or "/.".
            path: Path::new(path).components().collect(),
            live_if_default: None,
            store: into.to_path_buf(),
        })
    }

    pub(super) fn restore(&self, snapshot: Option<Snapshot>) -> Result<RestoreReport> {
        let Some(snapshot) = snapshot.filter(|snapshot| !snapshot.files.is_empty()) else {
            eprintln!("This backup held no workspaces; none were restored.");
            return Ok(RestoreReport {
                text: "  this backup held no workspaces; none were restored\n".into(),
                written: None,
            });
        };
        let destination = location(&self.path).map_err(restore_io)?;
        if destination.starts_with(location(&self.store).map_err(restore_io)?) {
            return Err(Error::InvalidArgument {
                name: "workspaces-into".into(),
                detail: "Choose a workspaces directory outside the store restore destination."
                    .into(),
            });
        }
        if let Some(live) = &self.live_if_default {
            if self.path == *live || destination == location(live).map_err(restore_io)? {
                return Err(Error::InvalidArgument {
                    name: "workspaces-into".into(),
                    detail: format!("The default workspaces directory {} is live. Pass workspaces-into with a separate recovery directory.", live.display()),
                });
            }
        }
        let (written, kept) = restore(&snapshot, &self.path)?;
        Ok(RestoreReport {
            text: format!("  workspaces into {}: wrote {written} version(s), kept {kept} identical version(s)\n", self.path.display()),
            written: Some((self.path.clone(), written)),
        })
    }
}

pub(super) struct RestoreReport {
    pub text: String,
    pub written: Option<(PathBuf, usize)>,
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
            "directories": [".."],
            "files": {}
        });
        assert!(decode(&serde_json::to_vec(&traversal).unwrap()).is_err());
        assert!(from_comments(format!("{COMMENT}\n{COMMENT} dir ..\n").as_bytes()).is_err());
    }
}
