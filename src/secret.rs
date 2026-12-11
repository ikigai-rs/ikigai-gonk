//! Where gonk keeps its secrets (ledger #4506, epic ledger #4485): the `[secret]` section of the
//! config home's `config.toml`, read once at start into ikigai-secret's routing backend.
//!
//! Gonk keeps two kinds of secret: the onboarding controller's private key
//! ([`crate::onboard::DEFAULT_KEY`], `ikigai-gonk.onboard.controller`) and each open invite's
//! pairing code ([`crate::onboard::INVITE_SECRET_PREFIX`]). Both go through ONE
//! [`Keystore`], built here once and handed to every place gonk reads or writes a secret, so a
//! `[[secret.route]]` for `ikigai-gonk.*` moves all of them to the store it names.
//!
//! ```toml
//! [secret]
//! default = "keychain"
//!
//! [secret.store.keychain]
//! kind = "keychain"
//!
//! [secret.store.gonk]
//! kind = "file"
//! path = "~/.ikigai/gonk-secrets"
//!
//! [[secret.route]]
//! match = "ikigai-gonk.*"
//! store = "gonk"
//! ```
//!
//! With no section, gonk follows ikigai-secret's host order ([`ikigai_secret::found_install`]
//! then [`SecretConfig::for_host`]), as ikigai-cli does (ledger #4548):
//!
//! - **An install from before** ([`Found::Existing`]: Keychain items under `ikigai-secret`, a
//!   file store with secrets in it, or `IKIGAI_SECRETS` set) keeps exactly the store
//!   `default_backend()` built before, and the start-up summary prints ikigai-secret's
//!   [`SecretConfig::notice`] as one line. No secret moves.
//! - **A new install** ([`Found::Nothing`]) gets ikigai-secret's `age-file` store in the data
//!   home's `secrets` directory, each secret encrypted at rest to the host's key (below).
//! - **An `age-file` marker** ([`Found::AgeFile`], left by the first write of a new install's
//!   store) stays that store.
//!
//! A host whose home is not absolute has no data home to make an `age-file` store in, and keeps
//! today's store ([`chosen`]).
//!
//! ## The host's key
//!
//! An `age-file` store whose `identity` is `default` ([`HOST_DEFAULT_IDENTITY`], what a new
//! install's store names) is sealed to the host's key: an X25519 age identity file named
//! [`SECRET_KEY_FILE`], in `$CREDENTIALS_DIRECTORY` when systemd passes it as a credential, else
//! in the config home ([`key_place`]). For a new install's store gonk makes that file (`0600`) on
//! the store's first write, and never remakes it: every other store needs it to be there
//! already, and a missing key refuses to start, naming the file, because a new key would open
//! none of the secrets already sealed. Any other `identity` is refused at start: identity
//! sources and a recovery recipient are ledger #4495. Until then such a store is sealed to this
//! one file only, and the start-up summary says so once ([`Keystore::no_recovery`]).
//!
//! This is the same resolution, and the same sentences, as ikigai-cli's host (ikigai-cli PR 779,
//! ledger #4548). ikigai-secret 0.6.0 ships [`X25519Keys`] but no key-file helper, so the
//! file's finding, making and checking are kept here.
//!
//! A section ikigai-secret refuses stops the server (and `onboard init`) with ikigai-secret's
//! own sentence; nothing in it is half-applied.
//!
//! The rest of `config.toml` is gonk's `key = value` line grammar, which a whole-document TOML
//! parse refuses (repeated keys, bare values), so only the `[secret]` tables are parsed as TOML:
//! every other line is blanked, which keeps the line numbers a TOML error names the file's own.
//!
//! The section is read at start only: gonk has no reload of it, so nothing here cuts
//! [`ikigai_secret::CONFIG_THREAD`]; a changed section takes effect at the next start.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ikigai_core::EndpointSpace;
use ikigai_secret::{
    AgeError, AgeKeys, Backend, Found, PresenceGate, RoutingBackend, SecretConfig, SecretSection,
    StoreKind, X25519Keys, HOST_DEFAULT_IDENTITY,
};

/// The host key's file name, in `$CREDENTIALS_DIRECTORY` and in the config home.
pub const SECRET_KEY_FILE: &str = "secret.key";

