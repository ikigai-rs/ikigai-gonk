//! Ledger [#4682](http://localhost:1062/l/default/item/4682), group 3: the Harness pages'
//! revision token (`/rev/harness`), the Queue's `data-rev` generalized to `/harness` and its
//! control, guide, incident, coverage and firing pages.
//!
//! - [`a_firing_and_an_edit_move_the_token_and_nothing_else_does`]: a firing appended to the
//!   git-ignored segment and an edit to `harness.ttl` each move it; with no change it stands.
//! - [`a_reader_without_the_root_reads_nothing_of_it`]: under a grant without the root, the
//!   token reads no file, so a change there is no news to that reader.
//! - [`the_harness_pages_are_wired_to_the_same_redraw`]: the part and the route (a source check).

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
    _watch: RootWatch,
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
        epochs: None,
        holder_aliases: Default::default(),
        display: Default::default(),
        page_assets: Default::default(),
        projects: Default::default(),
        toolbox: false,
        faces: Vec::new(),
        inquiry: None,
    });
    Served {
        http: Arc::new(doors::http_kernel(hub, web::space(face))),
        _watch: watch,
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
        let request = Request::new(
            Verb::Source,
            Iri::parse("urn:iki:gonk:fragment:rev:harness").unwrap(),
        )
        .with_arg("root", ArgRef::Inline(b"demo".to_vec()));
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
