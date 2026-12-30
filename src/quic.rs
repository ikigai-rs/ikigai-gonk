//! The QUIC door: who is trusted, and what each trusted certificate may do.
//!
//! Two questions, answered by two different things, exactly as `ikigai serve quic://…`
//! answers them:
//!
//! 1. **Is this certificate trusted at all?** Mutual TLS with pinned certificates, no CA:
//!    the server presents `quic/server.crt`, and accepts a client only if it presents one of
//!    the certificates under `quic/clients/<name>/client.crt`. Read at startup, so adding a
//!    client takes a restart.
//! 2. **What may it do?** The certificate's SHA-256 fingerprint maps to a grant name in
//!    `clients.json`, and the grant name maps to capability scopes in `grants.json` — the
//!    cli's two files in the cli's two shapes. Read when a client connects, and read AGAIN on
//!    every call that arrives on its connection ([`current_authority`], ledger
//!    [#1710](http://localhost:1062/l/default/item/1710)): deleting a client's entry in either
//!    file refuses its next call, and narrowing its grant answers its next call under the
//!    narrower authority — on the connection it already holds, which a client answering the
//!    door's keep-alive may hold for days. A WIDENED grant waits for a new connection (a
//!    session only narrows), and the door closes every connection at
//!    [`MAX_CONNECTION_AGE`], so it arrives within that bound.
//!
//! **Fail closed at every step.** A trusted certificate with no grant is refused. A grant
//! that names no scopes (a typo, or one deleted from `grants.json`) is refused, not treated
//! as unrestricted. A grant naming a broad store token, an offering wildcard or the backup
//! family is refused ([`grant_refusal`]) — at startup, and again on every connection and
//! every call in case the file was edited after. An enrollment file
//! that does not parse stops the server rather than degrading it.
//!
//! Everything lives under `<config home>/gonk/`:
//!
//! ```text
//! gonk/clients.json              { "clients": { "<fingerprint>": { "grant": "laptop" } } }
//! gonk/grants.json               { "laptop": ["urn:cap:ledger:read:default", …] }
//! gonk/quic/server.crt, .key     this server's identity, generated on first use
//! gonk/quic/clients/<name>/      client.crt (trusted), server.crt (to pin), client.key (if minted here)
//! ```
//!
//! A `clients/<name>/` directory is laid out as `ikigai --cert-dir` expects, so a client
//! copies it and connects with `ikigai --connect quic://host:1062 --cert-dir <it>`.
//! Provisioning, rotation and trust distribution are not built: the server's certificate is
//! pinned by copying it, and a client admitted today is admitted until its entry is removed.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ikigai_core::Capability;
use ikigai_quic::{Identity, Minter, PeerIdentity, Session};
use serde_json::{json, Map, Value};

use crate::config::QuicBind;
use crate::grants::broad_store_scopes;

/// Where the QUIC door's files live.
#[derive(Debug, Clone)]
pub struct Layout {
    dir: PathBuf,
    enrolment_cache: Arc<crate::file_cache::FileCache<Enrolment>>,
    passkeys_cache: Arc<crate::file_cache::FileCache<BTreeMap<String, crate::identity::Enrolled>>>,
    grants_cache: Arc<crate::file_cache::FileCache<BTreeMap<String, Vec<String>>>>,
}

impl Layout {
    /// `<config home>/gonk`.
    pub fn in_config_home(config_home: &Path) -> Layout {
        Layout {
            dir: config_home.join("gonk"),
            enrolment_cache: Arc::default(),
            passkeys_cache: Arc::default(),
            grants_cache: Arc::default(),
        }
    }

    pub(crate) fn current_passkeys(
        &self,
    ) -> Result<Arc<BTreeMap<String, crate::identity::Enrolled>>, String> {
        // An absent clients file is an empty enrollment, so identity ends its sessions.
        // It never reuses a cached enrollment when the file cannot be opened.
        Ok(self
            .passkeys_cache
            .get_optional(&self.clients_json(), |text| {
                let doc =
                    serde_json::from_str(text).map_err(|e| format!("not a JSON object: {e}"))?;
                crate::identity::parse_passkeys(&doc)
            })?
            .unwrap_or_default())
    }

    pub(crate) fn current_grants(&self) -> Result<Arc<BTreeMap<String, Vec<String>>>, String> {
        self.grants_cache.get(&self.grants_json(), parse_grants)
    }

    /// gonk's own directory in the config home, `gonk/`: what everything else here is under.
    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    /// Where the log's segments land unless `log.toml` or `gonk.log.toml` says otherwise:
    /// `gonk/log/` (ledger #383).
    pub fn log_dir(&self) -> PathBuf {
        self.dir.join("log")
    }

    /// Make `gonk/` if it is missing, and set it to 0700. gonk calls this as it starts, before
    /// the log's folder is made inside it with the umask's mode (ledger #5472).
    pub fn keep_private(&self) -> Result<(), String> {
        private_dir(&self.dir)
    }

    /// `gonk/quic`.
    pub fn quic_dir(&self) -> PathBuf {
        self.dir.join("quic")
    }

    /// The server certificate, which every client pins.
    pub fn server_cert(&self) -> PathBuf {
        self.quic_dir().join("server.crt")
    }

    /// The server's private key.
    pub fn server_key(&self) -> PathBuf {
        self.quic_dir().join("server.key")
    }

    /// One directory per trusted client.
    ///
    /// ★ A client fingerprint here is one peer's view of a principal: treat it as opaque, and never assume another
    /// peer sees the same string (ledger #4555, the rule at [`crate::quic::client_iri`]).
    pub fn clients_dir(&self) -> PathBuf {
        self.quic_dir().join("clients")
    }

    /// Fingerprint → grant name.
    ///
    /// ★ The fingerprint key is one peer's view of a principal: treat it as opaque, and never assume another
    /// peer sees the same string (ledger #4555, the rule at [`crate::quic::client_iri`]).
    pub fn clients_json(&self) -> PathBuf {
        self.dir.join("clients.json")
    }

    /// Hold [`FileLock`] for one read-modify-write of [`clients_json`](Self::clients_json),
    /// blocking until no other writer, in this process or another, holds it.
    pub(crate) fn lock_clients(&self) -> Result<FileLock, String> {
        self.lock_beside("clients.json")
    }

    /// Hold [`FileLock`] for one read-modify-write of [`grants_json`](Self::grants_json)
    /// (ledger [#2777](http://localhost:1062/l/default/item/2777)).
    pub(crate) fn lock_grants(&self) -> Result<FileLock, String> {
        self.lock_beside("grants.json")
    }

    /// Hold [`FileLock`] for one read-modify-write of [`invites_json`](Self::invites_json)
    /// (ledger [#2777](http://localhost:1062/l/default/item/2777)).
    pub(crate) fn lock_invites(&self) -> Result<FileLock, String> {
        self.lock_beside("invites.json")
    }

    /// The exclusive lock on `.<name>.lock` beside the authority file `name`. With no
    /// directory there is no file to write, and nothing to hold: the write itself will fail.
    /// Every writer in this module makes the directory first with [`private_dir`], so the
    /// first command in an empty config home leaves `gonk/` at 0700, not the umask's mode
    /// (ledger #5472).
    ///
    /// ★ **Taken in one order: clients, then grants, then invites**, never the reverse, so two
    /// writers that each need two of them cannot wait on each other. And never twice in one
    /// thread: a second `flock` on a second descriptor of the same file waits on the first.
    fn lock_beside(&self, name: &str) -> Result<FileLock, String> {
        let path = self.dir.join(format!(".{name}.lock"));
        let file = match open_private(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(FileLock(None)),
            Err(e) => return Err(format!("opening {}: {e}", path.display())),
        };
        file.lock()
            .map_err(|e| format!("locking {}: {e}", path.display()))?;
        Ok(FileLock(Some(file)))
    }

    /// Grant name → scopes: what a fingerprint in [`clients_json`](Self::clients_json) is
    /// granted.
    ///
    /// ★ The fingerprint that reaches a grant through it is one peer's view of a principal: treat it as opaque, and never assume another
    /// peer sees the same string (ledger #4555, the rule at [`crate::quic::client_iri`]).
    pub fn grants_json(&self) -> PathBuf {
        self.dir.join("grants.json")
    }

    /// The live passkey sessions, so they survive a restart: SHA-256 of each token →
    /// principal, grant, issued, last used and end (ledger #3229; see [`crate::identity`]).
    pub fn sessions_json(&self) -> PathBuf {
        self.dir.join("sessions.json")
    }

    /// Outstanding passkey invites: SHA-256 of the code → grant and expiry.
    pub fn invites_json(&self) -> PathBuf {
        self.dir.join("invites.json")
    }

    /// The deployment display-rule table, validated before serving any page.
    pub fn display_rules_ttl(&self) -> PathBuf {
        self.dir.join("display-rules.ttl")
    }

    /// This deployment's render rules, replacing [`crate::rules::DEFAULT_RULES`] wholesale
    /// when the file exists. Read once at startup and served at the render-rules resource.
    pub fn render_rules_ttl(&self) -> PathBuf {
        self.dir.join("render-rules.ttl")
    }
}

/// The server identity, generated on first use. The `bool` says whether it was just made.
///
/// A certificate without its key (or the reverse) is refused rather than regenerated: every
/// client pins the certificate, and silently replacing it would break all of them.
pub fn server_identity(layout: &Layout) -> Result<(Identity, bool), String> {
    let (crt, key) = (layout.server_cert(), layout.server_key());
    match (crt.exists(), key.exists()) {
        (true, true) => Ok((
            Identity {
                cert_pem: read(&crt)?,
                key_pem: read(&key)?,
            },
            false,
        )),
        (false, false) => {
            // `gonk/` first: `create_dir_all` makes a missing parent with the umask's mode.
            private_dir(&layout.dir)?;
            private_dir(&layout.quic_dir())?;
            let identity = ikigai_quic::generate();
            write_private(&key, &identity.key_pem)?;
            write_private(&crt, &identity.cert_pem)?;
            Ok((identity, true))
        }
        _ => Err(format!(
            "{} and {} must exist together — restore the missing half, or remove both to \
             generate a new identity (every client then needs the new server.crt)",
            crt.display(),
            key.display()
        )),
    }
}

/// Every trusted client certificate, as `(name, PEM)`, in name order.
pub fn trusted_client_certs(layout: &Layout) -> Result<Vec<(String, String)>, String> {
    let dir = layout.clients_dir();
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("reading {}: {e}", dir.display())),
    };
    let mut trusted = Vec::new();
    for entry in entries.flatten() {
        let crt = entry.path().join("client.crt");
        if crt.is_file() {
            trusted.push((
                entry.file_name().to_string_lossy().into_owned(),
                read(&crt)?,
            ));
        }
    }
    trusted.sort();
    Ok(trusted)
}

