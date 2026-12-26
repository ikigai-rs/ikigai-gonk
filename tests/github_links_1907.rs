//! "On GitHub" from the browse pages (ledger #1907): where the repository comes from, which ref
//! a link names and when, the link on a directory and on a file, the page that draws it, and
//! the escaping of a path a URL cannot carry raw.
//!
//! Every repository here is a HERMETIC scratch repository built in the test. "Origin has the
//! commit" is simulated the way a fetch leaves it: a `refs/remotes/origin/…` ref, written with
//! `update-ref`, because no test reaches GitHub.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Error, Iri, Kernel, Request, Verb};
use ikigai_gonk::github::{self, repository};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::watch::RootWatch;
use ikigai_gonk::{browse, compose_with, doors, quic, web};
use ikigai_store::DurableStore;
use tempfile::TempDir;

// ---------------------------------------------------------------- the scratch repository

const WHEN: &str = "2026-10-18T12:00:00Z";
const ORIGIN: &str = "git@github.com:ikigai-rs/demo.git";
const REPO: &str = "https://github.com/ikigai-rs/demo";

/// `git -C dir args…` with a fixed identity and nothing from the machine's own config.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Scratch",
            "-c",
            "user.email=scratch@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_DATE", WHEN)
        .env("GIT_COMMITTER_DATE", WHEN)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("the directory");
    std::fs::write(path, text).expect("the file");
}

fn commit(dir: &Path, message: &str) -> String {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
    git(dir, &["rev-parse", "HEAD"])
}

/// A file name no URL carries raw: a space, `#`, `%`, `+`, `&`, `=` and a non-ASCII letter.
const ODD: &str = "sp ace/a b#c%d+e&f=g é.rs";
/// The same name as `ikigai-browse` spells it in a `urn:repo:` IRI (it keeps `+&=` literal).
const ODD_IN_BROWSE: &str = "sp%20ace/a%20b%23c%25d+e&f=g%20%C3%A9.rs";
/// …and as a GitHub path, every segment through `url_segment`.
const ODD_ON_GITHUB: &str = "sp%20ace/a%20b%23c%25d%2Be%26f%3Dg%20%C3%A9.rs";

/// A repository with `src/lib.rs` and [`ODD`], one commit, and `origin` set to `origin` (none
/// for `None`). Answers the scratch dir and the HEAD.
fn scratch(origin: Option<&str>) -> (TempDir, String) {
    let tmp = tempfile::tempdir().expect("a scratch dir");
    let dir = tmp.path();
    git(dir, &["init", "-q"]);
    write(dir, "src/lib.rs", "pub fn one() {}\n");
    write(dir, ODD, "// odd\n");
    let head = commit(dir, "the first commit");
    if let Some(origin) = origin {
        git(dir, &["remote", "add", "origin", origin]);
    }
    (tmp, head)
}

