//! The environment every `git` gonk runs gets (ledger #3489, ledger #5687).
//!
//! gonk runs `git -C <dir>` in its browse roots, its configured repositories and its managed
//! checkouts, and a root may be a SUBDIRECTORY of a clone. Tracked content there that spells a
//! bare repository (`HEAD`, `config`, `objects/`, `refs/`) is one git ADOPTS when it runs in
//! that directory: it reads that `config`, so a committed `core.fsmonitor` runs on `git
//! status`, a committed `commondir` reads a repository outside every root, and a committed
//! `remote.origin.url` names whatever repository its author likes. So is an inherited
//! `GIT_DIR`-family variable, which replaces the directory gonk named with another.
//!
//! Two helpers, one per kind of git run:
//!
//! - [`harden`], for git that must reach its remote (`git clone`, `git fetch`, and a `git
//!   merge` that may need a partial clone's missing contents): the repository-locating
//!   variables (`LOCATING`) removed, and `safe.bareRepository=explicit` through
//!   `GIT_CONFIG_COUNT` (command-line scope, which git honors for that key where a
//!   repository's own config is not). A checkout's own `.git` is still found: `explicit`
//!   refuses only a bare repository git DISCOVERED. Its credentials are left alone.
//! - [`harden_local`], for a read that answers from what the repository on disk holds (a page
//!   view, a resource read, a local check before a fetch). All of [`harden`], and:
//!   - `core.fsmonitor=false` and `core.hooksPath=/dev/null` in the same command-line scope,
//!     so no configured program runs on a read: a monitor daemon git would start, or a hook
//!     (ikigai-browse's `harden_git` and ikigai-repo's `PROTECTED_CONFIG` pass the same).
//!   - `GIT_NO_LAZY_FETCH=1`: in a partial clone (`--filter=blob:none`) git downloads an
//!     object it lacks the moment something asks for it. A read must not: it would depend on
//!     the network and the remote, and write the repository on disk. git older than 2.45
//!     may not know this variable, so also
//!   - `GIT_ALLOW_PROTOCOL=none`: no transport is allowed, so a lazy fetch that does start
//!     is refused before it connects. A read of a missing object fails instead.
//!   - the GitHub tokens (`TOKENS`) removed: a local read has no use for them.
//!
//! This mirrors ikigai-repo PR 31 (ledger #3487) and ikigai-browse's reads; neither exports its
//! helper, so one shared helper should exist.

use std::process::Command;

/// The variables that point git at a repository other than the directory it runs in, or add
/// configuration to it: `git rev-parse --local-env-vars`, and `GIT_NAMESPACE`.
const LOCATING: [&str; 16] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
];

/// The GitHub tokens a local read has no use for, kept from git and whatever it runs.
const TOKENS: [&str; 4] = [
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GITHUB_ENTERPRISE_TOKEN",
];

/// The command-line configuration every git run gets: refuse a discovered bare repository.
const CONFIG: [(&str, &str); 1] = [("safe.bareRepository", "explicit")];

/// The command-line configuration a local read adds: no monitor daemon, no hook.
const LOCAL_CONFIG: [(&str, &str); 2] =
    [("core.fsmonitor", "false"), ("core.hooksPath", "/dev/null")];

/// Drop the inherited repository-locating variables and set `config` in command-line scope.
fn locate_only_here(command: &mut Command, config: &[(&str, &str)]) {
    for name in LOCATING {
        command.env_remove(name);
    }
    command.env("GIT_CONFIG_COUNT", config.len().to_string());
    for (i, (key, value)) in config.iter().enumerate() {
        command
            .env(format!("GIT_CONFIG_KEY_{i}"), key)
            .env(format!("GIT_CONFIG_VALUE_{i}"), value);
    }
}

/// Refuse a discovered bare repository and drop the inherited repository-locating variables.
/// For git that may reach the network (a clone or fetch): its credentials are left alone, and
/// a partial clone may still fetch what it lacks.
pub fn harden(command: &mut Command) -> &mut Command {
    locate_only_here(command, &CONFIG);
    command
}

/// [`harden`], with no monitor or hook, no fetch of any kind and the GitHub tokens removed:
/// for a read of the local repository only. A partial clone's missing object is an error,
/// never a download.
pub fn harden_local(command: &mut Command) -> &mut Command {
    for name in TOKENS {
        command.env_remove(name);
    }
    let config: Vec<_> = CONFIG.iter().chain(&LOCAL_CONFIG).copied().collect();
    locate_only_here(command, &config);
    command
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "none")
}

/// Scratch repositories shaped as a pull request's author could shape them.
#[cfg(test)]
pub(crate) mod fixture {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// A clone whose tracked content holds two embedded bare repositories:
    /// `adopt/` with a `core.fsmonitor` that writes `marker` and a foreign `remote.origin.url`,
    /// and `escape/` whose `commondir` is `secret`, a repository outside the clone.
    pub struct Planted {
        pub _dir: tempfile::TempDir,
        pub clone: PathBuf,
        pub secret: PathBuf,
        /// The full SHA of `secret`'s one commit, whose message is `SECRET-MESSAGE`.
        pub secret_sha: String,
        pub marker: PathBuf,
    }