/// A client bundle on disk.
#[derive(Debug)]
pub struct Bundle {
    /// `gonk/quic/clients/<name>`.
    pub dir: PathBuf,
    /// Lowercase hex SHA-256 of the client certificate — the `clients.json` key.
    pub fingerprint: String,
    /// Whether this call generated a private key into the bundle.
    pub key_minted: bool,
    /// The fingerprint of the certificate this call REPLACED (`rotate`), which the caller
    /// must take out of `clients.json` ([`unenrol`]) — `None` when nothing was replaced.
    pub replaced: Option<String>,
}

/// Trust a client: mint an identity into `clients/<name>/`, or import a certificate the
/// client generated itself (`import`), so its private key never leaves its machine.
///
/// ★ **An existing bundle is the client's IDENTITY, and only `rotate` replaces it** (ledger
/// #864, R7). An existing bundle is reused as it is, so `client add` is also how an existing
/// client is enrolled or re-granted — and `--force`, which replaces a GRANT, no longer
/// touches the key pair. Until R7, `--force` (the word the grant refusal tells an operator to
/// type) also minted a new key pair: the client's deployed certificate silently stopped being
/// trusted at the next restart, and its old fingerprint stayed enrolled beside the new one.
/// `rotate` says it out loud and reports the fingerprint it replaced in
/// [`Bundle::replaced`], for the caller to unenrol.
///
/// Importing over an existing bundle without `rotate` is refused (it would leave a private
/// key beside a certificate it does not match); with `rotate` the old key is removed.
pub fn add_client(
    layout: &Layout,
    name: &str,
    import: Option<&Path>,
    rotate: bool,
) -> Result<Bundle, String> {
    valid_name(name)?;
    let dir = layout.clients_dir().join(name);
    let existing = dir.join("client.crt");
    let exists = existing.is_file();
    if exists && import.is_some() && !rotate {
        return Err(format!(
            "client `{name}` already exists at {} — import under a new name, or pass --rotate \
             to replace its certificate (the old one stops being trusted)",
            dir.display()
        ));
    }
    if rotate && !exists {
        return Err(format!(
            "client `{name}` does not exist, so there is no identity to rotate — drop --rotate"
        ));
    }
    let replaced = if rotate {
        Some(fingerprint_of(&read(&existing)?, name)?)
    } else {
        None
    };
    let (server, _) = server_identity(layout)?;
    private_dir(&layout.dir)?;
    private_dir(&layout.quic_dir())?;
    private_dir(&layout.clients_dir())?;
    private_dir(&dir)?;
    let (cert_pem, key_minted) = match import {
        Some(path) => (read(path)?, false),
        None if exists && !rotate => (read(&existing)?, false),
        None => {
            let identity = ikigai_quic::generate();
            write_private(&dir.join("client.key"), &identity.key_pem)?;
            (identity.cert_pem, true)
        }
    };
    let fingerprint = fingerprint_of(&cert_pem, name)?;
    if import.is_some() && rotate {
        // The client generated this one: the key beside the old certificate is not its key.
        match std::fs::remove_file(dir.join("client.key")) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("removing the old client.key: {e}")),
        }
    }
    write_private(&dir.join("client.crt"), &cert_pem)?;
    write_private(&dir.join("server.crt"), &server.cert_pem)?;
    Ok(Bundle {
        dir,
        key_minted,
        // Rotating onto the SAME certificate (an import of the one already there) replaces
        // nothing, and unenrolling it would revoke the identity just kept.
        replaced: replaced.filter(|old| *old != fingerprint),
        fingerprint,
    })
}

/// The IRI of the client `name`, read from the certificate of the bundle `client add` wrote.
pub fn client_iri_of(layout: &Layout, name: &str) -> Result<String, String> {
    valid_name(name)?;
    let crt = layout.clients_dir().join(name).join("client.crt");
    if !crt.is_file() {
        return Err(format!(
            "there is no client `{name}` (no {}) — `ikigai-gonk client list` shows what there is",
            crt.display()
        ));
    }
    Ok(client_iri(&fingerprint_of(&read(&crt)?, name)?))
}

fn fingerprint_of(pem: &str, name: &str) -> Result<String, String> {
    ikigai_quic::fingerprint_of_pem(pem)
        .map(|fingerprint| normalize(&fingerprint))
        .map_err(|e| format!("client `{name}`: not a PEM certificate: {e}"))
}

/// The fingerprint [`add_client`] WOULD enroll, worked out without writing anything — so
/// every refusal can run before a key pair is minted ([`enrol_refusal`]).
///
/// `None` when the call would mint a new identity, whose fingerprint does not exist yet and
/// so cannot already be enrolled under anything.
///
/// # Errors
///
/// The refusals [`add_client`] makes up front: a name that cannot be a bundle, an import
/// over an existing bundle without `rotate`, `rotate` with no bundle to rotate, and an
/// unreadable certificate.
pub fn planned_fingerprint(
    layout: &Layout,
    name: &str,
    import: Option<&Path>,
    rotate: bool,
) -> Result<Option<String>, String> {
    valid_name(name)?;
    let existing = layout.clients_dir().join(name).join("client.crt");
    let exists = existing.is_file();
    if exists && import.is_some() && !rotate {
        return Err(format!(
            "client `{name}` already exists at {} — import under a new name, or pass --rotate \
             to replace its certificate (the old one stops being trusted)",
            layout.clients_dir().join(name).display()
        ));
    }
    if rotate && !exists {
        return Err(format!(
            "client `{name}` does not exist, so there is no identity to rotate — drop --rotate"
        ));
    }
    let pem = match import {
        Some(path) => read(path)?,
        None if exists && !rotate => read(&existing)?,
        None => return Ok(None),
    };
    fingerprint_of(&pem, name).map(Some)
}

/// Take `fingerprint` out of `clients.json`'s `clients`, leaving passkeys, the default and
/// `grants.json` alone. `Ok(false)` when it was not enrolled.
///
/// Takes effect at the fingerprint's next call, on the connection it already holds:
/// `clients.json` is re-read on every call (ledger
/// [#1710](http://localhost:1062/l/default/item/1710)). A certificate's TRUST is read at
/// startup, so a removed bundle is still accepted by the TLS handshake until a restart — and
/// then refused for want of a grant.
pub fn unenrol(layout: &Layout, fingerprint: &str) -> Result<bool, String> {
    private_dir(&layout.dir)?;
    let _lock = layout.lock_clients()?;
    let mut doc = read_object(&layout.clients_json())?;
    let Some(Value::Object(mut clients)) = doc.remove("clients") else {
        return Ok(false);
    };
    let removed = clients.remove(&normalize(fingerprint)).is_some();
    doc.insert("clients".to_string(), Value::Object(clients));
    if removed {
        let text = pretty(&Value::Object(doc))?;
        parse_enrolment(&text)?;
        write_private(&layout.clients_json(), &text)?;
    }
    Ok(removed)
}

/// Move `old`'s enrollment in `clients.json` to `new`, in ONE write: the same grant, the same
/// label, nothing in `grants.json` touched. `Ok(Some(grant))` names the grant the new
/// certificate is now served under (its entry's, or the file's `default` for an entry that
/// names none); `Ok(None)` when `old` had no entry of its own, in which case nothing is
/// written.
///
/// ★ This is what `client add <name> --rotate` does when it is given no scopes (ledger
/// [#918](http://localhost:1060/l/default/item/918)): a rotation replaces a client's IDENTITY,
/// and its authority goes with it. Through 0.1.x it unenrolled the old certificate and left the
/// new one enrolled under nothing, so the rotated client was refused at its next connection
/// while `grants.json` still held its grant — and the printed fix named a fixed
/// `--ledger default=write`, which against a broader grant is a NARROWING.
pub fn rotate_enrolment(layout: &Layout, old: &str, new: &str) -> Result<Option<String>, String> {
    private_dir(&layout.dir)?;
    let _lock = layout.lock_clients()?;
    let mut doc = read_object(&layout.clients_json())?;
    let mut clients = match doc.remove("clients") {
        None => return Ok(None),
        Some(Value::Object(map)) => map,
        Some(_) => return Err("`clients` must be an object".to_string()),
    };
    let Some(entry) = clients.remove(&normalize(old)) else {
        return Ok(None);
    };
    let named = |entry: &Value| {
        entry
            .as_str()
            .or_else(|| entry.get("grant").and_then(Value::as_str))
            .map(str::to_string)
    };
    // An entry that names no grant is served under `default` (ledger #1825), and is carried
    // the same way: the new certificate is served under it too.
    let grant = named(&entry)
        .or_else(|| {
            doc.get("default")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .ok_or("the old certificate's enrollment names no grant")?;
    if let Some(existing) = clients.get(&normalize(new)) {
        if named(existing) != named(&entry) {
            return Err(format!(
                "the new certificate is already enrolled under grant `{}` — nothing was written",
                named(existing).unwrap_or_else(|| "(the default)".to_string())
            ));
        }
    }
    clients.insert(normalize(new), entry);
    doc.insert("clients".to_string(), Value::Object(clients));
    let text = pretty(&Value::Object(doc))?;
    parse_enrolment(&text)?;
    write_private(&layout.clients_json(), &text)?;
    Ok(Some(grant))
}

/// One row of `client list`: a bundle, an enrolled fingerprint, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientRow {
    /// The bundle's name, when a `clients/<name>/client.crt` holds this certificate.
    pub name: Option<String>,
    /// The certificate's fingerprint.
    pub fingerprint: String,
    /// Whether `clients.json` has an entry for it: the one thing that admits a certificate
    /// (ledger #1825).
    pub enrolled: bool,
    /// The grant its own entry names. `None` for an entry that names none (it is served under
    /// the file's `default`) or for no entry at all (see `enrolled`).
    pub grant: Option<String>,
}

impl ClientRow {
    /// What this row means for a connection from that certificate.
    pub fn state(&self) -> &'static str {
        match (&self.name, self.enrolled) {
            (Some(_), true) => "trusted and enrolled",
            (Some(_), false) => "trusted, NOT enrolled (refused at connection)",
            (None, true) => "enrolled, NO bundle (not trusted after a restart)",
            (None, false) => "unknown",
        }
    }
}

/// Every QUIC client this server knows of — each bundle under `clients/`, and each
/// fingerprint `clients.json` enrolls — joined on the fingerprint, bundles first by name.
/// The `String` is `clients.json`'s explicit `default` grant, when one is set: the grant an
/// enrolled entry that names none is served under.
pub fn list_clients(layout: &Layout) -> Result<(Vec<ClientRow>, Option<String>), String> {
    let enrolment = read_enrolment(&layout.clients_json())?.unwrap_or_default();
    let mut rows: Vec<ClientRow> = Vec::new();
    for (name, pem) in trusted_client_certs(layout)? {
        let fingerprint = fingerprint_of(&pem, &name)?;
        let entry = enrolment.clients.get(&fingerprint);
        rows.push(ClientRow {
            enrolled: entry.is_some(),
            grant: entry.cloned().flatten(),
            name: Some(name),
            fingerprint,
        });
    }
    for (fingerprint, grant) in &enrolment.clients {
        if !rows.iter().any(|row| &row.fingerprint == fingerprint) {
            rows.push(ClientRow {
                name: None,
                fingerprint: fingerprint.clone(),
                enrolled: true,
                grant: grant.clone(),
            });
        }
    }
    Ok((rows, enrolment.default_grant))
}

