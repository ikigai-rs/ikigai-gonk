//! Ledger #4506: gonk reads the `[secret]` section of its config home's `config.toml` and keeps
//! every secret (the controller key, the open invites' codes) in the stores it names.
//!
//! - No section, an install from before: the keystore is exactly ikigai-secret's no-section
//!   configuration (what `default_backend()` builds), and its space reserves no new name.
//! - No section, a new install: the age-file store sealed to the host's key file
//!   (`secret.key`), made `0600` on the first write and never remade.
//! - A section routing `ikigai-gonk.*` to a second file store: the controller key minted through
//!   gonk's keystore, and an invite's code, are kept there and read from there.
//! - A malformed section: `serve` refuses to start with ikigai-secret's sentence, before anything
//!   is opened.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use ikigai_gonk::onboard::{generate_key_in, DEFAULT_KEY, INVITE_SECRET_PREFIX};
use ikigai_gonk::secret::{chosen, key_place_in, Keystore, SECRET_KEY_FILE};
use ikigai_secret::{Backend, FileBackend, Found, PresenceGate, SecretConfig, StoreKind};

/// A gate that finds someone at the machine, so the mint runs headless (Touch ID on a Mac).
fn present() -> Option<Arc<dyn PresenceGate>> {
    Some(Arc::new(|_reason: &str| Ok(())))
}

fn routed_text(gonk: &Path, other: &Path) -> String {
    format!(
        "gonk.bind = \"127.0.0.1:1062\"\n\
         gonk.browse.root = core=~/git/core\n\
         gonk.browse.root = edge=~/git/edge\n\
         \n\
         [secret]\n\
         default = \"other\"\n\
         \n\
         [secret.store.other]\n\
         kind = \"file\"\n\
         path = \"{}\"\n\
         \n\
         [secret.store.gonk]\n\
         kind = \"file\"\n\
         path = \"{}\"\n\
         \n\
         [[secret.route]]\n\
         match = \"ikigai-gonk.*\"\n\
         store = \"gonk\"\n",
        other.display(),
        gonk.display()
    )
}

#[test]
fn no_section_is_the_store_gonk_always_used() {
    let home = tempfile::tempdir().unwrap();
    let text = "gonk.bind = \"127.0.0.1:1062\"\ngonk.browse.root = core=~/git/core\n";
    assert_eq!(ikigai_gonk::secret::section(text).unwrap(), None);
    // An install from before (what ikigai-secret's `found_install` answers for one).
    let key = home.path().join("secret.key");
    let keystore = Keystore::for_host(None, Some(home.path()), Found::Existing, &key).unwrap();
    assert!(!keystore.is_configured());
    // The same configuration as no section at all, which ikigai-secret builds exactly as
    // `default_backend()` does: one store, the platform's, as the default, with no routes.
    let none = SecretConfig::from_section(None, Some(home.path())).unwrap();
    assert_eq!(keystore.routing().config(), &none);
    assert!(keystore.routing().config().routes().is_empty());
    let store = &keystore.routing().config().stores()[0];
    if cfg!(target_os = "macos") {
        assert!(matches!(
            store.kind(),
            ikigai_secret::StoreKind::Keychain { service } if service == ikigai_secret::DEFAULT_SERVICE
        ));
    } else {
        assert!(matches!(
            store.kind(),
            ikigai_secret::StoreKind::File { dir: None }
        ));
    }
    let said = keystore.describe();
    assert!(said.contains("as before"), "{said}");
    assert!(!said.contains("reserved"), "{said}");
    // And ikigai-secret's notice, word for word, as the one extra start-up line.
    assert_eq!(keystore.notice(), none.notice().as_deref());
    assert!(keystore.notice().unwrap().contains("age-file"));
    // It keeps its old store, so it is never told it has no recovery, and no key is made.
    assert_eq!(keystore.no_recovery(), None);
    assert!(!key.exists());
}