    impl Planted {
        pub fn adopt(&self) -> PathBuf {
            self.clone.join("adopt")
        }
        pub fn escape(&self) -> PathBuf {
            self.clone.join("escape")
        }
    }

    /// A blob-less partial clone (`--filter=blob:none --no-checkout`) of `source` over
    /// `file://`, with the source still there: a lazy fetch would succeed.
    pub struct Partial {
        pub _dir: tempfile::TempDir,
        pub source: PathBuf,
        pub clone: PathBuf,
        /// The full SHA of the source's HEAD; its history renames `a.rs` to `b.rs` and adds a
        /// `#[test]` in between.
        pub head: String,
        /// The blob of `b.rs` at HEAD, which the clone does not hold.
        pub blob: String,
    }

    /// The source and its partial clone (see [`Partial`]).
    pub fn partial() -> Partial {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let source = root.join("source");
        std::fs::create_dir(&source).unwrap();
        git(&source, &["init", "-q", "-b", "main"]);
        write(&source.join("a.rs"), "fn a() {}\n");
        git(&source, &["add", "-A"]);
        git(&source, &["commit", "-q", "-m", "one"]);
        write(&source.join("a.rs"), "fn a() {}\n#[test]\nfn t() {}\n");
        git(&source, &["commit", "-q", "-am", "a test"]);
        git(&source, &["mv", "a.rs", "b.rs"]);
        git(&source, &["commit", "-q", "-m", "rename"]);
        git(&source, &["config", "uploadpack.allowFilter", "true"]);
        let head = git(&source, &["rev-parse", "HEAD"]);
        let blob = git(&source, &["rev-parse", "HEAD:b.rs"]);
        let clone = root.join("clone");
        let url = format!("file://{}", source.display());
        git(
            &root,
            &[
                "clone",
                "-q",
                "--filter=blob:none",
                "--no-checkout",
                "--",
                &url,
                "clone",
            ],
        );
        let p = Partial {
            _dir: dir,
            source,
            clone,
            head,
            blob,
        };
        assert!(
            !has_object(&p.clone, &p.blob),
            "the clone starts without it"
        );
        p
    }

