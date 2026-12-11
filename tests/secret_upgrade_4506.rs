//! Ledger #4506: gonk started on a data and config home as an older release left it, with no
//! `[secret]` section, on ikigai-secret 0.6.0's host order and option (a) (as ikigai-cli PR 779).
//!
//! The older shapes. No gonk release tag (`ledger-v*`) before this change wrote a `[secret]`
//! section, so the shapes an older gonk leaves are: no store at all, and the store
//! `default_backend()` keeps (the file store in `~/.ikigai/secrets`, or the one
//! `IKIGAI_SECRETS` names) holding the controller key that `onboard init` minted (since ledger
//! #2009) and the open invites' codes, beside the config home `onboard init` wrote.
//!
//! - **No store** (a new install): the age-file store. Its first write makes `secret.key` in the
//!   config home (`0600`) and seals to it; the start-up summary says once that the store is
//!   sealed to that file alone.
//! - **Today's store**: kept, unchanged, read as before, with ikigai-secret's notice and no
//!   key file and no no-recovery line.
//! - **An age-file store whose key file is gone**: refused at start, naming the file; no new
//!   key is made.
//!
//! These run the built binary with a scratch `HOME` and explicit `--config-home` and
//! `--data-home`. Off a Mac only: on a Mac `found_install` asks the real Keychain, which a
//! scratch `HOME` does not isolate.
#![cfg(all(unix, not(target_os = "macos")))]

use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ikigai_gonk::onboard::{DEFAULT_KEY, INVITE_SECRET_PREFIX};
use ikigai_gonk::secret::{Keystore, SECRET_KEY_FILE};
use ikigai_secret::{Backend, FileBackend, Found, AGE_HEADER};

/// A data and config home under a scratch `HOME`.
struct Homes {
    _root: tempfile::TempDir,
    home: PathBuf,
    config: PathBuf,
    data: PathBuf,
}

impl Homes {
    fn new() -> Homes {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let config = home.join(".config").join("ikigai");
        let data = root.path().join("data");
        for dir in [&home, &config, &data] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        std::fs::write(config.join("config.toml"), "gonk.bind = \"127.0.0.1:0\"\n").unwrap();
        Homes {
            _root: root,
            home,
            config,
            data,
        }
    }

    fn key(&self) -> PathBuf {
        self.config.join(SECRET_KEY_FILE)
    }

    /// `{home}/.ikigai/secrets`, where ikigai-secret's data-home stores live.
    fn store(&self) -> PathBuf {
        self.home.join(".ikigai").join("secrets")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ikigai-gonk"));
        command
            .args(args)
            .arg("--config-home")
            .arg(&self.config)
            .arg("--data-home")
            .arg(&self.data)
            .env("HOME", &self.home)
            .env_remove("IKIGAI_SECRETS")
            .env_remove("CREDENTIALS_DIRECTORY")
            .env_remove("XDG_CONFIG_HOME")
            .stdin(Stdio::null());
        command
    }

    /// `serve`'s start-up summary: its stderr up to the `quic` line, then the server is
    /// stopped. Or, when it refuses to start, all of its stderr and its exit code.
    fn serve(&self, secrets: Option<&Path>) -> (String, Option<i32>) {
        let mut command = self.command(&["serve", "--port", "0", "--no-backup"]);
        if let Some(dir) = secrets {
            command.env("IKIGAI_SECRETS", dir);
        }
        let mut child = command
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run ikigai-gonk");
        let stderr = child.stderr.take().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let mut said = String::new();
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(line) => {
                    let done = line.starts_with("  quic");
                    said.push_str(&line);
                    said.push('\n');
                    if done {
                        let _ = child.kill();
                        let _ = child.wait();
                        return (said, None);
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    let status = child.wait().unwrap();
                    return (said, status.code());
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    let _ = child.kill();
                    panic!("serve printed no summary in time:\n{said}");
                }
            }
        }
    }

    fn serve_plain(&self) -> (String, Option<i32>) {
        self.serve(None)
    }
}

/// Every file under `dir` with its bytes, to show nothing in a store changed.
fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap(),
            )
        })
        .collect();
    all.sort();
    all
}

