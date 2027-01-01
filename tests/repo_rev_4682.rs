//! Ledger [#4682](http://localhost:1062/l/default/item/4682), groups 3 and 5, over a watched
//! scratch repository: the Harness pages' revision token (`/rev/harness`, `/harness` and its
//! control, guide, incident, coverage and firing pages) and the browse pages' (`/rev/browse`,
//! the root watch's epoch), the Queue's `data-rev` generalized.
//!
//! - [`a_firing_and_an_edit_move_the_token_and_nothing_else_does`]: a firing appended to the
//!   git-ignored segment and an edit to `harness.ttl` each move it; with no change it stands.
//! - [`a_reader_without_the_root_reads_nothing_of_it`]: under a grant without the root, the
//!   token reads no file, so a change there is no news to that reader.
//! - [`the_harness_pages_are_wired_to_the_same_redraw`]: the part and the route (a source check).
//! - [`an_edit_in_the_root_moves_the_browse_token_and_nothing_else_does`]: a file written in the
//!   root moves its epoch, read through `/rev/browse?root=`, with no store read; idle, it stands.
//! - [`the_roots_token_is_the_readable_roots_and_an_outsider_learns_nothing`].
//! - [`the_browse_pages_are_wired_to_the_same_redraw`] (a source check).

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::watch::RootWatch;
use ikigai_gonk::{browse, compose_with, doors, quic, web};
use ikigai_store::DurableStore;
use tempfile::TempDir;

const HARNESS: &str = r#"@prefix harness: <https://ikigai-rs.dev/ns/harness#> .
@prefix rdfs:    <http://www.w3.org/2000/01/rdf-schema#> .
@prefix ctl:     <urn:iki:harness:demo:control:> .

ctl:require-claim a harness:Control ;
    rdfs:label "hook: no claim, no write" ;
    harness:outcome harness:refuse .
<urn:iki:harness:demo:guide:example> a harness:Guide ; rdfs:label "Example guide" .
<urn:iki:harness:demo:incident:example> a harness:Incident ; rdfs:label "Example incident" .
"#;

const SEGMENT: &str = "# ikigai-log v1\n@prefix harness: <https://ikigai-rs.dev/ns/harness#> .\n\
     @prefix log:     <https://ikigai-rs.dev/ns/log#> .\n\
     @name     urn:log:harness:tree-demo\n@instance urn:iki:harness:tree:demo\n\
     @level    log:info\n@started  2026-11-01T00:00:00.000Z\n@prev     genesis\n\n";

fn scratch() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".gonk/harness")).unwrap();
    std::fs::create_dir_all(dir.path().join(".gonk/state/harness")).unwrap();
    std::fs::write(dir.path().join(".gitignore"), "/.gonk/state/\n").unwrap();
    std::fs::write(dir.path().join(".gonk/harness/harness.ttl"), HARNESS).unwrap();
    std::fs::write(dir.path().join(".gonk/state/harness/firings.log"), SEGMENT).unwrap();
    dir
}

struct Served {
    http: Arc<Kernel>,
    _config: TempDir,
}

fn served(dir: &TempDir) -> Served {
    let roots = vec![("demo".to_string(), dir.path().to_path_buf())];
    let graph = browse::Graph::chosen();
    let (store, _handle) = DurableStore::in_memory_shared_declaring(graph.sharer_writes()).unwrap();
    let (watch, refused) = RootWatch::start(&roots);
    assert!(refused.is_empty(), "{refused:?}");
    let wired = browse::wire(
        roots,
        store.shared_writer().unwrap(),
        Some(&watch),
        None,
        &graph,
        None,
    );
    let hub = Arc::new(compose_with(
        store,
        Some(Arc::new(wired.space)),
        Vec::new(),
        Vec::new(),
        None,
        None,
        None,
    ));
    let config = tempfile::tempdir().unwrap();
    let face = Arc::new(web::Web {
        hub: Arc::clone(&hub),
        ledgers: vec!["default".to_string()],
        browse_roots: vec!["demo".to_string()].into(),
        passkeys: Arc::new(Passkeys::new(
            quic::Layout::in_config_home(config.path()),
            1062,
        )),
        rules: ikigai_gonk::rules::DEFAULT_RULES.into(),
        queue: ikigai_gonk::config::QueuePolicy::default(),
        epochs: Some(watch.epochs()),
        holder_aliases: Default::default(),
        display: ikigai_gonk::display::Rules::parse(
            r#"
            @prefix d: <urn:iki:gonk:display#> .
            <urn:iki:gonk:display-rule:label:repo> a d:Rule; d:prefix "repo:"; d:group true .
        "#,
        )
        .unwrap(),
        page_assets: Default::default(),
        projects: Default::default(),
        toolbox: false,
        faces: Vec::new(),
        inquiry: None,
        workspaces: None,
        revs: Default::default(),
        decision: Default::default(),
    });
    // The watch, applying what the platform reports, as `main` runs it.
    watch.spawn(Arc::clone(&hub));
    Served {
        http: Arc::new(doors::http_kernel(hub, web::door_space(face, None, None))),
        _config: config,
    }
}