/// What [`remove_client`] did.
#[derive(Debug)]
pub struct Removed {
    /// The bundle directory removed, when there was one.
    pub bundle: Option<PathBuf>,
    /// The fingerprint taken out of `clients.json`, when it was enrolled.
    pub unenrolled: Option<String>,
}

/// Remove a client: its bundle (`by_name`), or an enrolled fingerprint with no bundle
/// (`by_name` false, `key` a fingerprint) — what `client remove` runs.
///
/// `grants.json` is left alone: a grant name may be shared by other certificates and by
/// passkeys, so dropping it would change identities this command was not asked about.
pub fn remove_client(layout: &Layout, key: &str, by_name: bool) -> Result<Removed, String> {
    if !by_name {
        let fingerprint = normalize(key);
        return if unenrol(layout, &fingerprint)? {
            Ok(Removed {
                bundle: None,
                unenrolled: Some(fingerprint),
            })
        } else {
            Err(format!(
                "no certificate with fingerprint {fingerprint} is enrolled in {}",
                layout.clients_json().display()
            ))
        };
    }
    valid_name(key)?;
    let dir = layout.clients_dir().join(key);
    let crt = dir.join("client.crt");
    if !crt.is_file() {
        return Err(format!(
            "there is no client `{key}` (no {}) — `ikigai-gonk client list` shows what there is",
            crt.display()
        ));
    }
    let fingerprint = fingerprint_of(&read(&crt)?, key)?;
    let unenrolled = unenrol(layout, &fingerprint)?.then_some(fingerprint);
    std::fs::remove_dir_all(&dir).map_err(|e| format!("removing {}: {e}", dir.display()))?;
    Ok(Removed {
        bundle: Some(dir),
        unenrolled,
    })
}

/// The IRI prefix a QUIC client is NAMED by — the principal its connection carries:
/// `urn:iki:host:{name}:client:<fingerprint>`, every host's door convention (Brian,
/// 2026-10-10; ledger [#1183](http://localhost:1060/l/default/item/1183)), with this host's
/// name, `gonk`.
pub const CLIENT_IRI_PREFIX: &str = "urn:iki:host:gonk:client:";

/// The prefix this server minted BEFORE the convention, kept as a **permanent alias**:
/// `urn:iki:gonk:client:<fingerprint>`.
///
/// ★ **Recognized, never minted, never rewritten.** Ledger authors, the access log and
/// hash-chained `ikigai-log` segments written before 2026-10-10 hold this spelling, and it
/// stays true for what it labels: a rewrite would falsify who wrote what when, and break the
/// segments' tamper evidence. So every place that decides whether an author names a principal
/// ([`crate::admit::is_principal_iri`]) keeps recognizing it — or a client could write the old
/// spelling of ANOTHER machine's name as its author and pass as that machine in the record —
/// and every face that shows an author treats both spellings of one fingerprint as one actor
/// ([`client_fingerprint`]).
pub const LEGACY_CLIENT_IRI_PREFIX: &str = "urn:iki:gonk:client:";

/// Both spellings a QUIC client's name has had, the current one first.
pub const CLIENT_IRI_PREFIXES: [&str; 2] = [CLIENT_IRI_PREFIX, LEGACY_CLIENT_IRI_PREFIX];

/// The stable IRI of the client whose certificate has `fingerprint` (normalized: lowercase
/// hex, no colons) — what the access log writes as a QUIC request's `principal`, and the
/// principal-shaped `author` a write through that connection may name.
///
/// ★ **Opaque, never keyed across sectors** (ledger #4555; ikigai-core
/// `docs/design/pairwise-identifiers.md`, task 2): the key is ONE peer's view of a principal.
/// Treat it as opaque, and never assume another peer sees the same string. Every table keyed by it
/// (`clients.json`, the `clients/` directory, the grants a fingerprint reaches in `grants.json`,
/// the participants graph, an onboarding entitlement) is read by this server alone: no
/// allowlist, registry or grant table keyed by it is ever to be shared with a service in
/// another sector. Today a participant is known by this one fingerprint everywhere, so two
/// services COULD join their records on it; the rule keeps per-peer identifiers open.
///
/// ```
/// assert_eq!(
///     ikigai_gonk::quic::client_iri("AB:CD"),
///     "urn:iki:host:gonk:client:abcd"
/// );
/// ```
pub fn client_iri(fingerprint: &str) -> String {
    format!("{CLIENT_IRI_PREFIX}{}", normalize(fingerprint))
}

/// The fingerprint a client IRI names, in EITHER spelling ([`CLIENT_IRI_PREFIXES`]), or
/// `None` for any other text. Exact: the prefix as minted (lowercase), and a non-empty tail.
/// Two IRIs naming one fingerprint name one actor.
///
/// ```
/// use ikigai_gonk::quic::client_fingerprint;
/// assert_eq!(client_fingerprint("urn:iki:host:gonk:client:ab12"), Some("ab12"));
/// assert_eq!(client_fingerprint("urn:iki:gonk:client:ab12"), Some("ab12"));
/// assert_eq!(client_fingerprint("urn:iki:host:layers:client:ab12"), None);
/// assert_eq!(client_fingerprint("urn:iki:gonk:client:"), None);
/// assert_eq!(client_fingerprint("hermes"), None);
/// ```
pub fn client_fingerprint(iri: &str) -> Option<&str> {
    CLIENT_IRI_PREFIXES
        .iter()
        .find_map(|prefix| iri.strip_prefix(prefix))
        .filter(|tail| !tail.is_empty())
}

/// Whether `a` and `b` name the same QUIC client, in either spelling — or are the same text.
///
/// ```
/// use ikigai_gonk::quic::same_client;
/// assert!(same_client("urn:iki:host:gonk:client:ab12", "urn:iki:gonk:client:ab12"));
/// assert!(!same_client("urn:iki:host:gonk:client:ab12", "urn:iki:gonk:client:cd34"));
/// assert!(same_client("hermes", "hermes"));
/// ```
pub fn same_client(a: &str, b: &str) -> bool {
    a == b
        || matches!(
            (client_fingerprint(a), client_fingerprint(b)),
            (Some(x), Some(y)) if x == y
        )
}

/// The parsed `clients.json`: fingerprint → the grant its entry names (`None`: it names none),
/// plus an explicit default for an entry that names none.
///
/// ★ **`default` applies only to an enrolled client that names no grant** (ledger
/// [#1825](http://localhost:1062/l/default/item/1825)), and never to anyone else. Through
/// 0.1.x it was the grant for every TRUSTED certificate with no entry, so removing a client's
/// entry under a `default` moved that client to the default grant instead of refusing it, and
/// a certificate still trusted at the TLS handshake (trust is read at startup) kept a grant
/// after `client remove`. Now a certificate with no entry is refused whatever `default` says,
/// at its next connection and at its next call on a connection it already holds.
///
/// ★ Each fingerprint key is one peer's view of a principal: treat it as opaque, and never assume another
/// peer sees the same string (ledger #4555, the rule at [`crate::quic::client_iri`]).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Enrolment {
    clients: BTreeMap<String, Option<String>>,
    default_grant: Option<String>,
}

impl Enrolment {
    /// How many certificates are enrolled.
    pub fn len(&self) -> usize {
        self.clients.len()
    }

    /// Whether none are.
    pub fn is_empty(&self) -> bool {
        self.clients.is_empty()
    }

    /// Whether this file admits any client certificate at all: one enrolled fingerprint. A
    /// `default` alone admits nobody, since it covers enrolled entries only. Passkeys do not
    /// count — they are the HTTP door's.
    pub fn admits_certificates(&self) -> bool {
        !self.clients.is_empty()
    }

    /// The explicitly configured default, if any: the grant an enrolled entry that names none
    /// is served under. Absence is never a default.
    pub fn default_grant(&self) -> Option<&str> {
        self.default_grant.as_deref()
    }

    /// Whether `fingerprint` has an entry of its own (normalized the way every key is).
    pub fn is_enrolled(&self, fingerprint: &str) -> bool {
        self.clients.contains_key(&normalize(fingerprint))
    }

    /// The grant for a fingerprint: the one its own entry names, else the explicit default
    /// when its entry names none. `None` for a fingerprint with no entry, whatever `default`
    /// says: `default` applies only to an enrolled client that names no grant.
    ///
    /// ```
    /// use ikigai_gonk::quic::parse_enrolment;
    /// let fp = "6f1c00000000000000000000000000000000000000000000000000000000abcd";
    /// let stranger = "0".repeat(64);
    /// let e = parse_enrolment(&format!(
    ///     r#"{{"clients": {{"{fp}": {{"label": "spare laptop"}}}}, "default": "shared"}}"#
    /// ))
    /// .unwrap();
    /// assert_eq!(e.grant_for(fp), Some("shared"));
    /// assert_eq!(e.grant_for(&stranger), None);
    /// ```
    pub fn grant_for(&self, fingerprint: &str) -> Option<&str> {
        self.clients
            .get(&normalize(fingerprint))?
            .as_deref()
            .or(self.default_grant.as_deref())
    }
}

/// Parse `clients.json` — the cli's shape: `{"clients": {fp: "grant" | {"grant": …} |
/// {"label": …}}, "default": "grant"}`. Fingerprints are normalized, so `openssl`'s
/// `AB:CD:…` pastes in. An object entry that names no grant is served under `default`, and
/// is refused with the file when the file sets none.
pub fn parse_enrolment(text: &str) -> Result<Enrolment, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let has_default = matches!(v.get("default"), Some(Value::String(_)));
    let mut clients = BTreeMap::new();
    if let Some(map) = v.get("clients") {
        let map = map
            .as_object()
            .ok_or("`clients` must be an object of fingerprint → grant")?;
        for (fingerprint, entry) in map {
            let grant = match entry {
                Value::String(name) => Some(name.clone()),
                Value::Object(_) => match entry.get("grant") {
                    Some(Value::String(name)) => Some(name.clone()),
                    None | Some(Value::Null) if has_default => None,
                    None | Some(Value::Null) => {
                        return Err(format!(
                            "client `{fingerprint}` has no `grant`, and the file sets no \
                             `default` to serve it under"
                        ))
                    }
                    Some(_) => {
                        return Err(format!("client `{fingerprint}`'s `grant` must be a name"))
                    }
                },
                _ => {
                    return Err(format!(
                        "client `{fingerprint}` must be a grant name or an object with one"
                    ))
                }
            };
            clients.insert(normalize(fingerprint), grant);
        }
    }
    let default_grant = match v.get("default") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(name.clone()),
        Some(_) => return Err("`default` must be a grant name".to_string()),
    };
    Ok(Enrolment {
        clients,
        default_grant,
    })
}