/// The store `default_backend()` kept for an older gonk, at `dir`: the controller key and an
/// open invite's code.
fn older_store(dir: &Path) -> String {
    std::fs::create_dir_all(dir).unwrap();
    for d in [dir.parent().unwrap(), dir] {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let invite = format!("{INVITE_SECRET_PREFIX}abc");
    let old = FileBackend::new(dir);
    old.set(DEFAULT_KEY, b"-----BEGIN PRIVATE KEY-----\nold\n")
        .unwrap();
    old.set(&invite, b"123456").unwrap();
    invite
}

/// The config home `onboard init` of an older gonk wrote beside that store: the controller's
/// public half and the kinds file (so a later init keeps them and mints nothing).
fn older_config_home(homes: &Homes) {
    let dir = homes.config.join("gonk").join("onboard");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("controller.pub.pem"),
        "-----BEGIN PUBLIC KEY-----\nold\n",
    )
    .unwrap();
    std::fs::write(dir.join("kinds.ttl"), "").unwrap();
}

fn lines_with(text: &str, needle: &str) -> usize {
    text.lines().filter(|l| l.contains(needle)).count()
}

/// The no-recovery line's opening words, ikigai-cli PR 779's sentence after gonk's prefix.
const SINGLE_KEY: &str = "the age-file secret store `age-file` has no recovery recipient yet";
const NOTICE: &str = "ikigai-secret: secrets stay in the";

#[test]
fn no_store_gets_an_age_file_store_sealed_to_a_new_0600_key() {
    let homes = Homes::new();
    // Before any secret is written, the summary already names the store and the one key file.
    let (said, code) = homes.serve_plain();
    assert_eq!(code, None, "serve started:\n{said}");
    assert_eq!(lines_with(&said, SINGLE_KEY), 1, "{said}");
    assert_eq!(
        lines_with(&said, &format!("  secrets {SINGLE_KEY}: its secrets are sealed only to the key file {}, so losing that file loses those secrets.", homes.key().display())),
        1,
        "{said}"
    );
    assert!(said.contains("ledger #4495"), "{said}");
    assert_eq!(
        lines_with(&said, NOTICE),
        0,
        "a new install gets no notice:\n{said}"
    );
    assert!(
        !homes.key().exists(),
        "nothing is made before the first write"
    );

    // `onboard init` mints the controller key: the first write makes the key file and seals.
    let out = homes
        .command(&["onboard", "init", "--yes"])
        .output()
        .expect("run onboard init");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stdout.contains("minted"), "{stdout}\n{stderr}");
    assert_eq!(
        lines_with(&stderr, &format!("ikigai-gonk: secrets: {SINGLE_KEY}: its secrets are sealed only to the key file {}", homes.key().display())),
        1,
        "{stderr}"
    );
    let mode = std::fs::metadata(homes.key()).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let item = std::fs::read(homes.store().join(DEFAULT_KEY)).unwrap();
    assert!(item.starts_with(AGE_HEADER), "sealed at rest");
    let key_before = std::fs::read(homes.key()).unwrap();

    // The next start finds the age-file store, keeps it, reads the key back, never remakes it.
    let found = ikigai_secret::found_install(Some(&homes.home)).unwrap();
    if std::env::var_os("IKIGAI_SECRETS").is_none() {
        assert_eq!(found, Found::AgeFile);
    }
    let keystore = Keystore::for_host(None, Some(&homes.home), Found::AgeFile, &homes.key())
        .expect("the store opens with its key");
    let pem = keystore.backend().get(DEFAULT_KEY).unwrap().unwrap();
    assert!(String::from_utf8_lossy(&pem).contains("PRIVATE KEY"));
    let (said, code) = homes.serve_plain();
    assert_eq!(code, None, "serve started:\n{said}");
    assert_eq!(lines_with(&said, SINGLE_KEY), 1, "{said}");
    assert_eq!(std::fs::read(homes.key()).unwrap(), key_before);
}