/// Where the host key is, or would be made: `$CREDENTIALS_DIRECTORY/secret.key` when that file
/// exists, else `<config_home>/secret.key`.
pub fn key_place(config_home: &Path) -> PathBuf {
    key_place_in(std::env::var_os("CREDENTIALS_DIRECTORY"), config_home)
}

/// [`key_place`] with `$CREDENTIALS_DIRECTORY`'s value passed in.
pub fn key_place_in(credentials: Option<std::ffi::OsString>, config_home: &Path) -> PathBuf {
    credentials
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join(SECRET_KEY_FILE))
        .filter(|path| path.exists())
        .unwrap_or_else(|| config_home.join(SECRET_KEY_FILE))
}

/// What to build for: `found`, except that with no section and no absolute `home` (so no data
/// home to make an `age-file` store in) the host keeps today's store rather than refusing to
/// start.
pub fn chosen(section: bool, home: Option<&Path>, found: Found) -> Found {
    if section || found == Found::Existing || home.is_some_and(Path::is_absolute) {
        found
    } else {
        Found::Existing
    }
}

/// The secrets every part of gonk reads and writes: one routing backend, built once at start.
#[derive(Clone)]
pub struct Keystore {
    routing: Arc<RoutingBackend>,
    configured: bool,
    notice: Option<String>,
    key: PathBuf,
    /// The `age-file` stores sealed to the host's key file and to nothing else, quoted.
    no_recovery: Vec<String>,
}

impl Keystore {
    /// The keystore `config.toml`'s text names, `home` being the home directory a store path
    /// beginning with `~/` is read under, and the one whose data home ikigai-secret looks in for
    /// an install from before ([`ikigai_secret::found_install`], asked only with no section).
    /// `key` is the host key's file ([`key_place`]).
    ///
    /// # Errors
    ///
    /// A `[secret]` section that does not read as TOML, or that ikigai-secret refuses: the
    /// sentence ikigai-secret wrote (every problem, each naming its line), unchanged. An
    /// `age-file` store whose identity gonk cannot read, or whose key file is missing or unusable.
    pub fn from_config_text(
        text: &str,
        home: Option<&Path>,
        key: &Path,
    ) -> Result<Keystore, String> {
        let section = section(text)?;
        let found = match section {
            // A section is all there is to it: what is on the machine is not consulted.
            Some(_) => Found::Existing,
            None => ikigai_secret::found_install(home).map_err(|e| {
                format!("the secret store could not be chosen, because looking for one failed: {e}")
            })?,
        };
        let found = chosen(section.is_some(), home, found);
        Keystore::for_host(section.as_ref(), home, found, key)
    }

    /// The keystore for `section` (or none) on a machine where ikigai-secret found `found`, with
    /// the host key at `key`.
    ///
    /// # Errors
    ///
    /// As [`Self::from_config_text`].
    pub fn for_host(
        section: Option<&SecretSection>,
        home: Option<&Path>,
        found: Found,
        key: &Path,
    ) -> Result<Keystore, String> {
        let config = SecretConfig::for_host(section, home, found).map_err(|e| e.to_string())?;
        // ikigai-secret's notice is for an install from before with no section only.
        let notice = match (section, found) {
            (None, Found::Existing) => config.notice(),
            _ => None,
        };
        // Only the store a new install gets may make the key: any other store with no key file
        // would get a key that opens none of the secrets already in it.
        let may_make = section.is_none() && found == Found::Nothing;
        let mut keys: BTreeMap<String, Arc<dyn AgeKeys>> = BTreeMap::new();
        let mut refused = Vec::new();
        let mut no_recovery = Vec::new();
        for store in config.stores() {
            let StoreKind::AgeFile {
                identity,
                recipients,
                ..
            } = store.kind()
            else {
                continue;
            };
            if identity == HOST_DEFAULT_IDENTITY {
                let host = HostKey::new(key.to_path_buf(), recipients.clone(), may_make);
                // A missing or unusable key refuses to start, rather than at the first use.
                if key.exists() || !may_make {
                    host.keys(false).map_err(|e| e.to_string())?;
                }
                if recipients.is_empty() {
                    no_recovery.push(format!("`{}`", store.name()));
                }
                keys.insert(store.name().to_string(), Arc::new(host));
            } else {
                refused.push(format!(
                    "- `identity = {identity:?}` in [secret.store.{}] is not an identity this \
                     host can read: it reads only `identity = \"default\"`, its own key file \
                     ({SECRET_KEY_FILE} in the config home, or in $CREDENTIALS_DIRECTORY)",
                    store.name()
                ));
            }
        }
        if !refused.is_empty() {
            return Err(format!(
                "The [secret] section was refused and nothing in it was applied ({}):\n{}",
                match refused.len() {
                    1 => "1 problem".to_string(),
                    n => format!("{n} problems"),
                },
                refused.join("\n")
            ));
        }
        let configured = config.is_configured();
        let routing = config.build_with_keys(keys).map_err(|e| e.to_string())?;
        Ok(Keystore {
            routing: Arc::new(routing),
            configured,
            notice,
            key: key.to_path_buf(),
            no_recovery,
        })
    }