/// Read `clients.json`. `Ok(None)` when there is no file; `Err` when it exists and is
/// unusable, which must stop a server rather than leave it serving under a guess.
pub fn read_enrolment(path: &Path) -> Result<Option<Enrolment>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_enrolment(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("reading {}: {e}", path.display())),
    }
}

/// The QUIC door this run: shut, with the banner's reason, or open with what it serves.
pub enum QuicDoor {
    /// Not opening. The text is the banner's `quic` line, written for a person to act on.
    Off(String),
    /// Opening.
    Open {
        /// The UDP address.
        addr: SocketAddr,
        /// This server's identity (generated now if it did not exist).
        identity: Identity,
        /// Trusted client certificates, PEM.
        trusted: Vec<String>,
        /// How many fingerprints `clients.json` enrolls.
        enrolled: usize,
        /// The banner's line per client, from the same read ([`client_lines`]).
        clients: Vec<String>,
    },
}

/// Decide whether the QUIC door opens, and prepare it if so.
///
/// ★ **The door opens only on a decision to face the network**: an enrolled client
/// certificate (a fingerprint under `clients`; a `default` alone admits nobody), or a bind the operator
/// named. `clients.json` EXISTING is not one — a browser enrolling a passkey writes that file
/// too, and through 0.1.0 that made the next start refuse (gonk PENDING §3).
///
/// - A default bind with no certificate enrolled: [`QuicDoor::Off`], and nothing is written.
/// - A named bind with no certificate enrolled: refused, because the operator expects a door.
/// - A certificate enrolled but no `client.crt` trusted: refused, as before.
///
/// The server identity is generated only on the path that returns [`QuicDoor::Open`], so a
/// run that will not serve QUIC leaves no `quic/server.*` behind.
pub fn open_door(layout: &Layout, bind: QuicBind) -> Result<QuicDoor, String> {
    let (addr, named) = match bind {
        QuicBind::Off => return Ok(QuicDoor::Off("off (--no-quic)".to_string())),
        QuicBind::Default(addr) => (addr, false),
        QuicBind::Explicit(addr) => (addr, true),
    };
    let clients_json = layout.clients_json();
    let enrolment = read_enrolment(&clients_json)?;
    if !enrolment
        .as_ref()
        .is_some_and(Enrolment::admits_certificates)
    {
        let why = match enrolment {
            None => format!(
                "no client certificate is enrolled (there is no {})",
                clients_json.display()
            ),
            Some(_) => format!(
                "{} enrolls no client certificate (passkeys sign in on the HTTP door only)",
                clients_json.display()
            ),
        };
        let add = "`ikigai-gonk client add <name> --ledger <ledger>=write`";
        return if named {
            Err(format!(
                "the QUIC door was asked for on udp {addr} (--quic-bind or gonk.quic.bind), but \
                 {why} — enroll one with {add}, or remove the bind (or start with --no-quic)"
            ))
        } else {
            Ok(QuicDoor::Off(format!(
                "off — {why}; to open it, run {add} and restart"
            )))
        };
    }
    let trusted: Vec<String> = trusted_client_certs(layout)?
        .into_iter()
        .map(|(_, pem)| pem)
        .collect();
    if trusted.is_empty() {
        return Err(format!(
            "{} enrolls a client certificate but none is trusted (no client.crt under {}) — add \
             one with `ikigai-gonk client add <name>`, or start with --no-quic",
            clients_json.display(),
            layout.clients_dir().display()
        ));
    }
    let (identity, _) = server_identity(layout)?;
    Ok(QuicDoor::Open {
        addr,
        identity,
        trusted,
        enrolled: enrolment.map_or(0, |e| e.len()),
        clients: client_lines(layout)?,
    })
}

/// How much of a certificate fingerprint the banner prints: the leading 16 of its 64 hex
/// characters (ledger [#427](http://localhost:1062/l/default/item/427)). Sixteen because the
/// cli chose it first (ledger #426) for its own banner, a PREFIX of the id `client list` and
/// `clients.json` spell in full, so one id is never truncated two ways in one ecosystem.
pub const FINGERPRINT_SHOWN: usize = 16;

/// The banner's line per QUIC client: label, short fingerprint, the file that makes it one,
/// and what a connection from it gets — every row [`list_clients`] answers, so a trusted
/// certificate that is NOT enrolled, and an enrolled fingerprint with no bundle, are named
/// too rather than counted together.
///
/// ⚠ A fingerprint is not a secret: it is a hash of a PUBLIC certificate, which a client sends
/// in the clear at every handshake, and it admits nobody without the private key. That is why
/// it may sit on a banner that lands in a log.
///
/// ```
/// let config = tempfile::tempdir().unwrap();
/// let layout = ikigai_gonk::quic::Layout::in_config_home(config.path());
/// let pem = ikigai_quic::generate().cert_pem;
/// let full = ikigai_quic::fingerprint_of_pem(&pem).unwrap().to_lowercase();
/// let bundle = layout.clients_dir().join("laptop");
/// std::fs::create_dir_all(&bundle).unwrap();
/// std::fs::write(bundle.join("client.crt"), &pem).unwrap();
/// let lines = ikigai_gonk::quic::client_lines(&layout).unwrap();
/// assert_eq!(
///     lines,
///     [format!(
///         "client  laptop  {}  {}  trusted, NOT enrolled (refused at connection)",
///         &full[..16],
///         bundle.join("client.crt").display()
///     )]
/// );
/// ```
///
/// # Errors
///
/// The reasons [`list_clients`] gives.
pub fn client_lines(layout: &Layout) -> Result<Vec<String>, String> {
    let (rows, default) = list_clients(layout)?;
    let label = |row: &ClientRow| row.name.clone().unwrap_or_else(|| "-".to_string());
    let width = rows.iter().map(|row| label(row).len()).max().unwrap_or(0);
    Ok(rows
        .iter()
        .map(|row| {
            let file = match &row.name {
                Some(name) => layout.clients_dir().join(name).join("client.crt"),
                None => layout.clients_json(),
            };
            let state = match (&row.grant, &default) {
                (None, Some(grant)) if row.enrolled => {
                    format!("{}, under the default grant `{grant}`", row.state())
                }
                _ => row.state().to_string(),
            };
            format!(
                "client  {:width$}  {}  {}  {state}",
                label(row),
                &row.fingerprint[..row.fingerprint.len().min(FINGERPRINT_SHOWN)],
                file.display(),
            )
        })
        .collect())
}

/// Parse `grants.json` — the cli's shape: grant name → an array of scopes, or an object
/// with a `scopes` array.
pub fn parse_grants(text: &str) -> Result<BTreeMap<String, Vec<String>>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let map = v
        .as_object()
        .ok_or("grants must be an object of grant name → scopes")?;
    let mut grants = BTreeMap::new();
    for (name, entry) in map {
        let array = match entry {
            Value::Array(_) => entry,
            Value::Object(_) => entry
                .get("scopes")
                .ok_or_else(|| format!("grant `{name}` has no `scopes`"))?,
            _ => return Err(format!("grant `{name}` must be an array of scopes")),
        };
        let scopes = array
            .as_array()
            .ok_or_else(|| format!("grant `{name}`: `scopes` must be an array"))?
            .iter()
            .map(|s| {
                s.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("grant `{name}`: every scope must be a string"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        grants.insert(name.clone(), scopes);
    }
    Ok(grants)
}

/// Read `grants.json`; absent is an empty map (and then every enrolled client is refused).
pub fn read_grants(path: &Path) -> Result<BTreeMap<String, Vec<String>>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_grants(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("reading {}: {e}", path.display())),
    }
}

/// Refuse a grants file in which any grant names a token [`grant_refusal`] refuses.
///
/// Run before the store opens and before either identity door reads the file, so a grant
/// that would hand a remote client the whole dataset, the whole shell or the backup family
/// stops the server instead of admitting one connection under it. It is the STARTUP copy of
/// the one rule; [`scopes_for_grant`] is the per-use copy, and both are [`grant_refusal`].
pub fn check_grants(grants: &BTreeMap<String, Vec<String>>) -> Result<(), String> {
    for (name, scopes) in grants {
        if let Some(refusal) = grant_refusal(name, scopes) {
            return Err(refusal);
        }
    }
    Ok(())
}

/// ★★ **The one decision about which tokens no identity this server admits may hold** — and
/// every path that turns a grant into scopes goes through it: the startup check
/// ([`check_grants`]), every QUIC connection and every passkey request
/// ([`scopes_for_grant`], through [`authority`] and `identity::scopes_of`), the headless
/// reviewer (`trigger::reviewer_scopes`), and both writers of `grants.json` ([`put_grant`],
/// [`enrol`]).
///
/// The families, each a token whose SHAPE says "all of them", "the airlock" or "the host":
///
/// - the store's broad tokens ([`broad_store_scopes`]): every graph, or `DROP ALL`;
/// - the offering wildcards (`wildcard_refusal`): every program, or every host;
/// - the exec spellings `ikigai-repo` 0.6.0 retired (`retired_exec_refusal`, ledger #3820),
///   which grant nothing there: the refusal names the spelling that replaced each;
/// - a door's markers and an identity's name, which only a door computes;
/// - the owner's administrative tokens ([`crate::grants::gonk_admin_scopes`]): backup,
///   restore, onboarding, and browse root administration. Reachable from the owner-only
///   socket only;
/// - the store's host reserve ([`crate::budget::store_reserve_scopes`], ledger
///   [#1600](http://localhost:1062/l/default/item/1600)): the evaluation slots kept for gonk's
///   own jobs. A priority, not an authority, but one a caller must never hold.
///
/// ⚠ Audit round 4 (ledger [#864](http://localhost:1060/l/default/item/864), R1) found the
/// third family checked at STARTUP and nowhere else: `grants.json` is re-read per connection
/// (and, since ledger #1710, per call) precisely so an edit takes effect, and an edit after startup put `urn:cap:gonk:restore` on
/// a QUIC client, which then wrote a RocksDB store at a path it chose. The list lived in four
/// places and one of them had all three; this function is the list, once.
pub fn grant_refusal(name: &str, scopes: &[String]) -> Option<String> {
    let broad = broad_store_scopes(scopes);
    if !broad.is_empty() {
        return Some(broad_refusal(name, &broad));
    }
    if let Some(refusal) = wildcard_refusal(name, scopes) {
        return Some(refusal);
    }
    if let Some(refusal) = retired_exec_refusal(name, scopes) {
        return Some(refusal);
    }
    let markers: Vec<&str> = scopes
        .iter()
        .map(String::as_str)
        .filter(|scope| scope.starts_with(crate::admit::DOOR_PREFIX))
        .collect();
    if !markers.is_empty() {
        return Some(format!(
            "grant `{name}` names {} — a door's marker (a refusal, or the label of a request \
             from another page), which only the door computes. As a grant it would refuse or \
             narrow every request the identity makes",
            markers.join(" and ")
        ));
    }
    let names: Vec<&str> = scopes
        .iter()
        .map(String::as_str)
        .filter(|scope| {
            CLIENT_IRI_PREFIXES
                .iter()
                .any(|prefix| scope.starts_with(prefix))
                || scope.starts_with(ikigai_core::PRINCIPAL_SCOPE_PREFIX)
        })
        .collect();
    if !names.is_empty() {
        return Some(format!(
            "grant `{name}` names {} — an identity's NAME, which only a door mints, into the \
             capability of a request it authenticated (`urn:cap:principal:<iri>`). A name is \
             not authority, and as a grant it would read as though it let every identity \
             under `{name}` act as someone else; the door replaces it with the caller's own",
            names.join(" and ")
        ));
    }
    let admin = crate::grants::gonk_admin_scopes(scopes);
    if !admin.is_empty() {
        return Some(format!(
            "grant `{name}` names {} — the owner's tokens. A backup is every graph in the \
             dataset in one file, a restore builds a store from bytes the caller supplies, \
             onboarding signs entitlements under the controller key, and browse root \
             administration can mount any existing directory; none belongs on a \
             certificate or a passkey. They are reachable from the owner-only socket, whose \
             caller can read the dataset's files anyway",
            admin.join(" and ")
        ));
    }
    let reserve = crate::budget::store_reserve_scopes(scopes);
    if !reserve.is_empty() {
        return Some(format!(
            "grant `{name}` names {} — the store's HOST RESERVE: the evaluation slots kept for \
             this server's own jobs (the backup, the reviewer, the judge backfill, a layer's \
             mirror and taker), so a pool full of callers cannot refuse them. It is the host's \
             own priority, never a caller's: on a certificate or a passkey it would take the \
             caller out of its per-caller share and into the slots kept for the backup. Remove \
             it; gonk gives it to its own jobs itself",
            reserve.join(" and ")
        ));
    }
    None
}

