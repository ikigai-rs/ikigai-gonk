//! A store for workspace atoms that keeps every version (ledger #3960; ikigai-ui
//! `docs/design/workspace.md` section 7, proposal 17, and decision 4: ikigai-ui stores nothing,
//! so the host keeps the versions, and a host whose store cannot keep them does not offer
//! `as-of`).
//!
//! | Name | Verb | What it answers |
//! |---|---|---|
//! | `urn:iki:ui:workspace:person:{person}:name:{name}` | Source | the latest version's atom |
//! | the same | Sink (`content`, optional `if-version`) | saves the atom as a new version, and answers its number |
//! | `…:name:{name}:version:{n}` | Source | version `n`, never rewritten |
//! | `…:name:{name}:as-of:{instant}` | Source | the highest version saved at or before the RFC 3339 `instant` |
//! | `…:name:{name}:versions` | Source | every version's number and when it was saved, as JSON |
//! | `…:name:{name}:edit` | Sink (`op` and its arguments, `if-version` required) | the edit applied to the latest version, saved as the next; the screen's "Layout" form posts here |
//! | `…:name:{name}:revert` | Sink (`to-version` required, `if-version` checked when given) | the content of version `to-version`, saved as the next |
//! | `…:name:{name}:copy` | Sink (`label`, optional) | the latest version, saved as version 1 of a new name in the CALLER's own partition |
//!
//! Every Sink also takes an optional `served-lenses` ([`SERVED_LENSES`]): with it, an atom
//! whose pane names any other lens is refused in words and nothing is saved.
//!
//! **Kept, never rewritten.** Each version is its own file, `{n}.json`, under a `0700`
//! directory per person (named by the sha256 hex of the person's IRI) and one per workspace
//! under it (the sha256 hex of the workspace's IRI), so any IRI, however long, is one 64-byte
//! name. A save writes a private (`0600`) temporary, fsyncs it, and `hard_link`s it to
//! `{n}.json`, which never replaces a file that exists; then it removes the temporary and fsyncs
//! the directory. The first save into a person or a workspace also fsyncs the parent of each
//! directory it created, so a power loss right after it cannot lose them. Two saves of the same version, in one process or two, cannot both land: the
//! second link finds the name taken and answers `Conflict`. A save is checked by
//! `ikigai_ui::workspace::validate` first, so nothing that is not an atom is stored, and a
//! person's partition holds at most [`MAX_VERSIONS`] versions.
//!
//! **The contract** (ikigai-ui's demo store, ledger #3952 and #4483): every atom answers
//! `application/json; version=n`; a `:version:{n}` answer is cacheable (it never changes), and
//! the bare name's and an `:as-of:`'s are not. The Sink body is `content`, as a pipe feeds it.
//!
//! **Grants** (section 1, "Saved per person, shareable"): a read needs
//! `urn:cap:ui:workspace:read:person:{person}` (the whole partition) or
//! `urn:cap:ui:workspace:read:person:{person}:name:{name}` (one shared workspace); a save needs
//! `urn:cap:ui:workspace:write:person:{person}`. Declared per verb: a Source
//! declares `urn:cap:ui:workspace:read:*` and a Sink `urn:cap:ui:workspace:write:*` (ledger
//! #4768 keeps the Sink's a write floor). The kernel enforces both as a floor, and the person in
//! the name is checked at runtime. The store grants nothing: a workspace adds no authority (decision 10).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ikigai_core::{
    ActionSpec, ArgSpec, Capability, Description, EndpointSpace, Error, FnEndpoint, Invocation,
    ReprType, Representation, Result, UriTemplate, Verb,
};
use ikigai_ui::workspace;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A workspace partition's read grant: `{READ}{person}`, or `{READ}{person}:name:{name}`.
pub const READ: &str = "urn:cap:ui:workspace:read:person:";
/// A workspace partition's write grant: `{WRITE}{person}`.
pub const WRITE: &str = "urn:cap:ui:workspace:write:person:";
/// What a Source declares: any workspace read grant (the floor); the person is checked after.
pub const READ_ANY: &str = "urn:cap:ui:workspace:read:*";
/// What a Sink declares: any workspace write grant (the floor); the person is checked after.
///
/// ★ Ledger #4768 keeps this the floor: a downgraded person who keeps reading what they saved
/// holds no write grant, so a save is refused AT the floor, before the endpoint is entered, and
/// what an action declares is what it enforces (`urn:kernel:actions` does not offer them a save).
pub const WRITE_ANY: &str = "urn:cap:ui:workspace:write:*";
/// The Sink argument that narrows the lenses a saved atom's panes may name: the lens names
/// separated by spaces. A door that draws only some lenses sets it on every save it forwards
/// (`crate::workspace_page`'s Sink route sets it to its `LENSES`), so a save through that door
/// never stores a pane the door could not draw. Without it any lens is kept, as before: the
/// store draws nothing, and gonk's other lenses (`gonk-item`, `gonk-dashboard`) are saved
/// through the store's own name. It only narrows, so a caller who sends it narrows only its
/// own save.
pub const SERVED_LENSES: &str = "served-lenses";
/// The most versions one person's partition keeps, across all of its workspaces.
pub const MAX_VERSIONS: u64 = 10_000;
/// The saved record's schema.
pub const SCHEMA: u32 = 1;