    /// ikigai-secret's one start-up line for an install from before with no section, when it
    /// has one.
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// The one start-up line for the `age-file` stores sealed to the host's key file and to
    /// nothing else: they have no recovery recipient yet, it names the key file, and it says
    /// that losing that file loses those secrets. One line however many such stores there are;
    /// a store with a `recipients` entry has a way back and is not named. `None` when no store
    /// is sealed that way, and so never for an install from before that keeps its old store.
    ///
    /// The sentence is ikigai-cli's (`no_recovery_for`, ikigai-cli PR 779 at cd58c5c) word for
    /// word, after the host's own prefix.
    pub fn no_recovery(&self) -> Option<String> {
        let (stores, them) = match self.no_recovery.as_slice() {
            [] => return None,
            [one] => (format!("the age-file secret store {one} has"), "its"),
            many => (
                format!("the age-file secret stores {} have", many.join(", ")),
                "their",
            ),
        };
        Some(format!(
            "{stores} no recovery recipient yet: {them} secrets are sealed only to the key file \
             {}, so losing that file loses those secrets. Keep a copy of it somewhere safe; real \
             identities and a recovery recipient come next (ledger #4495).",
            self.key.display()
        ))
    }

    /// The backend, for the places that read and write a secret directly (the signer, the
    /// invites' codes). The same routing backend every time.
    pub fn backend(&self) -> Arc<dyn Backend> {
        Arc::clone(&self.routing) as Arc<dyn Backend>
    }

    /// The routing backend itself, for its configuration.
    pub fn routing(&self) -> &Arc<RoutingBackend> {
        &self.routing
    }

    /// Whether a `[secret]` section configured this keystore (`false`: no section).
    pub fn is_configured(&self) -> bool {
        self.configured
    }

    /// The `urn:secret:*` space over this keystore, proving presence through `gate` (the
    /// platform's Touch ID when `None`).
    ///
    /// With no section it is the plain space it always was, so no secret name is newly
    /// reserved. With a section it is the routed space, whose inspection resources
    /// (`urn:secret:store`, `urn:secret:route` and the names under them) are bound ahead of
    /// `urn:secret:{name}`: [`Self::describe`] says so at start.
    pub fn space(&self, gate: Option<Arc<dyn PresenceGate>>) -> EndpointSpace {
        match (self.configured, gate) {
            (false, Some(gate)) => ikigai_secret::space_with_gate(self.backend(), gate),
            (false, None) => ikigai_secret::space(self.backend()),
            (true, Some(gate)) => {
                ikigai_secret::routed_space_with_gate(Arc::clone(&self.routing), gate)
            }
            (true, None) => ikigai_secret::routed_space(Arc::clone(&self.routing)),
        }
    }