/// The offering wildcards that must never be a grant, and why each is not.
///
/// ★ **A wildcard is an offering form, not a grant form, and the two are the same string.**
/// `ikigai-repo` declares `urn:cap:exec:*` and `ikigai-browse` declares `urn:cap:net:*` to
/// mean "holds some grant under this prefix"; copied into `grants.json` each means the
/// opposite of the narrowing a reader would take it for. Both are refused at startup and
/// again per connection and per call, because the file is re-read then and an edit after
/// startup is exactly when this would slip in.
fn wildcard_refusal(name: &str, scopes: &[String]) -> Option<String> {
    let exec = crate::grants::unbounded_exec_scopes(scopes);
    if !exec.is_empty() {
        return Some(format!(
            "grant `{name}` names {} — an exec WILDCARD, which as a grant is every program \
             (or every reading or writing program) on this machine. Name the tools instead: \
             `{}`, `{}`",
            exec.join(" and "),
            crate::grants::CAP_EXEC_READ_GIT,
            crate::grants::CAP_EXEC_READ_GH,
        ));
    }
    let net = crate::grants::unbounded_net_scopes(scopes);
    if !net.is_empty() {
        return Some(format!(
            "grant `{name}` names {} — the OFFERING wildcard `ikigai-browse` declares on \
             every derivation, which as a grant is every host this kernel could dial. Name \
             the host instead: `urn:cap:net:localhost` for a mounted peer on this machine",
            net.join(" and ")
        ));
    }
    None
}

/// The exec spellings `ikigai-repo` 0.6.0 retired (ledger #3818), refused with the spelling
/// that replaced each.
///
/// ★ **At the switch they were rewritten, so one here was written after it.** gonk rewrites
/// every stored grant to the read spelling before this check first runs
/// ([`crate::refresh::respell_exec`]); a retired spelling met later came from a hand edit, a
/// `--scope`, or a script still minting the old name. It grants nothing against
/// `ikigai-repo` 0.6.0, so admitting it would be a grant that reads as authority and is none.
fn retired_exec_refusal(name: &str, scopes: &[String]) -> Option<String> {
    let retired = crate::grants::retired_exec_scopes(scopes);
    if retired.is_empty() {
        return None;
    }
    let instead: Vec<String> = retired
        .iter()
        .filter_map(|old| crate::grants::exec_respelling(old))
        .map(|new| format!("`{new}`"))
        .collect();
    Some(format!(
        "grant `{name}` names {} — an exec spelling ikigai-repo 0.6.0 retired, which grants \
         nothing now. Name {} instead (a restart of ikigai-gonk, or `ikigai-gonk client \
         refresh --write`, rewrites grants.json to it)",
        retired.join(" and "),
        instead.join(" and ")
    ))
}

fn broad_refusal(grant: &str, broad: &[String]) -> String {
    format!(
        "grant `{grant}` names {} — the store's whole-dataset tokens. This server hands out \
         per-ledger grants only; use `ikigai-gonk grants <ledger> <authority>` for the \
         tokens a ledger caller needs",
        broad.join(" and ")
    )
}

/// The authority one authenticated fingerprint runs under, or the reason it is refused —
/// with the client's NAME minted into it ([`client_iri`], as `urn:cap:principal:<iri>`).
///
/// ★ **The name is in the capability again, and this time it survives** (ledger
/// [#1077](http://localhost:1060/l/default/item/1077)). Through ikigai-quic 0.1.40 this
/// function added [`client_iri`] as an ordinary scope, and a client carrying a scoped capability
/// of its own (`ikigai mcp --grant …`, every Hermes write) was answered at the INTERSECTION of
/// the two, which dropped it: the log read `principal=-` and the write recorded no author
/// (ledger [#879](http://localhost:1060/l/default/item/879)). The fix then was a name BESIDE
/// the authority (`Session::principal`, stamped as an argument). Core 0.1.93 makes a principal
/// a capability scope with its own rule: `clamp` keeps the CEILING's principal and never takes
/// one from the carried capability, so the session's name reaches every endpoint at every
/// depth, and a client cannot shed it or substitute another. [`crate::admit::principal`] reads
/// it there. The minter still sets `Session::principal` too, because `ikigai-quic` stamps that
/// argument and the ledger's claim kind reads it ([`crate::admit::claim_kind`]).
///
/// It is not authority: `allows(<client iri>)` stays false, and no resource requires it.
pub fn authority(
    enrolment: &Enrolment,
    grants: &BTreeMap<String, Vec<String>>,
    fingerprint: &str,
) -> Result<(String, Capability), String> {
    // ★ The order is the rule, the same as `ikigai_embedded::clients::authorize` (ledger
    // #1825): an entry of its own FIRST, and only then the grant it names or the default.
    if !enrolment.is_enrolled(fingerprint) {
        return Err(
            "this certificate is not enrolled: the `clients` map has no entry for it (a \
             `default` grant serves only enrolled entries that name no grant)"
                .to_string(),
        );
    }
    let grant = enrolment
        .grant_for(fingerprint)
        .ok_or("no grant is configured for this certificate")?;
    let scopes = scopes_for_grant(grants, grant)?;
    let capability = Capability::scoped(scopes)
        .with_principal(&client_iri(fingerprint))
        .map_err(|e| format!("the client's name cannot be minted into its capability: {e}"))?;
    Ok((grant.to_string(), capability))
}

/// A grant name's scopes, **fail closed** — the one rule both identity doors apply: a grant
/// that is unknown, that names no scopes, or that names any token [`grant_refusal`] refuses
/// is refused. The QUIC door calls it per connection and again per call
/// ([`current_authority`]); the HTTP door per request carrying a passkey session; the trigger
/// once, for the reviewer.
pub fn scopes_for_grant(
    grants: &BTreeMap<String, Vec<String>>,
    grant: &str,
) -> Result<Vec<String>, String> {
    let scopes = grants
        .get(grant)
        .filter(|scopes| !scopes.is_empty())
        .ok_or_else(|| {
            format!("grant `{grant}` is unknown or grants no scopes (check grants.json)")
        })?;
    if let Some(refusal) = grant_refusal(grant, scopes) {
        return Err(refusal);
    }
    Ok(scopes.clone())
}

/// What writing a scope list under a grant name would do to the grant already there.
///
/// ★ **A silent narrowing of authority is the same class of defect as a silent widening, and
/// arguably worse**, because nothing fails until someone clicks a button (ledger
/// [#435](http://localhost:1060/l/default/item/435)). `passkey invite brian --force` used to
/// rewrite a hand-widened grant back to what the flags could express and say nothing about
/// what it dropped; the feature that needed the dropped scopes went dark with no signal. So
/// every rewrite of an existing grant is described in both directions — a refusal names what
/// it WOULD remove and add, and a forced write prints what it DID.
///
/// Compared as SETS: a reordering is no change, so it is neither refused nor reported.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GrantChange {
    /// Whether a grant of that name was already in the file.
    pub existed: bool,
    /// Scopes the existing grant holds that the new list does not — what a write takes away.
    pub removed: Vec<String>,
    /// Scopes the new list holds that the existing grant does not — what a write hands out.
    pub added: Vec<String>,
}