const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";
const XSD_INTEGER: &str = "http://www.w3.org/2001/XMLSchema#integer";
const JSON: &str = "application/json";

/// One saved version's record on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// The record's schema: [`SCHEMA`].
    pub schema: u32,
    /// Its number, from 1.
    pub n: u64,
    /// When it was saved, RFC 3339 in UTC with milliseconds.
    pub at: String,
    /// The atom, as it was given (validated).
    pub atom: String,
}

/// What a name under [`workspace::PREFIX`] asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// The bare name: the latest version, or a save.
    Latest,
    /// One version by number.
    Version(u64),
    /// The version in force at an instant.
    AsOf(chrono::DateTime<chrono::Utc>),
    /// Every version's number and time.
    Versions,
    /// The edit Sink (`…:edit`): an edit applied to the latest version, saved as the next.
    Edit,
    /// The revert Sink (`…:revert`): an earlier version's content, saved as the next.
    Revert,
    /// The copy Sink (`…:copy`): the latest version saved as version 1 of a new workspace in
    /// the caller's own partition.
    Copy,
}

/// Split a name into its workspace IRI, person, name and what it asks for, or `None` when it is
/// not a workspace's name.
///
/// ⚠ For whoever builds shared grants: `ikigai_ui::workspace::parse_name` splits at the LAST
/// `:name:`, so a person IRI may itself hold `:name:`. A shared-read grant
/// `{READ}{P}:name:{x}` ([`may_read`]) is then spelled exactly as the whole-partition grant
/// `{READ}{Q}` of the pseudo-person `Q = {P}:name:{x}`, and whoever holds one holds the other.
/// Nothing can exploit that today, since this store and gonk's grants mint no shared grant
/// (`grants::workspace_grants` gives a person only their own partition). Before minting one,
/// give the two grants spellings that cannot collide, or refuse a person IRI holding `:name:`.
pub fn parse(iri: &str) -> Option<(String, String, String, Asked)> {
    let (base, asked) = if let Some((base, n)) = iri.rsplit_once(":version:") {
        (base, Asked::Version(n.parse().ok().filter(|n| *n > 0)?))
    } else if let Some((base, at)) = iri.rsplit_once(":as-of:") {
        let at = chrono::DateTime::parse_from_rfc3339(at).ok()?;
        (base, Asked::AsOf(at.with_timezone(&chrono::Utc)))
    } else if let Some(base) = iri.strip_suffix(":versions") {
        (base, Asked::Versions)
    } else if let Some((base, asked)) = [
        (":edit", Asked::Edit),
        (":revert", Asked::Revert),
        (":copy", Asked::Copy),
    ]
    .into_iter()
    .find_map(|(suffix, asked)| {
        // Only when what is left is a workspace's name: `…:name:edit` is a workspace called
        // `edit`, and `parse_name` refuses `name:edit` as a key.
        let base = iri.strip_suffix(suffix)?;
        workspace::parse_name(base)?;
        Some((base, asked))
    }) {
        (base, asked)
    } else {
        (iri, Asked::Latest)
    };
    let (person, name) = workspace::parse_name(base)?;
    Some((
        base.to_string(),
        person.to_string(),
        name.to_string(),
        asked,
    ))
}

/// Whether `capability` may read `person`'s workspace `name`.
pub fn may_read(capability: &Capability, person: &str, name: &str) -> bool {
    capability.allows(&format!("{READ}{person}"))
        || capability.allows(&format!("{READ}{person}:name:{name}"))
}

/// Whether `capability` may save into `person`'s partition.
pub fn may_write(capability: &Capability, person: &str) -> bool {
    capability.allows(&format!("{WRITE}{person}"))
}