    /// The one start-up sentence: where gonk's secrets are kept.
    pub fn describe(&self) -> String {
        let config = self.routing.config();
        if !self.configured {
            let store = config.default_store();
            if let Some(StoreKind::AgeFile { dir, .. }) = config.stores().first().map(|s| s.kind())
            {
                return format!(
                    "the {store} store in {} (no [secret] section in config.toml), each secret \
                     encrypted at rest to the key file {}; gonk's keys and invite codes are kept \
                     there",
                    dir.display(),
                    self.key.display()
                );
            }
            return format!(
                "the {store} store, as before (no [secret] section in config.toml); gonk's keys \
                 and invite codes are kept there"
            );
        }
        let stores: Vec<&str> = config.stores().iter().map(|s| s.name()).collect();
        let gonk = config.route_for(crate::onboard::DEFAULT_KEY).store;
        let invites = config
            .route_for(&format!("{}x", crate::onboard::INVITE_SECRET_PREFIX))
            .store;
        let routes = config.routes().len();
        format!(
            "the [secret] section in config.toml: {count} {stores_word} ({names}), default \
             `{default}`, {routes} {routes_word}; the controller key is kept in `{gonk}` and \
             invite codes in `{invites}`. The names urn:secret:store and urn:secret:route are \
             reserved for inspecting the stores and routes, so no secret is named `store` or \
             `route`.",
            count = stores.len(),
            stores_word = if stores.len() == 1 { "store" } else { "stores" },
            names = stores.join(", "),
            default = config.default_store(),
            routes_word = if routes == 1 { "route" } else { "routes" },
        )
    }
}

/// The host's age key for an `age-file` store whose identity is `default`: the age identity file
/// at its place ([`key_place`]), read once, and made there on the store's first write when the
/// host may make it (the store a new install gets). Every item is sealed to the key's own
/// recipient and to the store's configured `recipients`. Nothing here ever names a key or a
/// value.
struct HostKey {
    path: PathBuf,
    recipients: Vec<String>,
    may_make: bool,
    keys: Mutex<Option<Arc<X25519Keys>>>,
}

impl HostKey {
    fn new(path: PathBuf, recipients: Vec<String>, may_make: bool) -> Self {
        HostKey {
            path,
            recipients,
            may_make,
            keys: Mutex::new(None),
        }
    }

    /// The keys, read once from the file; made first when `make` and the file is not there.
    fn keys(&self, make: bool) -> Result<Arc<X25519Keys>, AgeError> {
        let mut held = self.keys.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(keys) = held.as_ref() {
            return Ok(Arc::clone(keys));
        }
        let path = self.path.as_path();
        let text = match read_key(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && make && self.may_make => {
                make_key(path)?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(AgeError::Failed(format!(
                    "the host's secret key {} is not there, so this store can neither read nor \
                     write a secret; put the age identity it was made with back in that file",
                    path.display()
                )))
            }
            Err(e) => {
                return Err(AgeError::Failed(format!(
                    "the host's secret key {} cannot be used: {e}",
                    path.display()
                )))
            }
        };
        let keys = X25519Keys::new(&text, &self.recipients).map_err(|e| {
            AgeError::Failed(format!(
                "the host's secret key {} cannot be used: {e}",
                path.display()
            ))
        })?;
        let keys = Arc::new(keys);
        *held = Some(Arc::clone(&keys));
        Ok(keys)
    }
}

impl AgeKeys for HostKey {
    fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, AgeError> {
        self.keys(true)?.seal(plaintext)
    }

    fn open(&self, ciphertext: &[u8]) -> Result<Vec<u8>, AgeError> {
        self.keys(false)?.open(ciphertext)
    }
}

/// The key file's text. Refused, never echoing a line of it, when group or others can reach it
/// (a root-owned file may be group-readable, as systemd's credential store writes it).
fn read_key(path: &Path) -> std::io::Result<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata(path)?;
        let mode = meta.mode() & 0o777;
        let allowed = if meta.uid() == 0 { 0o740 } else { 0o700 };
        if mode & !allowed != 0 {
            return Err(std::io::Error::other(format!(
                "it is mode {mode:o}, so others can reach it (fix: chmod 600 {})",
                path.display()
            )));
        }
    }
    std::fs::read_to_string(path)
}