/// What a fetch leaves behind: origin's `main` at the HEAD, and `origin/HEAD` naming it.
fn origin_has_head(dir: &Path) {
    git(dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(
        dir,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
}

// ---------------------------------------------------------------- the composition

/// The composition `main` builds for one root named `demo` over `dir`, watched, with the
/// given `gonk.browse.github` overrides.
fn served(dir: &Path, overrides: &[(String, String)]) -> (Arc<Kernel>, RootWatch) {
    served_with_object_repositories(dir, overrides, &[])
}

fn served_with_object_repositories(
    dir: &Path,
    overrides: &[(String, String)],
    repositories: &[ikigai_gonk::git_object::Repository],
) -> (Arc<Kernel>, RootWatch) {
    let roots = vec![("demo".to_string(), dir.to_path_buf())];
    let graph = browse::Graph::chosen();
    let (store, _handle) = DurableStore::in_memory_shared_declaring(graph.sharer_writes())
        .expect("a shared in-memory store");
    let (watch, refused) = RootWatch::start(&roots);
    assert!(refused.is_empty(), "{refused:?}");
    let wired = browse::wire_with_github(
        roots.clone(),
        store.shared_writer().expect("the store's writer"),
        Some(&watch),
        None,
        &graph,
        None,
        overrides,
    );
    let space = wired.space;
    let hub = Arc::new(compose_with(
        store,
        Some(Arc::new(space)),
        Vec::new(),
        vec![Arc::new(ikigai_gonk::git_object::space(
            "configured",
            repositories,
        ))],
        None,
        None,
        None,
    ));
    (hub, watch)
}

fn request(iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(Verb::Source, Iri::parse(iri).expect("a test IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

fn read(
    kernel: &Kernel,
    iri: &str,
    args: &[(&str, &str)],
    cap: &Capability,
) -> Result<String, Error> {
    block_on(Kernel::issue(kernel, request(iri, args), cap))
        .map(|r| String::from_utf8_lossy(&r.bytes).into_owned())
}

fn text(kernel: &Kernel, iri: &str, args: &[(&str, &str)]) -> String {
    read(kernel, iri, args, &Capability::root()).unwrap_or_else(|e| panic!("{iri} {args:?}: {e}"))
}

/// The `href` a link's text face names, or `None` when it answers `none …`.
fn href(kernel: &Kernel, iri: &str) -> Option<String> {
    github::fields(&text(kernel, iri, &[])).and_then(|f| f.get("href").cloned())
}

/// The browse page `/browse/{start}` as the HTTP door renders it, under `cap`.
fn shell(hub: &Arc<Kernel>, start: &str, cap: &Capability) -> String {
    page(hub, &format!("urn:iki:gonk:page:browse:{start}"), cap)
}

fn page(hub: &Arc<Kernel>, iri: &str, cap: &Capability) -> String {
    let config = tempfile::tempdir().expect("a config home");
    let layout = quic::Layout::in_config_home(config.path());
    let face = Arc::new(web::Web {
        hub: Arc::clone(hub),
        ledgers: vec!["default".to_string()],
        browse_roots: vec!["demo".to_string()].into(),
        passkeys: Arc::new(Passkeys::new(layout, 1062)),
        rules: ikigai_gonk::rules::DEFAULT_RULES.into(),
        queue: ikigai_gonk::config::QueuePolicy::default(),
        epochs: None,
        holder_aliases: Default::default(),
        display: Default::default(),
        page_assets: Default::default(),
        projects: Default::default(),
        toolbox: false,
        faces: Vec::new(),
        inquiry: None,
        workspaces: None,
        revs: Default::default(),
        decision: Default::default(),
    });
    let http = doors::http_kernel(Arc::clone(hub), web::space(face));
    read(&http, iri, &[("as", "text/html")], cap).unwrap_or_else(|e| panic!("the page {iri}: {e}"))
}

// ---------------------------------------------------------------- the tests

/// ★ Every origin form GitHub hands out normalizes to the one https form, userinfo is never
/// carried, and anything that is not a repository on GitHub gives no link.
#[test]
fn every_github_origin_normalizes_and_nothing_else_does() {
    let want = Some(REPO.to_string());
    for origin in [
        "git@github.com:ikigai-rs/demo.git",
        "git@github.com:ikigai-rs/demo",
        "ssh://git@github.com/ikigai-rs/demo",
        "ssh://git@github.com/ikigai-rs/demo.git",
        "ssh://git@github.com:22/ikigai-rs/demo.git",
        "https://github.com/ikigai-rs/demo",
        "https://github.com/ikigai-rs/demo.git",
        "https://github.com/ikigai-rs/demo/",
        "https://user@github.com/ikigai-rs/demo",
        "https://user:ghp_s3cret@github.com/ikigai-rs/demo.git",
        "HTTPS://GitHub.com/ikigai-rs/demo",
        "  https://github.com/ikigai-rs/demo.git\n",
    ] {
        assert_eq!(repository(origin), want, "{origin:?}");
        assert!(
            !repository(origin).unwrap_or_default().contains('@'),
            "no userinfo in an href: {origin:?}"
        );
    }
    for origin in [
        "https://gitlab.com/ikigai-rs/demo.git",
        "git@gitlab.com:ikigai-rs/demo.git",
        "https://github.com.evil.example/ikigai-rs/demo",
        "https://evil.example/github.com/ikigai-rs/demo",
        "http://github.com/ikigai-rs/demo",
        "git://github.com/ikigai-rs/demo.git",
        "file:///srv/git/demo.git",
        "/srv/git/demo.git",
        "../demo.git",
        "https://github.com/ikigai-rs",
        "https://github.com/ikigai-rs/demo/tree/main",
        "https://github.com/ikigai-rs/..",
        "https://github.com/ikigai-rs/demo?tab=readme",
        "https://github.com/ikigai-rs/demo#readme",
        "git@github.com:ikigai-rs/de mo.git",
        "",
    ] {
        assert_eq!(repository(origin), None, "{origin:?}");
    }
}

/// ★ The directory link and the file link, at a permalink: `tree/{sha}/…` for a directory,
/// `blob/{sha}/…` for a file, and the file link marked as one a selected line carries onto.
#[test]
fn a_directory_and_a_file_link_to_the_same_path_at_the_head_commit() {
    let (tmp, head) = scratch(Some(ORIGIN));
    origin_has_head(tmp.path());
    let (hub, _watch) = served(tmp.path(), &[]);

    let root = github::fields(&text(&hub, &github::root_iri("demo"), &[])).expect("a repo");
    assert_eq!(root["repository"], REPO);
    assert_eq!(root["ref"], head);
    assert_eq!(root["permalink"], "true");
    // Cached under the `state` it read, so the `git` runs are paid once per change.
    let cache = text(&hub, "urn:kernel:cache", &[]);
    assert!(
        cache.contains(&github::root_iri("demo")),
        "the root's answer is cached: {cache}"
    );

    assert_eq!(
        href(&hub, "urn:iki:gonk:github:demo:tree").as_deref(),
        Some(format!("{REPO}/tree/{head}").as_str()),
        "the root's own tree"
    );
    assert_eq!(
        href(&hub, "urn:iki:gonk:github:demo:tree:src").as_deref(),
        Some(format!("{REPO}/tree/{head}/src").as_str())
    );
    assert_eq!(
        href(&hub, "urn:iki:gonk:github:demo:file:src/lib.rs").as_deref(),
        Some(format!("{REPO}/blob/{head}/src/lib.rs").as_str())
    );

    // The html face (the renderer writes single-quoted attributes): the link, and on a file
    // only, the mark `web/gonk.js` carries `#L10` or
    // `#L10-L20` onto from `data-base`. No note: this is a permalink.
    let file = text(
        &hub,
        "urn:iki:gonk:github:demo:file:src/lib.rs",
        &[("as", "text/html")],
    );
    let want = format!("{REPO}/blob/{head}/src/lib.rs");
    assert!(file.contains(&format!("href='{want}'")), "{file}");
    assert!(file.contains(&format!("data-base='{want}'")), "{file}");
    assert!(file.contains("data-lines='true'"), "{file}");
    assert!(
        file.contains(">On GitHub<span class='sr-only'> (opens in a new tab)</span></a>"),
        "{file}"
    );
    assert!(!file.contains("github-note"), "{file}");
    assert!(
        // Each on its own: the page's serializer sorts attributes, so their order is not ours.
        file.contains(" target='_blank'") && file.contains(" rel='noopener noreferrer'"),
        "a link to GitHub opens in a new tab: {file}"
    );
    let dir = text(
        &hub,
        "urn:iki:gonk:github:demo:tree:src",
        &[("as", "text/html")],
    );
    assert!(
        !dir.contains("data-lines"),
        "a directory has no lines: {dir}"
    );
}

/// ★ The fallback: a HEAD origin does not have links to origin's default branch and says so;
/// and the answer moves when the root does, because it hangs from the `state` it read.
#[test]
fn a_tree_ahead_of_origin_links_to_the_default_branch_with_a_note() {
    let (tmp, first) = scratch(Some(ORIGIN));
    origin_has_head(tmp.path());
    let (hub, watch) = served(tmp.path(), &[]);
    let file = "urn:iki:gonk:github:demo:file:src/lib.rs";
    assert_eq!(
        href(&hub, file).as_deref(),
        Some(format!("{REPO}/blob/{first}/src/lib.rs").as_str())
    );

    // A local commit origin does not have: the tree is ahead.
    write(tmp.path(), "src/lib.rs", "pub fn two() {}\n");
    let second = commit(tmp.path(), "a commit origin does not have");
    let want = format!("{REPO}/blob/main/src/lib.rs");
    let mut now = href(&hub, file);
    let deadline = Instant::now() + Duration::from_secs(60);
    while now.as_deref() != Some(want.as_str()) && Instant::now() < deadline {
        let _ = watch.apply_next(&hub, Duration::from_millis(500));
        now = href(&hub, file);
    }
    assert_eq!(
        now.as_deref(),
        Some(want.as_str()),
        "the default branch, once the watch cut"
    );
    let read = github::fields(&text(&hub, file, &[])).expect("a link");
    assert_eq!(read["permalink"], "false");
    assert!(
        read["note"].contains("ahead of origin") && read["note"].contains("main"),
        "{read:?}"
    );
    let html = text(&hub, file, &[("as", "text/html")]);
    assert!(
        html.contains("github-note") && html.contains("ahead of origin"),
        "the note is on the page: {html}"
    );

    // A push catches origin up, and the link is a permalink again.
    git(
        tmp.path(),
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    );
    let want = format!("{REPO}/blob/{second}/src/lib.rs");
    let mut now = href(&hub, file);
    let deadline = Instant::now() + Duration::from_secs(60);
    while now.as_deref() != Some(want.as_str()) && Instant::now() < deadline {
        let _ = watch.apply_next(&hub, Duration::from_millis(500));
        now = href(&hub, file);
    }
    assert_eq!(now.as_deref(), Some(want.as_str()), "a permalink again");
}

/// With no `origin/HEAD` to name the default branch, the fallback is GitHub's own `HEAD`,
/// which GitHub resolves to the default branch.
#[test]
fn with_no_origin_head_the_fallback_is_githubs_own_head() {
    let (tmp, _) = scratch(Some(ORIGIN));
    let (hub, _watch) = served(tmp.path(), &[]);
    assert_eq!(
        href(&hub, "urn:iki:gonk:github:demo:tree:src").as_deref(),
        Some(format!("{REPO}/tree/HEAD/src").as_str())
    );
    let read =
        github::fields(&text(&hub, "urn:iki:gonk:github:demo:tree:src", &[])).expect("a link");
    assert!(read["note"].contains("the default branch"), "{read:?}");
}

/// ★ No origin and no override: no link, and the page draws none. A non-GitHub origin is the
/// same, and an override names the repository either way.
#[test]
fn no_origin_and_no_override_is_no_link() {
    let (bare, _) = scratch(None);
    let (hub, _watch) = served(bare.path(), &[]);
    let answer = text(&hub, "urn:iki:gonk:github:demo:file:src/lib.rs", &[]);
    assert!(answer.starts_with("none "), "{answer}");
    assert!(github::fields(&answer).is_none());
    let page = shell(&hub, "urn:repo:demo:tree", &Capability::root());
    assert!(!page.contains("On GitHub"), "{page}");
    assert!(
        page.contains("id='github'") && page.contains("hidden"),
        "the empty place the script swaps into is still drawn: {page}"
    );

    let (elsewhere, _) = scratch(Some("https://gitlab.com/ikigai-rs/demo.git"));
    let (hub, _watch) = served(elsewhere.path(), &[]);
    assert_eq!(href(&hub, "urn:iki:gonk:github:demo:tree"), None);

    // The override, for a root whose origin is not on GitHub.
    let overrides = vec![(
        "demo".to_string(),
        github::override_repository("ikigai-rs/demo").expect("owner/repo"),
    )];
    let (hub, _watch) = served(elsewhere.path(), &overrides);
    assert_eq!(
        href(&hub, "urn:iki:gonk:github:demo:tree").as_deref(),
        Some(format!("{REPO}/tree/HEAD").as_str())
    );
}

/// ★ An odd path: browse's IRI spelling is decoded, and every segment of the GitHub path is
/// percent-encoded on its own, so `#`, `%`, `+`, `&`, `=`, a space and non-ASCII stay inside
/// the path they belong to.
#[test]
fn an_odd_path_is_escaped_segment_by_segment() {
    let (tmp, head) = scratch(Some(ORIGIN));
    origin_has_head(tmp.path());
    let (hub, _watch) = served(tmp.path(), &[]);
    // browse names the file as this test expects it to.
    let listing = text(&hub, "urn:repo:demo:tree:sp%20ace", &[]);
    assert!(listing.contains("a b#c%d+e&f=g é.rs"), "{listing}");
    let iri = format!("urn:iki:gonk:github:demo:file:{ODD_IN_BROWSE}");
    assert_eq!(
        href(&hub, &iri).as_deref(),
        Some(format!("{REPO}/blob/{head}/{ODD_ON_GITHUB}").as_str())
    );
    // A path that is not a plain relative path once decoded names nothing.
    for bad in [
        "urn:iki:gonk:github:demo:file:..%2F..%2Fetc/passwd",
        "urn:iki:gonk:github:demo:file:%2Fetc/passwd",
    ] {
        assert_eq!(href(&hub, bad), None, "{bad}");
    }
}

/// A root below its repository's top links to its own place in the repository.
#[test]
fn a_root_inside_its_repository_links_below_the_top() {
    let (tmp, head) = scratch(Some(ORIGIN));
    origin_has_head(tmp.path());
    let sub = tmp.path().join("src");
    let (hub, _watch) = served(&sub, &[]);
    assert_eq!(
        href(&hub, "urn:iki:gonk:github:demo:tree").as_deref(),
        Some(format!("{REPO}/tree/{head}/src").as_str())
    );
    assert_eq!(
        href(&hub, "urn:iki:gonk:github:demo:file:lib.rs").as_deref(),
        Some(format!("{REPO}/blob/{head}/src/lib.rs").as_str())
    );
}

/// ★ The browse page draws the link for the view it opens on: a directory's, a file's, and
/// none for a caller who may not read the root (whose page draws no region either).
#[test]
fn the_browse_page_draws_the_link_for_its_view() {
    let (tmp, head) = scratch(Some(ORIGIN));
    origin_has_head(tmp.path());
    let (hub, _watch) = served(tmp.path(), &[]);
    let reader = Capability::scoped([format!("{}demo", ikigai_browse::CAP_PREFIX)]);

    let page = shell(&hub, "urn:repo:demo:tree:src", &reader);
    assert!(
        page.contains(&format!("href='{REPO}/tree/{head}/src'")),
        "{page}"
    );
    assert!(
        page.contains(">On GitHub<span class='sr-only'> (opens in a new tab)</span></a>"),
        "{page}"
    );

    let page = shell(&hub, "urn:repo:demo:file:src/lib.rs", &reader);
    assert!(
        page.contains(&format!("href='{REPO}/blob/{head}/src/lib.rs'")),
        "{page}"
    );
    assert!(page.contains("data-lines='true'"), "{page}");

    // Another view of the root (its pull requests, an explanation) draws no link.
    let page = shell(&hub, "urn:repo:demo:prs", &reader);
    assert!(!page.contains("On GitHub"), "{page}");

    // A grant naming another root: no region, and no link.
    let stranger = Capability::scoped([format!("{}other", ikigai_browse::CAP_PREFIX)]);
    let page = shell(&hub, "urn:repo:demo:tree", &stranger);
    assert!(!page.contains("On GitHub"), "{page}");
    assert!(
        read(&hub, "urn:iki:gonk:github:demo:tree", &[], &stranger).is_err(),
        "naming a root's repository is reading the root"
    );
}

/// ★ The line anchor: a file link's `data-base` plus the selected line, and nothing but a line.
/// Wiring only (the repository runs no browser in CI); the behavior was checked by hand in a
/// browser, and the shape the script accepts is pinned here.
#[test]
fn a_selected_line_carries_onto_a_file_link_and_nothing_else_does() {
    let js = include_str!("../web/gonk.js");
    let wiring = &js[js
        .find("\"On GitHub\" follows the region")
        .expect("the link's wiring")..];
    let wiring = &wiring[..wiring.find("sign-in notices").expect("the next section")];
    for needle in [
        r"const LINES_HASH = /^#L\d+(?:-L\d+)?$/;",
        "#github a.github-link[data-lines]",
        "a.getAttribute(\"data-base\")",
        "+ lineFragment()",
        "a.browse-annotation-line",
        "window.addEventListener(\"hashchange\", carryLines)",
        "\"urn:iki:gonk:github:\" + m[1] + \":\" + (m[3] ? \"pull:\" + m[3] : m[2])",
        "target: \"#github\"",
    ] {
        assert!(wiring.contains(needle), "the link wiring lost `{needle}`");
    }
    // What the script hands back is the server's own href, or that href and a line; a hash
    // of any other shape adds nothing.
    let fragment = &wiring[wiring.find("function lineFragment").unwrap()..];
    let fragment = &fragment[..fragment.find("function carryLines").unwrap()];
    assert!(
        fragment.contains("return LINES_HASH.test(href) ? href : \"\";"),
        "{fragment}"
    );
}

/// Ledger #3198's minimum reproduction: a configured browse root really contains the
/// object, and the viewer has root authority, but the item's about-target is plain text.
/// This reproduces the original plain-text rendering through the real HTTP page endpoint.
fn git_about_link(kind: &str) {
    let (dir, head) = scratch(None);
    let sha = match kind {
        "commit" => head,
        "blob" => git(dir.path(), &["rev-parse", "HEAD:src/lib.rs"]),
        _ => unreachable!(),
    };
    let target = format!("urn:git:{kind}:{sha}");
    let (hub, _watch) = served(dir.path(), &[]);
    let filed = block_on(Kernel::issue(
        &hub,
        Request::new(Verb::Sink, Iri::parse("urn:iki:ledger:append").unwrap())
            .with_arg(
                "content",
                ArgRef::Inline(b"Git object link reproduction".to_vec()),
            )
            .with_arg("about", ArgRef::Inline(target.as_bytes().to_vec())),
        &Capability::root(),
    ))
    .expect("file an item about the existing git object");
    let filed = String::from_utf8(filed.bytes).unwrap();
    let prefix = "urn:iki:ledger:default:item:";
    let rest = filed.split_once(prefix).expect("the filed item IRI").1;
    let id: String = rest
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    assert!(!id.is_empty(), "{filed}");
    let html = page(
        &hub,
        &format!("urn:iki:gonk:page:item:default:{id}"),
        &Capability::root(),
    );
    assert!(html.contains(&target), "the about IRI is visible: {html}");
    let linked = html.split("<a ").any(|anchor| {
        let Some((attributes, body)) = anchor.split_once('>') else {
            return false;
        };
        attributes.contains("href=")
            && body
                .split("</a>")
                .next()
                .is_some_and(|text| text.contains(&target))
    });
    assert!(
        linked,
        "an existing {kind} should link into the configured clone: {html}"
    );
}

#[test]
fn an_about_commit_in_a_browse_root_links_to_code() {
    git_about_link("commit");
}

#[test]
fn an_about_blob_in_a_browse_root_links_to_code() {
    git_about_link("blob");
}

/// Ledger #3238: an `about` target naming a file at the working tree,
/// `urn:repo:file:{root}/{path}`, links to browse's page for that file when the viewer may
/// read the root, the way a Git object's about target already links. Before the change the
/// IRI rendered as plain text.
fn file_about_page(cap: &Capability) -> (String, String) {
    let (dir, _head) = scratch(None);
    let target = "urn:repo:file:demo/src/lib.rs".to_string();
    let (hub, _watch) = served(dir.path(), &[]);
    let filed = block_on(Kernel::issue(
        &hub,
        Request::new(Verb::Sink, Iri::parse("urn:iki:ledger:append").unwrap())
            .with_arg(
                "content",
                ArgRef::Inline(b"File link reproduction".to_vec()),
            )
            .with_arg("about", ArgRef::Inline(target.as_bytes().to_vec())),
        &Capability::root(),
    ))
    .expect("file an item about a working-tree file");
    let filed = String::from_utf8(filed.bytes).unwrap();
    let id: String = filed
        .split_once("urn:iki:ledger:default:item:")
        .unwrap()
        .1
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    let html = page(&hub, &format!("urn:iki:gonk:page:item:default:{id}"), cap);
    (target, html)
}

#[test]
fn an_about_working_tree_file_links_to_browse() {
    let (target, html) = file_about_page(&Capability::root());
    let linked = html.split("<a ").any(|anchor| {
        anchor.split_once('>').is_some_and(|(attributes, body)| {
            attributes.contains("href='/browse/urn:repo:demo:file:src/lib.rs'")
                && body.starts_with(&format!("{target}</a>"))
        })
    });
    assert!(
        linked,
        "a readable root's file should link to browse: {html}"
    );
}

#[test]
fn an_about_file_in_an_unreadable_root_stays_text() {
    let cap = Capability::scoped(
        ikigai_gonk::grants::grants_for("default", ikigai_gonk::grants::Authority::Read).unwrap(),
    );
    let (target, html) = file_about_page(&cap);
    assert!(html.contains(&target), "the about IRI is visible: {html}");
    assert!(!html.contains("/browse/urn:repo:demo:file:"), "{html}");
}

// Git object map (#3198). All subprocesses below only construct fixtures.
fn object_hub(repositories: &[ikigai_gonk::git_object::Repository]) -> Arc<Kernel> {
    Arc::new(compose_with(
        DurableStore::in_memory().unwrap(),
        None,
        Vec::new(),
        vec![Arc::new(ikigai_gonk::git_object::space(
            "configured",
            repositories,
        ))],
        None,
        None,
        None,
    ))
}

fn mapped(dir: &Path) -> ikigai_gonk::git_object::Repository {
    ikigai_gonk::git_object::Repository {
        name: "demo".into(),
        dir: dir.to_path_buf(),
        commit: Some("https://code.example/commit/{sha}".into()),
        blob: Some("https://code.example/blob/{commit}/{path}?object={sha}&view=code".into()),
        file: Some("https://code.example/tree/{path}".into()),
        browse: false,
    }
}

fn object_link(hub: &Kernel, kind: &str, sha: &str, cap: &Capability) -> String {
    read(
        hub,
        &ikigai_gonk::git_object::link_iri("configured", kind, sha),
        &[],
        cap,
    )
    .unwrap()
}

/// Ledger #3653: Git evidence uses the same GitHub repository as the browse root.
#[test]
fn browse_git_objects_fall_back_to_the_resolved_github_repository() {
    for (origin, overrides, repository) in [
        (Some(ORIGIN), vec![], Some(REPO)),
        (Some("https://gitlab.com/owner/demo.git"), vec![], None),
        (None, vec![], None),
        (
            None,
            vec![("demo".into(), "https://github.com/other/override".into())],
            Some("https://github.com/other/override"),
        ),
        (
            Some(ORIGIN),
            vec![("demo".into(), "https://github.com/other/override".into())],
            Some("https://github.com/other/override"),
        ),
        (
            Some("https://gitlab.com/owner/demo.git"),
            vec![("demo".into(), "https://github.com/other/override".into())],
            Some("https://github.com/other/override"),
        ),
    ] {
        let (dir, head) = scratch(origin);
        let blob = git(dir.path(), &["rev-parse", &format!("HEAD:{ODD}")]);
        let (hub, _watch) = served(dir.path(), &overrides);
        for (kind, sha, suffix) in [
            ("commit", head.as_str(), format!("commit/{head}")),
            (
                "blob",
                blob.as_str(),
                format!("blob/{head}/{ODD_ON_GITHUB}"),
            ),
        ] {
            let answer = text(
                &hub,
                &ikigai_gonk::git_object::link_iri("browse", kind, sha),
                &[],
            );
            let expected = repository.map_or_else(
                || {
                    format!(
                        "/browse/{}",
                        ikigai_gonk::git_object::object_iri("browse", "demo", sha)
                    )
                },
                |repository| format!("{repository}/{suffix}"),
            );
            assert_eq!(answer, expected, "origin {origin:?}, kind {kind}");
        }
    }
}

#[test]
fn github_git_object_fallback_changes_when_the_origin_changes() {
    let (dir, head) = scratch(Some(ORIGIN));
    let (hub, watch) = served(dir.path(), &[]);
    let iri = ikigai_gonk::git_object::link_iri("browse", "commit", &head);
    assert_eq!(text(&hub, &iri, &[]), format!("{REPO}/commit/{head}"));
    git(
        dir.path(),
        &[
            "remote",
            "set-url",
            "origin",
            "git@github.com:other/moved.git",
        ],
    );
    let expected = format!("https://github.com/other/moved/commit/{head}");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut answer = text(&hub, &iri, &[]);
    while answer != expected && Instant::now() < deadline {
        let _ = watch.apply_next(&hub, Duration::from_millis(100));
        answer = text(&hub, &iri, &[]);
    }
    assert_eq!(answer, expected);
}

#[test]
fn explicit_git_templates_win_independently_over_github_fallbacks() {
    let (dir, head) = scratch(Some(ORIGIN));
    let blob = git(dir.path(), &["rev-parse", &format!("HEAD:{ODD}")]);
    for explicit_commit in [true, false] {
        let mut repository = mapped(dir.path());
        repository.browse = true;
        if explicit_commit {
            repository.blob = None;
        } else {
            repository.commit = None;
        }
        let (hub, _watch) = served_with_object_repositories(dir.path(), &[], &[repository]);
        assert_eq!(
            object_link(&hub, "commit", &head, &Capability::root()),
            format!(
                "{}/commit/{head}",
                if explicit_commit {
                    "https://code.example"
                } else {
                    REPO
                }
            ),
        );
        let expected = if explicit_commit {
            format!("{REPO}/blob/{head}/{ODD_ON_GITHUB}")
        } else {
            format!("https://code.example/blob/{head}/{ODD_ON_GITHUB}?object={blob}&view=code")
        };
        assert_eq!(
            object_link(&hub, "blob", &blob, &Capability::root()),
            expected
        );
    }
}

#[test]
fn object_map_links_commits_and_blob_snapshots_and_encodes_paths() {
    let (dir, head) = scratch(None);
    let blob = git(dir.path(), &["rev-parse", &format!("HEAD:{ODD}")]);
    let hub = object_hub(&[mapped(dir.path())]);
    assert_eq!(
        object_link(&hub, "commit", &head, &Capability::root()),
        format!("https://code.example/commit/{head}")
    );
    assert_eq!(
        object_link(&hub, "blob", &blob, &Capability::root()),
        format!("https://code.example/blob/{head}/{ODD_ON_GITHUB}?object={blob}&view=code")
    );
    // The object type must match the IRI, and malformed or missing identities stay plain.
    for (kind, sha) in [
        ("commit", blob.as_str()),
        ("blob", head.as_str()),
        ("commit", "main"),
        ("commit", &"f".repeat(40)),
    ] {
        assert_eq!(object_link(&hub, kind, sha, &Capability::root()), "");
    }
    assert_eq!(
        object_link(&hub, "commit", &head.to_uppercase(), &Capability::root()),
        format!("https://code.example/commit/{head}")
    );
}

#[test]
fn object_map_searches_each_readable_clone_and_checks_authority_on_cache_hits() {
    let (first, _) = scratch(None);
    let (second, _) = scratch(None);
    write(second.path(), "unique", "Only in the second repository\n");
    let head = commit(second.path(), "Unique");
    let mut a = mapped(first.path());
    a.name = "first".into();
    let mut b = mapped(second.path());
    b.name = "second".into();
    let hub = object_hub(&[a, b]);
    let reader = Capability::scoped(["urn:cap:exec:read:git", "urn:cap:browse:read:second"]);
    assert_eq!(
        object_link(&hub, "commit", &head, &reader),
        format!("https://code.example/commit/{head}")
    );
    for scopes in [
        vec!["urn:cap:exec:read:git"],
        vec!["urn:cap:browse:read:second"],
        vec!["urn:cap:exec:read:git", "urn:cap:browse:read:first"],
    ] {
        let stranger = Capability::scoped(scopes);
        assert_eq!(object_link(&hub, "commit", &head, &stranger), "");
        assert!(read(
            &hub,
            &ikigai_gonk::git_object::object_iri("configured", "second", &head),
            &[],
            &stranger
        )
        .is_err());
    }
    // Positive resolution is SHA-keyed: removing the loose object cannot change the answer.
    std::fs::remove_file(
        second
            .path()
            .join(".git/objects")
            .join(&head[..2])
            .join(&head[2..]),
    )
    .unwrap();
    assert_eq!(
        object_link(&hub, "commit", &head, &reader),
        format!("https://code.example/commit/{head}")
    );
}

#[test]
fn an_absent_object_can_be_resolved_after_it_arrives() {
    let (dir, _) = scratch(None);
    write(dir.path(), "untracked", "A not-yet-written blob\n");
    let sha = git(dir.path(), &["hash-object", "untracked"]);
    let mut repo = mapped(dir.path());
    repo.blob = Some("https://code.example/object/{sha}".into());
    let hub = object_hub(&[repo]);
    assert_eq!(object_link(&hub, "blob", &sha, &Capability::root()), "");
    git(dir.path(), &["hash-object", "-w", "untracked"]);
    let deadline = Instant::now() + Duration::from_secs(10);
    let answer = loop {
        let answer = object_link(&hub, "blob", &sha, &Capability::root());
        if !answer.is_empty() || Instant::now() >= deadline {
            break answer;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(answer, format!("https://code.example/object/{sha}"));
}

#[test]
fn local_blob_view_reads_historical_bytes_and_escapes_code() {
    let (dir, _head) = scratch(None);
    write(dir.path(), "src/lib.rs", "// <script> & historical\n");
    let original = commit(dir.path(), "Historical code");
    let sha = git(dir.path(), &["rev-parse", "HEAD:src/lib.rs"]);
    write(dir.path(), "src/lib.rs", "// current code differs\n");
    commit(dir.path(), "Current code");
    let (hub, _watch) = served(dir.path(), &[]);
    let iri = ikigai_gonk::git_object::object_iri("browse", "demo", &sha);
    let html = text(&hub, &iri, &[("as", "text/html")]);
    assert!(html.contains("&lt;script&gt; &amp; historical"), "{html}");
    assert!(
        html.contains(&original) && !html.contains("current code differs"),
        "{html}"
    );
    assert!(html.contains("aria-label='File contents'") && html.contains("tabindex='0'"));
    let shell = shell(&hub, &iri, &Capability::root());
    assert!(shell.contains(&iri), "{shell}");
    assert!(read(
        &hub,
        &iri,
        &[("as", "text/html")],
        &Capability::scoped(["urn:cap:exec:read:git"])
    )
    .is_err());
}

/// ★ A commit's page (#3233): its message, author, date and changed files, each changed file
/// linked to its blob page, a deleted one shown as text, every value escaped.
#[test]
fn local_commit_view_shows_message_author_date_and_linked_files() {
    let (dir, _) = scratch(None);
    write(dir.path(), "src/lib.rs", "pub fn two() {}\n");
    write(dir.path(), "docs/new <b>.md", "# New\n");
    std::fs::remove_file(dir.path().join(ODD)).unwrap();
    git(dir.path(), &["add", "-A"]);
    git(
        dir.path(),
        &[
            "commit",
            "-q",
            "-m",
            "Change <lib> & docs",
            "-m",
            "Why: the <b>body</b>.\nSecond line.",
        ],
    );
    let head = git(dir.path(), &["rev-parse", "HEAD"]);
    let lib = git(dir.path(), &["rev-parse", "HEAD:src/lib.rs"]);
    let docs = git(dir.path(), &["rev-parse", "HEAD:docs/new <b>.md"]);
    let (hub, _watch) = served(dir.path(), &[]);
    let iri = ikigai_gonk::git_object::object_iri("browse", "demo", &head);
    let html = text(&hub, &iri, &[("as", "text/html")]);
    assert!(
        html.contains("<h2>Change &lt;lib&gt; &amp; docs</h2>"),
        "{html}"
    );
    assert!(
        html.contains("<code>Why: the &lt;b&gt;body&lt;/b&gt;.\nSecond line.</code></pre>"),
        "{html}"
    );
    assert!(
        html.contains("Scratch")
            && html.contains("<time datetime='2026-10-18T12:00:00Z'>2026-10-18T12:00:00Z</time>"),
        "{html}"
    );
    let link = |sha: &str, label: &str| {
        format!(
            "<li><a href='/browse/{}'>{label}</a>",
            ikigai_gonk::git_object::object_iri("browse", "demo", sha)
        )
    };
    assert!(html.contains(&link(&lib, "src/lib.rs")), "{html}");
    assert!(
        html.contains(&link(&docs, "docs/new &lt;b&gt;.md")),
        "{html}"
    );
    assert!(html.contains("<h2>Changed files</h2><p>3 files changed (compared with its first parent).</p><ul><li>"), "{html}");
    assert!(
        html.contains("<li><code class='iri'>sp ace/a b#c%d+e&amp;f=g é.rs</code> (deleted)</li>"),
        "{html}"
    );
    // The page is behind the same grants as the object.
    assert!(read(
        &hub,
        &iri,
        &[("as", "text/html")],
        &Capability::scoped(["urn:cap:exec:read:git"])
    )
    .is_err());
}

/// A changed file whose blob has no code link the viewer may follow stays its path, as text.
#[test]
fn a_commit_file_without_a_readable_blob_stays_text() {
    let (dir, head) = scratch(None);
    let mut repo = mapped(dir.path());
    repo.blob = None;
    let hub = object_hub(&[repo]);
    let iri = ikigai_gonk::git_object::object_iri("configured", "demo", &head);
    let html = text(&hub, &iri, &[("as", "text/html")]);
    assert!(html.contains("<h2>the first commit</h2>"), "{html}");
    assert!(
        html.contains("<li><code class='iri'>src/lib.rs</code> (added)</li>"),
        "{html}"
    );
    assert!(!html.contains("<li><a "), "{html}");
}

/// A large commit lists a bounded number of files and says how many more it changed.
#[test]
fn a_large_commit_lists_a_bounded_number_of_files() {
    let (dir, _) = scratch(None);
    let shown = ikigai_gonk::git_object::CHANGED_FILES_SHOWN;
    for n in 0..shown + 3 {
        write(dir.path(), &format!("many/{n:03}.txt"), &format!("{n}\n"));
    }
    let head = commit(dir.path(), "Many files");
    let mut repo = mapped(dir.path());
    repo.blob = None;
    let hub = object_hub(&[repo]);
    let iri = ikigai_gonk::git_object::object_iri("configured", "demo", &head);
    let html = text(&hub, &iri, &[("as", "text/html")]);
    assert_eq!(html.matches("<li>").count(), shown, "{html}");
    assert!(
        html.contains(&format!("{} files changed", shown + 3)),
        "{html}"
    );
    assert!(html.contains("3 more files are not listed here."), "{html}");
}

#[test]
fn close_evidence_git_iris_link_and_survive_reopening() {
    let (dir, head) = scratch(None);
    let (hub, _watch) = served(dir.path(), &[]);
    let target = format!("urn:git:commit:{head}");
    let filed = block_on(Kernel::issue(
        &hub,
        Request::new(Verb::Sink, Iri::parse("urn:iki:ledger:append").unwrap())
            .with_arg("content", ArgRef::Inline(b"Evidence fixture".to_vec())),
        &Capability::root(),
    ))
    .unwrap();
    let filed = String::from_utf8(filed.bytes).unwrap();
    let id: String = filed
        .split_once("urn:iki:ledger:default:item:")
        .unwrap()
        .1
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    let item = format!("urn:iki:ledger:default:item:{id}");
    for action in ["close", "reopen"] {
        let mut req = Request::new(
            Verb::Sink,
            Iri::parse(format!("urn:iki:ledger:{action}")).unwrap(),
        )
        .with_arg("item", ArgRef::Inline(item.as_bytes().to_vec()));
        if action == "close" {
            req = req.with_arg("evidence", ArgRef::Inline(target.as_bytes().to_vec()));
        }
        block_on(Kernel::issue(&hub, req, &Capability::root())).unwrap();
        let html = page(
            &hub,
            &format!("urn:iki:gonk:page:item:default:{id}"),
            &Capability::root(),
        );
        assert!(html.contains("close evidence"), "{html}");
        assert!(html.contains(&format!(">{target}</a>")), "{html}");
    }
    let denied = Capability::scoped(
        ikigai_gonk::grants::grants_for("default", ikigai_gonk::grants::Authority::Read).unwrap(),
    );
    let html = page(
        &hub,
        &format!("urn:iki:gonk:page:item:default:{id}"),
        &denied,
    );
    assert!(
        html.contains(&format!("<code class='iri'>{target}</code>")),
        "{html}"
    );
}

// ---------------------------------------------------------------- the resolution route (#3238)

/// `GET /resolution/iri/{name}` as the HTTP door's page space answers it, under `cap`.
fn resolution(hub: &Arc<Kernel>, name: &str, cap: &Capability) -> Result<String, Error> {
    let config = tempfile::tempdir().expect("a config home");
    let layout = quic::Layout::in_config_home(config.path());
    let face = Arc::new(web::Web {
        hub: Arc::clone(hub),
        ledgers: vec!["default".to_string()],
        browse_roots: vec!["demo".to_string()].into(),
        passkeys: Arc::new(Passkeys::new(layout, 1062)),
        rules: ikigai_gonk::rules::DEFAULT_RULES.into(),
        queue: ikigai_gonk::config::QueuePolicy::default(),
        epochs: None,
        holder_aliases: Default::default(),
        display: Default::default(),
        page_assets: Default::default(),
        projects: Default::default(),
        toolbox: false,
        faces: Vec::new(),
        inquiry: None,
        workspaces: None,
        revs: Default::default(),
        decision: Default::default(),
    });
    let http = doors::http_kernel(Arc::clone(hub), web::door_space(face, None, None));
    read(
        &http,
        &format!("urn:iki:gonk:resolution:iri:{name}"),
        &[("as", "text/html")],
        cap,
    )
}

/// The resolved page: the instant refresh and the visible link both name `target` (escaped).
fn assert_resolves(page: &str, target: &str) {
    assert!(
        page.contains(&format!(
            "<meta content='0; url={target}' http-equiv='refresh'/>"
        )),
        "the refresh names {target}: {page}"
    );
    assert!(
        page.contains(&format!("<a href='{target}'>{target}</a>")),
        "a visible link to {target}: {page}"
    );
}

/// The 404's words with the name taken out, so two names' answers can be compared.
fn refusal(answer: Result<String, Error>, name: &str) -> String {
    match answer {
        Err(Error::NotFound(words)) => words.replace(name, "NAME"),
        other => panic!("{name}: expected the one 404, got {other:?}"),
    }
}

const NOBODY: [&str; 1] = ["urn:cap:ledger:read:elsewhere"];

#[test]
fn a_commit_and_a_blob_under_a_readable_root_resolve_with_the_target_escaped() {
    let (dir, head) = scratch(None);
    let blob = git(dir.path(), &["rev-parse", "HEAD:src/lib.rs"]);
    let hub = object_hub(&[mapped(dir.path())]);
    let root = Capability::root();
    let page = resolution(&hub, &format!("urn:git:commit:{head}"), &root).unwrap();
    assert_resolves(&page, &format!("https://code.example/commit/{head}"));
    assert!(page.contains("<h1>Name resolved</h1>"), "{page}");
    let page = resolution(&hub, &format!("urn:git:blob:{blob}"), &root).unwrap();
    // The template's `&` is escaped in both places, never raw.
    assert_resolves(
        &page,
        &format!("https://code.example/blob/{head}/src/lib.rs?object={blob}&amp;view=code"),
    );
    assert!(!page.contains("&view=code"), "{page}");
    // A reader without the root's grant gets the same 404 as a name nobody knows.
    let stranger = Capability::scoped(NOBODY);
    let name = format!("urn:git:commit:{head}");
    assert_eq!(
        refusal(resolution(&hub, &name, &stranger), &name),
        refusal(
            resolution(&hub, "urn:example:nothing", &root),
            "urn:example:nothing"
        )
    );
}

#[test]
fn a_file_resolves_to_browse_or_else_to_its_template() {
    let (dir, _) = scratch(None);
    let name = "urn:repo:file:demo/src/lib.rs";
    let hub = object_hub(&[mapped(dir.path())]);
    let browse = Capability::scoped(["urn:cap:browse:read:demo"]);
    assert_resolves(
        &resolution(&hub, name, &browse).unwrap(),
        "/browse/urn:repo:demo:file:src/lib.rs",
    );
    // No browse grant: the root's `gonk.repository.file` template.
    assert_resolves(
        &resolution(&hub, name, &Capability::scoped(NOBODY)).unwrap(),
        "https://code.example/tree/src/lib.rs",
    );
    // No browse grant and no template: the one 404, byte for byte the unknown name's.
    let mut bare = mapped(dir.path());
    bare.file = None;
    let hub = object_hub(&[bare]);
    let stranger = Capability::scoped(NOBODY);
    assert_eq!(
        refusal(resolution(&hub, name, &stranger), name),
        refusal(
            resolution(&hub, "tag:example.com,2026:none", &stranger),
            "tag:example.com,2026:none"
        )
    );
}

#[test]
fn a_ledger_item_resolves_only_when_its_ledger_is_readable() {
    let hub = object_hub(&[]);
    let name = "urn:iki:ledger:default:item:12";
    assert_resolves(
        &resolution(&hub, name, &Capability::root()).unwrap(),
        "/l/default/item/12",
    );
    let stranger = Capability::scoped(NOBODY);
    assert_eq!(
        refusal(resolution(&hub, name, &stranger), name),
        refusal(
            resolution(&hub, "urn:example:nothing", &stranger),
            "urn:example:nothing"
        )
    );
}

#[test]
fn a_layer_entry_is_unknown_without_a_readable_layers_view() {
    let hub = object_hub(&[]);
    let name = "urn:layer:talk-chris:entry:01m6vcrdky000000000001y";
    assert_eq!(
        refusal(resolution(&hub, name, &Capability::root()), name),
        refusal(
            resolution(&hub, "urn:example:nothing", &Capability::root()),
            "urn:example:nothing"
        )
    );
}

#[test]
fn a_github_alias_resolves_to_its_issue() {
    let hub = object_hub(&[]);
    assert_resolves(
        &resolution(&hub, "gh:ikigai-rs/ikigai-gonk%23319", &Capability::root())
            .or_else(|_| resolution(&hub, "gh:ikigai-rs/ikigai-gonk#319", &Capability::root()))
            .unwrap(),
        "https://github.com/ikigai-rs/ikigai-gonk/issues/319",
    );
}

/// No name becomes a URL it carries: the target is only ever built by gonk.
#[test]
fn a_name_that_smuggles_an_absolute_url_never_becomes_the_target() {
    let (dir, _) = scratch(None);
    let hub = object_hub(&[mapped(dir.path())]);
    let root = Capability::root();
    for name in [
        "https://evil.example/x",
        "urn:repo:file:https://evil.example/x",
        "urn:repo:file:demo//evil.example/x",
        "urn:repo:file:demo/../../etc/passwd",
        "urn:iki:ledger:default:item:1//evil.example",
        "urn:iki:ledger:https://evil.example:item:1",
        "gh:evil.example/x#1",
        "gh:o/r#1/../../evil",
        "urn:layer:x:entry:1//evil.example",
    ] {
        match resolution(&hub, name, &root) {
            Ok(page) => assert!(
                !page.contains("evil.example'") && !page.contains("url=https://evil"),
                "{name}: {page}"
            ),
            Err(Error::NotFound(_)) => {}
            Err(other) => panic!("{name}: {other}"),
        }
    }
}

/// Ledger #3268: an origin alone does not opt a root into the PR source.
#[test]
fn pull_request_panels_require_a_configured_github_repository() {
    let (repo, _) = scratch(Some(ORIGIN));
    for (overrides, enabled) in [
        (vec![], false),
        (
            vec![("demo".to_string(), "ikigai-rs/demo".to_string())],
            true,
        ),
    ] {
        let (hub, _watch) = served(repo.path(), &overrides);
        for iri in ["urn:repo:demo:tree", "urn:repo:demo:tree:src"] {
            let html = text(&hub, iri, &[("as", "text/html")]);
            assert_eq!(html.contains("browse-recent-prs"), enabled, "{iri}: {html}");
            assert_eq!(html.contains("pull requests"), enabled, "{iri}: {html}");
            assert_eq!(
                html.contains("hx-trigger=\"load\""),
                enabled,
                "{iri}: {html}"
            );
            let reader = Capability::scoped(["urn:cap:browse:read:demo"]);
            let html = read(&hub, iri, &[("as", "text/html")], &reader).expect("tree read");
            assert!(!html.contains("pull requests"), "{iri}: {html}");
        }
    }
}

#[test]
fn git_objects_do_not_silently_replace_an_unreadable_face_with_json() {
    use ikigai_core::{Invocation, Resolution, Scope, Space};
    let (dir, head) = scratch(None);
    let repo = ikigai_gonk::git_object::Repository {
        name: "demo".to_string(),
        dir: dir.path().into(),
        commit: None,
        blob: None,
        file: None,
        browse: false,
    };
    let space = ikigai_gonk::git_object::space("test", &[repo]);
    let iri = ikigai_gonk::git_object::object_iri("test", "demo", &head);
    let req = request(&iri, &[]);
    let cap = Capability::root();
    let invoke = |req: &Request| {
        let Resolution::Hit(route) = space.resolve(req, &Scope::empty()) else {
            panic!("missing endpoint for {iri}");
        };
        block_on(
            route
                .endpoint
                .invoke(&Invocation::detached(req, &route.bindings, &cap)),
        )
    };
    assert_eq!(
        invoke(&req).unwrap().repr_type.media_type,
        "application/json"
    );
    assert_eq!(
        invoke(
            &req.clone()
                .with_arg("as", ArgRef::Inline(b"text/html".to_vec()))
        )
        .unwrap()
        .repr_type
        .media_type,
        "text/html"
    );
    for arg in [
        ArgRef::Inline(vec![0xff]),
        ArgRef::Reference(Iri::parse("urn:test:format").unwrap()),
        ArgRef::Content(ikigai_core::ContentId::of(b"format")),
    ] {
        let error = invoke(&req.clone().with_arg("as", arg));
        assert!(matches!(error, Err(Error::InvalidArgument { name, .. }) if name == "as"));
    }
}
