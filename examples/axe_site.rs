//! `cargo run --example axe_site -- <out-dir>` — gonk's anonymous pages as a static site, for
//! `ikigai-ui`'s axe checker and its reusable `axe.yml` workflow (UI conventions D18, ledger #2834).
//!
//! It serves the pages through the same HTTP door `main` wires, reads them as a browser would and
//! writes them with [`ikigai_ui::testkit::site`], each under a name ending in `.html`, with the
//! files they link at the paths they link them. The checker opens every `.html` file under a
//! same-origin CSP and fails on an axe violation, a page error or a console error, so an
//! SRI value or a script the CSP would refuse is a failure here too.
//!
//! ⚠ Anonymous only: a static site has no sign-in, and a signed-in header polls paths a file
//! server cannot answer. `ACCESSIBILITY.md` says what covers the signed-in pages.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::anonymous_http_grants;
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{compose_serving, doors, git_object, quic, web};
use ikigai_store::DurableStore;

// Ledger #3695: the inquiry client's views over a scratch layer host on the layer files
// `ikigai-inquiry` ships, the one `tests/inquiry_3695.rs` reads.
#[path = "../tests/inquiry_host/mod.rs"]
mod inquiry_host;
// Ledger #3883: the Layers page as tabs by kind, over a scratch layer host whose layers declare
// kinds, the one `tests/layers_tabs_3883.rs` reads.
#[path = "../tests/kinds_host/mod.rs"]
mod kinds_host;

const PAGES: [(&str, &str); 45] = [
    ("home.html", "/"),
    ("ledgers.html", "/l"),
    ("dashboard.html", "/dashboard"),
    ("dashboard-system.html", "/dashboard/system"),
    // Ledger #3717: the Stalled claims tab.
    ("dashboard-stalled.html", "/dashboard/stalled"),
    // Ledger #5268: the decision page, as the anonymous reader (who may decide nothing) sees it.
    ("decision.html", "/decision"),
    ("ledger.html", "/l/default"),
    (
        "display-group.html",
        "/l/default/group/label/Ym9vazppa2lnYWk",
    ),
    (
        "label-filter.html",
        "/l/default?labels=needs-person&without=blocked",
    ),
    (
        "label-empty.html",
        "/l/default?labels=missing&without=blocked",
    ),
    ("closed.html", "/l/default?status=closed"),
    // Ledger #4051: a number search the ledger holds no item for, said in #status over the
    // list. (A number it holds answers a page that refreshes away at once, which a static
    // site cannot follow, so it is not here: tests/item_jump_4051.rs pins it.)
    ("item-missing.html", "/l/default?text=%2399999"),
    // Ledger #4130: a search with its "most relevant first" link (or the sentence saying it is
    // not available), that order in effect and said in words, and a phrase search.
    ("search.html", "/l/default?text=a"),
    ("search-relevance.html", "/l/default?text=a&sort=relevance"),
    ("search-phrase.html", "/l/default?phrase=a"),
    // Ledger #3024: item 1 carries the Agent sessions table.
    ("item.html", "/l/default/item/1"),
    ("linked-item.html", "/l/default/item/4"),
    // Ledger #3217: an item blocked from three ledgers, with its inbound links panel.
    ("inbound-item.html", "/l/default/item/3"),
    ("named-ledger.html", "/l/crew"),
    // A union of ledgers (ledger #3216): `ledger#N` rows, the sentence naming the ledgers
    // read and one left out (`private` is not in the anonymous grant), and a filtered union.
    (
        "union-ledger.html",
        "/l/default?ledgers=default,crew,private",
    ),
    (
        "union-filter.html",
        "/l/default?ledgers=default,crew&labels=needs-person",
    ),
    (
        "project-ledger.html",
        "/l/default?projects=work&ledgers=default",
    ),
    (
        "project-filter.html",
        "/l/default?projects=work,overlap&labels=needs-person",
    ),
    ("project-empty.html", "/l/default?projects=empty"),
    (
        "saved-filter.html",
        "/l/default?projects=work,overlap&priority=1,none&sort=priority,-number",
    ),
    ("saved-view.html", "/view/triage"),
    ("views.html", "/views"),
    ("named-item.html", "/l/crew/item/1"),
    ("lifecycle.html", "/l/default/lifecycle"),
    ("doctor.html", "/l/default/doctor"),
    ("sparql.html", "/sparql"),
    ("browse.html", "/browse"),
    // Ledger #3721: the fixture repository's harness, its gaps and its firings.
    ("harness.html", "/harness"),
    // Ledger #3787: the index filtered, its status sentence and its counts, and the view of the
    // unchecked guides, one with its reason and one without.
    (
        "harness-filtered.html",
        "/harness?root=fixture&category=authoritySafety&category=behavior&stage=toolCall&fired=fired",
    ),
    (
        "harness-unchecked.html",
        "/harness?root=fixture&gap=unchecked-guide",
    ),
    // Ledger #3777: its detail pages, as a browser is answered them (no `as`, `Accept` HTML).
    (
        "harness-control.html",
        "/harness/control/require-claim?root=fixture",
    ),
    (
        "harness-guide.html",
        "/harness/guide/claim-before-write?root=fixture",
    ),
    (
        "harness-incident.html",
        "/harness/incident/unclaimed-edit?root=fixture",
    ),
    (
        "harness-day.html",
        "/harness/firing/2026-11-02?root=fixture",
    ),
    (
        "harness-coverage.html",
        "/harness/coverage/sensors-without-guide?root=fixture",
    ),
    ("queue.html", "/queue"),
    // Ledger #3285: the sign-in state only, since a static site has no passkey and the door's
    // feeds are live; the subscribed page with its checkbox tree is `tests/feeds_3285.rs`'s.
    ("feed.html", "/feed"),
    // Ledger #3695: the inquiry client's two views, one inquiry and one day's spam in each; the
    // spam view of a day with none; and (below) an action's answer, a Conflict's, and an
    // unconfigured server's page. The anonymous caller here is handed the inquiry tokens, which
    // the real server never does.
    ("inquiry-pending.html", "/inquiry/view/name/pending"),
    (
        "inquiry-spam.html",
        "/inquiry/view/name/spam?day=2026-11-14",
    ),
    (
        "inquiry-spam-empty.html",
        "/inquiry/view/name/spam?day=2026-11-13",
    ),
];

const FILES: [(&str, &str); 7] = [
    ("static/tokens.css", "text/css"),
    ("static/gonk.css", "text/css"),
    ("static/gonk-frame.css", "text/css"),
    ("static/shell.js", "text/javascript"),
    ("static/htmx.min.js", "text/javascript"),
    // The proof client gonk.js uses, loaded before it (ledger #4577).
    ("static/proof.js", "text/javascript"),
    ("static/gonk.js", "text/javascript"),
];

/// The fixture repository's harness (ledger #3721), the one `tests/harness_3721.rs` builds: two
/// guides (one no control checks), three sensors (one no guide states, one never fired) and two
/// incidents (one no control exists for), so the page draws each grouping and a gap of each kind;
/// and a third guide left unchecked on purpose, with its reason (ledger #3787).
const HARNESS: &str = r#"@prefix harness: <https://ikigai-rs.dev/ns/harness#> .
@prefix rdfs:    <http://www.w3.org/2000/01/rdf-schema#> .
@prefix ctl:     <urn:iki:harness:fixture:control:> .
@prefix guide:   <urn:iki:harness:fixture:guide:> .
@prefix inc:     <urn:iki:harness:fixture:incident:> .
@prefix test:    <urn:iki:harness:fixture:test:> .
guide:claim-before-write a harness:Guide ; rdfs:label "no claim, no write" ;
    harness:statedIn "AGENTS.md" ; harness:section "1. Claim the item before you write" ;
    harness:direction harness:feedforward ; harness:execution harness:inferential ;
    harness:stage harness:toolCall ; harness:category harness:authoritySafety .
guide:reproduce-first a harness:Guide ; rdfs:label "reproduce before you fix" ;
    harness:statedIn "AGENTS.md" ; harness:section "3. Reproduce first" ;
    harness:direction harness:feedforward ; harness:execution harness:inferential ;
    harness:stage harness:toolCall ; harness:category harness:behavior .