fn root_reader() -> Capability {
    let mut grants = grants_for("default", Authority::Read).unwrap();
    grants.push(format!("{}demo", ikigai_browse::CAP_PREFIX));
    Capability::scoped(grants)
}

impl Served {
    /// What `/rev/harness` answers `cap`: the token in its `data-rev`.
    fn rev(&self, cap: &Capability) -> String {
        self.token("urn:iki:gonk:fragment:rev:harness", Some("demo"), cap)
    }

    /// What the token resource `iri` answers `cap`, for `root`: its `data-rev`.
    fn token(&self, iri: &str, root: Option<&str>, cap: &Capability) -> String {
        let mut request = Request::new(Verb::Source, Iri::parse(iri).unwrap());
        if let Some(root) = root {
            request = request.with_arg("root", ArgRef::Inline(root.as_bytes().to_vec()));
        }
        // A composition nests further than a debug build fits in a test thread's stack.
        let (http, cap) = (&*self.http, cap.clone());
        let html = std::thread::scope(|s| {
            std::thread::Builder::new()
                .stack_size(ikigai_gonk::stack::THREAD_STACK_BYTES)
                .spawn_scoped(s, move || block_on(Kernel::issue(http, request, &cap)))
                .unwrap()
                .join()
                .unwrap()
        })
        .map(|r| String::from_utf8_lossy(&r.bytes).into_owned())
        .expect("the harness token answers");
        assert!(
            html.contains("data-every=\"15\""),
            "the answer says its cadence: {html}"
        );
        let start = html.find("data-rev=\"").expect("a data-rev") + "data-rev=\"".len();
        let end = start + html[start..].find('"').unwrap();
        html[start..end].to_string()
    }

