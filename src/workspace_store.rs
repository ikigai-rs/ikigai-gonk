//! A store for workspace atoms that keeps every version (ledger #3960; ikigai-ui
//! `docs/design/workspace.md` section 7, proposal 17, and decision 4: ikigai-ui stores nothing,
//! so the host keeps the versions, and a host whose store cannot keep them does not offer
//! `as-of`).
//!
//! | Name | Verb | What it answers |
//! |---|---|---|
//! | `urn:iki:ui:workspace:person:{person}:name:{name}` | Source | the latest version's atom |
//! | the same | Sink (`as`, optional `if-version`) | saves the atom as a new version, and answers its number |
//! | `…:name:{name}:version:{n}` | Source | version `n`, never rewritten |
//! | `…:name:{name}:as-of:{instant}` | Source | the highest version saved at or before the RFC 3339 `instant` |
//! | `…:name:{name}:versions` | Source | every version's number and when it was saved, as JSON |
//!
//! **Kept, never rewritten.** Each version is its own file, created with `create_new`, under a
//! directory per workspace: a save can only add a file, so no version is ever changed or lost.
//! A save is checked by `ikigai_ui::workspace::validate` first, so nothing that is not an atom
//! is stored.
//!
//! **Grants** (section 1, "Saved per person, shareable"): a read needs
//! `urn:cap:ui:workspace:read:person:{person}` (the whole partition) or
//! `urn:cap:ui:workspace:read:person:{person}:name:{name}` (one shared workspace), or the
//! partition's write grant; a save needs `urn:cap:ui:workspace:write:person:{person}`. The store
//! grants nothing: a workspace adds no authority (decision 10).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ikigai_core::{
    ArgSpec, Capability, Description, EndpointSpace, Error, FnEndpoint, Invocation, ReprType,
    Representation, Result, UriTemplate, Verb,
};
use ikigai_ui::workspace;
use serde::{Deserialize, Serialize};

/// A workspace partition's read grant: `{READ}{person}`, or `{READ}{person}:name:{name}`.
pub const READ: &str = "urn:cap:ui:workspace:read:person:";
/// A workspace partition's write grant: `{WRITE}{person}`.
pub const WRITE: &str = "urn:cap:ui:workspace:write:person:";

/// One saved version's record on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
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
}

/// Split a name into its workspace IRI, person, name and what it asks for, or `None` when it is
/// not a workspace's name.
pub fn parse(iri: &str) -> Option<(String, String, String, Asked)> {
    let (base, asked) = if let Some((base, n)) = iri.rsplit_once(":version:") {
        (base, Asked::Version(n.parse().ok().filter(|n| *n > 0)?))
    } else if let Some((base, at)) = iri.rsplit_once(":as-of:") {
        let at = chrono::DateTime::parse_from_rfc3339(at).ok()?;
        (base, Asked::AsOf(at.with_timezone(&chrono::Utc)))
    } else if let Some(base) = iri.strip_suffix(":versions") {
        (base, Asked::Versions)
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
        || may_write(capability, person)
}

/// Whether `capability` may save into `person`'s partition.
pub fn may_write(capability: &Capability, person: &str) -> bool {
    capability.allows(&format!("{WRITE}{person}"))
}

/// The versions of every workspace, one directory per workspace under a root, or in memory.
#[derive(Debug, Clone)]
pub struct Versions {
    root: Option<PathBuf>,
    memory: Arc<Mutex<BTreeMap<String, Vec<Saved>>>>,
    lock: Arc<Mutex<()>>,
}

impl Versions {
    /// Versions kept under `root` (created when the first version is saved).
    pub fn at(root: impl Into<PathBuf>) -> Versions {
        Versions {
            root: Some(root.into()),
            memory: Arc::default(),
            lock: Arc::default(),
        }
    }

    /// Versions kept in memory only, for tests.
    pub fn in_memory() -> Versions {
        Versions {
            root: None,
            memory: Arc::default(),
            lock: Arc::default(),
        }
    }

    fn dir(root: &Path, workspace: &str) -> PathBuf {
        // Hex, so any IRI is one safe file name and no two IRIs share one.
        let hex: String = workspace.bytes().map(|b| format!("{b:02x}")).collect();
        root.join(hex)
    }

    /// Every version of `workspace`, oldest first.
    pub fn list(&self, workspace: &str) -> Result<Vec<Saved>> {
        let Some(root) = &self.root else {
            let memory = self.memory.lock().expect("the versions lock");
            return Ok(memory.get(workspace).cloned().unwrap_or_default());
        };
        let dir = Self::dir(root, workspace);
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io(&dir, e)),
        };
        let mut saved = Vec::new();
        for entry in entries {
            let path = entry.map_err(|e| io(&dir, e))?.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let bytes = std::fs::read(&path).map_err(|e| io(&path, e))?;
            let one: Saved = serde_json::from_slice(&bytes).map_err(|e| {
                Error::Endpoint(format!("`{}` is not a saved version: {e}", path.display()))
            })?;
            saved.push(one);
        }
        saved.sort_by_key(|s| s.n);
        Ok(saved)
    }

    /// The latest version of `workspace`, if any.
    pub fn latest(&self, workspace: &str) -> Result<Option<Saved>> {
        Ok(self.list(workspace)?.pop())
    }

    /// Version `n` of `workspace`, if saved.
    pub fn version(&self, workspace: &str, n: u64) -> Result<Option<Saved>> {
        Ok(self.list(workspace)?.into_iter().find(|s| s.n == n))
    }

    /// The highest version of `workspace` saved at or before `at`.
    pub fn as_of(
        &self,
        workspace: &str,
        at: chrono::DateTime<chrono::Utc>,
    ) -> Result<Option<Saved>> {
        Ok(self
            .list(workspace)?
            .into_iter()
            .rfind(|s| chrono::DateTime::parse_from_rfc3339(&s.at).is_ok_and(|saved| saved <= at)))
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
                name: "as".into(),
                detail: "the atom is not UTF-8".into(),
            })?
            .to_string();
        let _held = self.lock.lock().expect("the versions lock");
        let latest = self.latest(workspace)?.map_or(0, |s| s.n);
        if let Some(asked) = if_version {
            if asked != latest {
                return Err(Error::Conflict(format!(
                    "`{workspace}` is at version {latest}, not {asked}: nothing was saved. \
                     Read the latest version and make the change again"
                )));
            }
        }
        let saved = Saved {
            n: latest + 1,
            at: at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            atom,
        };
        match &self.root {
            None => {
                let mut memory = self.memory.lock().expect("the versions lock");
                memory.entry(workspace.to_string()).or_default().push(saved);
            }
            Some(root) => {
                use std::io::Write;
                let dir = Self::dir(root, workspace);
                std::fs::create_dir_all(&dir).map_err(|e| io(&dir, e))?;
                let path = dir.join(format!("{}.json", latest + 1));
                let body = serde_json::to_vec(&saved).expect("a saved version serializes");
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                    .map_err(|e| io(&path, e))?;
                file.write_all(&body).map_err(|e| io(&path, e))?;
                file.sync_all().map_err(|e| io(&path, e))?;
            }
        }
        Ok(latest + 1)
    }
}