/// Make a new age identity in a new owner-only file at `path`, and answer its text. Another
/// process that made it first wins: its file is read instead.
fn make_key(path: &Path) -> Result<String, AgeError> {
    use ikigai_encrypt::age::{ExposeSecret, Identity};
    use std::io::Write;
    let failed = |e: std::io::Error| {
        AgeError::Failed(format!(
            "the host's secret key {} could not be made: {e}",
            path.display()
        ))
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    let identity = Identity::generate();
    let text = format!(
        "# The age identity ikigai seals its age-file secret store to. Keep a copy somewhere \
         safe: without it no secret in the store can be opened.\n# public key: {}\n{}\n",
        identity.to_public(),
        identity.to_string().expose_secret()
    );
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(mut out) => {
            out.write_all(text.as_bytes())
                .and_then(|()| out.sync_all())
                .map_err(failed)?;
            Ok(text)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => read_key(path).map_err(failed),
        Err(e) => Err(failed(e)),
    }
}

/// The `[secret]` section of `config.toml`'s text, or `None` when it has none.
///
/// # Errors
///
/// The section's TOML does not read, or names a key ikigai-secret does not know.
pub fn section(text: &str) -> Result<Option<SecretSection>, String> {
    #[derive(serde::Deserialize)]
    struct Doc {
        secret: Option<SecretSection>,
    }
    let Some(only) = secret_lines(text) else {
        return Ok(None);
    };
    toml::from_str::<Doc>(&only)
        .map(|doc| doc.secret)
        .map_err(|e| {
            format!(
                "The [secret] section was refused and nothing in it was applied: {}",
                e.to_string().trim_end()
            )
        })
}

/// `text` with every line that is not part of a `[secret]` table blanked, or `None` when no
/// line is. A table is `[secret]`, `[secret.…]` or `[[secret.…]]`, and runs to the next header
/// that is not; a top-level `secret.… = …` line before any header is part of it too.
fn secret_lines(text: &str) -> Option<String> {
    let mut inside = false;
    let mut seen_header = false;
    let mut any = false;
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let trimmed = line.trim();
        let keep = if trimmed.starts_with('[') {
            seen_header = true;
            inside = header_is_secret(trimmed);
            inside
        } else if seen_header {
            inside
        } else {
            let key = trimmed.split_once('=').map(|(k, _)| k.trim()).unwrap_or("");
            key == "secret" || key.starts_with("secret.")
        };
        if keep {
            any = true;
            out.push_str(line);
        }
        out.push('\n');
    }
    any.then_some(out)
}

/// Whether a table header (`[a.b]` or `[[a.b]]`) names a table under `secret`.
fn header_is_secret(header: &str) -> bool {
    let name = header.trim_start_matches('[').trim_start();
    let first = name
        .split(|c: char| c == '.' || c == ']' || c.is_whitespace())
        .next()
        .unwrap_or("");
    matches!(first, "secret" | "\"secret\"" | "'secret'")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_no_section_has_none() {
        let text = "gonk.bind = \"127.0.0.1:1062\"\ngonk.browse.root = core=~/x\n";
        assert_eq!(section(text).unwrap(), None);
        assert_eq!(section("").unwrap(), None);
    }

    #[test]
    fn only_the_secret_tables_are_parsed_and_lines_keep_their_numbers() {
        let text = "gonk.browse.root = core=~/x\ngonk.browse.root = core=~/y\n[secret]\n\
                    default = \"a\"\n[secret.store.a]\nkind = \"file\"\npath = \"/s\"\n\
                    [other]\nx = = 1\n[[secret.route]]\nmatch = \"ikigai-gonk.*\"\nstore = \"a\"\n";
        let only = secret_lines(text).unwrap();
        assert_eq!(only.lines().count(), text.lines().count());
        assert!(!only.contains("gonk.browse.root"));
        assert!(!only.contains("x = = 1"));
        let section = section(text).unwrap().unwrap();
        assert_eq!(section.default.as_deref(), Some("a"));
        assert_eq!(section.routes.len(), 1);
    }

    #[test]
    fn an_unknown_key_is_refused_naming_its_line() {
        let text = "gonk.bind = \"127.0.0.1:1062\"\n\n[secret]\ndefault = \"a\"\nbogus = 1\n";
        let e = section(text).unwrap_err();
        assert!(e.contains("line 5"), "{e}");
        assert!(e.contains("bogus"), "{e}");
    }
}