#[test]
#[cfg(unix)]
fn a_new_install_gets_the_age_file_store_sealed_to_a_new_key_file() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let key = home.path().join("cfg").join(SECRET_KEY_FILE);
    let keystore = Keystore::for_host(None, Some(home.path()), Found::Nothing, &key).unwrap();
    let config = keystore.routing().config();
    assert_eq!(config.default_store(), "age-file");
    assert!(matches!(
        config.stores()[0].kind(),
        StoreKind::AgeFile { identity, recipients, .. }
            if identity == ikigai_secret::HOST_DEFAULT_IDENTITY && recipients.is_empty()
    ));
    // No notice: that is for an install from before. The no-recovery line instead, ikigai-cli
    // PR 779's sentence: its opening words, the key file, and ledger #4495.
    assert_eq!(keystore.notice(), None);
    let line = keystore.no_recovery().unwrap();
    assert!(
        line.starts_with(
            "the age-file secret store `age-file` has no recovery recipient yet: its secrets are \
             sealed only to the key file "
        ),
        "{line}"
    );
    assert!(line.contains(&key.display().to_string()), "{line}");
    assert!(
        line.contains("losing that file loses those secrets"),
        "{line}"
    );
    assert!(line.contains("ledger #4495"), "{line}");
    assert!(
        !line.contains('\n') && !line.contains('\u{1b}'),
        "one plain line: {line}"
    );
    assert!(keystore.describe().contains("age-file"));
    assert!(!key.exists(), "nothing is made before the first write");

    // The controller key, minted the way `onboard init` mints it: the key file is made 0600,
    // the item is age ciphertext, and it reads back.
    generate_key_in(keystore.space(present()), DEFAULT_KEY).unwrap();
    let mode = std::fs::metadata(&key).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let item = std::fs::read(
        home.path()
            .join(".ikigai")
            .join("secrets")
            .join(DEFAULT_KEY),
    )
    .unwrap();
    assert!(item.starts_with(ikigai_secret::AGE_HEADER));
    let made = std::fs::read(&key).unwrap();
    let again = Keystore::for_host(None, Some(home.path()), Found::AgeFile, &key).unwrap();
    assert!(again.backend().get(DEFAULT_KEY).unwrap().is_some());
    assert_eq!(again.no_recovery(), keystore.no_recovery());
    assert_eq!(std::fs::read(&key).unwrap(), made, "never remade");
}

#[test]
fn an_age_file_store_without_its_key_refuses_and_makes_none() {
    let home = tempfile::tempdir().unwrap();
    let key = home.path().join(SECRET_KEY_FILE);
    let e = Keystore::for_host(None, Some(home.path()), Found::AgeFile, &key)
        .err()
        .expect("no key: refused");
    assert_eq!(
        e,
        format!(
            "the host's secret key {} is not there, so this store can neither read nor write a \
             secret; put the age identity it was made with back in that file",
            key.display()
        )
    );
    assert!(!key.exists());
}

#[test]
#[cfg(unix)]
fn a_key_others_can_read_refuses_without_echoing_it() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let key = home.path().join(SECRET_KEY_FILE);
    let made = Keystore::for_host(None, Some(home.path()), Found::Nothing, &key).unwrap();
    made.backend().set("x", b"y").unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();
    let e = Keystore::for_host(None, Some(home.path()), Found::AgeFile, &key)
        .err()
        .expect("a reachable key: refused");
    assert!(e.contains("mode 644"), "{e}");
    assert!(!e.contains("AGE-SECRET-KEY"), "{e}");
}

#[test]
fn only_a_store_sealed_to_the_key_file_alone_says_it_has_no_recovery() {
    let home = tempfile::tempdir().unwrap();
    let key = home.path().join(SECRET_KEY_FILE);
    // A section's age-file store with `identity = "default"` reads the same key file, which it
    // never makes; with a recovery recipient it is not sealed to the file alone.
    let recovery = {
        use ikigai_encrypt::age::Identity;
        Identity::generate().to_public().to_string()
    };
    let made = Keystore::for_host(None, Some(home.path()), Found::Nothing, &key).unwrap();
    made.backend().set("x", b"y").unwrap();
    let text = |recipients: &str| {
        format!(
            "[secret]\ndefault = \"enc\"\n[secret.store.enc]\nkind = \"age-file\"\n\
             path = \"{}\"\nidentity = \"default\"\nrecipients = [{recipients}]\n",
            home.path().join("enc").display()
        )
    };
    let alone = Keystore::from_config_text(&text(""), Some(home.path()), &key).unwrap();
    let line = alone.no_recovery().expect("said");
    assert!(
        line.starts_with("the age-file secret store `enc` has no recovery recipient yet"),
        "{line}"
    );
    assert!(line.contains(&key.display().to_string()), "{line}");
    let with =
        Keystore::from_config_text(&text(&format!("\"{recovery}\"")), Some(home.path()), &key)
            .unwrap();
    assert_eq!(with.no_recovery(), None);
    // A file store: no line.
    let other = tempfile::tempdir().unwrap();
    let file = Keystore::from_config_text(
        &routed_text(other.path(), other.path()),
        Some(home.path()),
        &key,
    )
    .unwrap();
    assert_eq!(file.no_recovery(), None);
}

