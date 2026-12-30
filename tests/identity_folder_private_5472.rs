//! Ledger [#5472](http://localhost:1062/l/default/item/5472): gonk's identity folder (`gonk/`
//! in the config home, beside `clients.json`) is private to its owner, 0700, whichever command
//! makes it. `client add --cert` as the first command in an empty config home used to make it
//! with the umask's mode (0755 under umask 022): its files stayed 0600, but anyone with an
//! account on the machine could list them.
//!
//! Each command runs under `umask 022`, set in a shell that then `exec`s the binary, so the
//! test does not depend on the umask of whoever runs it.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Home {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

impl Home {
    fn new() -> Home {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for dir in ["home", "cfg", "data"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        Home { _tmp: tmp, root }
    }

    fn gonk(&self) -> PathBuf {
        self.root.join("cfg/gonk")
    }

    /// Run `ikigai-gonk {args}` under `umask 022`; panic unless it succeeds.
    fn run(&self, args: &[&str]) {
        let out = Command::new("/bin/sh")
            .arg("-c")
            .arg("umask 022 && exec \"$0\" \"$@\"")
            .arg(env!("CARGO_BIN_EXE_ikigai-gonk"))
            .args(args)
            .arg("--config-home")
            .arg(self.root.join("cfg"))
            .arg("--data-home")
            .arg(self.root.join("data"))
            .env("HOME", self.root.join("home"))
            .output()
            .expect("run ikigai-gonk");
        assert!(
            out.status.success(),
            "ikigai-gonk {args:?} failed:\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The test fixture's client certificate, copied into the home.
    fn fixture(&self) -> String {
        let to = self.root.join("home/test-fixture-client.crt");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/identity_snapshots/test-fixture-client.crt"),
            &to,
        )
        .unwrap();
        to.display().to_string()
    }
}

/// The permission bits of `path`, in octal: `755`, `700`.
fn mode(path: &Path) -> String {
    format!(
        "{:o}",
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    )
}

#[test]
fn client_add_cert_first_in_an_empty_config_home_makes_the_folder_0700() {
    let home = Home::new();
    let cert = home.fixture();
    assert!(!home.gonk().exists());
    home.run(&[
        "client",
        "add",
        "imported",
        "--cert",
        &cert,
        "--ledger",
        "default=read",
    ]);
    assert_eq!(
        mode(&home.gonk()),
        "700",
        "{} after `client add --cert` under umask 022",
        home.gonk().display()
    );
    // Every folder under it is private as well.
    for sub in ["quic", "quic/clients", "quic/clients/imported"] {
        assert_eq!(mode(&home.gonk().join(sub)), "700", "gonk/{sub}");
    }
}

#[test]
fn an_existing_wider_folder_is_narrowed_at_the_next_write() {
    let home = Home::new();
    let cert = home.fixture();
    home.run(&[
        "client",
        "add",
        "imported",
        "--cert",
        &cert,
        "--ledger",
        "default=read",
    ]);
    // A folder some older gonk, or a person, left wider.
    std::fs::set_permissions(home.gonk(), std::fs::Permissions::from_mode(0o755)).unwrap();
    home.run(&[
        "client",
        "add",
        "imported",
        "--ledger",
        "default=write",
        "--force",
    ]);
    assert_eq!(mode(&home.gonk()), "700", "after an enrollment's write");

    std::fs::set_permissions(home.gonk(), std::fs::Permissions::from_mode(0o755)).unwrap();
    home.run(&[
        "client",
        "remove",
        "--fingerprint",
        "f66248e7c68c10c7fc9b925fbc8d0aaa5f47fe5eda6cbc17b03072c7f89f9c24",
    ]);
    assert_eq!(mode(&home.gonk()), "700", "after `client remove`'s write");
}

/// A gonk started before it has any client opens its log in `gonk/log`, which used to make
/// `gonk/` with the umask's mode. A folder left wider is narrowed at the next start.
#[test]
fn starting_gonk_makes_and_keeps_the_folder_0700() {
    let home = Home::new();
    for start in ["first", "after the folder was left wider"] {
        let log = home.root.join("home/stderr");
        let stderr = std::fs::File::create(&log).unwrap();
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg("umask 022 && exec \"$0\" \"$@\"")
            .arg(env!("CARGO_BIN_EXE_ikigai-gonk"))
            .args(["serve", "--no-quic", "--no-backup", "--port", "0"])
            .arg("--config-home")
            .arg(home.root.join("cfg"))
            .arg("--data-home")
            .arg(home.root.join("data"))
            .env("HOME", home.root.join("home"))
            .stderr(stderr)
            .spawn()
            .expect("start ikigai-gonk");
        // The log opens before the store, so its folder is enough: no port or socket is needed.
        for _ in 0..600 {
            if home.gonk().join("log").exists() && mode(&home.gonk()) == "700" {
                break;
            }
            if child.try_wait().unwrap().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = child.kill();
        child.wait().unwrap();
        assert!(
            home.gonk().join("log").exists(),
            "{start}: {}",
            std::fs::read_to_string(&log).unwrap()
        );
        assert_eq!(mode(&home.gonk()), "700", "{start}");
        std::fs::set_permissions(home.gonk(), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}