#[test]
fn a_missing_key_refuses_to_start_naming_the_file() {
    let homes = Homes::new();
    let out = homes
        .command(&["onboard", "init", "--yes"])
        .output()
        .expect("run onboard init");
    assert!(
        homes.key().exists(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::remove_file(homes.key()).unwrap();
    let before = snapshot(&homes.store());

    let (said, code) = homes.serve_plain();
    assert_eq!(code, Some(1), "{said}");
    let wanted = format!(
        "the host's secret key {} is not there, so this store can neither read nor write a \
         secret; put the age identity it was made with back in that file",
        homes.key().display()
    );
    assert!(said.contains(&wanted), "{said}");
    assert!(!homes.key().exists(), "a lost key is never remade");
    assert_eq!(snapshot(&homes.store()), before, "the store is untouched");

    // `onboard init` refuses the same way, before anything is minted.
    let out = homes
        .command(&["onboard", "init", "--yes"])
        .output()
        .expect("run onboard init");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains(&wanted), "{stderr}");
    assert!(!homes.key().exists());
}

#[test]
fn todays_store_in_the_data_home_is_kept_with_the_notice() {
    let homes = Homes::new();
    let invite = older_store(&homes.store());
    older_config_home(&homes);
    let before = snapshot(&homes.store());

    let (said, code) = homes.serve_plain();
    assert_eq!(code, None, "serve started:\n{said}");
    assert_eq!(lines_with(&said, NOTICE), 1, "the notice, once:\n{said}");
    assert!(said.contains("as before"), "{said}");
    assert_eq!(lines_with(&said, SINGLE_KEY), 0, "{said}");

    // `onboard init` keeps the controller key it finds and writes no secret.
    let out = homes
        .command(&["onboard", "init", "--yes"])
        .output()
        .expect("run onboard init");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("kept      the controller key"), "{stdout}");
    assert_eq!(
        lines_with(&String::from_utf8_lossy(&out.stderr), SINGLE_KEY),
        0
    );

    // The store gonk builds is today's, exactly: ikigai-secret's no-section file store, whose
    // directory `default_backend()` resolves from `HOME` (the scratch home, in the runs above),
    // so the key and the code are there, as they were.
    let keystore =
        Keystore::for_host(None, Some(&homes.home), Found::Existing, &homes.key()).unwrap();
    assert_eq!(
        keystore.routing().config(),
        &ikigai_secret::SecretConfig::from_section(None, Some(&homes.home)).unwrap()
    );
    assert!(matches!(
        keystore.routing().config().stores()[0].kind(),
        ikigai_secret::StoreKind::File { dir: None }
    ));
    let backend = FileBackend::new(homes.store());
    assert_eq!(
        backend.get(DEFAULT_KEY).unwrap().as_deref(),
        Some(&b"-----BEGIN PRIVATE KEY-----\nold\n"[..])
    );
    assert_eq!(
        backend.get(&invite).unwrap().as_deref(),
        Some(&b"123456"[..])
    );
    assert_eq!(
        snapshot(&homes.store()),
        before,
        "nothing in the old store changed"
    );
    assert!(
        !homes.store().join(".ikigai-age-file").exists(),
        "no marker"
    );
    assert!(
        !homes.key().exists(),
        "no key is made for an install from before"
    );
}

#[test]
fn todays_store_named_by_ikigai_secrets_is_kept_with_the_notice() {
    let homes = Homes::new();
    let dir = homes.home.join("elsewhere").join("secrets");
    older_store(&dir);
    older_config_home(&homes);
    let before = snapshot(&dir);

    let (said, code) = homes.serve(Some(&dir));
    assert_eq!(code, None, "serve started:\n{said}");
    assert_eq!(lines_with(&said, NOTICE), 1, "{said}");
    assert!(said.contains("IKIGAI_SECRETS is deprecated"), "{said}");
    assert_eq!(lines_with(&said, SINGLE_KEY), 0, "{said}");
    assert_eq!(snapshot(&dir), before);
    assert!(!homes.store().exists(), "nothing is made in the data home");
    assert!(!homes.key().exists());
}

#[test]
fn a_malformed_section_refuses_over_every_older_shape() {
    let section = "gonk.bind = \"127.0.0.1:0\"\n\n[secret]\ndefault = \"nowhere\"\n";
    let refusal = ikigai_secret::SecretConfig::from_section(
        ikigai_gonk::secret::section(section).unwrap().as_ref(),
        None,
    )
    .unwrap_err()
    .to_string();
    for shape in ["no store", "today's store", "age-file store"] {
        let homes = Homes::new();
        match shape {
            "today's store" => {
                older_store(&homes.store());
                older_config_home(&homes);
            }
            "age-file store" => {
                homes
                    .command(&["onboard", "init", "--yes"])
                    .output()
                    .expect("run onboard init");
                assert!(homes.key().exists());
            }
            _ => {}
        }
        let store_before = homes.store().exists().then(|| snapshot(&homes.store()));
        std::fs::write(homes.config.join("config.toml"), section).unwrap();
        let (said, code) = homes.serve_plain();
        assert_eq!(code, Some(1), "{shape}: {said}");
        assert!(said.contains(&refusal), "{shape}: {said}\n---\n{refusal}");
        let out = homes
            .command(&["onboard", "init", "--yes"])
            .output()
            .expect("run onboard init");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{shape}: {stderr}");
        assert!(stderr.contains(&refusal), "{shape}: {stderr}");
        assert_eq!(
            homes.store().exists().then(|| snapshot(&homes.store())),
            store_before,
            "{shape}: no store changed"
        );
    }
}