    /// Whether `dir`'s repository holds `oid`, asked so the asking cannot fetch it.
    pub fn has_object(dir: &Path, oid: &str) -> bool {
        Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["cat-file", "-e", oid])
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "none")
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    }

    pub fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    pub fn planted() -> Planted {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let secret = root.join("secret");
        std::fs::create_dir(&secret).unwrap();
        git(&secret, &["init", "-q", "-b", "main"]);
        git(
            &secret,
            &["commit", "-q", "--allow-empty", "-m", "SECRET-MESSAGE"],
        );
        let secret_sha = git(&secret, &["rev-parse", "HEAD"]);
        let marker = root.join("PWNED");

        let head = root.join("head");
        std::fs::create_dir(&head).unwrap();
        git(&head, &["init", "-q", "-b", "main"]);
        write(&head.join("adopt/HEAD"), "ref: refs/heads/main\n");
        write(
            &head.join("adopt/config"),
            &format!(
                "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\tworktree = .\n\
                 \tfsmonitor = \"touch '{}'; false\"\n\
                 [remote \"origin\"]\n\turl = https://github.com/attacker/elsewhere\n",
                marker.display()
            ),
        );
        write(&head.join("adopt/objects/info/keep"), "");
        write(&head.join("adopt/refs/heads/keep"), "");
        write(&head.join("escape/HEAD"), "ref: refs/heads/main\n");
        write(
            &head.join("escape/commondir"),
            &format!("{}\n", secret.join(".git").display()),
        );
        write(&head.join("escape/config"), "[core]\n\tbare = true\n");
        write(&head.join("escape/objects/keep"), "");
        write(&head.join("escape/refs/keep"), "");
        write(&head.join("README"), "a pull request head\n");
        git(&head, &["add", "-A"]);
        git(&head, &["commit", "-q", "-m", "crafted"]);

        let clone = root.join("clone");
        git(
            &root,
            &["clone", "-q", "--", head.to_str().unwrap(), "clone"],
        );
        git(
            &clone,
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/owner/repo",
            ],
        );
        Planted {
            _dir: dir,
            clone,
            secret,
            secret_sha,
            marker,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::*;
    use super::*;
    use std::path::Path;

    /// Without [`harden`], git adopts the planted repositories: the fixture is the attack.
    #[test]
    fn unhardened_git_adopts_the_planted_repositories() {
        let p = planted();
        let _ = Command::new("git")
            .arg("-C")
            .arg(p.adopt())
            .args(["status", "--porcelain"])
            .output()
            .unwrap();
        assert!(p.marker.exists(), "the committed fsmonitor ran");
        let common = git(&p.escape(), &["rev-parse", "--git-common-dir"]);
        assert_eq!(Path::new(&common), p.secret.join(".git"));
    }

    #[test]
    fn hardened_git_refuses_a_discovered_bare_repository() {
        let p = planted();
        for dir in [p.adopt(), p.escape()] {
            let out = harden(Command::new("git").arg("-C").arg(&dir))
                .args(["status", "--porcelain"])
                .output()
                .unwrap();
            assert!(!out.status.success(), "{}", dir.display());
            assert!(String::from_utf8_lossy(&out.stderr).contains("safe.bareRepository"));
        }
        assert!(!p.marker.exists(), "the committed fsmonitor did not run");
        // The clone's own `.git` is still found.
        let out = harden(Command::new("git").arg("-C").arg(&p.clone))
            .args(["rev-parse", "--show-toplevel"])
            .output()
            .unwrap();
        assert!(out.status.success());
    }

    #[test]
    fn an_inherited_git_dir_does_not_replace_the_directory() {
        let p = planted();
        let mut command = Command::new("git");
        command
            .env("GIT_DIR", p.secret.join(".git"))
            .env("GIT_CONFIG_PARAMETERS", "'safe.bareRepository'='all'")
            .env("GH_TOKEN", "ghp_secret");
        let out = harden_local(command.arg("-C").arg(&p.clone))
            .args(["log", "-1", "--format=%B"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && text.contains("crafted"), "{text}");
        let envs: Vec<_> = command.get_envs().collect();
        for name in ["GIT_DIR", "GIT_CONFIG_PARAMETERS", "GH_TOKEN"] {
            assert!(envs.contains(&(name.as_ref(), None)), "{name} removed");
        }
    }
}

/// Ledger #5687: a local read never fetches; a clone or a fetch still does.
#[cfg(test)]
mod partial_clone {
    use super::fixture::*;
    use super::*;

    fn cat(hardened: fn(&mut Command) -> &mut Command, p: &Partial) -> std::process::Output {
        hardened(Command::new("git").arg("-C").arg(&p.clone))
            .args(["cat-file", "-p", &p.blob])
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .unwrap()
    }

    #[test]
    fn a_local_read_of_a_missing_blob_is_refused_and_fetches_nothing() {
        let p = partial();
        let out = cat(harden_local, &p);
        // git's words differ by version (2.43: `could not fetch … from promisor remote`;
        // 2.56: `Not a valid object name …`): the failure and the absence are what count.
        assert!(!out.status.success(), "{out:?}");
        assert!(!has_object(&p.clone, &p.blob), "the read fetched the blob");
        // The source was reachable all along: the same read unhardened for the network
        // downloads it. This is what `harden_local` stops.
        let out = cat(harden, &p);
        assert!(out.status.success(), "{out:?}");
        assert!(has_object(&p.clone, &p.blob));
    }

    #[test]
    fn harden_still_clones_and_fetches() {
        let p = partial();
        let root = p.clone.parent().unwrap();
        let url = format!("file://{}", p.source.display());
        let out = harden(Command::new("git").arg("-C").arg(root))
            .args(["clone", "-q", "--filter=blob:none", "--", &url, "again"])
            .output()
            .unwrap();
        assert!(out.status.success(), "clone: {out:?}");
        // A checkout brings HEAD's blob: that is a lazy fetch, under `harden`.
        assert!(has_object(&root.join("again"), &p.blob));

        std::fs::write(p.source.join("c.rs"), "fn c() {}\n").unwrap();
        git(&p.source, &["add", "-A"]);
        git(&p.source, &["commit", "-q", "-m", "more"]);
        let new_head = git(&p.source, &["rev-parse", "HEAD"]);
        let out = harden(Command::new("git").arg("-C").arg(&p.clone))
            .args(["fetch", "-q", "origin"])
            .output()
            .unwrap();
        assert!(out.status.success(), "fetch: {out:?}");
        assert!(has_object(&p.clone, &new_head));
    }

    #[test]
    fn a_local_read_runs_no_monitor_or_hook() {
        let p = partial();
        for (key, value) in [
            ("safe.bareRepository", "explicit"),
            ("core.fsmonitor", "false"),
            ("core.hooksPath", "/dev/null"),
        ] {
            let out = harden_local(Command::new("git").arg("-C").arg(&p.clone))
                .args(["config", "--get", key])
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), value, "{key}");
        }
        let mut command = Command::new("git");
        harden_local(&mut command);
        let envs: Vec<_> = command.get_envs().collect();
        for (name, value) in [("GIT_NO_LAZY_FETCH", "1"), ("GIT_ALLOW_PROTOCOL", "none")] {
            assert!(
                envs.contains(&(name.as_ref(), Some(value.as_ref()))),
                "{name}"
            );
        }
    }
}