guide:small-commits a harness:Guide ; rdfs:label "small commits" ;
    harness:statedIn "AGENTS.md" ; harness:section "4. Commit small" ;
    harness:direction harness:feedforward ; harness:execution harness:inferential ;
    harness:stage harness:preCommit ; harness:category harness:maintainability ;
    harness:uncheckedBecause "a reviewer judges what small means" .
inc:unclaimed-edit a harness:Incident ; rdfs:label "an edit landed with no claim" .
inc:lost-lease a harness:Incident ; rdfs:label "a lease ran out mid-run" .
ctl:require-claim a harness:Control ; rdfs:label "hook: no claim, no write" ;
    harness:direction harness:feedback ; harness:execution harness:computational ;
    harness:stage harness:toolCall ; harness:category harness:authoritySafety ;
    harness:outcome harness:refuse ; harness:enforcedAt "tools/claim_hook.py#main" ;
    harness:statedBy guide:claim-before-write ; harness:existsFor inc:unclaimed-edit ;
    harness:firedBy test:test_harness:SensorsFire.test_require_claim .
ctl:big-diff a harness:Control ; rdfs:label "gate: a diff too big to review" ;
    harness:direction harness:feedback ; harness:execution harness:computational ;
    harness:stage harness:preCommit ; harness:category harness:maintainability ;
    harness:outcome harness:warn ; harness:enforcedAt "tools/gonk.py#check_diff" ;
    harness:firedBy test:test_harness:SensorsFire.test_big_diff .
ctl:never-fires a harness:Control ; rdfs:label "gate: secrets in a commit" ;
    harness:direction harness:feedback ; harness:execution harness:computational ;
    harness:stage harness:preCommit ; harness:category harness:authoritySafety ;
    harness:outcome harness:refuse ; harness:enforcedAt "hooks/pre-commit#secrets" ;
    harness:noFiringTest "the scanner is a third party's" .
"#;

/// Its firing segment: a refusal and two warnings over two days.
const FIRINGS: &str = "# ikigai-log v1
@prefix harness: <https://ikigai-rs.dev/ns/harness#> .
@prefix log:     <https://ikigai-rs.dev/ns/log#> .
@name     urn:log:harness:tree-fixture
@instance urn:iki:harness:tree:fixture
@level    log:info
@started  2026-11-01T00:00:00.000Z
@prev     genesis

2026-11-01T01:00:00.000Z harness:Refusal urn:iki:harness:fixture:control:require-claim seq=1 cmd=sha256:000000000001
2026-11-02T01:00:00.000Z harness:Warning urn:iki:harness:fixture:control:big-diff seq=2 cmd=sha256:000000000002
2026-11-02T02:00:00.000Z harness:Warning urn:iki:harness:fixture:control:big-diff seq=3 cmd=sha256:000000000002
";

/// A pack (ledger #3786) whose shape matches the fixture root by name, and one rule of its own.
const PACK: &str = r#"@prefix harness: <https://ikigai-rs.dev/ns/harness#> .
@prefix rdfs:    <http://www.w3.org/2000/01/rdf-schema#> .
@prefix owl:     <http://www.w3.org/2002/07/owl#> .
@prefix sh:      <http://www.w3.org/ns/shacl#> .
@prefix browse:  <https://ikigai-rs.dev/ns/browse#> .
<urn:iki:harness:pack:name:ops> a harness:Pack ; rdfs:label "operator rules" ;
    owl:versionInfo "1.0" ; harness:rootShape <urn:iki:harness:shape:fixture> .
<urn:iki:harness:shape:fixture> a sh:NodeShape ; rdfs:label "are the fixture" ;
    sh:property [ sh:path browse:rootName ; sh:hasValue "fixture" ] .
<urn:iki:harness:ops:control:one-gate> a harness:Control ; rdfs:label "hook: one gate per command" ;
    harness:direction harness:feedback ; harness:outcome harness:warn ;
    harness:statedBy <urn:iki:harness:fixture:guide:claim-before-write> .
"#;

/// The pack's firings: one on the fixture, one outside any root.
const PACK_FIRINGS: &str = "# ikigai-log v1
@prefix harness: <https://ikigai-rs.dev/ns/harness#> .
@prefix log:     <https://ikigai-rs.dev/ns/log#> .
@name     urn:log:harness:ops-s1
@instance urn:iki:harness:ops:s1
@level    log:info
@started  2026-11-01T00:00:00.000Z
@prev     genesis

2026-11-02T03:00:00.000Z harness:Warning urn:iki:harness:ops:control:one-gate seq=1 repo=fixture cmd=sha256:000000000003
2026-11-02T04:00:00.000Z harness:Warning urn:iki:harness:ops:control:one-gate seq=2 repo=- cmd=sha256:000000000004
";

/// A browser's GET of `path`: its status and its body.
fn get(addr: SocketAddr, path: &str) -> (u16, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).expect("connect");
    let head = format!(
        "GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: text/html,*/*;q=0.8\r\n\
         Sec-Fetch-Site: none\r\nSec-Fetch-Mode: navigate\r\nConnection: close\r\n\r\n",
        port = addr.port()
    );
    stream.write_all(head.as_bytes()).expect("write");
    let mut response = Vec::new();
    stream.read_to_end(&mut response).expect("read");
    let split = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a head");
    let status = String::from_utf8_lossy(&response[..split])
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("a status line");
    (status, response[split + 4..].to_vec())
}

