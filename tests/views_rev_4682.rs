//! Ledger [#4682](http://localhost:1062/l/default/item/4682), group 4: the Views page's revision
//! token (`/rev/views`) and a named view's redraw.
//!
//! - [`a_save_elsewhere_moves_the_views_token`]: a declaration written through its own `Sink` (as
//!   another browser's save or the socket writes one) moves the token, once bound; with no change
//!   it stands; a caller without the views' read grant gets a token that moves for nothing it
//!   may not read.
//! - [`a_named_view_of_the_ledger_page_is_wired_to_its_ledger_token`] (a source check).

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, DynamicStatus, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::views::{self, Views, DECLARATION};
use ikigai_gonk::{doors, identity::Passkeys, quic, web};
use ikigai_store::DurableStore;

const DECLARED: &str = "@prefix ik: <https://ikigai-rs.dev/ns#> .\n\
     @prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .\n\n\
     <urn:ikigai:space:_:1> a ik:Alias ;\n    ik:maxHops 8 ;\n    \
     ik:rewrites <urn:ikigai:space:_:1:rule:1> ;\n    ik:space <urn:ikigai:space:_:2> .\n\n\
     <urn:ikigai:space:_:1:rule:1> a ik:RewriteRule ;\n    ik:ruleKind \"exact\" ;\n    \
     ik:logical \"urn:iki:gonk:view:open\" ;\n    \
     ik:canonical \"urn:iki:ledger:default:items\" ;\n    ik:resolveAt \"root\" .\n\n\
     <urn:ikigai:space:_:2> a ik:EndpointSpace ; ik:doors rdf:nil .\n";

fn wait_for(views: &Views, done: impl Fn(&DynamicStatus) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(&views.dynamic().status()) {
        assert!(Instant::now() < deadline, "the views never bound");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn token(http: &Kernel, cap: &Capability) -> String {
    let ask = Request::new(
        Verb::Source,
        Iri::parse("urn:iki:gonk:fragment:rev:views").unwrap(),
    );
    let html = String::from_utf8(block_on(http.issue(ask, cap)).unwrap().bytes).unwrap();
    assert!(html.contains("data-every=\"15\""), "{html}");
    let start = html.find("data-rev=\"").expect("a data-rev") + "data-rev=\"".len();
    let end = start + html[start..].find('"').unwrap();
    html[start..end].to_string()
}

#[test]
fn a_save_elsewhere_moves_the_views_token() {
    let views = Views::new();
    let hub = Arc::new(ikigai_gonk::compose_serving(
        DurableStore::in_memory().unwrap(),
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        None,
        Some(&views),
    ));
    views.start(&hub, Capability::root()).unwrap();
    wait_for(&views, |status| status.refusal.is_some());
    let config = tempfile::tempdir().unwrap();
    let face = Arc::new(web::Web {
        hub: Arc::clone(&hub),
        ledgers: vec!["default".to_string()],
        browse_roots: Vec::new().into(),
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
        workspaces: None,
        revs: Default::default(),
        decision: Default::default(),
    });
    let http = doors::http_kernel(Arc::clone(&hub), web::space(face));
    let mut grants = grants_for("default", Authority::Read).unwrap();
    grants.push(views::read_grant());
    let operator = Capability::scoped(grants);
    let outsider = Capability::scoped(grants_for("default", Authority::Read).unwrap());

    let first = token(&http, &operator);
    assert_eq!(first, token(&http, &operator), "no change, no news");

    let write = Request::new(Verb::Sink, Iri::parse(DECLARATION).unwrap())
        .with_arg("content", ArgRef::Inline(DECLARED.as_bytes().to_vec()));
    block_on(hub.issue(write, &Capability::root())).expect("the declaration is written");
    wait_for(&views, |status| status.installs >= 1);
    let saved = token(&http, &operator);
    assert_ne!(first, saved, "a save elsewhere is news");
    assert_eq!(saved, token(&http, &operator), "and then it stands");
    // The declaration is read under the caller's grant: once there is one, a reader without
    // the views' read grant digests a refusal where the operator digests its text.
    assert_ne!(
        saved,
        token(&http, &outsider),
        "a reader without the views' read grant is not answered the operator's token"
    );
}

/// ⚠ A source check: the ledger page's part names its token, so a named view of it polls that
/// token and is redrawn from the view's own address; the Views page's part and route.
#[test]
fn a_named_view_of_the_ledger_page_is_wired_to_its_ledger_token() {
    const XSL: &str = include_str!("../web/gonk.xsl");
    for part in [
        "<xsl:attribute name=\"data-rev-src\">/l/<xsl:value-of select=\"@ledger\"/>/rev</xsl:attribute>",
        "<section id=\"views\" class=\"panel views\" aria-labelledby=\"views-title\">",
    ] {
        assert!(XSL.contains(part), "web/gonk.xsl: {part}");
    }
    const JS: &str = include_str!("../web/gonk.js");
    for wired in [
        "const VIEWS_ROUTE = /^\\/views\\/?$/;",
        "const NAMED_VIEW_ROUTE = /^\\/view\\/[^/]+\\/?$/;",
        "const elt = document.querySelector(\"[data-rev-src][id]\");",
        "return { elt, id: elt.id, rev: src, url: location.pathname + location.search };",
        "return { elt, id: \"views\", rev: \"/rev/views\", url: location.pathname + location.search };",
    ] {
        assert!(JS.contains(wired), "web/gonk.js: {wired}");
    }
}