impl GrantChange {
    /// The change from `existing` (a grant's JSON value, if there is one) to `wanted`.
    ///
    /// A malformed existing value — not an array, or with non-string members — is read as
    /// the strings it does hold, so a forced write can still replace it and say what it
    /// replaced.
    pub fn against(existing: Option<&Value>, wanted: &[String]) -> GrantChange {
        let Some(existing) = existing else {
            return GrantChange::default();
        };
        // A grant stored as an object holds its list under `scopes` ([`parse_grants`]).
        let held: Vec<String> = existing
            .as_array()
            .or_else(|| existing.get("scopes").and_then(Value::as_array))
            .map(|scopes| {
                scopes
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        GrantChange {
            existed: true,
            removed: held
                .iter()
                .filter(|scope| !wanted.contains(scope))
                .cloned()
                .collect(),
            added: wanted
                .iter()
                .filter(|scope| !held.contains(scope))
                .cloned()
                .collect(),
        }
    }

    /// Whether the write would change an EXISTING grant — what needs `--force`.
    pub fn changes(&self) -> bool {
        self.existed && !(self.removed.is_empty() && self.added.is_empty())
    }

    /// Whether the write would take authority away from an existing grant.
    pub fn narrows(&self) -> bool {
        self.existed && !self.removed.is_empty()
    }

    /// One line per scope, `removes` first: what an operator reads before (or after) a
    /// `--force`.
    ///
    /// ```
    /// use ikigai_gonk::quic::GrantChange;
    /// let existing = serde_json::json!(["urn:cap:net:localhost", "urn:cap:annotate"]);
    /// let change = GrantChange::against(
    ///     Some(&existing),
    ///     &["urn:cap:annotate".to_string(), "urn:cap:net:127.0.0.1".to_string()],
    /// );
    /// assert_eq!(
    ///     change.lines(),
    ///     "    removes  urn:cap:net:localhost\n    adds     urn:cap:net:127.0.0.1"
    /// );
    /// ```
    pub fn lines(&self) -> String {
        self.removed
            .iter()
            .map(|scope| format!("    removes  {scope}"))
            .chain(
                self.added
                    .iter()
                    .map(|scope| format!("    adds     {scope}")),
            )
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The refusal for a change written without `--force`, naming every scope it would move.
    pub fn refusal(&self, grant: &str, grants_json: &Path) -> String {
        let how = match (self.removed.is_empty(), self.added.is_empty()) {
            (false, true) => "NARROW it",
            (false, false) => "NARROW it and widen it",
            _ => "widen it",
        };
        format!(
            "grant `{grant}` already exists in {} with different scopes — nothing was \
             written. Replacing it would {how}:\n{}\nUse --force to replace it, which \
             changes every identity enrolled under it",
            grants_json.display(),
            self.lines()
        )
    }
}

/// The change writing `scopes` under `grant` would make to `grants.json` as it is now — read
/// BEFORE anything is written, so a command can refuse (or describe) the rewrite before it
/// mints a bundle or an invite.
pub fn grant_change(
    layout: &Layout,
    grant: &str,
    scopes: &[String],
) -> Result<GrantChange, String> {
    let grants = read_object(&layout.grants_json())?;
    Ok(GrantChange::against(grants.get(grant), scopes))
}

/// Write one grant into `grants.json` alone — for an identity that is not a certificate (a
/// passkey invite). The same refusals as [`enrol`]: [`grant_refusal`] always, and an
/// existing grant with different scopes unless `force`, because a grant name may be shared by
/// a certificate and a passkey and replacing it changes both.
pub fn put_grant(
    layout: &Layout,
    grant: &str,
    scopes: &[String],
    force: bool,
) -> Result<(), String> {
    valid_name(grant)?;
    if let Some(refusal) = grant_refusal(grant, scopes) {
        return Err(refusal);
    }
    private_dir(&layout.dir)?;
    let _lock = layout.lock_grants()?;
    let mut grants = read_object(&layout.grants_json())?;
    let change = GrantChange::against(grants.get(grant), scopes);
    if change.changes() && !force {
        return Err(change.refusal(grant, &layout.grants_json()));
    }
    grants.insert(grant.to_string(), json!(scopes));
    let text = pretty(&Value::Object(grants))?;
    parse_grants(&text)?;
    write_private(&layout.grants_json(), &text)
}

/// How old a QUIC connection may grow before the door closes it and the client reconnects
/// under an authority minted afresh: ten minutes (ledger
/// [#1710](http://localhost:1062/l/default/item/1710), through `ikigai-quic`'s ledger #1179
/// seam).
///
/// ★ **Not the revocation bound.** A removed or narrowed grant reaches a standing connection on
/// its next call ([`current_authority`], read per call by [`crate::admit`]), so nothing about
/// taking authority away waits on this. What does wait is GIVING it: a call can only be
/// narrowed below the authority its connection was minted with, never widened above it, so a
/// widened grant reaches a client that never reconnects only when this bound closes its
/// connection. Ten minutes and not two, because each close costs a handshake and opens the one
/// race the library documents (a write opened in the instant the door closes fails as a lost
/// reply and is not replayed), and nothing security-relevant is left behind it to hurry.
pub const MAX_CONNECTION_AGE: Duration = Duration::from_secs(10 * 60);

/// The most a stop waits for the QUIC door's calls to finish: two seconds (ledger
/// [#3326](http://localhost:1062/l/default/item/3326)).
///
/// ★ **Short on purpose.** A call the drain turned away is sent again by its client on a new
/// connection, and that dial gives up after the client's five-second `CONNECT_TIMEOUT`
/// (`ikigai-quic`). The gap a restart leaves (this cap, then the next process opening its
/// store) has to stay well under that, or a call that could have been answered by the next
/// process fails instead. A call still running at this cap has its connection closed under it.
pub const DRAIN_CAP: Duration = Duration::from_secs(2);

/// The authority the client with `fingerprint` holds NOW, read from `clients.json` and
/// `grants.json` as they are on disk: what [`minter`] mints a connection from, and what
/// [`crate::admit`] re-reads on every call that arrives on one. Fail closed: a missing or
/// unparsable file, an unenrolled fingerprint, or a grant [`scopes_for_grant`] refuses is the
/// reason, never a fallback.
///
/// # Errors
///
/// Why the fingerprint holds no authority, in a sentence that names the file to look at.
///
/// ★ `fingerprint` is one peer's view of a principal: treat it as opaque, and never assume
/// another peer sees the same string (ledger #4555, the rule at [`client_iri`]).
pub fn current_authority(
    layout: &Layout,
    fingerprint: &str,
) -> Result<(String, Capability), String> {
    read_authority(layout, fingerprint).1
}

type AuthorityResult = Result<(String, Capability), String>;

// Return the enrollment even when the grants read or authority check fails, so the minter
// can prune remembered clients using the same read path as per-request admission.
fn read_authority(layout: &Layout, fingerprint: &str) -> (Option<Arc<Enrolment>>, AuthorityResult) {
    let enrolment = match layout
        .enrolment_cache
        .get(&layout.clients_json(), parse_enrolment)
    {
        Ok(enrolment) => enrolment,
        Err(why) => return (None, Err(why)),
    };
    let result = layout
        .current_grants()
        .and_then(|grants| authority(&enrolment, &grants, fingerprint));
    (Some(enrolment), result)
}

/// The per-connection minter: re-reads both files ([`current_authority`]), and refuses —
/// logging the full fingerprint and the fix — whenever [`authority`] does.
///
/// It prints the grant name on a client's first admitted connection in this process, when
/// the name differs from the remembered name, and on the first admission after a refusal.
/// A scope change under the same name prints nothing. The map is keyed by normalized client
/// fingerprint and holds enrolled clients only, pruning it on each minter call.
///
/// An admitted connection's [`Session`] carries the grant's capability with the client's name
/// ([`client_iri`]) minted into it ([`authority`], core 0.1.93's `urn:cap:principal:`), and the
/// same name as its `principal`, which `ikigai-quic` stamps on every request as an argument
/// after removing any a client sent. The capability is what gonk reads
/// ([`crate::admit::principal`]): `clamp` keeps the session's principal whatever capability the
/// client carries.
pub fn minter(layout: Layout) -> Minter {
    let remembered_grants = Mutex::new(BTreeMap::<String, String>::new());
    Arc::new(move |peer: &PeerIdentity| {
        let (enrolment, result) = read_authority(&layout, &peer.fingerprint);
        let fingerprint = normalize(&peer.fingerprint);
        // Different grant changes observed in opposite order can print an extra line in a
        // rare race. Concurrent first admissions with the same grant print exactly one.
        let mut remembered = remembered_grants.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(enrolment) = enrolment {
            remembered.retain(|fingerprint, _| enrolment.is_enrolled(fingerprint));
        }
        match result {
            Ok((grant, capability)) => {
                if remembered.get(&fingerprint) != Some(&grant) {
                    eprintln!(
                        "ikigai-gonk: quic client {} → grant \"{grant}\"",
                        client_iri(&peer.fingerprint)
                    );
                    remembered.insert(fingerprint, grant);
                }
                drop(remembered);
                Some(Session {
                    capability,
                    file_segment: peer.segment_id.clone(),
                    principal: Some(client_iri(&peer.fingerprint)),
                })
            }
            Err(why) => {
                remembered.remove(&fingerprint);
                drop(remembered);
                eprintln!(
                    "ikigai-gonk: REFUSED a trusted client certificate — {why}\n  \
                     fingerprint: {}\n  \
                     enroll it with `ikigai-gonk client add <its name> --ledger <ledger>=<authority>`",
                    peer.fingerprint
                );
                None
            }
        }
    })
}

/// Everything [`enrol`] would refuse, checked WITHOUT writing — so `client add` can ask
/// before it mints a key pair or writes a bundle (ledger
/// [#805](http://localhost:1060/l/default/item/805), part 3). Returns what the write would do
/// to an existing grant, for the caller to report.
///
/// `fingerprint` is `None` when it is not known yet (a key pair about to be minted is a new
/// identity, so it cannot already be enrolled under anything).
///
/// # Errors
///
/// A name that cannot be a grant, any token [`grant_refusal`] refuses, an existing grant
/// with different scopes without `force`, or a fingerprint already enrolled under a different
/// grant without `force`.
pub fn enrol_refusal(
    layout: &Layout,
    grant: &str,
    fingerprint: Option<&str>,
    scopes: &[String],
    force: bool,
) -> Result<GrantChange, String> {
    valid_name(grant)?;
    if let Some(refusal) = grant_refusal(grant, scopes) {
        return Err(refusal);
    }
    let grants = read_object(&layout.grants_json())?;
    let change = GrantChange::against(grants.get(grant), scopes);
    if change.changes() && !force {
        return Err(change.refusal(grant, &layout.grants_json()));
    }
    if let Some(fingerprint) = fingerprint {
        let mut clients_doc = read_object(&layout.clients_json())?;
        let clients = match clients_doc.remove("clients") {
            None => Map::new(),
            Some(Value::Object(map)) => map,
            Some(_) => return Err("`clients` must be an object".to_string()),
        };
        if let Some(existing) = clients.get(&normalize(fingerprint)) {
            let current = existing
                .as_str()
                .or_else(|| existing.get("grant").and_then(Value::as_str));
            if current != Some(grant) && !force {
                return Err(format!(
                    "this certificate is already enrolled under grant `{}` — nothing was \
                     written (use --force to replace it)",
                    current.unwrap_or("?")
                ));
            }
        }
    }
    Ok(change)
}

/// Enroll `fingerprint` under a grant called `grant` holding `scopes`, writing both files.
///
/// Both files are checked before either is written ([`enrol_refusal`]): any token
/// [`grant_refusal`] refuses always, and an existing grant with different scopes, or a
/// fingerprint already enrolled under a different grant, unless `force`.
pub fn enrol(
    layout: &Layout,
    grant: &str,
    fingerprint: &str,
    scopes: &[String],
    force: bool,
) -> Result<(), String> {
    private_dir(&layout.dir)?;
    let _lock = layout.lock_clients()?;
    let _grants = layout.lock_grants()?;
    enrol_refusal(layout, grant, Some(fingerprint), scopes, force)?;
    let mut grants = read_object(&layout.grants_json())?;
    let mut clients_doc = read_object(&layout.clients_json())?;
    let key = normalize(fingerprint);
    let mut clients = match clients_doc.remove("clients") {
        None => Map::new(),
        Some(Value::Object(map)) => map,
        Some(_) => return Err("`clients` must be an object".to_string()),
    };
    grants.insert(grant.to_string(), json!(scopes));
    clients.insert(key, json!({ "grant": grant, "label": grant }));
    clients_doc.insert("clients".to_string(), Value::Object(clients));

    let grants_text = pretty(&Value::Object(grants))?;
    let clients_text = pretty(&Value::Object(clients_doc))?;
    // What is written must be what the server will read.
    parse_grants(&grants_text)?;
    parse_enrolment(&clients_text)?;
    write_private(&layout.grants_json(), &grants_text)?;
    write_private(&layout.clients_json(), &clients_text)
}

/// A JSON object file, or an empty object when the file does not exist.
pub(crate) fn read_object(path: &Path) -> Result<Map<String, Value>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str(&text) {
            Ok(Value::Object(map)) => Ok(map),
            Ok(_) => Err(format!("{}: must be a JSON object", path.display())),
            Err(e) => Err(format!("{}: not valid JSON: {e}", path.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(format!("reading {}: {e}", path.display())),
    }
}

/// Pretty JSON with a trailing newline — how every authority file here is written.
pub(crate) fn pretty(value: &Value) -> Result<String, String> {
    serde_json::to_string_pretty(value)
        .map(|text| text + "\n")
        .map_err(|e| e.to_string())
}

/// A bundle name is a directory name and a grant name: lowercase letters, digits, `-`, `_`.
pub(crate) fn valid_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "client name `{name}`: use lowercase letters, digits, `-` and `_` (at most 64)"
        ))
    }
}