/// A same-origin form post of `body`, as a view's button sends it.
fn post(addr: SocketAddr, path: &str, body: &str) -> (u16, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).expect("connect");
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: text/html,*/*;q=0.8\r\n\
         Origin: http://localhost:{port}\r\nSec-Fetch-Site: same-origin\r\n\
         Sec-Fetch-Mode: navigate\r\nContent-Type: application/x-www-form-urlencoded\r\n\
         Content-Length: {len}\r\nConnection: close\r\n\r\n{body}",
        port = addr.port(),
        len = body.len()
    );
    stream.write_all(head.as_bytes()).expect("write");
    let mut response = Vec::new();
    stream.read_to_end(&mut response).expect("read");
    let split = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a head");
    let status = String::from_utf8_lossy(&response[..split])
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("a status line");
    (status, response[split + 4..].to_vec())
}

/// The inquiry client's page on a server without `gonk.inquiry.owner` (ledger #3695): its own
/// door over `face`'s hub, answering the one path.
fn unconfigured_inquiry(face: &web::Web) -> Vec<u8> {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .expect("a loopback port");
    let addr = listener.local_addr().expect("its address");
    let face = Arc::new(web::Web {
        hub: Arc::clone(&face.hub),
        ledgers: face.ledgers.clone(),
        browse_roots: Vec::new().into(),
        passkeys: Arc::clone(&face.passkeys),
        rules: Arc::clone(&face.rules),
        queue: face.queue.clone(),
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
    let pages = ikigai_gonk::inquiry::bind(
        web::space(Arc::clone(&face)),
        &face,
        None,
        Default::default(),
    );
    let http = Arc::new(doors::http_kernel_serving(
        Arc::clone(&face.hub),
        pages,
        Vec::new(),
        None,
    ));
    let door = doors::HttpDoor {
        anonymous: anonymous_http_grants(&face.ledgers).expect("the anonymous grant"),
        bind: addr,
        passkeys: Some(Arc::clone(&face.passkeys)),
        public: Vec::new(),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        workspaces: None,
    };
    let edge = doors::edge_config(door.clone());
    std::thread::spawn(move || {
        runtime.block_on(ikigai_web::serve_with_listener(
            http,
            doors::http_cap(door),
            listener,
            edge,
        ))
    });
    let (status, body) = get(addr, "/inquiry/view/name/pending");
    assert_eq!(status, 200, "the unconfigured inquiry page");
    body
}

/// The Layers page as tabs by kind (ledger #3883), from its own door over `face`'s hub and a
/// scratch layer host whose layers declare kinds: a tab with a "new" mark on another, and the
/// "Other" tab, with the header's count and the page's poll exported at the paths they ask, so
/// the static server answers them as gonk does.
///
/// ⚠ The fixture: the door's anonymous caller holds the Layers page's read token, which the real
/// server mints for no anonymous caller, so a static page can show it.
fn tabbed_layers(face: &web::Web) -> Vec<(String, &'static str, Vec<u8>)> {
    let host = kinds_host::Host::open();
    host.message("bobby", "talk", "The tabs are in.");
    host.message("bobby", "misc", "Something of no kind.");
    let view = ikigai_gonk::layers_view::LayersView::new(
        host.door("brian"),
        "scratch-door".to_string(),
        None,
        ikigai_gonk::layers_view::Waits { feed_secs: 1 },
    );
    let addr = layer_server(face, view, None);
    let mut out = Vec::new();
    for (name, path) in [
        // Unread on Talk and Other: the overview lands on Talk, and Other carries its mark.
        ("layers-tabs.html", "/layers"),
        ("layers-tab-other.html", "/layers/kind/other"),
        ("layers/~/count", "/layers/~/count?quiet=1&kinds=1"),
        (
            "layers/~/wait",
            "/layers/~/wait?after=0&seen=0&door=ok&kind=talk",
        ),
    ] {
        let (status, body) = get(addr, path);
        assert_eq!(status, 200, "{path}");
        let page = String::from_utf8_lossy(&body);
        if name == "layers-tabs.html" {
            assert!(
                page.contains("aria-label='Layer kinds'") && page.contains(", new messages"),
                "the fixture is a tabbed page with a new mark: {page}"
            );
        }
        out.push((name.to_string(), "text/html; charset=utf-8", body));
    }
    out
}

/// Fixture only. Give the static viewer the Layers grant and, when mounted, inquiry read.
fn layer_server(
    face: &web::Web,
    view: Arc<ikigai_gonk::layers_view::LayersView>,
    inquiry: Option<Arc<ikigai_gonk::inquiry::Inquiry>>,
) -> SocketAddr {
    view.refresh().expect("the scratch door answers");
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .expect("a loopback port");
    let addr = listener.local_addr().expect("its address");
    let face = Arc::new(web::Web {
        hub: Arc::clone(&face.hub),
        ledgers: face.ledgers.clone(),
        browse_roots: Vec::new().into(),
        passkeys: Arc::clone(&face.passkeys),
        rules: Arc::clone(&face.rules),
        queue: face.queue.clone(),
        epochs: None,
        holder_aliases: Default::default(),
        display: Default::default(),
        page_assets: Default::default(),
        projects: Default::default(),
        toolbox: false,
        faces: Vec::new(),
        inquiry: inquiry.as_ref().map(|i| i.owner().to_string()),
        workspaces: None,
        revs: Default::default(),
        decision: Default::default(),
    });
    let read = inquiry
        .as_ref()
        .map(|i| ikigai_gonk::inquiry::Token::Read.iri(i.owner()));
    let pages = web::door_space(Arc::clone(&face), Some(view), inquiry);
    let http = Arc::new(doors::http_kernel_serving(
        Arc::clone(&face.hub),
        pages,
        Vec::new(),
        None,
    ));
    let door = doors::HttpDoor {
        anonymous: anonymous_http_grants(&face.ledgers)
            .expect("the anonymous grant")
            .into_iter()
            .chain([ikigai_gonk::layers_view::CAP_READ.to_string()])
            .chain(read)
            .collect(),
        bind: addr,
        passkeys: Some(Arc::clone(&face.passkeys)),
        public: Vec::new(),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        workspaces: None,
    };
    let edge = doors::edge_config(door.clone());
    std::thread::spawn(move || {
        runtime.block_on(ikigai_web::serve_with_listener(
            http,
            doors::http_cap(door),
            listener,
            edge,
        ))
    });
    addr
}

/// Ledger #5295. The overview and all four kinds of guidance above the entries.
fn inquiry_layers(
    face: &web::Web,
    host: &inquiry_host::Host,
) -> Vec<(String, &'static str, Vec<u8>)> {
    let view = ikigai_gonk::layers_view::LayersView::new(
        host.door("auditor"),
        "scratch-door".to_string(),
        None,
        ikigai_gonk::layers_view::Waits { feed_secs: 1 },
    );
    let client =
        ikigai_gonk::inquiry::Inquiry::new(inquiry_host::OWNER, None, host.door("auditor"))
            .unwrap();
    let addr = layer_server(face, view, Some(client));
    [
        (
            "inquiry-layers.html",
            "",
            "Waiting inquiries<span class='unread has-unread'>, 2 new</span>",
        ),
        (
            "inquiry-holding-layer.html",
            inquiry_host::HOLD,
            "Pending inquiries",
        ),
        (
            "inquiry-spam-layer.html",
            inquiry_host::SPAM,
            "Spam inquiries",
        ),
        (
            "inquiry-examples-layer.html",
            inquiry_host::EXAMPLE,
            "spam a person confirmed",
        ),
        (
            "inquiry-intents-layer.html",
            inquiry_host::INTENT,
            "decisions waiting",
        ),
    ]
    .into_iter()
    .map(|(name, layer, words)| {
        let path = if layer.is_empty() {
            "/layers".to_string()
        } else {
            format!("/layers/{layer}")
        };
        let (status, body) = get(addr, &path);
        assert_eq!(status, 200, "{path}");
        assert!(
            String::from_utf8_lossy(&body).contains(words),
            "{path}: missing {words}"
        );
        (name.to_string(), "text/html; charset=utf-8", body)
    })
    .collect()
}

/// The page a browser lands on while gonk's store is briefly down (ledger #3811): a `503` in
/// gonk's error shell, marked to load itself again, from its own door over `face`'s hub whose
/// front page answers `Unavailable`, with gonk's error page installed as `main` installs it.
///
/// ⚠ A static page cannot fail again, so the fixture is held at its waiting state: the limit is
/// an hour and the error's `Retry-After` 50 minutes, so `web/gonk.js` says it is waiting in
/// `#status` and offers "Stop trying", and the checker never sees it reload.
fn outage(face: &web::Web) -> Vec<u8> {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .expect("a loopback port");
    let addr = listener.local_addr().expect("its address");
    let face = Arc::new(web::Web {
        hub: Arc::clone(&face.hub),
        ledgers: face.ledgers.clone(),
        browse_roots: Vec::new().into(),
        passkeys: Arc::clone(&face.passkeys),
        rules: Arc::clone(&face.rules),
        queue: face.queue.clone(),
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
    let down = ikigai_core::FnEndpoint::new("down", |_| {
        Err(ikigai_core::Error::Unavailable(
            "the store is restarting".into(),
        ))
    })
    .with_description(ikigai_core::Description::new("down").verb(Verb::Source));
    let pages = ikigai_core::EndpointSpace::new()
        .bind(ikigai_core::Exact::new("urn:iki:gonk:page:home"), down);
    let http = Arc::new(doors::http_kernel(Arc::clone(&face.hub), pages));
    let door = doors::HttpDoor {
        anonymous: anonymous_http_grants(&face.ledgers).expect("the anonymous grant"),
        bind: addr,
        passkeys: Some(Arc::clone(&face.passkeys)),
        public: Vec::new(),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        workspaces: None,
    };
    let edge = ikigai_gonk::refusal::install(doors::edge_config(door.clone()), door.clone(), face);
    std::thread::spawn(move || {
        runtime.block_on(ikigai_web::serve_with_listener(
            http,
            doors::http_cap(door),
            listener,
            edge,
        ))
    });
    let (status, body) = get(addr, "/");
    assert_eq!(status, 503, "the outage page");
    let page = String::from_utf8(body).expect("the page is text");
    for marker in [
        "data-reload='true'",
        "data-retry-after-ms='0'",
        "data-ui-retry-limit='90000'",
    ] {
        assert!(page.contains(marker), "the outage page carries {marker}");
    }
    page.replacen(
        "data-retry-after-ms='0'",
        "data-retry-after-ms='3000000'",
        1,
    )
    .replacen(
        "data-ui-retry-limit='90000'",
        "data-ui-retry-limit='3600000'",
        1,
    )
    .into_bytes()
}

/// Ledger #5269: the decision page as a reader who may decide sees it, drawn by the page's own
/// `compose_with_queue` and `to_html` from a fixture, inside the frame the anonymous page was
/// served in (a static site has no sign-in). `rows`: two groups, one unbroken 100-character
/// title, a hand-back that blocks work and the Queue's row; otherwise a gap: one ledger not
/// read and the Queue still counting.
fn decision_fixture(shell: &[u8], rows: bool) -> Vec<u8> {
    use ikigai_gonk::decision::{compose_with_queue, Failure, Input, Labeled, QueueInput};
    use serde_json::json;
    let at = |text: &str| {
        chrono::DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&chrono::Utc)
    };
    let item = |n: i64, title: &str, priority: Option<i64>, links: Vec<i64>| {
        json!({
            "number": n, "display": format!("#{n}"),
            "iri": format!("urn:iki:ledger:default:item:{n}"), "title": title,
            "priority": priority, "status": "open", "created": "2026-12-01T09:00:00Z",
            "links": links.iter().map(|t| json!({"type": "blocks", "target": {"number": t}})).collect::<Vec<_>>(),
        })
    };
    let long = "a".repeat(100);
    let default = Input {
        ledger: ikigai_ledger::Ledger::parse("default").unwrap(),
        may_decide: true,
        labeled: Ok(Labeled {
            items: vec![item(4, "Renew the signing certificate", Some(0), vec![])],
            total: 1,
            unreadable: 0,
        }),
        handbacks: Ok(Labeled {
            items: vec![
                {
                    let mut first = item(1, "Seed the adapter repository", Some(1), vec![3]);
                    first["awaiting"] = json!("dispatcher");
                    first["awaiting_at"] = json!("2026-12-22T09:14:00Z");
                    first["blocking"] = json!(1);
                    first
                },
                {
                    let mut second = item(2, &long, None, vec![]);
                    second["awaiting"] = json!("dispatcher");
                    second
                },
            ],
            total: 2,
            unreadable: 0,
        }),
        // Ledger #5265: a question waiting, whose text tries to inject markup.
        questions: Some(Ok(Labeled {
            total: 1,
            unreadable: 0,
            items: vec![{
                let mut asked = item(5, "Migrate the column", None, vec![]);
                asked["awaiting_at"] = json!("2026-12-26T13:00:00Z");
                asked["comments"] = json!([{"id": "urn:iki:ledger:default:comment:q1", "kind": "question",
                "state": "waiting", "holder": "worker-1", "epoch": 1, "time": "2026-12-26T13:00:00Z",
                "text": "Keep the old column? <script>alert(1)</script>"}]);
                asked
            }],
        })),
    };
    let (inputs, queue) = if rows {
        (
            vec![default],
            QueueInput {
                findings: 12,
                ranks: vec![("first".to_string(), 0), ("second".to_string(), 9)],
                oldest: Some(at("2026-12-20T08:00:00Z")),
                undated: 1,
                roots: 1,
                ..Default::default()
            },
        )
    } else {
        let crew = Input {
            ledger: ikigai_ledger::Ledger::parse("crew").unwrap(),
            may_decide: true,
            labeled: Err(Failure::Unavailable),
            handbacks: Err(Failure::Unavailable),
            questions: None,
        };
        let counting = QueueInput {
            roots: 1,
            counting: 1,
            ..Default::default()
        };
        (vec![default, crew], counting)
    };
    let decision = compose_with_queue(
        at("2026-12-26T14:02:00Z"),
        "needs-person",
        true,
        inputs,
        Some(queue),
    );
    let page = String::from_utf8(shell.to_vec()).expect("the page is text");
    let id = page
        .find("id='decision'")
        .or_else(|| page.find("id=\"decision\""))
        .expect("the decision section");
    let start = page[..id].rfind("<section").expect("its tag");
    let main = page.find("</main>").expect("the main region");
    let close = page[..main]
        .rfind("</section>")
        .expect("the section closes")
        + "</section>".len();
    format!(
        "{}{}{}",
        &page[..start],
        ikigai_gonk::decision::section(&decision, "fixture"),
        &page[close..]
    )
    .into_bytes()
}

fn appended_iri(bytes: &[u8], ledger: &str) -> String {
    let text = String::from_utf8_lossy(bytes);
    let prefix = format!("urn:iki:ledger:{ledger}:item:");
    let id: String = text
        .split(&prefix)
        .nth(1)
        .expect("the append names its item")
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    format!("{prefix}{id}")
}

fn main() {
    let out = PathBuf::from(std::env::args().nth(1).expect("usage: axe_site <out-dir>"));
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .expect("a loopback port");
    let addr = listener.local_addr().expect("its address");
    let config = tempfile::tempdir().expect("a scratch config home");
    let layout = quic::Layout::in_config_home(config.path());
    // Git evidence (#3198): a local clone, never a network read, and the real map resources.
    let repository = config.path().join("repository");
    std::fs::create_dir(&repository).unwrap();
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&repository)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    };
    git(&["init", "-q"]);
    std::fs::write(
        repository.join("example.rs"),
        "// <code> & evidence\nfn main() {}\n",
    )
    .unwrap();
    git(&["add", "example.rs"]);
    git(&["commit", "-qm", "Accessibility fixture"]);
    // Ledger #3721: a harness in the shape a gonk-starter repository carries, and its firing log.
    std::fs::create_dir_all(repository.join(".gonk/harness")).unwrap();
    std::fs::create_dir_all(repository.join(".gonk/state/harness")).unwrap();
    std::fs::write(repository.join(".gonk/harness/harness.ttl"), HARNESS).unwrap();
    std::fs::write(repository.join(".gonk/state/harness/firings.log"), FIRINGS).unwrap();
    // Ledger #3786: a pack that applies to the fixture by its shape, with firings kept outside
    // the tree, and an adoption no line binds, so the page states it.
    std::fs::create_dir_all(repository.join("packs")).unwrap();
    std::fs::write(repository.join("packs/ops.ttl"), PACK).unwrap();
    std::fs::write(
        repository.join(".gonk/harness/harness.ttl"),
        format!("{HARNESS}<> harness:adopts <urn:iki:harness:pack:name:unbound> .\n"),
    )
    .unwrap();
    let pack_firings = config.path().join("pack-firings");
    std::fs::create_dir_all(&pack_firings).unwrap();
    std::fs::write(pack_firings.join("s1.log"), PACK_FIRINGS).unwrap();
    let packs = ikigai_gonk::packs::Config::parse(
        &[],
        &["ops fixture:packs/ops.ttl".to_string()],
        &[format!("ops {}", pack_firings.display())],
        &[("fixture".to_string(), repository.clone())],
        &[],
        config.path(),
    )
    .expect("the fixture's pack");
    // Where the guides are stated, so a guide's page links into browse at its section.
    std::fs::write(
        repository.join("AGENTS.md"),
        "# Agents\n\n## 1. Claim the item before you write\n\nClaim it.\n\n## 3. Reproduce first\n",
    )
    .unwrap();
    let commit = git(&["rev-parse", "HEAD"]);
    let blob = git(&["rev-parse", "HEAD:example.rs"]);
    let graph = ikigai_gonk::browse::Graph::chosen();
    let (store, shared) =
        DurableStore::in_memory_shared_declaring(graph.sharer_writes()).expect("a store");
    // The ledgers' word index, as `main` enrolls it (ledger #4130).
    let store = store
        .with_text_index(ikigai_gonk::text_index::enrollment())
        .expect("the ledgers' word index");
    let browsed = ikigai_gonk::browse::wire(
        vec![("fixture".to_string(), repository.clone())],
        store.shared_writer().expect("the store's writer"),
        None,
        None,
        &graph,
        None,
    );
    let repositories = vec![git_object::Repository {
        name: "fixture".into(),
        dir: repository,
        commit: Some("https://code.example/commit/{sha}".into()),
        blob: Some("https://code.example/blob/{commit}/{path}".into()),
        file: None,
        browse: true,
    }];
    // Headroom's states and trend are in the actual System page axe checks.
    let backups = config.path().join("backups");
    std::fs::create_dir(&backups).unwrap();
    let now = chrono::Utc::now();
    for (day, size_mib) in [(0, 54), (1, 57), (2, 60)] {
        let taken = now - chrono::Duration::days(2 - day);
        let name = format!("gonk-store-{}.nq.gz", taken.format("%Y-%m-%dT%H%M%SZ"));
        std::fs::File::create(backups.join(&name))
            .unwrap()
            .set_len(size_mib * (1 << 20))
            .unwrap();
        let mut meta = serde_json::json!({
            "taken_at_ms": taken.timestamp_millis(),
            "quads": 8_000_000 + day,
            "nquads_bytes": 950_000_000 + day * 10_000_000,
        });
        // Ledger #4837: the newest backup's rehearsal failed, so the System tab's store panel
        // shows its attention sentence and its Rehearsal row to axe.
        if day == 2 {
            let at = (now - chrono::Duration::hours(1)).timestamp_millis() as u64;
            let record = serde_json::json!({
                "result": "failed",
                "class": "restore",
                "at": ikigai_gonk::backup::stamp_iso(at),
                "at_ms": at,
                "took_ms": 4_000,
                "sentence": format!("FAILED: {name} did not restore"),
            });
            meta["rehearsal"] = record.clone();
            std::fs::write(
                backups.join(ikigai_gonk::backup::rehearse::STATE_FILE),
                serde_json::json!({
                    "last": [name, record],
                    "since": 0,
                    "failing": [name, record],
                })
                .to_string(),
            )
            .unwrap();
        }
        std::fs::write(backups.join(format!("{name}.meta.json")), meta.to_string()).unwrap();
    }
    let system = ikigai_gonk::system::System::new(
        config.path().to_path_buf(),
        backups.clone(),
        None,
        store.time_budget(),
    );
    system.set_rehearsing(true);
    // The backup family over the same rotation, so the store panel reads its newest backup
    // and that backup's rehearsal (ledger #4837).
    let backup_family = ikigai_gonk::backup::Backups {
        settings: Arc::new(ikigai_gonk::backup::Settings {
            dir: backups.clone(),
            keep: 5,
            every: None,
            store_path: config.path().join("nonexistent-store"),
            scripts: None,
            rehearse: Some(ikigai_gonk::backup::rehearse::Cadence::Every),
        }),
        jobs: None,
        next: Default::default(),
        dataset: ikigai_gonk::backup::Dataset::new(&store, shared),
    };
    let views = ikigai_gonk::views::Views::new();
    let hub = Arc::new(compose_serving(
        store,
        Some(Arc::new(browsed.space)),
        Vec::new(),
        vec![
            Arc::new(git_object::space("configured", &repositories)),
            Arc::new(system.space()),
        ],
        Some(backup_family),
        None,
        None,
        Some(&views),
    ));
    system.attach(&hub);
    views.start(&hub, Capability::root()).unwrap();
    let saved = ikigai_gonk::views_page::declaration(
        &[ikigai_gonk::views_page::Rule {
            kind: "exact",
            name: "urn:iki:gonk:view:triage".into(),
            target: "urn:iki:gonk:page:ledger:default".into(),
            at: "root",
            original: None,
            filters: [
                ("projects", "work,overlap"),
                ("ledgers", "default"),
                ("labels", "needs-person"),
                ("without", "blocked"),
                ("priority", "1,none"),
                ("status", "open"),
                ("text", ""),
                ("sort", "priority,-number"),
            ]
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect(),
        }],
        8,
    );
    block_on(
        hub.issue(
            Request::new(
                Verb::Sink,
                Iri::parse(ikigai_gonk::views::DECLARATION).unwrap(),
            )
            .with_arg("content", ArgRef::Inline(saved.into_bytes())),
            &Capability::root(),
        ),
    )
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while views.dynamic().status().installs == 0 {
        assert!(
            std::time::Instant::now() < deadline,
            "saved fixture did not bind"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let object_html = block_on(Kernel::issue(
        &hub,
        Request::new(
            Verb::Source,
            Iri::parse(git_object::object_iri("configured", "fixture", &blob)).unwrap(),
        )
        .with_arg("as", ArgRef::Inline(b"text/html".to_vec())),
        &Capability::root(),
    ))
    .unwrap()
    .bytes;
    let checked = block_on(Kernel::issue(
        &hub,
        Request::new(
            Verb::Sink,
            Iri::parse("urn:iki:ledger:append").expect("an IRI"),
        )
        .with_arg(
            "content",
            // Ledger #3344: the body's qualified references link into `crew`, which the site
            // holds, and `nosuch#2` stays text, so axe reads both in every theme. Ledger
            // #3345: the body is Markdown, so axe reads its rendered heading, strikethrough,
            // table, task list and code block, and the links inside them, in every theme too.
            ArgRef::Inline(
                b"An item for the checker to read\n\n# Plan\n\n~~See nothing.~~ See crew#1, \
                  crew #1 and crew:#1, not nosuch#2; and ledger #2.\n\n\
                  | Step | Where |\n|---|---|\n| one | https://example.com/a |\n\n\
                  - [x] done in ledger #2\n- [ ] next, <b>not bold</b>\n\n\
                  ```\nlet x = 1 < 2;\n```"
                    .to_vec(),
            ),
        )
        .with_arg(
            "labels",
            ArgRef::Inline(b"needs-person,book:ikigai".to_vec()),
        )
        .with_arg("kind", ArgRef::Inline(b"urn:example:Task".to_vec())),
        &Capability::root(),
    ))
    .expect("the scratch item");
    // Ledger #3024: item 1 is worked by two agents, one of which reported no turns or tokens,
    // so `item.html` carries the Agent sessions table, "not reported" cells included.
    let checked = appended_iri(&checked.bytes, "default");
    for summary in [
        r#"{"session": "claude-run", "machineName": "lawnboy", "harness": "claude",
                "model": "claude-opus-5-5", "exitStatus": 0, "wallClockMs": 1830000,
                "turns": 41, "toolCalls": 118, "inputTokens": 5120,
                "cachedInputTokens": 880000, "cacheCreationTokens": 64000,
                "outputTokens": 21000}"#,
        r#"{"session": "codex-run", "machineName": "dogcow", "harness": "codex",
                "model": "a-model-with-a-rather-long-name-2026-11", "exitStatus": 1,
                "wallClockMs": 850}"#,
    ] {
        for (action, args) in [
            ("claim", vec![("content", "w1"), ("lease", "1h")]),
            ("comment", vec![("content", "done"), ("handback", "true")]),
        ] {
            let mut request = Request::new(
                Verb::Sink,
                Iri::parse(format!("urn:iki:ledger:{action}")).expect("an IRI"),
            )
            .with_arg("item", ArgRef::Inline(checked.clone().into_bytes()));
            for (name, value) in args {
                request = request.with_arg(name, ArgRef::Inline(value.as_bytes().to_vec()));
            }
            block_on(Kernel::issue(&hub, request, &Capability::root())).expect("a hand-back");
        }
        block_on(Kernel::issue(
            &hub,
            Request::new(
                Verb::Sink,
                Iri::parse(format!("{checked}:sessions")).expect("an IRI"),
            )
            .with_arg("content", ArgRef::Inline(summary.as_bytes().to_vec())),
            &Capability::root(),
        ))
        .expect("a session summary");
    }
    let crew = block_on(Kernel::issue(
        &hub,
        Request::new(
            Verb::Sink,
            Iri::parse("urn:iki:ledger:crew:append").expect("an IRI"),
        )
        .with_arg("content", ArgRef::Inline(b"A crew item".to_vec()))
        .with_arg("labels", ArgRef::Inline(b"crew-label".to_vec())),
        &Capability::root(),
    ))
    .expect("the named-ledger scratch item");
    // Ledger #3195: rows whose badges carry the hub's own facts, so axe reads every one in
    // every theme: an in-flight state held by a claim whose lease has run out, and an item
    // handed back to its dispatcher. Written into the store, because a lease cannot be issued
    // already expired and a scratch site should not sleep to see one end.
    let mut seeded = Vec::new();
    for title in [
        "An item in flight under an expired lease",
        "An item handed back",
    ] {
        let answer = block_on(Kernel::issue(
            &hub,
            Request::new(
                Verb::Sink,
                Iri::parse("urn:iki:ledger:append").expect("an IRI"),
            )
            .with_arg("content", ArgRef::Inline(title.as_bytes().to_vec())),
            &Capability::root(),
        ))
        .expect("a badge scratch item");
        let text = String::from_utf8_lossy(&answer.bytes).into_owned();
        let prefix = "urn:iki:ledger:default:item:";
        let at = text.find(prefix).expect("the append names its item");
        let id: String = text[at + prefix.len()..]
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        seeded.push(format!("{prefix}{id}"));
    }
    let facts = format!(
        "@prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .\n\
         @prefix xsd: <http://www.w3.org/2001/XMLSchema#> .\n\
         <{flying}> ledger:state <urn:iki:ledger:lifecycle:kata-flight:resolving> ; \
         ledger:claimedBy \"w1\" ; ledger:claimKind ledger:machine ; ledger:lease \"30m\" ; \
         ledger:leaseExpires \"2001-01-01T00:00:00.000Z\"^^xsd:dateTime ; ledger:deferred true .\n\
         <{waiting}> ledger:awaiting <urn:iki:ledger:awaiting:dispatcher> .\n",
        flying = seeded[0],
        waiting = seeded[1],
    );
    block_on(Kernel::issue(
        &hub,
        Request::new(
            Verb::Sink,
            Iri::parse("urn:iki:store:load").expect("an IRI"),
        )
        .with_arg("content", ArgRef::Inline(facts.into_bytes()))
        .with_arg("format", ArgRef::Inline(b"text/turtle".to_vec()))
        .with_arg(
            "graph",
            ArgRef::Inline(b"urn:iki:ledger:graph:default".to_vec()),
        ),
        &Capability::root(),
    ))
    .expect("the badge facts");
    // #3197: an outgoing flight plan with live badges, another readable ledger,
    // a self-link and unavailable/external IRIs. #3217: it also blocks the handed-back item
    // (#3), which mirrors of a crew blocker and an unreadable private one block as well, so
    // #3's row carries a blocked badge naming all three and its page an inbound panel.
    let record = block_on(Kernel::issue(
        &hub,
        Request::new(Verb::Sink, Iri::parse("urn:iki:ledger:append").unwrap())
            .with_arg("content", ArgRef::Inline(b"A live flight plan".to_vec()))
            .with_arg("labels", ArgRef::Inline(b"flight-plan".to_vec())),
        &Capability::root(),
    ))
    .expect("the flight plan");
    let record = appended_iri(&record.bytes, "default");
    let crew = appended_iri(&crew.bytes, "crew");
    let links = format!(
        "@prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .\n\
         <{record}> ledger:related <{flying}>, <{waiting}>, <{crew}> ; \
         ledger:parent <{record}> ; ledger:blocks <urn:iki:ledger:private:item:01unreadable>, <{waiting}> ; \
         ledger:about <urn:external:record:abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz>, <urn:git:commit:{commit}>, <urn:git:blob:{blob}> .\n\
         <{waiting}:mirror:blocks:crew> a ledger:Mirror ; ledger:onItem <{waiting}> ; \
         ledger:linkType ledger:blocks ; ledger:mirrorOf <{crew}> ; ledger:linkPresent true ; \
         ledger:subjectOpen true .\n\
         <{waiting}:mirror:blocks:private> a ledger:Mirror ; ledger:onItem <{waiting}> ; \
         ledger:linkType ledger:blocks ; ledger:mirrorOf <urn:iki:ledger:private:item:01unreadable> ; \
         ledger:linkPresent true ; ledger:subjectOpen true .",
        flying = seeded[0], waiting = seeded[1],
    );
    block_on(Kernel::issue(
        &hub,
        Request::new(Verb::Sink, Iri::parse("urn:iki:store:load").unwrap())
            .with_arg("content", ArgRef::Inline(links.into_bytes()))
            .with_arg("format", ArgRef::Inline(b"text/turtle".to_vec()))
            .with_arg(
                "graph",
                ArgRef::Inline(b"urn:iki:ledger:graph:default".to_vec()),
            ),
        &Capability::root(),
    ))
    .expect("the outgoing flight-plan links");
    let closed = block_on(Kernel::issue(
        &hub,
        Request::new(Verb::Sink, Iri::parse("urn:iki:ledger:append").unwrap())
            .with_arg("content", ArgRef::Inline(b"A finished book group".to_vec()))
            .with_arg("labels", ArgRef::Inline(b"book:closed".to_vec())),
        &Capability::root(),
    ))
    .unwrap();
    let closed = appended_iri(&closed.bytes, "default");
    block_on(Kernel::issue(
        &hub,
        Request::new(Verb::Sink, Iri::parse("urn:iki:ledger:close").unwrap())
            .with_arg("item", ArgRef::Inline(closed.into_bytes())),
        &Capability::root(),
    ))
    .unwrap();
    // Exercise the Dashboard count, Doctor list and item gaps in every theme (ledger #4831).
    block_on(Kernel::issue(
        &hub,
        Request::new(
            Verb::Sink,
            Iri::parse("urn:iki:ledger:item:1:condition").unwrap(),
        )
        .with_arg(
            "content",
            ArgRef::Inline(
                br#"
                @prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .
                [] a ledger:Condition ; ledger:requires [
                    <http://www.w3.org/2000/01/rdf-schema#label> "child work" ;
                    ledger:partyLink ledger:parent ; ledger:partyLabel "missing-child"
                ] ."#
                    .to_vec(),
            ),
        ),
        &Capability::root(),
    ))
    .expect("a close condition with no matching child");
    let passkeys = Arc::new(Passkeys::new(layout, addr.port()));
    let face = Arc::new(web::Web {
        hub: Arc::clone(&hub),
        ledgers: vec!["default".to_string(), "crew".to_string()],
        browse_roots: vec!["fixture".to_string()].into(),
        passkeys: Arc::clone(&passkeys),
        // Ledger #365: include deployment CURIE bindings in the browser fixture.
        rules: format!(
            "{}\n{}",
            ikigai_gonk::rules::DEFAULT_RULES,
            r#"
@prefix render: <urn:iki:gonk:render#> .
<urn:example:curie> a render:Rule ; render:matchKind "uri" ;
    render:matchPrefix "https://example.org/vocab#" ; render:curie "example" .
<urn:example:link> a render:Rule ; render:matchKind "uri" ;
    render:matchPrefix "https://example.org/vocab#" ; render:link "/inspect?value={value}" ;
    render:label "Inspect {value}" .
<urn:example:long> a render:Rule ; render:matchKind "uri" ;
    render:matchPrefix "https://example.org/a-deployment-with-a-long-namespace/another-long-segment/vocabulary#" ;
    render:curie "deployment" .
"#
        ).into(),
        queue: ikigai_gonk::config::QueuePolicy::default(),
        epochs: None,
        holder_aliases: Default::default(),
        display: ikigai_gonk::display::Rules::parse(r#"
@prefix d: <urn:iki:gonk:display#> .
<urn:iki:gonk:display-rule:label:book> a d:Rule; d:prefix "book:"; d:badge "outline"; d:order 1; d:counts false; d:group true .
<urn:iki:gonk:display-rule:label:person> a d:Rule; d:label "needs-person"; d:badge "strong"; d:order -5 .
<urn:iki:gonk:display-rule:level:task> a d:Rule; d:level "urn:example:Task"; d:badge "strong" .
<urn:iki:gonk:display-rule:state:filed> a d:Rule; d:state "filed"; d:badge "outline" .
<urn:iki:gonk:display-rule:ledger:default> a d:Rule; d:ledger "default"; d:badge "strong" .
"#).unwrap(),
        page_assets: Default::default(),
        projects: ikigai_gonk::projects::Projects::parse(&[
            "work crew,private".into(), "overlap default,crew".into(), "empty".into(),
            "catalog sample-1,sample-2,sample-3,sample-4,sample-5,sample-6,sample-7".into(),
        ]).expect("fixture projects"),
        toolbox: false,
        // The add-on row (ledger #3279) on every page below.
        faces: vec!["demo".to_string(), "intake".to_string()],
        // The inquiry client's header link, for the fixture's anonymous holder of its token.
        inquiry: Some(inquiry_host::OWNER.to_string()),
        // Ledger #4577: a workspace to draw as a page (`workspace.html` below), in memory.
        workspaces: Some(ikigai_gonk::workspace_store::Versions::in_memory()),
        revs: Default::default(),
        decision: Default::default(),
    });
    let inquiry_host = inquiry_host::Host::open();
    for (layer, id, site, text, received) in [
        (
            inquiry_host::INQUIRY,
            "q1",
            "a.example",
            "Could you speak at our meetup next spring?\nWe are a small group.",
            "2026-11-14T10:00:00.000Z",
        ),
        (
            inquiry_host::SPAM,
            "s1",
            "b.example",
            "Cheap watches, today only",
            "2026-11-14T09:00:00.000Z",
        ),
        (
            inquiry_host::SPAM,
            "s2",
            "a.example",
            "You have won a prize",
            "2026-11-14T08:00:00.000Z",
        ),
        // Ledger #5306: spam on another day, so the spam view's list of days has a link.
        (
            inquiry_host::SPAM,
            "s3",
            "c.example",
            "Win a prize at example dot test",
            "2026-11-12T08:00:00.000Z",
        ),
        // Ledger #4909: one inquiry the holding stage has not judged, so `inquiry-pending.html`
        // carries ikigai-inquiry 0.4.0's "Not yet judged" section and its two buttons.
        (
            inquiry_host::HOLD,
            "h1",
            "c.example",
            "Is this a real question?\nIt arrived from a new sender.",
            "2026-11-14T11:00:00.000Z",
        ),
    ] {
        inquiry_host.arrive(layer, id, site, text, received);
    }
    let inquiry =
        ikigai_gonk::inquiry::Inquiry::new(inquiry_host::OWNER, None, inquiry_host.door("brian"))
            .expect("the inquiry client");
    let http = Arc::new(doors::http_kernel_serving(
        Arc::clone(&hub),
        ikigai_gonk::inquiry::bind(
            ikigai_gonk::layers_view::bind(
                web::space_with(Arc::clone(&face), Arc::new(packs)),
                &face,
                None,
            ),
            &face,
            Some(inquiry),
            Default::default(),
        ),
        Vec::new(),
        None,
    ));
    let door = doors::HttpDoor {
        anonymous: anonymous_http_grants(
            &[
                "default", "crew", "sample-1", "sample-2", "sample-3", "sample-4", "sample-5",
                "sample-6", "sample-7",
            ]
            .map(str::to_string),
        )
        .expect("the anonymous grant")
        .into_iter()
        .chain([
            ikigai_gonk::views::read_grant(),
            ikigai_gonk::views::write_grant(),
            "urn:cap:exec:read:git".to_string(),
            "urn:cap:browse:read:fixture".to_string(),
            // The fixture alone gives the anonymous viewer the operator readout.
            ikigai_gonk::system::CAP_READ.to_string(),
        ])
        // ⚠ The fixture: the real server mints the inquiry tokens for NO anonymous caller.
        .chain(
            [
                ikigai_gonk::inquiry::Token::Read,
                ikigai_gonk::inquiry::Token::Triage,
                // Ledger #5306: Confirm as spam, so `inquiry-confirmed.html` has a row.
                ikigai_gonk::inquiry::Token::Curate,
            ]
            .map(|t| t.iri(inquiry_host::OWNER)),
        )
        .collect(),
        bind: addr,
        passkeys: Some(passkeys),
        public: Vec::new(),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        workspaces: None,
    };
    let edge = doors::edge_config(door.clone());
    let drawn = (Arc::clone(&http), door.anonymous.clone());
    std::thread::spawn(move || {
        runtime.block_on(ikigai_web::serve_with_listener(
            http,
            doors::http_cap(door),
            listener,
            edge,
        ))
    });

    let mut bodies: Vec<(String, &str, Vec<u8>)> = Vec::new();
    for (name, path) in PAGES {
        let (status, body) = get(addr, path);
        assert_eq!(status, 200, "{path}");
        if name == "dashboard.html" {
            let page = std::str::from_utf8(&body).expect("header fixture is UTF-8");
            for group in ["work", "outside", "tool"] {
                assert!(
                    page.contains(&format!("data-group='{group}'")),
                    "missing {group}: {page}"
                );
            }
        }
        bodies.push((name.to_string(), "text/html; charset=utf-8", body));
    }
    // Ledger #5297: the same Dashboard drawn for an owner, so axe sees the Queue badge and
    // all three named groups as well as the anonymous header. The static count answers
    // stand in for the two existing polls; no new request is added to the page.
    let owner_page = block_on(drawn.0.issue(
        Request::new(
            Verb::Source,
            Iri::parse(ikigai_gonk::dashboard::PAGE_IRI).unwrap(),
        ),
        &Capability::root(),
    ))
    .expect("the owner's Dashboard");
    let mut owner_html = String::from_utf8(owner_page.bytes.to_vec()).unwrap();
    // Keep this fixture focused on the shell: the chart has its own axe fixture and may be
    // wider than a phone at 200% text, unrelated to the header's reflow.
    let main = owner_html.find("<main id='main'>").unwrap();
    let end = owner_html[main..].find("</main>").unwrap() + main + "</main>".len();
    owner_html.replace_range(main..end, "<main id='main'><h1>Dashboard</h1></main>");
    for expected in [
        "data-group='work'",
        "data-group='outside'",
        "data-group='tool'",
        "queue-badge",
        "layers-badge",
    ] {
        assert!(
            owner_html.contains(expected),
            "owner header missing {expected}: {owner_html}"
        );
    }
    bodies.push((
        "header-owner.html".to_string(),
        "text/html; charset=utf-8",
        owner_html.into_bytes(),
    ));
    let queue_page = block_on(drawn.0.issue(
        Request::new(
            Verb::Source,
            Iri::parse(ikigai_gonk::queue::QUEUE_IRI).unwrap(),
        ),
        &Capability::root(),
    ))
    .expect("the owner's Queue");
    let mut queue_html = String::from_utf8(queue_page.bytes.to_vec()).unwrap();
    let main = queue_html.find("<main id='main'>").unwrap();
    let end = queue_html[main..].find("</main>").unwrap() + main + "</main>".len();
    queue_html.replace_range(main..end, "<main id='main'><h1>Queue</h1></main>");
    let queue_link = queue_html
        .split("href='/queue'")
        .next()
        .expect("Queue link");
    let queue_link = queue_link.rsplit("<a ").next().expect("Queue anchor");
    assert!(
        queue_link.contains("aria-current='page'"),
        "Queue link: {queue_link}"
    );
    bodies.push((
        "header-owner-queue.html".to_string(),
        "text/html; charset=utf-8",
        queue_html.into_bytes(),
    ));
    bodies.push((
        "queue/depth".to_string(),
        "text/html; charset=utf-8",
        b"<span class='badge-depth count'>12</span>".to_vec(),
    ));
    // Ledger #3695: an action's answer (the view again, the crate's sentence in the status
    // region), then the same press again, answered with the Conflict naming who took it.
    for name in ["inquiry-action.html", "inquiry-conflict.html"] {
        let (status, body) = post(
            addr,
            "/inquiry/view/name/spam/action/name/remove?day=2026-11-14",
            "inquiry=s2",
        );
        assert_eq!(status, 200, "{name}");
        bodies.push((name.to_string(), "text/html; charset=utf-8", body));
    }
    // Ledger #5306: s1 confirmed as spam, then the confirmed view with its row, its message in a
    // disclosure and its Not spam, Remove and Block sender buttons; and the spam view, whose
    // list of days ("Spam waiting, by day") the crate now draws.
    let (status, _) = post(
        addr,
        "/inquiry/view/name/spam/action/name/confirm-spam?day=2026-11-14",
        "inquiry=s1",
    );
    assert_eq!(status, 200, "confirm-spam");
    for (name, path) in [
        ("inquiry-confirmed.html", "/inquiry/view/name/confirmed"),
        (
            "inquiry-spam-days.html",
            "/inquiry/view/name/spam?day=2026-11-13",
        ),
    ] {
        let (status, body) = get(addr, path);
        assert_eq!(status, 200, "{path}");
        if name == "inquiry-confirmed.html" {
            let page = String::from_utf8_lossy(&body);
            assert!(page.contains("confirmed-remove"), "{page}");
        }
        bodies.push((name.to_string(), "text/html; charset=utf-8", body));
    }
    bodies.push((
        "inquiry-unconfigured.html".to_string(),
        "text/html; charset=utf-8",
        unconfigured_inquiry(&face),
    ));
    // Ledger #5269: the decision page with rows and the Queue's row, and with a gap.
    let (status, shell) = get(addr, "/decision");
    assert_eq!(status, 200, "/decision");
    for (name, rows) in [("decision-rows.html", true), ("decision-gap.html", false)] {
        bodies.push((
            name.to_string(),
            "text/html; charset=utf-8",
            decision_fixture(&shell, rows),
        ));
    }
    bodies.extend(tabbed_layers(&face));
    bodies.extend(inquiry_layers(&face, &inquiry_host));
    bodies.push((
        "outage.html".to_string(),
        "text/html; charset=utf-8",
        outage(&face),
    ));
    // Used bindings are visible once each, including a linked CURIE; the long namespace
    // exercises legend wrapping at phone width in the CI axe job.
    let query = "SELECT ?value WHERE { VALUES ?value { <https://example.org/vocab#open> <https://example.org/vocab#closed> <https://example.org/a-deployment-with-a-long-namespace/another-long-segment/vocabulary#ready> <https://ikigai-rs.dev/ns/ledger#open> } }";
    let (status, body) = get(
        addr,
        &format!("/sparql?query={}", ikigai_fn::html::url_segment(query)),
    );
    assert_eq!(status, 200, "the CURIE fixture");
    bodies.push((
        "sparql-curies.html".into(),
        "text/html; charset=utf-8",
        body,
    ));
    // The local object fragment in the same page shell and shared tokens as the item.
    let (_, shell) = get(addr, "/l/default/item/1");
    let object_page = String::from_utf8(shell).unwrap().replace(
        "</main>",
        &format!("{}</main>", String::from_utf8(object_html).unwrap()),
    );
    bodies.push((
        "git-object.html".into(),
        "text/html; charset=utf-8",
        object_page.into_bytes(),
    ));
    // Independently loaded whole-match counts. The route is also exported so CI's
    // static server can answer the pages' lazy request (queries do not change a11y).
    for (name, path) in [
        ("l/default/facet", "/l/default/facet"),
        ("l/crew/facet", "/l/crew/facet"),
        (
            "union-facet.fragment",
            "/l/default/facet?ledgers=default,crew",
        ),
        ("facet.fragment", "/l/default/facet"),
        ("facet-empty.fragment", "/l/default/facet?labels=missing"),
        ("facet-page.html", "/l/default/facet?page=true"),
    ] {
        let (status, body) = get(addr, path);
        assert_eq!(status, 200, "{path}");
        bodies.push((name.to_string(), "text/html; charset=utf-8", body));
    }
    let (status, headroom) = get(addr, "/dashboard/part/headroom");
    assert_eq!(status, 200, "live headroom fixture");
    let headroom_text = std::str::from_utf8(&headroom).unwrap();
    assert!(headroom_text.contains("act now (93.8%)"), "{headroom_text}");
    assert!(
        headroom_text.contains("estimate from 3 backups"),
        "{headroom_text}"
    );
    bodies.push((
        "dashboard/part/headroom".into(),
        "text/html; charset=utf-8",
        headroom,
    ));
    // Ledger #4837: the store panel with a failed rehearsal, as the System page fetches it.
    let (status, store_part) = get(addr, "/dashboard/part/store");
    assert_eq!(status, 200, "the store panel fixture");
    let store_text = std::str::from_utf8(&store_part).unwrap();
    assert!(
        store_text.contains("the last rehearsal of a scheduled backup failed 1h"),
        "{store_text}"
    );
    assert!(
        store_text.contains("<dt>Rehearsal</dt><dd>Failed 1h"),
        "{store_text}"
    );
    bodies.push((
        "dashboard/part/store".into(),
        "text/html; charset=utf-8",
        store_part,
    ));
    for (name, media) in FILES {
        let (status, body) = get(addr, &format!("/{name}"));
        assert_eq!(status, 200, "/{name}");
        bodies.push((name.to_string(), media, body));
    }
    // A face's page in gonk's bar (ledger #3279), framed by the code that frames a served one.
    let roster = ["demo".to_string(), "intake".to_string()];
    let framed = ikigai_gonk::face_frame::Frame::new("demo", &roster)
        .apply(
            b"<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
              <title>Demo add-on</title></head><body><main><h1>Demo add-on</h1>\
              <p>A deployment's own page.</p></main></body></html>",
        )
        .expect("the fixture has a body tag");
    bodies.push((
        "face-demo.html".to_string(),
        "text/html; charset=utf-8",
        framed,
    ));
    // Ledger #4577: a workspace as a page, as a signed-in person's browser shows it once
    // `web/workspace.js` has fetched it signed (a static site has no sign-in: the fixture's
    // root capability only saves the workspace, and the page is drawn under the owner's scoped
    // workspace read, the anonymous grants plus `urn:cap:ui:workspace:read:person:urn:person:axe`;
    // the shell over the workspace, its panes the contact lenses), with the shell's artifacts at
    // the paths it links them.
    bodies.push((
        "workspace.html".to_string(),
        "text/html; charset=utf-8",
        workspace_page(&drawn.0, &drawn.1),
    ));
    for (name, media) in [
        ("ui/base.css", "text/css"),
        ("ui/scene-renderer.js", "text/javascript"),
        ("ui/tokens.css", "text/css"),
        ("ui/shell.js", "text/javascript"),
        ("ui/htmx", "text/javascript"),
        ("static/workspace.js", "text/javascript"),
    ] {
        let (status, body) = get(addr, &format!("/{name}"));
        assert_eq!(status, 200, "/{name}");
        bodies.push((name.to_string(), media, body));
    }
    // A browser asks for one on every first load; the checker fails on a 404 in the console.
    bodies.push(("favicon.ico".to_string(), "image/x-icon", Vec::new()));
    // Ledger #3841: every page names its session answer, and the shell reads it on load. The
    // server's own anonymous answer (`{}`, "nothing changes") is exported, so CI's static
    // server answers it as gonk does.
    let (status, body) = get(addr, "/auth/session");
    assert_eq!(status, 200, "/auth/session");
    assert_eq!(body, b"{}", "the anonymous session answer");
    bodies.push(("auth/session".to_string(), "application/json", body));
    let files: Vec<(&str, &str, &[u8])> = bodies
        .iter()
        .map(|(name, media, body)| (name.as_str(), *media, body.as_slice()))
        .collect();
    ikigai_ui::testkit::site::write(&out, &files).expect("the site");
    println!("{} pages in {}", PAGES.len(), out.display());
}

/// The workspace page (ledger #4577) for a workspace saved in the fixture's store: the page
/// `GET /workspace/{+iri}` answers its owner's signed read, drawn under the fixture's anonymous
/// grant and the owner's workspace read (`urn:cap:ui:workspace:read:person:{owner}`). Like a
/// person's session, it holds no read of the example graph, so the panes say that it is withheld.
fn workspace_page(http: &Kernel, anonymous: &[String]) -> Vec<u8> {
    let ws = "urn:iki:ui:workspace:person:urn:person:axe:name:desk";
    let atom = r#"{"label":"Axe desk","layout":{"split":"row","children":[{"share":400,"pane":"a"},{"share":600,"pane":"b"}]},"panes":{"a":{"label":"First pane","content":"lens:contact-graph:resource:urn:iki:ui:example:graph:contact"},"b":{"label":"Second pane","content":"lens:contact-list:resource:urn:iki:ui:example:graph:contact"}}}"#;
    block_on(
        http.issue(
            Request::new(Verb::Sink, Iri::parse(ws).expect("an IRI"))
                .with_arg("content", ArgRef::Inline(atom.as_bytes().to_vec())),
            &Capability::root(),
        ),
    )
    .expect("the workspace saves");
    let owner = Capability::scoped(anonymous.iter().cloned().chain([format!(
        "{}urn:person:axe",
        ikigai_gonk::workspace_store::READ
    )]));
    let page = block_on(http.issue(
        Request::new(
            Verb::Source,
            Iri::parse(format!("urn:iki:gonk:ui:door:page:workspace:{ws}")).expect("an IRI"),
        ),
        &owner,
    ))
    .expect("the workspace page");
    let html = page.bytes.to_vec();
    let text = String::from_utf8_lossy(&html);
    assert!(
        text.contains("Second pane") && !text.contains("data-workspace-pending"),
        "the workspace drawn, not the note: {text}"
    );
    html
}