    /// The token, asked until it differs from `was` (the root's watch cuts a cached read a
    /// moment after the edit), or `was` itself after five seconds.
    fn moved_from(&self, was: &str, cap: &Capability) -> String {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let now = self.rev(cap);
            if now != was || Instant::now() > deadline {
                return now;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[test]
fn a_firing_and_an_edit_move_the_token_and_nothing_else_does() {
    let dir = scratch();
    let served = served(&dir);
    let first = served.rev(&root_reader());
    assert_eq!(first, served.rev(&root_reader()), "no change, no news");

    // A refusal, appended to the git-ignored firing segment (as the starter's hook writes one).
    let mut segment = SEGMENT.to_string();
    segment.push_str(
        "2026-12-03T10:00:00.000Z harness:Refusal urn:iki:harness:demo:control:require-claim \
         seq=1 cmd=sha256:00\n",
    );
    std::fs::write(dir.path().join(".gonk/state/harness/firings.log"), &segment).unwrap();
    let fired = served.moved_from(&first, &root_reader());
    assert_ne!(first, fired, "a firing is news");
    assert_eq!(fired, served.rev(&root_reader()), "and then it stands");

    // A control's label edited in the tracked graph: the root's watch cuts the cached read.
    std::fs::write(
        dir.path().join(".gonk/harness/harness.ttl"),
        HARNESS.replace("no claim, no write", "claim first"),
    )
    .unwrap();
    let edited = served.moved_from(&fired, &root_reader());
    assert_ne!(fired, edited, "an edit to harness.ttl is news");
}

#[test]
fn a_reader_without_the_root_reads_nothing_of_it() {
    let dir = scratch();
    let served = served(&dir);
    let outsider = Capability::scoped(grants_for("default", Authority::Read).unwrap());
    let before = served.rev(&outsider);
    assert!(before.starts_with("0."), "no file was read: {before}");
    std::fs::write(
        dir.path().join(".gonk/harness/harness.ttl"),
        HARNESS.replace("no claim, no write", "claim first"),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        before,
        served.rev(&outsider),
        "a change to a root this reader may not read is no news to it"
    );
}

/// ⚠ A source check, not a browser run: the part each Harness page's redraw takes, the route,
/// and the `Accept` that gets a Harness resource's page rather than its Turtle.
#[test]
fn the_harness_pages_are_wired_to_the_same_redraw() {
    const XSL: &str = include_str!("../web/gonk.xsl");
    assert!(XSL.contains(
        "<section id=\"harness\" class=\"panel harness\" aria-labelledby=\"harness-title\">"
    ));
    const JS: &str = include_str!("../web/gonk.js");
    for wired in [
        "const HARNESS_ROUTE = /^\\/harness(?:\\/(?:control|guide|incident|coverage|firing)\\/[^/]+)?\\/?$/;",
        "rev: \"/rev/harness\" + (root ? \"?root=\" + encodeURIComponent(root) : \"\"),",
        "const headers = { \"HX-Request\": \"true\", Accept: \"text/html\" };",
    ] {
        assert!(JS.contains(wired), "web/gonk.js: {wired}");
    }
}

// ---------------------------------------------------------------- group 5: the browse pages

const BROWSE: &str = "urn:iki:gonk:fragment:rev:browse";

#[test]
fn browse_answer_keeps_revision_from_before_an_annotation() {
    let dir = scratch();
    std::fs::write(dir.path().join("README.md"), "Hello world\n").unwrap();
    let served = served(&dir);
    let issue = |request, cap: Capability| {
        std::thread::scope(|s| {
            std::thread::Builder::new()
                .stack_size(ikigai_gonk::stack::THREAD_STACK_BYTES)
                .spawn_scoped(s, || block_on(Kernel::issue(&served.http, request, &cap)))
                .unwrap()
                .join()
                .unwrap()
                .unwrap()
        })
    };
    let request = Request::new(Verb::Source, Iri::parse("urn:iki:gonk:k").unwrap()).with_arg(
        "c",
        ArgRef::Inline(b"source urn:repo:demo:file:README.md as=text/html".to_vec()),
    );
    let page = String::from_utf8(issue(request, root_reader()).bytes).unwrap();
    let drawn = page
        .split("data-browse-rev=\"")
        .nth(1)
        .and_then(|value| value.split('"').next());
    let mut write = Request::new(Verb::Sink, Iri::parse("urn:iki:annotation:race").unwrap());
    for (name, value) in [
        ("target", "urn:repo:demo:file:README.md"),
        ("exact", "Hello"),
        ("body", "New annotation"),
    ] {
        write = write.with_arg(name, ArgRef::Inline(value.as_bytes().to_vec()));
    }
    issue(write, Capability::root());
    let first_poll = served.token(BROWSE, Some("demo"), &root_reader());
    assert_ne!(
        drawn.expect("the page carries its draw-time revision"),
        first_poll,
        "the first poll detects the annotation"
    );
}

#[test]
fn an_edit_in_the_root_moves_the_browse_token_and_nothing_else_does() {
    let dir = scratch();
    let served = served(&dir);
    let first = served.token(BROWSE, Some("demo"), &root_reader());
    assert!(first.starts_with("demo="), "the root's epoch: {first}");
    assert_eq!(
        first,
        served.token(BROWSE, Some("demo"), &root_reader()),
        "no change, no news"
    );
    std::fs::write(dir.path().join("README.md"), "# Demo\n").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut now = first.clone();
    while now == first && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        now = served.token(BROWSE, Some("demo"), &root_reader());
    }
    assert_ne!(first, now, "a file a listing can see is news");
    let outsider = Capability::scoped(grants_for("default", Authority::Read).unwrap());
    assert_eq!(
        served.token(BROWSE, Some("demo"), &outsider),
        "-",
        "a reader without the root learns nothing of its epoch"
    );
}

#[test]
fn the_roots_token_is_the_readable_roots_and_an_outsider_learns_nothing() {
    let dir = scratch();
    let served = served(&dir);
    assert_eq!(served.token(BROWSE, None, &root_reader()), "demo");
    let outsider = Capability::scoped(grants_for("default", Authority::Read).unwrap());
    assert_eq!(served.token(BROWSE, None, &outsider), "");
}

/// ⚠ A source check: the roots page's part, the region a repository's view is redrawn in, and
/// the compare that keeps a change elsewhere in the root from redrawing an unchanged view.
#[test]
fn the_browse_pages_are_wired_to_the_same_redraw() {
    const XSL: &str = include_str!("../web/gonk.xsl");
    assert!(XSL
        .contains("<section id=\"roots\" class=\"panel roots\" aria-labelledby=\"roots-title\">"));
    const JS: &str = include_str!("../web/gonk.js");
    for wired in [
        "const BROWSE_ROUTE = /^\\/browse(?:\\/(.*))?$/;",
        "rev: \"/rev/browse?root=\" + encodeURIComponent(root[1]),",
        "url: \"/k?c=\" + encodeURIComponent(\"source \" + iri + args + \" as=text/html\"),",
        "pageRestart(e.detail.xhr.responseText);",
        "if (fresh === pageSeen) {\n      pageHeld = false;\n      return;",
        "if (fresh !== null && fresh === pageSeen) return;",
        "if (part.elt.getAttribute(\"data-view-url\") !== location.pathname + location.search) return;",
        "window.htmx.swap(part.elt, fresh, { swapStyle: \"innerHTML\", settleDelay: 0 }",
    ] {
        assert!(JS.contains(wired), "web/gonk.js: {wired}");
    }
}

/// The cost of one idle poll of `/rev/harness` and `/rev/browse?root=` over a scratch repository:
/// the median of 50 asks each. Run by hand for the PR's numbers:
/// `cargo test --release --test repo_rev_4682 measure -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, run by hand for the PR's numbers"]
fn measure_one_idle_poll_of_the_repository_tokens() {
    let dir = scratch();
    let served = served(&dir);
    for (label, iri) in [
        ("/rev/harness", "urn:iki:gonk:fragment:rev:harness"),
        ("/rev/browse?root=demo", BROWSE),
    ] {
        served.token(iri, Some("demo"), &root_reader());
        let mut times: Vec<Duration> = (0..50)
            .map(|_| {
                let start = Instant::now();
                served.token(iri, Some("demo"), &root_reader());
                start.elapsed()
            })
            .collect();
        times.sort();
        println!("{label}: idle poll median {:?}", times[25]);
    }
}

#[test]
fn live_parts_carry_their_callers_revision_5679() {
    let dir = scratch();
    let served = served(&dir);
    let mut grants = grants_for("default", Authority::Read).unwrap();
    grants.push(format!("{}demo", ikigai_browse::CAP_PREFIX));
    grants.push(ikigai_gonk::views::read_grant());
    let cap = Capability::scoped(grants);
    let ledger = "ledger:default";
    let cases = [
        ("gonk:page:ledgers", "ledgers-index", "ledgers"),
        (
            "gonk:page:dashboard:stalled",
            "dashboard-panel-stalled",
            "stalled",
        ),
        ("gonk:page:harness", "harness", "harness"),
        ("harness:control:id:require-claim", "harness", "harness"),
        ("harness:guide:id:example", "harness", "harness"),
        ("harness:incident:id:example", "harness", "harness"),
        (
            "harness:coverage:query:sensors-without-guide",
            "harness",
            "harness",
        ),
        ("harness:firing:date:2026-11-01", "harness", "harness"),
        ("gonk:page:views", "views", "views"),
        ("gonk:page:browse", "roots", "browse"),
        ("gonk:page:feed", "feeds", "feed"),
        ("gonk:page:inquiry:view:name:pending", "inquiry", "inquiry"),
        ("gonk:page:inquiry:view:name:spam", "inquiry", "inquiry"),
        (
            "gonk:page:inquiry:view:name:confirmed",
            "inquiry",
            "inquiry",
        ),
        ("gonk:page:ledger:default", "ledger", ledger),
        ("gonk:page:lifecycle:default", "lifecycle", ledger),
        ("gonk:page:doctor:default", "doctor", ledger),
        (
            "gonk:fragment:facet:ledger:default",
            "listing-facet",
            ledger,
        ),
        (
            "gonk:page:group:ledger:default:label:cmVwbzpvbmU",
            "group-page",
            ledger,
        ),
    ];
    std::thread::Builder::new()
        .stack_size(ikigai_gonk::stack::THREAD_STACK_BYTES)
        .spawn(move || {
            let read = |iri: &str, root: bool| {
                let mut req =
                    Request::new(Verb::Source, Iri::parse(format!("urn:iki:{iri}")).unwrap());
                if root {
                    req = req.with_arg("root", ArgRef::Inline(b"demo".to_vec()));
                }
                if iri.starts_with("harness:") {
                    req = req.with_arg("as", ArgRef::Inline(b"text/html".to_vec()));
                }
                if iri.contains(":facet:") {
                    req = req.with_arg("page", ArgRef::Inline(b"true".to_vec()));
                }
                let answer =
                    block_on(served.http.issue(req, &cap)).unwrap_or_else(|e| panic!("{iri}: {e}"));
                String::from_utf8(answer.bytes).unwrap()
            };
            for (page, id, rev) in cases {
                let root = page.starts_with("harness:");
                let html = read(page, root);
                let token = read(&format!("gonk:fragment:rev:{rev}"), root);
                let at = token
                    .split_once("data-rev=\"")
                    .unwrap()
                    .1
                    .split('"')
                    .next()
                    .unwrap();
                let part = html
                    .split('<')
                    .map(|s| s.split('>').next().unwrap())
                    .find(|tag| tag.contains(&format!(" id='{id}'")))
                    .unwrap_or_else(|| panic!("{page}: missing {id}"));
                assert!(
                    part.contains(&format!("data-rev-at='{at}'")),
                    "{page}: {part} vs {token}"
                );
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