#[test]
fn two_stores_sealed_to_the_key_file_alone_are_named_in_one_line() {
    let home = tempfile::tempdir().unwrap();
    let key = home.path().join(SECRET_KEY_FILE);
    let made = Keystore::for_host(None, Some(home.path()), Found::Nothing, &key).unwrap();
    made.backend().set("x", b"y").unwrap();
    let recovery = {
        use ikigai_encrypt::age::Identity;
        Identity::generate().to_public().to_string()
    };
    // Two stores sealed to the key file alone, and a third with a recovery recipient, which is
    // not named.
    let store = |name: &str, recipients: &str| {
        format!(
            "[secret.store.{name}]\nkind = \"age-file\"\npath = \"{}\"\n\
             identity = \"default\"\nrecipients = [{recipients}]\n",
            home.path().join(name).display()
        )
    };
    let text = format!(
        "[secret]\ndefault = \"one\"\n{}{}{}",
        store("one", ""),
        store("two", ""),
        store("kept", &format!("\"{recovery}\""))
    );
    let keystore = Keystore::from_config_text(&text, Some(home.path()), &key).unwrap();
    let line = keystore.no_recovery().expect("said");
    assert_eq!(
        line,
        format!(
            "the age-file secret stores `one`, `two` have no recovery recipient yet: their \
             secrets are sealed only to the key file {}, so losing that file loses those \
             secrets. Keep a copy of it somewhere safe; real identities and a recovery recipient \
             come next (ledger #4495).",
            key.display()
        )
    );
}

#[test]
fn an_identity_gonk_cannot_read_refuses_naming_the_store() {
    let home = tempfile::tempdir().unwrap();
    let text = "[secret]\ndefault = \"enc\"\n[secret.store.enc]\nkind = \"age-file\"\n\
                path = \"~/enc\"\nidentity = \"file:/etc/ikigai/age\"\n";
    let e = Keystore::from_config_text(text, Some(home.path()), &home.path().join("k"))
        .err()
        .expect("refused");
    assert!(
        e.starts_with(
            "The [secret] section was refused and nothing in it was applied (1 problem):\n- \
             `identity = \"file:/etc/ikigai/age\"` in [secret.store.enc]"
        ),
        "{e}"
    );
}

#[test]
fn the_key_file_is_in_the_credentials_directory_when_systemd_passes_it() {
    let config = tempfile::tempdir().unwrap();
    let credentials = tempfile::tempdir().unwrap();
    let in_config = config.path().join(SECRET_KEY_FILE);
    assert_eq!(key_place_in(None, config.path()), in_config);
    // A credentials directory without the file: the config home's.
    let dir = Some(credentials.path().as_os_str().to_owned());
    assert_eq!(key_place_in(dir.clone(), config.path()), in_config);
    std::fs::write(credentials.path().join(SECRET_KEY_FILE), "x").unwrap();
    assert_eq!(
        key_place_in(dir, config.path()),
        credentials.path().join(SECRET_KEY_FILE)
    );
}

#[test]
fn no_absolute_home_keeps_todays_store() {
    for found in [Found::Nothing, Found::AgeFile] {
        assert_eq!(chosen(false, None, found), Found::Existing);
        assert_eq!(
            chosen(false, Some(Path::new("rel")), found),
            Found::Existing
        );
        assert_eq!(chosen(false, Some(Path::new("/home/x")), found), found);
    }
    assert_eq!(chosen(true, None, Found::Existing), Found::Existing);
}

#[test]
fn a_route_for_gonk_keeps_its_key_and_codes_in_the_second_store() {
    let gonk = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let keystore = Keystore::from_config_text(
        &routed_text(gonk.path(), other.path()),
        Some(home.path()),
        &home.path().join(SECRET_KEY_FILE),
    )
    .unwrap();
    assert!(keystore.is_configured());

    // The controller key, minted the way `onboard init` mints it.
    let public = generate_key_in(keystore.space(present()), DEFAULT_KEY).unwrap();
    assert!(public.contains("PUBLIC KEY"), "{public}");
    // An invite's code, kept the way `Onboard::invite` keeps it.
    let code = format!("{INVITE_SECRET_PREFIX}abc");
    keystore.backend().set(&code, b"123456").unwrap();

    let there = FileBackend::new(gonk.path());
    let elsewhere = FileBackend::new(other.path());
    assert!(there.get(DEFAULT_KEY).unwrap().is_some());
    assert_eq!(there.get(&code).unwrap().as_deref(), Some(&b"123456"[..]));
    assert_eq!(elsewhere.get(DEFAULT_KEY).unwrap(), None);
    assert_eq!(elsewhere.get(&code).unwrap(), None);
    // And read back from there through gonk's keystore.
    assert_eq!(
        keystore.backend().get(DEFAULT_KEY).unwrap(),
        there.get(DEFAULT_KEY).unwrap()
    );
    // A name no route matches goes to the default store.
    keystore.backend().set("someone.else", b"x").unwrap();
    assert!(elsewhere.get("someone.else").unwrap().is_some());
    assert_eq!(there.get("someone.else").unwrap(), None);

    let said = keystore.describe();
    assert!(said.contains("controller key is kept in `gonk`"), "{said}");
    assert!(said.contains("invite codes in `gonk`"), "{said}");
    assert!(
        said.contains("urn:secret:store and urn:secret:route"),
        "{said}"
    );
}