fn io(path: &Path, e: std::io::Error) -> Error {
    Error::Unavailable(format!("the workspace store at `{}`: {e}", path.display()))
}

fn atom(saved: Saved) -> Representation {
    Representation::new(ReprType::new("application/json"), saved.atom.into_bytes())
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
                        "reading `{base}` needs `{READ}{person}` or `{READ}{person}:name:{name}`"
                    )
                    .into(),
                ));
            }
            match asked {
                Asked::Latest => versions.latest(&base)?.map(atom),
                Asked::Version(n) => versions.version(&base, n)?.map(atom),
                Asked::AsOf(at) => versions.as_of(&base, at)?.map(atom),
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
                        ReprType::new("application/json"),
                        serde_json::to_vec(&list).expect("a list serializes"),
                    ))
                }
            }
            .ok_or_else(|| not_found(iri))
        }
        Verb::Sink => {
            if asked != Asked::Latest {
                return Err(Error::Refused(format!(
                    "`{iri}`: a saved version is never rewritten; save to `{base}`"
                )));
            }
            if !may_write(inv.capability, &person) {
                return Err(Error::Denied(
                    format!("saving `{base}` needs `{WRITE}{person}`").into(),
                ));
            }
            let body = inv.inline_arg("as")?;
            let if_version = match inv.optional_str("if-version")? {
                None => None,
                Some(n) => Some(n.parse::<u64>().map_err(|_| Error::InvalidArgument {
                    name: "if-version".into(),
                    detail: format!("`{n}` is not a version number"),
                })?),
            };
            let n = versions.save(&base, body, chrono::Utc::now(), if_version)?;
            Ok(Representation::new(
                ReprType::new("application/json"),
                serde_json::to_vec(&serde_json::json!({
                    "version": n,
                    "iri": workspace::version(&base, n),
                }))
                .expect("an answer serializes"),
            ))
        }
        verb => Err(Error::Endpoint(format!(
            "`{iri}` answers Source and Sink, not {verb:?}"
        ))),
    }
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
                     :as-of:{instant} or the :versions list; Sink the bare name with `as` (and \
                     `if-version`) to save a new version. No version is ever rewritten.",
                )
                .verb(Verb::Source)
                .verb(Verb::Sink)
                .input(
                    ArgSpec::new("rest")
                        .summary("{person}:name:{name}, with :version:{n}, :as-of:{instant} or :versions")
                        .class("http://www.w3.org/2001/XMLSchema#string")
                        .binding()
                        .example("urn:person:probe:name:probe"),
                )
                .output("application/json"),
        ),
    )
}