/// The sha256 hex of `iri`: one 64-byte file name for any IRI, and no two IRIs share one.
fn digest(iri: &str) -> String {
    Sha256::digest(iri.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The version number a file name `{n}.json` holds, if it is one.
fn number(name: &std::ffi::OsStr) -> Option<u64> {
    name.to_str()?
        .strip_suffix(".json")?
        .parse()
        .ok()
        .filter(|n| *n > 0)
}

/// The versions of every workspace, one directory per person and workspace under a root, or in
/// memory.
#[derive(Debug, Clone)]
pub struct Versions {
    root: Option<PathBuf>,
    memory: Arc<Mutex<BTreeMap<String, Vec<Saved>>>>,
    lock: Arc<Mutex<()>>,
    cap: u64,
}

impl Versions {
    /// Versions kept under `root` (created `0700` when the first version is saved).
    pub fn at(root: impl Into<PathBuf>) -> Versions {
        Versions {
            root: Some(root.into()),
            memory: Arc::default(),
            lock: Arc::default(),
            cap: MAX_VERSIONS,
        }
    }

    /// Versions kept in memory only, for tests.
    pub fn in_memory() -> Versions {
        Versions {
            root: None,
            memory: Arc::default(),
            lock: Arc::default(),
            cap: MAX_VERSIONS,
        }
    }

    /// The same store, each person's partition holding at most `cap` versions.
    pub fn with_cap(mut self, cap: u64) -> Versions {
        self.cap = cap;
        self
    }

    fn person_dir(root: &Path, workspace: &str) -> Option<PathBuf> {
        let (person, _) = workspace::parse_name(workspace)?;
        Some(root.join(digest(person)))
    }

    fn dir(root: &Path, workspace: &str) -> Result<PathBuf> {
        let person = Self::person_dir(root, workspace)
            .ok_or_else(|| Error::NotFound(format!("`{workspace}` is not a workspace")))?;
        Ok(person.join(digest(workspace)))
    }

    /// The version numbers saved in `dir`, read from the file names alone.
    fn numbers(dir: &Path) -> Result<Vec<u64>> {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io(dir, e)),
        };
        let mut numbers = Vec::new();
        for entry in entries {
            if let Some(n) = number(&entry.map_err(|e| io(dir, e))?.file_name()) {
                numbers.push(n);
            }
        }
        numbers.sort_unstable();
        Ok(numbers)
    }

    fn read(dir: &Path, n: u64) -> Result<Option<Saved>> {
        let path = dir.join(format!("{n}.json"));
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io(&path, e)),
        };
        serde_json::from_slice(&bytes).map(Some).map_err(|e| {
            Error::Endpoint(format!("`{}` is not a saved version: {e}", path.display()))
        })
    }

    /// Every version of `workspace`, oldest first.
    pub fn list(&self, workspace: &str) -> Result<Vec<Saved>> {
        let Some(root) = &self.root else {
            let memory = self.memory.lock().expect("the versions lock");
            return Ok(memory.get(workspace).cloned().unwrap_or_default());
        };
        let dir = Self::dir(root, workspace)?;
        let mut saved = Vec::new();
        for n in Self::numbers(&dir)? {
            saved.extend(Self::read(&dir, n)?);
        }
        Ok(saved)
    }

    /// The latest version's number of `workspace`, 0 for none, from the file names alone.
    pub fn latest_number(&self, workspace: &str) -> Result<u64> {
        let Some(root) = &self.root else {
            let memory = self.memory.lock().expect("the versions lock");
            return Ok(memory.get(workspace).map_or(0, |v| v.len() as u64));
        };
        Ok(Self::numbers(&Self::dir(root, workspace)?)?
            .last()
            .copied()
            .unwrap_or(0))
    }

    /// How many versions `workspace`'s person keeps, across all of their workspaces.
    fn partition_count(&self, workspace: &str) -> Result<u64> {
        let Some((person, _)) = workspace::parse_name(workspace) else {
            return Ok(0);
        };
        let Some(root) = &self.root else {
            let memory = self.memory.lock().expect("the versions lock");
            return Ok(memory
                .iter()
                .filter(|(k, _)| workspace::parse_name(k).is_some_and(|(p, _)| p == person))
                .map(|(_, v)| v.len() as u64)
                .sum());
        };
        let person_dir = root.join(digest(person));
        let entries = match std::fs::read_dir(&person_dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(io(&person_dir, e)),
        };
        let mut count = 0;
        for entry in entries {
            let path = entry.map_err(|e| io(&person_dir, e))?.path();
            if path.is_dir() {
                count += Self::numbers(&path)?.len() as u64;
            }
        }
        Ok(count)
    }

    /// Whether `person` (a person IRI, as in their workspaces' names) has saved at least one
    /// version of any workspace (ledger #4768: a writer later downgraded to read-only keeps
    /// reading what they saved). Stops at the first version found; an absent partition is
    /// `false`.
    pub fn has_saved(&self, person: &str) -> Result<bool> {
        let Some(root) = &self.root else {
            let memory = self.memory.lock().expect("the versions lock");
            return Ok(memory.iter().any(|(k, v)| {
                !v.is_empty() && workspace::parse_name(k).is_some_and(|(p, _)| p == person)
            }));
        };
        let person_dir = root.join(digest(person));
        let entries = match std::fs::read_dir(&person_dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(io(&person_dir, e)),
        };
        for entry in entries {
            let path = entry.map_err(|e| io(&person_dir, e))?.path();
            if !path.is_dir() {
                continue;
            }
            for file in std::fs::read_dir(&path).map_err(|e| io(&path, e))? {
                if number(&file.map_err(|e| io(&path, e))?.file_name()).is_some() {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// The latest version of `workspace`, if any.
    pub fn latest(&self, workspace: &str) -> Result<Option<Saved>> {
        match self.latest_number(workspace)? {
            0 => Ok(None),
            n => self.version(workspace, n),
        }
    }

    /// Version `n` of `workspace`, if saved.
    pub fn version(&self, workspace: &str, n: u64) -> Result<Option<Saved>> {
        let Some(root) = &self.root else {
            let memory = self.memory.lock().expect("the versions lock");
            return Ok(memory
                .get(workspace)
                .and_then(|v| v.iter().find(|s| s.n == n).cloned()));
        };
        Self::read(&Self::dir(root, workspace)?, n)
    }

    /// The highest version of `workspace` saved at or before `at`: read newest first, stopping
    /// at the first one old enough.
    pub fn as_of(
        &self,
        workspace: &str,
        at: chrono::DateTime<chrono::Utc>,
    ) -> Result<Option<Saved>> {
        let in_force =
            |s: &Saved| chrono::DateTime::parse_from_rfc3339(&s.at).is_ok_and(|saved| saved <= at);
        let Some(root) = &self.root else {
            return Ok(self.list(workspace)?.into_iter().rfind(in_force));
        };
        let dir = Self::dir(root, workspace)?;
        for n in Self::numbers(&dir)?.into_iter().rev() {
            if let Some(saved) = Self::read(&dir, n)?.filter(in_force) {
                return Ok(Some(saved));
            }
        }
        Ok(None)
    }

    /// Save `atom` as the next version of `workspace`, saved at `at`, when the latest version is
    /// `if_version` (if given): its number. A version is never rewritten.
    pub fn save(
        &self,
        workspace: &str,
        atom: &[u8],
        at: chrono::DateTime<chrono::Utc>,
        if_version: Option<u64>,
    ) -> Result<u64> {
        workspace::validate(atom)?;
        let atom = std::str::from_utf8(atom)
            .map_err(|_| Error::InvalidArgument {
                name: "content".into(),
                detail: "the atom is not UTF-8".into(),
            })?
            .to_string();
        let _held = self.lock.lock().expect("the versions lock");
        let latest = self.latest_number(workspace)?;
        if let Some(asked) = if_version {
            if asked != latest {
                return Err(changed(workspace, latest, asked));
            }
        }
        if self.partition_count(workspace)? >= self.cap {
            return Err(Error::Refused(format!(
                "This person's workspaces already keep {} versions, the most this server keeps \
                 for one person, so nothing was saved. Ask the operator to raise the limit.",
                self.cap
            )));
        }
        let n = latest + 1;
        let saved = Saved {
            schema: SCHEMA,
            n,
            at: at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            atom,
        };
        match &self.root {
            None => {
                let mut memory = self.memory.lock().expect("the versions lock");
                memory.entry(workspace.to_string()).or_default().push(saved);
            }
            Some(root) => {
                let dir = Self::dir(root, workspace)?;
                create_dirs_synced(&dir)?;
                let body = serde_json::to_vec(&saved).expect("a saved version serializes");
                write_once(&dir, n, &body).map_err(|e| match e {
                    Written::Taken => changed(workspace, n, latest),
                    Written::Io(path, e) => io(&path, e),
                })?;
            }
        }
        Ok(n)
    }
}

/// Create `dir` and any parent it needs, `0700` ([`crate::backup::create_private_dir`]), and
/// fsync each directory created and its parent, so the entries that name them are on disk
/// before a version is saved inside them. A directory another save created first is fsynced
/// again, which is harmless.
fn create_dirs_synced(dir: &Path) -> Result<()> {
    let missing: Vec<PathBuf> = dir
        .ancestors()
        .take_while(|d| !d.as_os_str().is_empty() && !d.exists())
        .map(Path::to_path_buf)
        .collect();
    crate::backup::create_private_dir(dir).map_err(|e| io(dir, e))?;
    for created in missing {
        std::fs::File::open(&created)
            .and_then(|d| d.sync_all())
            .map_err(|e| io(&created, e))?;
        let Some(parent) = created.parent().filter(|p| !p.as_os_str().is_empty()) else {
            continue;
        };
        std::fs::File::open(parent)
            .and_then(|d| d.sync_all())
            .map_err(|e| io(parent, e))?;
    }
    Ok(())
}

enum Written {
    /// `{n}.json` was already there: another save landed first.
    Taken,
    Io(PathBuf, std::io::Error),
}

/// Write `body` as `dir/{n}.json`, never replacing one that exists: a private temporary,
/// fsynced, hard-linked to the name, the temporary removed, the directory fsynced.
///
/// The temporary is `.{n}.{pid}.{nanos}.tmp`, not `.{n}.tmp`: a second process's save of the
/// same version removes a crashed `.{n}.tmp` before it creates its own, so a shared name would
/// let it remove the first process's temporary in flight and link its own half-written one.
fn write_once(dir: &Path, n: u64, body: &[u8]) -> std::result::Result<(), Written> {
    use std::io::Write;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let temp = dir.join(format!(".{n}.{}.{nanos}.tmp", std::process::id()));
    let path = dir.join(format!("{n}.json"));
    let wrote = (|| {
        let mut file = crate::backup::create_private(&temp)?;
        file.write_all(body)?;
        file.sync_all()
    })();
    if let Err(e) = wrote {
        let _ = std::fs::remove_file(&temp);
        return Err(Written::Io(temp, e));
    }
    let linked = std::fs::hard_link(&temp, &path);
    let _ = std::fs::remove_file(&temp);
    match linked {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(Written::Taken),
        Err(e) => return Err(Written::Io(path, e)),
        Ok(()) => {}
    }
    std::fs::File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| Written::Io(dir.to_path_buf(), e))
}

fn changed(workspace: &str, latest: u64, asked: u64) -> Error {
    Error::Conflict(format!(
        "This workspace changed in another window: `{workspace}` is at version {latest}, not \
         {asked}, so your last change was not saved. Read the latest version and make the \
         change again."
    ))
}

fn io(path: &Path, e: std::io::Error) -> Error {
    Error::Unavailable(format!("the workspace store at `{}`: {e}", path.display()))
}

/// One version as the store answers it: the atom, its type saying which version it is.
fn version_rep(saved: Saved) -> Representation {
    Representation::new(
        ReprType::new(JSON).with_param("version", saved.n.to_string()),
        saved.atom.into_bytes(),
    )
}

fn not_found(iri: &str) -> Error {
    Error::NotFound(format!("`{iri}`: no such workspace version is saved"))
}

/// Answer one request for a workspace name.
pub fn answer(versions: &Versions, inv: &Invocation<'_>) -> Result<Representation> {
    let iri = inv.request.target.as_str();
    let (base, person, name, asked) =
        parse(iri).ok_or_else(|| Error::NotFound(format!("`{iri}` is not a workspace")))?;
    match inv.request.verb {
        Verb::Source => {
            if !may_read(inv.capability, &person, &name) {
                return Err(Error::Denied(
                    format!(
                        "Reading `{base}` needs `{READ}{person}` or `{READ}{person}:name:{name}`; \
                         this sign-in holds neither, so nothing was read."
                    )
                    .into(),
                ));
            }
            match asked {
                Asked::Latest => versions.latest(&base)?.map(version_rep),
                // A saved version never changes, so its answer is cacheable (ledger #4483).
                Asked::Version(n) => versions
                    .version(&base, n)?
                    .map(|s| version_rep(s).cacheable()),
                Asked::AsOf(at) => versions.as_of(&base, at)?.map(version_rep),
                Asked::Edit | Asked::Revert | Asked::Copy => {
                    return Err(Error::Refused(format!(
                        "`{iri}` is a Sink: post to it, it has nothing to read."
                    )))
                }
                Asked::Versions => {
                    let list: Vec<_> = versions
                        .list(&base)?
                        .into_iter()
                        .map(|s| {
                            serde_json::json!({
                                "version": s.n,
                                "iri": workspace::version(&base, s.n),
                                "saved": s.at,
                            })
                        })
                        .collect();
                    Some(Representation::new(
                        ReprType::new(JSON),
                        serde_json::to_vec(&list).expect("a list serializes"),
                    ))
                }
            }
            .ok_or_else(|| not_found(iri))
        }
        Verb::Sink => match asked {
            Asked::Latest => save_latest(versions, inv, &base, &person),
            Asked::Edit => edit_sink(versions, inv, &base, &person),
            Asked::Revert => revert_sink(versions, inv, &base, &person),
            Asked::Copy => copy_sink(versions, inv, &base, &person, &name),
            _ => Err(Error::Refused(format!(
                "`{iri}` is a saved version, and a saved version is never rewritten, so \
                 nothing was saved. Save to `{base}` instead."
            ))),
        },
        verb => Err(Error::Endpoint(format!(
            "`{iri}` answers Source and Sink, not {verb:?}"
        ))),
    }
}

fn not_writer(base: &str, person: &str) -> Error {
    Error::Denied(
        format!(
            "Saving `{base}` needs `{WRITE}{person}`; this sign-in does not hold it, \
             so nothing was saved."
        )
        .into(),
    )
}

fn parse_version(inv: &Invocation<'_>, name: &str) -> Result<Option<u64>> {
    inv.optional_str(name)?
        .map(|n| {
            n.trim().parse::<u64>().map_err(|_| Error::InvalidArgument {
                name: name.into(),
                detail: format!("`{n}` is not a version number"),
            })
        })
        .transpose()
}

/// The bare name's Sink: save `content` as the next version.
fn save_latest(
    versions: &Versions,
    inv: &Invocation<'_>,
    base: &str,
    person: &str,
) -> Result<Representation> {
    if !may_write(inv.capability, person) {
        return Err(not_writer(base, person));
    }
    let body = inv.inline_arg("content")?;
    check_served(&workspace::validate(body)?, &served_lenses(inv)?)?;
    let if_version = parse_version(inv, "if-version")?;
    let n = versions.save(base, body, chrono::Utc::now(), if_version)?;
    Ok(Representation::new(
        ReprType::new(JSON).with_param("version", n.to_string()),
        serde_json::to_vec(&serde_json::json!({
            "version": n,
            "iri": workspace::version(base, n),
        }))
        .expect("an answer serializes"),
    ))
}

/// The lens a pane's content names, if it names one: `lens:{lens}:…`, or the same under
/// `urn:iki:ui:screen:name:` (what ikigai-ui's `workspace::content` reads it as).
pub fn pane_lens(content: &str) -> Option<&str> {
    let screen = content
        .strip_prefix("urn:iki:ui:screen:name:")
        .unwrap_or(content);
    let rest = screen.strip_prefix("lens:")?;
    Some(rest.split(':').next().unwrap_or(rest))
}

/// The request's [`SERVED_LENSES`], if it carries the argument.
fn served_lenses(inv: &Invocation<'_>) -> Result<Option<Vec<String>>> {
    Ok(inv
        .optional_str(SERVED_LENSES)?
        .map(|s| s.split_whitespace().map(str::to_string).collect()))
}

/// `atom` when every lens its panes name is one of `served` (or nothing narrows them); else
/// refused in words, naming the pane, its lens and the lenses served, and nothing is saved.
fn check_served(atom: &workspace::Workspace, served: &Option<Vec<String>>) -> Result<()> {
    let Some(served) = served else {
        return Ok(());
    };
    for (key, pane) in &atom.panes {
        if let Some(lens) = pane_lens(&pane.content) {
            if !served.iter().any(|s| s == lens) {
                return Err(Error::InvalidArgument {
                    name: "content".into(),
                    detail: format!(
                        "pane `{key}` (\u{201c}{}\u{201d}) names the lens `{lens}`, which this \
                         page does not serve; it serves {}. Nothing was saved.",
                        pane.label,
                        served.join(", ")
                    ),
                });
            }
        }
    }
    Ok(())
}

fn html(body: String) -> Representation {
    Representation::new(ReprType::new("text/html"), body.into_bytes())
}

/// A save that lost a race to another window says what `ikigai-ui` says of a stale
/// `if-version` ([`workspace::CHANGED_ELSEWHERE`]).
fn elsewhere(e: Error) -> Error {
    match e {
        Error::Conflict(_) => Error::Conflict(workspace::CHANGED_ELSEWHERE.into()),
        e => e,
    }
}

/// Every inline argument as text: what an edit's own arguments are read from.
fn text_args(inv: &Invocation<'_>) -> BTreeMap<String, String> {
    inv.request
        .args
        .iter()
        .filter(|(k, _)| k.as_str() != "rest" && k.as_str() != SERVED_LENSES)
        .filter_map(|(k, v)| match v {
            ikigai_core::ArgRef::Inline(b) => {
                Some((k.clone(), std::str::from_utf8(b).ok()?.to_string()))
            }
            _ => None,
        })
        .collect()
}

/// `…:edit`: the edit applied to the latest version, saved as the next. `if-version` is
/// required, and a stale one answers Conflict saying [`workspace::CHANGED_ELSEWHERE`].
fn edit_sink(
    versions: &Versions,
    inv: &Invocation<'_>,
    base: &str,
    person: &str,
) -> Result<Representation> {
    if !may_write(inv.capability, person) {
        return Err(not_writer(base, person));
    }
    let args = text_args(inv);
    let latest = versions.latest(base)?.ok_or_else(|| not_found(base))?;
    workspace::check_version(&args, latest.n)?;
    let current = workspace::validate(latest.atom.as_bytes())?;
    let edited = workspace::apply_with(&current, &args, &[])?;
    check_served(&edited.workspace, &served_lenses(inv)?)?;
    versions
        .save(
            base,
            &workspace::atom(&edited.workspace),
            chrono::Utc::now(),
            Some(latest.n),
        )
        .map_err(elsewhere)?;
    Ok(html(workspace::edited_html(
        base,
        edited.pane.as_deref(),
        &edited.said,
    )))
}

/// `…:revert`: version `to-version`'s content, saved as the next version.
fn revert_sink(
    versions: &Versions,
    inv: &Invocation<'_>,
    base: &str,
    person: &str,
) -> Result<Representation> {
    if !may_write(inv.capability, person) {
        return Err(not_writer(base, person));
    }
    let to = parse_version(inv, "to-version")?
        .ok_or_else(|| Error::MissingArgument("to-version".into()))?;
    let latest = versions.latest_number(base)?;
    if latest == 0 {
        return Err(not_found(base));
    }
    if let Some(asked) = parse_version(inv, "if-version")? {
        if asked != latest {
            return Err(Error::Conflict(workspace::CHANGED_ELSEWHERE.into()));
        }
    }
    let earlier = versions
        .version(base, to)?
        .filter(|_| to >= 1 && to <= latest)
        .ok_or_else(|| Error::InvalidArgument {
            name: "to-version".into(),
            detail: format!("`{to}` is not a version of this workspace (1 to {latest})"),
        })?;
    check_served(
        &workspace::validate(earlier.atom.as_bytes())?,
        &served_lenses(inv)?,
    )?;
    let n = versions
        .save(
            base,
            earlier.atom.as_bytes(),
            chrono::Utc::now(),
            Some(latest),
        )
        .map_err(elsewhere)?;
    Ok(html(workspace::edited_html(
        base,
        None,
        &format!("Reverted to version {to}, saved as version {n}."),
    )))
}

/// The person a capability's write grant names: the one `{WRITE}{person}` partition grant it
/// holds, none when it holds none or several (a copy then has no one to be the owner).
fn caller_person(capability: &Capability) -> Option<String> {
    let mut found = capability
        .scopes()?
        .iter()
        .filter_map(|s| s.strip_prefix(WRITE))
        .filter(|p| !p.is_empty() && !p.contains(":name:"));
    let person = found.next()?;
    found.next().is_none().then(|| person.to_string())
}

/// `…:copy`: the latest version, saved as version 1 of a new name in the CALLER's own
/// partition, labeled `label` (default "{label} (copy)"). The workspace copied is only read.
fn copy_sink(
    versions: &Versions,
    inv: &Invocation<'_>,
    base: &str,
    owner: &str,
    name: &str,
) -> Result<Representation> {
    if !may_read(inv.capability, owner, name) {
        return Err(Error::Denied(
            format!(
                "Copying `{base}` needs `{READ}{owner}` or `{READ}{owner}:name:{name}`; this \
                 sign-in holds neither, so nothing was copied."
            )
            .into(),
        ));
    }
    let caller = caller_person(inv.capability).ok_or_else(|| {
        Error::Denied(
            format!(
                "A copy is saved in the caller's own partition and this sign-in holds no \
                 `{WRITE}{{person}}` for one, so nothing was copied."
            )
            .into(),
        )
    })?;
    let latest = versions.latest(base)?.ok_or_else(|| not_found(base))?;
    let source = workspace::validate(latest.atom.as_bytes())?;
    let label = match inv.optional_str("label")? {
        Some(label) => label.trim().to_string(),
        None => workspace::copy_label(&source.label),
    };
    let copy = workspace::copied(&source, &label)?;
    check_served(&copy, &served_lenses(inv)?)?;
    let iri = copy_iri(&caller, &label, |iri| versions.latest_number(iri))?;
    versions
        .save(&iri, &workspace::atom(&copy), chrono::Utc::now(), Some(0))
        .map_err(elsewhere)?;
    let said = if caller == owner {
        format!("Saved as a new workspace, \u{201c}{label}\u{201d}.")
    } else {
        workspace::shared_sentence(person_name(owner), &label)
    };
    Ok(html(workspace::copied_html(&iri, &said)))
}

/// The name a copy is saved under: `workspace::copy_name`'s first name in `caller`'s partition
/// that `latest` says holds no version. `copy_name` asks only whether a name is taken, so a read
/// that fails is kept and answered, never taken for "taken" (which would ask again for ever) nor
/// for "free" (which would save into a name nobody could read).
fn copy_iri(caller: &str, label: &str, latest: impl Fn(&str) -> Result<u64>) -> Result<String> {
    let failed = std::cell::RefCell::new(None);
    let iri = workspace::copy_name(caller, label, |iri| match latest(iri) {
        Ok(n) => n > 0,
        Err(e) => {
            failed.borrow_mut().get_or_insert(e);
            false
        }
    })?;
    match failed.into_inner() {
        Some(e) => Err(e),
        None => Ok(iri),
    }
}

/// What a person's IRI is called in a sentence: its last segment (`urn:person:alice` is `alice`).
fn person_name(person: &str) -> &str {
    person
        .rsplit([':', '/'])
        .find(|s| !s.is_empty())
        .unwrap_or(person)
}

fn rest() -> ArgSpec {
    ArgSpec::new("rest")
        .summary("{person}:name:{name}, with :version:{n}, :as-of:{instant} or :versions")
        .class(XSD_STRING)
        .binding()
        .example("urn:person:probe:name:probe")
}

/// `space` with every workspace name answered from `versions`.
pub fn bind(space: EndpointSpace, versions: Versions) -> EndpointSpace {
    let template =
        UriTemplate::parse(format!("{}{{rest}}", workspace::PREFIX)).expect("a constant template");
    space.bind(
        template,
        FnEndpoint::new("gonk-workspace-store", move |inv: &Invocation<'_>| {
            answer(&versions, inv)
        })
        .with_description(
            Description::new("gonk-workspace-store")
                .title("Workspace atoms, every version kept")
                .summary(
                    "A person's workspace atoms: Source the latest, a :version:{n}, an \
                     :as-of:{instant} or the :versions list; Sink the bare name with `content` \
                     (and `if-version`) to save a new version, or `:edit` (`if-version`), \
                     `:revert` (`to-version`) or `:copy` (`label`), the workspace screen's \
                     Sinks. No version is ever rewritten.",
                )
                .verb(Verb::Source)
                .verb(Verb::Sink)
                .action(
                    ActionSpec::new(Verb::Source)
                        .summary(
                            "The latest version, a :version:{n} (cacheable), an \
                             :as-of:{instant}, or the :versions list; application/json; \
                             version=n.",
                        )
                        .requires(READ_ANY)
                        .input(rest())
                        .output(JSON),
                )
                .action(
                    ActionSpec::new(Verb::Sink)
                        .summary("Save `content` as the next version; answers its number.")
                        .requires(WRITE_ANY)
                        .input(rest())
                        .input(
                            ArgSpec::new("content")
                                .class(XSD_STRING)
                                .optional()
                                .summary("the workspace atom, as JSON (the bare name's Sink)"),
                        )
                        .input(
                            ArgSpec::new("to-version")
                                .class(XSD_INTEGER)
                                .optional()
                                .summary(
                                    "`:revert`: the version whose content is saved as the next",
                                ),
                        )
                        .input(
                            ArgSpec::new("label")
                                .class(XSD_STRING)
                                .optional()
                                .summary("`:copy`: the copy's label (default \"{label} (copy)\")"),
                        )
                        .open_arguments(
                            "`:edit`: `op` and the op's own arguments (ikigai-ui \
                             `docs/design/workspace.md` section 5A)",
                        )
                        .input(
                            ArgSpec::new(SERVED_LENSES)
                                .class(XSD_STRING)
                                .optional()
                                .summary(
                                    "the lens names a saved atom's panes may name, separated by \
                                     spaces; a save naming any other is refused",
                                ),
                        )
                        .input(
                            ArgSpec::new("if-version")
                                .class(XSD_INTEGER)
                                .optional()
                                .summary(
                                    "the version the edit was made against; refused with \
                                     Conflict when it is not the latest",
                                ),
                        )
                        .envelope("content")
                        .output(JSON),
                ),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name check that cannot be read answers the read's own error, and names no workspace to
    /// save into: the copy never reaches `Versions::save`.
    #[test]
    fn a_copy_name_whose_check_fails_answers_the_checks_error_and_no_name() {
        let asked = std::cell::Cell::new(0);
        let answer = copy_iri("urn:person:alice", "My Copy", |iri| {
            asked.set(asked.get() + 1);
            assert!(iri.ends_with(":name:my-copy"), "{iri}");
            Err(Error::Unavailable("the name check's own error".into()))
        });
        match answer {
            Err(Error::Unavailable(said)) => assert_eq!(said, "the name check's own error"),
            other => panic!("the check's error, and no name to save into: {other:?}"),
        }
        assert_eq!(asked.get(), 1, "asked once, never again for the next name");
        // A check that reads: the first free name.
        assert_eq!(
            copy_iri("urn:person:alice", "My Copy", |iri| Ok(u64::from(
                iri.ends_with(":name:my-copy")
            )))
            .unwrap(),
            "urn:iki:ui:workspace:person:urn:person:alice:name:my-copy-2"
        );
    }
}