#[test]
fn a_malformed_section_refuses_to_start_with_ikigai_secrets_sentence() {
    let root = tempfile::tempdir().unwrap();
    let config_home = root.path().join("cfg");
    let data_home = root.path().join("data");
    std::fs::create_dir_all(&config_home).unwrap();
    std::fs::create_dir_all(&data_home).unwrap();
    std::fs::write(
        config_home.join("config.toml"),
        "gonk.bind = \"127.0.0.1:0\"\n\n[secret]\ndefault = \"nowhere\"\n\n\
         [[secret.route]]\nmatch = \"ikigai-gonk.*\"\nstore = \"missing\"\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ikigai-gonk"))
        .args(["serve", "--port", "0", "--no-backup"])
        .arg("--config-home")
        .arg(&config_home)
        .arg("--data-home")
        .arg(&data_home)
        .env("HOME", root.path().join("home"))
        .output()
        .expect("run ikigai-gonk");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    // ikigai-secret's own sentence, every problem listed.
    let section = ikigai_gonk::secret::section(
        &std::fs::read_to_string(config_home.join("config.toml")).unwrap(),
    )
    .unwrap();
    let refusal = SecretConfig::from_section(section.as_ref(), Some(root.path()))
        .unwrap_err()
        .to_string();
    assert!(
        refusal.starts_with("The [secret] section was refused and nothing in it was applied"),
        "{refusal}"
    );
    assert!(stderr.contains(&refusal), "{stderr}\n---\n{refusal}");
    assert!(stderr.contains("nowhere"), "{stderr}");
    assert!(stderr.contains("missing"), "{stderr}");
    assert!(
        std::fs::read_dir(&data_home).unwrap().next().is_none(),
        "refused before anything is opened: nothing is written under the data home"
    );
}

#[test]
fn an_unknown_key_refuses_to_start_naming_its_line() {
    let root = tempfile::tempdir().unwrap();
    let config_home = root.path().join("cfg");
    let data_home = root.path().join("data");
    std::fs::create_dir_all(&config_home).unwrap();
    std::fs::create_dir_all(&data_home).unwrap();
    std::fs::write(
        config_home.join("config.toml"),
        "gonk.bind = \"127.0.0.1:0\"\n[secret]\ndefault = \"a\"\nfallback = \"b\"\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ikigai-gonk"))
        .args(["serve", "--port", "0", "--no-backup"])
        .arg("--config-home")
        .arg(&config_home)
        .arg("--data-home")
        .arg(&data_home)
        .env("HOME", root.path().join("home"))
        .output()
        .expect("run ikigai-gonk");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("The [secret] section was refused and nothing in it was applied"),
        "{stderr}"
    );
    assert!(stderr.contains("line 4"), "{stderr}");
    assert!(stderr.contains("fallback"), "{stderr}");
}

#[test]
fn a_malformed_section_refuses_onboard_init_with_ikigai_secrets_sentence() {
    let root = tempfile::tempdir().unwrap();
    let config_home = root.path().join("cfg");
    let data_home = root.path().join("data");
    let home = root.path().join("home");
    for dir in [&config_home, &data_home, &home] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let text = "gonk.bind = \"127.0.0.1:0\"\n\n[secret]\ndefault = \"nowhere\"\n";
    std::fs::write(config_home.join("config.toml"), text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ikigai-gonk"))
        .args(["onboard", "init"])
        .arg("--config-home")
        .arg(&config_home)
        .arg("--data-home")
        .arg(&data_home)
        .env("HOME", &home)
        .env_remove("IKIGAI_SECRETS")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("run ikigai-gonk");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stderr}");
    let section = ikigai_gonk::secret::section(text).unwrap();
    let refusal = SecretConfig::from_section(section.as_ref(), Some(&home))
        .unwrap_err()
        .to_string();
    assert!(stderr.contains(&refusal), "{stderr}\n---\n{refusal}");
    // Nothing minted anywhere.
    assert!(std::fs::read_dir(&home).unwrap().next().is_none());
    assert!(std::fs::read_dir(&data_home).unwrap().next().is_none());
}