/// Lowercase, no colons or whitespace.
fn normalize(fingerprint: &str) -> String {
    fingerprint
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':')
        .flat_map(char::to_lowercase)
        .collect()
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))
}

/// Write `contents` to `path`, readable by this user only, **atomically**.
///
/// Written to a temporary file beside the target and renamed over it, because
/// `clients.json` and `grants.json` are re-read on every QUIC connection: a plain write
/// truncates first, and a connection arriving in that window would read a partial file and
/// refuse a client that is enrolled. A rename is seen as the old file or the new one. The
/// temporary file is created `0600` rather than restricted afterwards, so a key is never
/// briefly readable at the process umask.
pub(crate) fn write_private(path: &Path, contents: &str) -> Result<(), String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    // A temporary of its own, so two writes of one file at once (whoever forgot its lock)
    // never rename each other's bytes or find theirs already gone (ledger #2777).
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temp = path.with_file_name(format!(".{name}.{}-{n}.tmp", std::process::id()));
    let written = create_private(&temp, contents)
        .map_err(|e| format!("writing {}: {e}", temp.display()))
        .and_then(|()| {
            std::fs::rename(&temp, path).map_err(|e| format!("replacing {}: {e}", path.display()))
        });
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// Every change to `clients.json`, `grants.json` or `invites.json` reads the file, decides,
/// and writes the whole file back; two at once would each write what they read, and the later
/// rename would silently undo the earlier change (ledger
/// [#2776](http://localhost:1062/l/default/item/2776): a sign-in writing its counter back
/// re-enrolled a passkey `passkey revoke` had just removed; ledger
/// [#2777](http://localhost:1062/l/default/item/2777): a `passkey invite` wrote back an invite
/// a registration had just redeemed). So each holds this, an exclusive `flock` on a lock file
/// beside the file it changes, from its read to its rename. It is a SEPARATE file because the
/// rename replaces the target's inode, and a lock on the old one would exclude nobody.
/// Released when dropped.
pub(crate) struct FileLock(#[allow(dead_code)] Option<std::fs::File>);

#[cfg(unix)]
fn open_private(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_private(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

#[cfg(unix)]
fn create_private(path: &Path, contents: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    // `mode` applies only when the file is created; a leftover temporary keeps its old mode.
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()
}

#[cfg(not(unix))]
fn create_private(path: &Path, contents: &str) -> std::io::Result<()> {
    std::fs::write(path, contents)
}

/// Make `path` (and any missing parent) and set it to 0700, narrowing one that already exists
/// wider. A missing PARENT is made with the umask's mode, so a caller that needs `gonk/`
/// private calls this on `layout.dir` first (ledger #5472).
pub(crate) fn private_dir(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|e| format!("creating {}: {e}", path.display()))?;
    restrict(path, 0o700)
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|e| format!("restricting {}: {e}", path.display()))
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grants::{grants_for, Authority};

    const FP: &str = "6f1c00000000000000000000000000000000000000000000000000000000abcd";

    fn grants() -> BTreeMap<String, Vec<String>> {
        BTreeMap::from([
            (
                "rw".to_string(),
                grants_for("default", Authority::Write).unwrap(),
            ),
            ("empty".to_string(), Vec::new()),
            ("broad".to_string(), vec!["urn:cap:store:write".to_string()]),
        ])
    }

    fn enrolled(grant: &str) -> Enrolment {
        parse_enrolment(&format!(
            r#"{{"clients": {{"{FP}": {{"grant": "{grant}"}}}}}}"#
        ))
        .unwrap()
    }

    #[test]
    fn an_enrolled_certificate_gets_exactly_its_grant() {
        let (grant, capability) = authority(&enrolled("rw"), &grants(), FP).unwrap();
        assert_eq!(grant, "rw");
        assert!(capability.allows("urn:cap:ledger:write:default"));
        assert!(!capability.allows("urn:cap:ledger:write:acme"));
        assert!(!capability.allows("urn:cap:store:read"));
    }

    /// FAIL CLOSED: a stranger, an empty grant, and an unknown grant are all refused.
    #[test]
    fn everything_undecided_is_refused() {
        let stranger = "00".repeat(32);
        assert!(authority(&enrolled("rw"), &grants(), &stranger).is_err());
        assert!(authority(&enrolled("empty"), &grants(), FP).is_err());
        assert!(authority(&enrolled("typo"), &grants(), FP).is_err());
    }

    #[test]
    fn a_grant_naming_a_broad_store_token_is_refused_at_both_checks() {
        let refused = authority(&enrolled("broad"), &grants(), FP).unwrap_err();
        assert!(refused.contains("urn:cap:store:write"), "{refused}");
        assert!(check_grants(&grants()).is_err());
    }

    /// ★ New with the browse family: `ikigai-repo` is compiled in, so a grants file can
    /// now name the exec wildcard — and a wildcard written as a grant is the opposite of what
    /// it looks like. The per-tool spelling is accepted, because that is what `ikigai-repo`
    /// enforces at dispatch.
    #[test]
    fn a_grant_naming_the_exec_wildcard_is_refused_but_a_tool_is_not() {
        let mut wildcard = BTreeMap::new();
        wildcard.insert(
            "shell".to_string(),
            vec![crate::grants::CAP_EXEC_ANY.to_string()],
        );
        let refused = check_grants(&wildcard).unwrap_err();
        assert!(refused.contains("urn:cap:exec:*"), "{refused}");
        assert!(
            refused.contains("urn:cap:exec:read:git"),
            "names the fix: {refused}"
        );
        for wild in [
            crate::grants::CAP_EXEC_READ_ANY,
            crate::grants::CAP_EXEC_WRITE_ANY,
        ] {
            let refused = grant_refusal("shell", &[wild.to_string()]).expect(wild);
            assert!(refused.contains(wild), "{refused}");
            assert!(refused.contains("urn:cap:exec:read:git"), "{refused}");
        }

        let mut narrow = BTreeMap::new();
        narrow.insert(
            "builder".to_string(),
            vec![
                "urn:cap:exec:read:git".to_string(),
                "urn:cap:exec:read:gh".to_string(),
                "urn:cap:browse:read:core".to_string(),
            ],
        );
        assert!(check_grants(&narrow).is_ok(), "a tool grant is legitimate");
    }

    /// ★ Ledger #3820: the exec spellings ikigai-repo 0.6.0 retired are refused at every
    /// check (startup, per connection through [`scopes_for_grant`], every writer), with a
    /// sentence naming the spelling that replaced each.
    #[test]
    fn a_retired_exec_spelling_is_refused_naming_the_new_one() {
        for (old, new) in crate::grants::RETIRED_EXEC {
            let mut grants = BTreeMap::new();
            grants.insert(
                "builder".to_string(),
                vec!["urn:cap:ledger:read:default".to_string(), old.to_string()],
            );
            let refused = check_grants(&grants).unwrap_err();
            assert!(refused.contains(old), "{refused}");
            assert!(refused.contains(&format!("`{new}`")), "{refused}");
            let per_use = scopes_for_grant(&grants, "builder").unwrap_err();
            assert_eq!(per_use, refused);
        }
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::in_config_home(dir.path());
        let old = vec!["urn:cap:exec:git".to_string()];
        let refused = put_grant(&layout, "builder", &old, true).unwrap_err();
        assert!(refused.contains("`urn:cap:exec:read:git`"), "{refused}");
        assert!(!layout.grants_json().exists(), "nothing was written");
    }

    /// ★ A store BUDGET grant (`urn:cap:store:budget:<ms>`, ledger #979) is accepted in
    /// `grants.json` and carried to the identity unchanged. It is not a privilege the
    /// startup check exists to stop: it can only raise a caller's time budget toward the
    /// store's ceiling (120 s), never past it, and grants nothing to read or write. That is
    /// how an operator gives a trusted client — or the backup's own [`crate::backup::JOB_SCOPES`]
    /// — more than the 5 s base.
    #[test]
    fn a_store_budget_grant_is_accepted_and_carried_through() {
        let budget = ikigai_store::budget::cap_budget(30_000);
        let mut tokens = grants_for("default", Authority::Read).unwrap();
        tokens.push(budget.clone());
        let grants = BTreeMap::from([("reader".to_string(), tokens)]);
        assert!(check_grants(&grants).is_ok());
        let scopes = scopes_for_grant(&grants, "reader").expect("the grant is admitted");
        assert!(scopes.contains(&budget), "{scopes:?}");
        assert_eq!(
            grant_refusal("reader", &[crate::backup::JOB_BUDGET.to_string()]),
            None
        );
    }

    /// ★ The store's ANSWER grants (`urn:cap:store:answer:<rows>` and
    /// `urn:cap:store:answer:bytes:<bytes>`, ledger #993) are accepted for the budget grant's
    /// reason: each can only raise the size of a caller's answers toward the store's ceiling
    /// (10,000,000 rows, 1 GiB), never past it, and grants nothing to read or write — the
    /// per-graph read tokens still decide what the answer may hold. That is how an operator
    /// lets a trusted client export more than the 100,000-row, 16 MiB base, and the backup's
    /// own pair passes the same check.
    #[test]
    fn the_store_answer_grants_are_accepted_and_carried_through() {
        let rows = ikigai_store::budget::cap_answer(1_000_000);
        let bytes = ikigai_store::budget::cap_answer_bytes(256 << 20);
        let mut tokens = grants_for("default", Authority::Read).unwrap();
        tokens.extend([rows.clone(), bytes.clone()]);
        let grants = BTreeMap::from([("exporter".to_string(), tokens)]);
        assert!(check_grants(&grants).is_ok());
        let scopes = scopes_for_grant(&grants, "exporter").expect("the grant is admitted");
        assert!(
            scopes.contains(&rows) && scopes.contains(&bytes),
            "{scopes:?}"
        );
        let job = [
            crate::backup::JOB_ANSWER_ROWS.to_string(),
            crate::backup::JOB_ANSWER_BYTES.to_string(),
        ];
        assert_eq!(grant_refusal("exporter", &job), None);
    }

    #[test]
    fn an_openssl_fingerprint_names_the_same_client_and_a_default_must_be_explicit() {
        let colons = "6F:1C:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:00:AB:CD";
        let e = parse_enrolment(&format!(r#"{{"clients": {{"{colons}": "rw"}}}}"#)).unwrap();
        assert_eq!(e.grant_for(FP), Some("rw"));
        assert_eq!(e.grant_for(&"00".repeat(32)), None);
        // ★ A default covers an enrolled entry that names no grant, never a certificate with
        // no entry (ledger #1825).
        let with_default = parse_enrolment(r#"{"default": "rw"}"#).unwrap();
        assert_eq!(with_default.grant_for(FP), None);
        let unnamed = parse_enrolment(&format!(
            r#"{{"clients": {{"{FP}": {{"label": "spare"}}}}, "default": "rw"}}"#
        ))
        .unwrap();
        assert!(unnamed.is_enrolled(FP));
        assert_eq!(unnamed.grant_for(FP), Some("rw"));
        assert_eq!(unnamed.grant_for(&"00".repeat(32)), None);
        let refused = parse_enrolment(&format!(
            r#"{{"clients": {{"{FP}": {{"label": "spare"}}}}}}"#
        ))
        .unwrap_err();
        assert!(refused.contains("no `default`"), "{refused}");
        // `"grant": null` is no grant, as the cli reads it.
        let null = parse_enrolment(&format!(
            r#"{{"clients": {{"{FP}": {{"grant": null}}}}, "default": "rw"}}"#
        ))
        .unwrap();
        assert_eq!(null.grant_for(FP), Some("rw"));
        assert!(parse_enrolment("{ nope").is_err());
        assert!(parse_grants(r#"{"x": [1]}"#).is_err());
    }

    #[test]
    fn client_add_then_enrol_writes_files_the_server_reads() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::in_config_home(dir.path());
        let bundle = add_client(&layout, "laptop", None, false).unwrap();
        assert!(bundle.key_minted);
        assert_eq!(bundle.fingerprint.len(), 64);
        for file in ["client.crt", "client.key", "server.crt"] {
            assert!(bundle.dir.join(file).is_file(), "{file}");
        }
        // Re-adding reuses the identity rather than replacing it.
        let again = add_client(&layout, "laptop", None, false).unwrap();
        assert_eq!(again.fingerprint, bundle.fingerprint);
        assert!(!again.key_minted);

        let scopes = grants_for("default", Authority::Write).unwrap();
        enrol(&layout, "laptop", &bundle.fingerprint, &scopes, false).unwrap();
        let enrolment = read_enrolment(&layout.clients_json()).unwrap().unwrap();
        let grants = read_grants(&layout.grants_json()).unwrap();
        let (grant, _) = authority(&enrolment, &grants, &bundle.fingerprint).unwrap();
        assert_eq!(grant, "laptop");
        assert_eq!(trusted_client_certs(&layout).unwrap().len(), 1);

        // A different scope set under the same grant name is refused without --force…
        let read_only = grants_for("default", Authority::Read).unwrap();
        assert!(enrol(&layout, "laptop", &bundle.fingerprint, &read_only, false).is_err());
        // …and the broad token is refused even with it.
        let broad = vec!["urn:cap:store:read".to_string()];
        assert!(enrol(&layout, "laptop", &bundle.fingerprint, &broad, true).is_err());
        assert!(add_client(&layout, "Bad Name", None, false).is_err());
    }

    /// ★ **A rewrite of an existing grant says what it moves, in both directions** (ledger
    /// #435). The live case: a hand-widened passkey grant re-enrolled with flags that cannot
    /// express all of it. Without `--force` it is refused and the refusal NAMES the scopes it
    /// would drop and the ones it would add; with `--force` the write happens and
    /// [`grant_change`], asked first, is what the CLI prints. A reorder is no change.
    #[test]
    fn rewriting_a_grant_names_what_it_removes_and_adds() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::in_config_home(dir.path());
        let owned = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let hand_widened = owned(&[
            "urn:cap:ledger:read:default",
            "urn:cap:browse:read:*",
            "urn:cap:annotate",
            "urn:cap:net:localhost",
            "urn:cap:exec:read:gh",
        ]);
        put_grant(&layout, "brian", &hand_widened, false).unwrap();
        // A new grant is no change, and a reordering of the same set is none either.
        let mut reordered = hand_widened.clone();
        reordered.reverse();
        assert!(!grant_change(&layout, "brian", &reordered)
            .unwrap()
            .changes());
        put_grant(&layout, "brian", &reordered, false).expect("the same set, reordered");

        let reenrolled = owned(&[
            "urn:cap:ledger:read:default",
            "urn:cap:browse:read:*",
            "urn:cap:annotate",
            "urn:cap:net:127.0.0.1",
        ]);
        let change = grant_change(&layout, "brian", &reenrolled).unwrap();
        assert!(change.changes() && change.narrows());
        // In the file's order — which the reorder above reversed.
        assert_eq!(
            change.removed,
            ["urn:cap:exec:read:gh", "urn:cap:net:localhost"]
        );
        assert_eq!(change.added, ["urn:cap:net:127.0.0.1"]);

        let refused = put_grant(&layout, "brian", &reenrolled, false).unwrap_err();
        assert!(refused.contains("NARROW it and widen it"), "{refused}");
        for line in [
            "    removes  urn:cap:net:localhost",
            "    removes  urn:cap:exec:read:gh",
            "    adds     urn:cap:net:127.0.0.1",
        ] {
            assert!(refused.contains(line), "`{line}` in: {refused}");
        }
        assert_eq!(
            read_grants(&layout.grants_json()).unwrap()["brian"],
            reordered,
            "nothing was written"
        );

        // The certificate path refuses with the same list.
        let bundle = add_client(&layout, "brian", None, false).unwrap();
        let by_cert = enrol(&layout, "brian", &bundle.fingerprint, &reenrolled, false).unwrap_err();
        assert!(
            by_cert.contains("    removes  urn:cap:exec:read:gh"),
            "{by_cert}"
        );

        // --force writes it.
        put_grant(&layout, "brian", &reenrolled, true).unwrap();
        assert_eq!(
            read_grants(&layout.grants_json()).unwrap()["brian"],
            reenrolled
        );

        // A pure widening is refused too, and says it widens.
        let mut wider = reenrolled.clone();
        wider.push("urn:cap:ledger:write:default".to_string());
        let widening = put_grant(&layout, "brian", &wider, false).unwrap_err();
        assert!(widening.contains("would widen it"), "{widening}");
        assert!(!widening.contains("removes"), "{widening}");
        assert!(widening.contains("    adds     urn:cap:ledger:write:default"));
        let change = grant_change(&layout, "brian", &wider).unwrap();
        assert!(change.changes() && !change.narrows());
    }

    fn at(spelled: &str) -> SocketAddr {
        spelled.parse().unwrap()
    }

    fn off_reason(door: Result<QuicDoor, String>) -> String {
        match door {
            Ok(QuicDoor::Off(why)) => why,
            Ok(QuicDoor::Open { .. }) => panic!("the door opened"),
            Err(e) => panic!("refused: {e}"),
        }
    }

    fn refusal(door: Result<QuicDoor, String>) -> String {
        match door {
            Err(e) => e,
            Ok(QuicDoor::Off(why)) => panic!("stayed off instead of refusing: {why}"),
            Ok(QuicDoor::Open { .. }) => panic!("the door opened"),
        }
    }

    /// ★ gonk PENDING §3: a file holding only passkeys is not a decision to face the network.
    #[test]
    fn a_passkey_only_clients_json_keeps_the_default_door_shut_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::in_config_home(dir.path());
        let default = QuicBind::Default(at("0.0.0.0:1060"));

        let none = off_reason(open_door(&layout, default));
        assert!(none.contains("no client certificate is enrolled"), "{none}");

        private_dir(&layout.dir).unwrap();
        write_private(
            &layout.clients_json(),
            r#"{"passkeys": {"cred": {"grant": "brian"}}}"#,
        )
        .unwrap();
        let passkeys = off_reason(open_door(&layout, default));
        assert!(
            passkeys.contains("enrolls no client certificate"),
            "{passkeys}"
        );
        assert!(passkeys.contains("ikigai-gonk client add"), "{passkeys}");
        assert!(!layout.quic_dir().exists(), "no identity for a shut door");

        // Named, the same file refuses — and still generates nothing.
        let named = refusal(open_door(&layout, QuicBind::Explicit(at("127.0.0.1:0"))));
        assert!(named.contains("asked for"), "{named}");
        assert!(!layout.quic_dir().exists());

        assert_eq!(
            off_reason(open_door(&layout, QuicBind::Off)),
            "off (--no-quic)"
        );
    }

    #[test]
    fn an_enrolled_certificate_opens_the_default_door_beside_passkeys() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::in_config_home(dir.path());
        let bundle = add_client(&layout, "laptop", None, false).unwrap();
        // Enrolled in clients.json, with no client.crt trusted yet: refused, nothing generated.
        std::fs::remove_file(bundle.dir.join("client.crt")).unwrap();
        let scopes = grants_for("default", Authority::Write).unwrap();
        enrol(&layout, "laptop", &bundle.fingerprint, &scopes, false).unwrap();
        let mut doc = read_object(&layout.clients_json()).unwrap();
        doc.insert("passkeys".into(), json!({"cred": {"grant": "brian"}}));
        write_private(
            &layout.clients_json(),
            &pretty(&Value::Object(doc)).unwrap(),
        )
        .unwrap();
        std::fs::remove_file(layout.server_cert()).unwrap();
        std::fs::remove_file(layout.server_key()).unwrap();
        let untrusted = refusal(open_door(&layout, QuicBind::Default(at("0.0.0.0:1060"))));
        assert!(untrusted.contains("none is trusted"), "{untrusted}");
        assert!(!layout.server_cert().exists());

        let again = add_client(&layout, "laptop2", None, false).unwrap();
        assert!(again.dir.join("client.crt").is_file());
        // `client add` generates the server identity itself; remove it so the assertion below
        // shows `open_door` generating it.
        std::fs::remove_file(layout.server_cert()).unwrap();
        std::fs::remove_file(layout.server_key()).unwrap();
        match open_door(&layout, QuicBind::Default(at("0.0.0.0:1060"))) {
            Ok(QuicDoor::Open {
                addr,
                trusted,
                enrolled,
                ..
            }) => {
                assert_eq!(addr, at("0.0.0.0:1060"));
                assert_eq!((trusted.len(), enrolled), (1, 1));
            }
            Ok(QuicDoor::Off(why)) => panic!("stayed off: {why}"),
            Err(e) => panic!("refused: {e}"),
        }
        assert!(
            layout.server_cert().is_file(),
            "generated on the path that serves"
        );
        // A default alone admits nobody: it covers enrolled entries only (ledger #1825).
        assert!(!parse_enrolment(r#"{"default": "rw"}"#)
            .unwrap()
            .admits_certificates());
    }
}
