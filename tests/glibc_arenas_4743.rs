#![cfg(all(target_os = "linux", target_env = "gnu"))]

use std::process::Command;

#[test]
fn server_applies_default_or_defers_to_the_environment() {
    let home = tempfile::tempdir().unwrap();
    let missing = home.path().join("absent.toml");
    for (key, value, expected) in [
        (None, "", "set the glibc malloc arena limit to 2"),
        (
            Some("MALLOC_ARENA_MAX"),
            "0",
            "leaving the glibc malloc arena limit to MALLOC_ARENA_MAX",
        ),
        (
            Some("GLIBC_TUNABLES"),
            "glibc.malloc.arena_max=4",
            "leaving the glibc malloc arena limit to GLIBC_TUNABLES",
        ),
        (
            Some("GLIBC_TUNABLES"),
            "glibc.malloc.arena_test=4",
            "set the glibc malloc arena limit to 2",
        ),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ikigai-gonk"));
        command
            .args(["serve", "--config-home"])
            .arg(home.path())
            .arg("--data-home")
            .arg(home.path())
            .arg("--config")
            .arg(&missing)
            .env_remove("MALLOC_ARENA_MAX")
            .env_remove("GLIBC_TUNABLES");
        if let Some(key) = key {
            command.env(key, value);
        }
        let output = command.output().unwrap();
        assert!(!output.status.success(), "the config file does not exist");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut lines = stderr.lines().filter(|line| line.contains("malloc arena"));
        let expected = format!("gonk: {expected}");
        assert_eq!(lines.next(), Some(expected.as_str()), "{stderr}");
        assert_eq!(lines.next(), None, "{stderr}");
    }
}
