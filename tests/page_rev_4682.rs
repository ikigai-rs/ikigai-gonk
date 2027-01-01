//! Ledger [#4682](http://localhost:1062/l/default/item/4682): a ledger's revision token, the
//! Queue's `data-rev` generalized to the ledger and item pages.
//!
//! - [`a_write_through_the_kernel_moves_the_token`]: a filing and a comment made through the
//!   hub (as the CLI, another browser or a worker would) each change what `/l/{L}/rev` answers.
//! - [`an_idle_poll_asks_the_store_nothing`]: a poll that finds no change renders no list and
//!   issues no store or ledger read at all: the token is a counter in memory (ledger #5080).
//! - [`a_reader_without_the_ledger_is_refused`].
//! - Stage 2: [`the_ledgers_other_views_learn_of_a_close_and_a_label`] (the lifecycle, doctor
//!   and label-group pages poll the same token) and [`measure_one_poll_on_4700_items`]
//!   (`#[ignore]`, run by hand for the cost the PR reports).

use std::sync::{Arc, Mutex};

use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, TraceEvent, Tracer, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_store::DurableStore;

#[derive(Default)]
struct Collect(Mutex<Vec<TraceEvent>>);

impl Tracer for Collect {
    fn record(&self, event: TraceEvent) {
        self.0.lock().unwrap().push(event);
    }
}

fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).expect("a test IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

fn served(
    items: usize,
) -> (
    tokio::runtime::Runtime,
    Arc<Kernel>,
    Kernel,
    tempfile::TempDir,
) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let config = tempfile::tempdir().unwrap();
    let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
    for n in 0..items {
        write(
            &runtime,
            &hub,
            "urn:iki:ledger:append",
            &[("content", &format!("item {n}"))],
        );
    }
    let face = Arc::new(web::Web {
        hub: Arc::clone(&hub),
        ledgers: vec!["default".to_string()],
        browse_roots: Vec::new().into(),
        passkeys: Arc::new(Passkeys::new(
            quic::Layout::in_config_home(config.path()),
            1,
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
    (runtime, hub, http, config)
}

fn write(runtime: &tokio::runtime::Runtime, hub: &Kernel, iri: &str, args: &[(&str, &str)]) {
    runtime
        .block_on(hub.issue(request(Verb::Sink, iri, args), &Capability::root()))
        .expect("a write through the hub");
}

fn reader() -> Capability {
    Capability::scoped(grants_for("default", Authority::Read).unwrap())
}

/// What `/l/default/rev` answers a reader: the token in its `data-rev`.
fn rev(runtime: &tokio::runtime::Runtime, http: &Kernel) -> String {
    let answer = runtime
        .block_on(http.issue(
            request(
                Verb::Source,
                "urn:iki:gonk:fragment:rev:ledger:default",
                &[],
            ),
            &reader(),
        ))
        .expect("the token answers a reader");
    let html = String::from_utf8(answer.bytes).unwrap();
    let start = html.find("data-rev=\"").expect("a data-rev") + "data-rev=\"".len();
    let end = start + html[start..].find('"').unwrap();
    assert!(
        html.contains("data-every=\"15\""),
        "the answer says its cadence: {html}"
    );
    html[start..end].to_string()
}

#[test]
fn a_write_through_the_kernel_moves_the_token() {
    let (runtime, hub, http, _config) = served(3);
    let first = rev(&runtime, &http);
    assert_eq!(first, rev(&runtime, &http), "no write, no news");
    write(
        &runtime,
        &hub,
        "urn:iki:ledger:append",
        &[("content", "filed elsewhere")],
    );
    let filed = rev(&runtime, &http);
    assert_ne!(first, filed, "a new item is news");
    write(
        &runtime,
        &hub,
        "urn:iki:ledger:comment",
        &[("item", "1"), ("content", "seen elsewhere")],
    );
    let commented = rev(&runtime, &http);
    assert_ne!(filed, commented, "a comment is news");
    // The token is `{epoch}.{counter}` (ledger #5080): one epoch for the process, a counter
    // that moved for each write.
    let (epoch, _) = commented.split_once('.').expect("{epoch}.{counter}");
    assert_eq!(epoch.len(), 16, "a 64-bit epoch: {commented}");
    assert!(commented.starts_with(&format!("{epoch}.")) && first.starts_with(&format!("{epoch}.")));
}

#[test]
fn ledger_list_carries_the_revision_from_before_its_reads() {
    let (runtime, hub, http, _config) = served(1);
    let answer = runtime
        .block_on(http.issue(
            request(Verb::Source, "urn:iki:gonk:page:ledger:default", &[]),
            &reader(),
        ))
        .unwrap();
    let page = String::from_utf8(answer.bytes).unwrap();
    let drawn = page
        .split("data-rev-at='")
        .nth(1)
        .unwrap()
        .split('\'')
        .next()
        .unwrap();
    write(
        &runtime,
        &hub,
        "urn:iki:ledger:append",
        &[("content", "between reads")],
    );
    assert_ne!(drawn, rev(&runtime, &http));
}

#[test]
fn an_idle_poll_asks_the_store_nothing() {
    let (runtime, hub, http, _config) = served(25);
    rev(&runtime, &http);
    let trace = Arc::new(Collect::default());
    hub.set_tracer(trace.clone());
    rev(&runtime, &http);
    hub.clear_tracer();
    let events = std::mem::take(&mut *trace.0.lock().unwrap());
    let store: Vec<_> = events
        .iter()
        .filter(|e| e.target.starts_with("urn:iki:store:"))
        .map(|e| e.target.clone())
        .collect();
    assert!(
        store.is_empty(),
        "an idle poll queried the store: {store:?}"
    );
    // The token comes from the in-memory counter (ledger #5080): no ledger read at all,
    // cached or not.
    let ledger: Vec<_> = events
        .iter()
        .filter(|e| e.target.starts_with("urn:iki:ledger:"))
        .map(|e| (e.target.clone(), e.cache_hit))
        .collect();
    assert!(
        ledger.is_empty(),
        "an idle poll read the ledger: {ledger:?}"
    );
}

#[test]
fn a_reader_without_the_ledger_is_refused() {
    let (runtime, _hub, http, _config) = served(1);
    let other = Capability::scoped(grants_for("other", Authority::Read).unwrap());
    assert!(runtime
        .block_on(http.issue(
            request(
                Verb::Source,
                "urn:iki:gonk:fragment:rev:ledger:default",
                &[]
            ),
            &other,
        ))
        .is_err());
}

/// ⚠ A source check, not a browser run: the ledger and item pages' redraw is wired to the
/// Queue's mid-decision hold, says the hold once, and keeps the scroll position.
#[test]
fn the_page_redraw_holds_for_a_decision_in_progress() {
    const JS: &str = include_str!("../web/gonk.js");
    for wired in [
        // The Queue's hold, apart from focus, which `pageBusy` weighs itself (rework 2 of
        // ledger #5265: a hold over typed text ends when the text is cleared).
        "if (changedInside(part.elt)) return true;",
        "if (typedInside(part)) return true;",
        // Against what the server drew: the item's edit form draws its body box full.
        "(t) => t.value !== t.defaultValue",
        // Ledger #5265: a text box's unsent text holds too, and the item's page says so in its
        // own words.
        "f.value !== f.defaultValue",
        "querySelectorAll(\"input, textarea\"), unsent)",
        "if (!pageHeld) announce(heldWords(part));",
        "\"New changes to this page are waiting.",
        "\"This item changed. The new version shows when you send or clear what you typed.\"",
        "\"This item changed. The new version shows when you leave the form.\"",
        "if (pageRev === null) {",
        "if (rev === pageRev && !pageVerify) return;",
        "if (!next || !now || now.elt !== part.elt || pageBusy(now)) {",
        "window.scrollTo(x, y);",
        "if (document.hidden || liveRemembered()) {",
        "document.addEventListener(\"focusout\", pageRetry);",
    ] {
        assert!(JS.contains(wired), "web/gonk.js: {wired}");
    }
}

/// Stage 2: the lifecycle, doctor and label-group pages show the same ledger's states and
/// labels, so they poll the same token. A close (a state count) and a label (a group) made
/// elsewhere each move it, and each page carries the part the redraw takes out of it.
#[test]
fn the_ledgers_other_views_learn_of_a_close_and_a_label() {
    let (runtime, hub, http, _config) = served(3);
    let first = rev(&runtime, &http);
    std::thread::sleep(std::time::Duration::from_millis(5));
    write(&runtime, &hub, "urn:iki:ledger:close", &[("item", "2")]);
    let closed = rev(&runtime, &http);
    assert_ne!(first, closed, "a close moves the lifecycle's counts: news");
    std::thread::sleep(std::time::Duration::from_millis(5));
    write(
        &runtime,
        &hub,
        "urn:iki:ledger:label",
        &[("item", "3"), ("content", "urgent")],
    );
    let labeled = rev(&runtime, &http);
    assert_ne!(closed, labeled, "a label moves a group: news");

    const XSL: &str = include_str!("../web/gonk.xsl");
    // The part each page's redraw takes out of the page it fetches.
    for part in [
        "<section id=\"lifecycle\" class=\"panel lifecycle\"",
        "<section id=\"doctor\" class=\"panel doctor\"",
        "<section class=\"panel\" id=\"group-page\"",
    ] {
        assert!(XSL.contains(part), "web/gonk.xsl: {part}");
    }

    const JS: &str = include_str!("../web/gonk.js");
    for wired in [
        "const VIEW_ROUTE = /^\\/l\\/([a-z0-9_-]+)\\/(lifecycle|doctor|facet|group\\/label\\/[^/]+)\\/?$/;",
        "const VIEW_PART = { lifecycle: \"lifecycle\", doctor: \"doctor\", facet: \"listing-facet\" };",
        "const id = VIEW_PART[v[2]] || \"group-page\";",
        "rev: \"/l/\" + v[1] + \"/rev\", url: location.pathname + location.search",
    ] {
        assert!(JS.contains(wired), "web/gonk.js: {wired}");
    }
}

/// The cost of one poll of `/l/default/rev` on a ledger of 4,700 items: cold, idle, and the
/// first poll after a write. Run by hand:
/// `cargo test --release --test page_rev_4682 measure -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, run by hand for the PR's numbers"]
fn measure_one_poll_on_4700_items() {
    let (runtime, hub, http, _config) = served(4700);
    let trace = Arc::new(Collect::default());
    let timed = |label: &str| {
        hub.set_tracer(trace.clone());
        let start = std::time::Instant::now();
        rev(&runtime, &http);
        let took = start.elapsed();
        hub.clear_tracer();
        let events = std::mem::take(&mut *trace.0.lock().unwrap());
        let store = events
            .iter()
            .filter(|e| e.target.starts_with("urn:iki:store:"))
            .count();
        let renders = events
            .iter()
            .filter(|e| e.target.contains("xslt") || e.target.contains("transform"))
            .count();
        println!("{label}: {took:?}, {store} store requests, {renders} renders");
        (store, renders)
    };
    timed("cold");
    for _ in 0..3 {
        assert_eq!(
            timed("idle"),
            (0, 0),
            "an idle poll reads and renders nothing"
        );
    }
    write(
        &runtime,
        &hub,
        "urn:iki:ledger:append",
        &[("content", "filed elsewhere")],
    );
    timed("after a write");
    assert_eq!(timed("idle again"), (0, 0));
}

// ------------------------------------------------- stage 3: the index and the stalled claims

/// What `/rev/ledgers` or `/rev/stalled` answers `cap`.
fn aggregate(
    runtime: &tokio::runtime::Runtime,
    http: &Kernel,
    iri: &str,
    cap: &Capability,
) -> String {
    let answer = runtime
        .block_on(http.issue(request(Verb::Source, iri, &[]), cap))
        .expect("the aggregate token answers");
    let html = String::from_utf8(answer.bytes).unwrap();
    let start = html.find("data-rev=\"").expect("a data-rev") + "data-rev=\"".len();
    let end = start + html[start..].find('"').unwrap();
    html[start..end].to_string()
}

const INDEX: &str = "urn:iki:gonk:fragment:rev:ledgers";
const STALLED: &str = "urn:iki:gonk:fragment:rev:stalled";

#[test]
fn a_write_through_the_kernel_moves_the_index_and_stalled_tokens() {
    let (runtime, hub, http, _config) = served(2);
    for iri in [INDEX, STALLED] {
        let first = aggregate(&runtime, &http, iri, &reader());
        assert_eq!(
            first,
            aggregate(&runtime, &http, iri, &reader()),
            "no write, no news"
        );
        assert!(
            first.starts_with("default="),
            "names the ledger it joins: {first}"
        );
        write(
            &runtime,
            &hub,
            "urn:iki:ledger:append",
            &[("content", "elsewhere")],
        );
        assert_ne!(
            first,
            aggregate(&runtime, &http, iri, &reader()),
            "{iri}: a filing is news"
        );
    }
}

#[test]
fn the_index_token_holds_only_the_ledgers_the_reader_may_read() {
    let (runtime, _hub, http, _config) = served(2);
    let other = Capability::scoped(grants_for("other", Authority::Read).unwrap());
    let theirs = aggregate(&runtime, &http, INDEX, &other);
    assert!(
        !theirs.contains("default"),
        "a reader of `other` learns nothing of default: {theirs}"
    );
}

#[test]
fn an_idle_index_poll_asks_the_store_nothing() {
    let (runtime, hub, http, _config) = served(25);
    for iri in [INDEX, STALLED] {
        aggregate(&runtime, &http, iri, &reader());
        let trace = Arc::new(Collect::default());
        hub.set_tracer(trace.clone());
        aggregate(&runtime, &http, iri, &reader());
        hub.clear_tracer();
        let events = std::mem::take(&mut *trace.0.lock().unwrap());
        let store: Vec<_> = events
            .iter()
            .filter(|e| e.target.starts_with("urn:iki:store:"))
            .map(|e| e.target.clone())
            .collect();
        assert!(
            store.is_empty(),
            "{iri}: an idle poll queried the store: {store:?}"
        );
    }
}

/// ⚠ A source check, not a browser run: the part each page's redraw takes, and the wiring.
#[test]
fn the_index_and_stalled_pages_are_wired_to_the_same_redraw() {
    const XSL: &str = include_str!("../web/gonk.xsl");
    assert!(XSL.contains("<section id=\"ledgers-index\" class=\"panel ledgers-index\""));
    const JS: &str = include_str!("../web/gonk.js");
    for wired in [
        "const AGGREGATE_ROUTE = /^\\/(l|dashboard\\/stalled)\\/?$/;",
        "rev: stalled ? \"/rev/stalled\" : \"/rev/ledgers\"",
        "const id = stalled ? \"dashboard-panel-stalled\" : \"ledgers-index\";",
    ] {
        assert!(JS.contains(wired), "web/gonk.js: {wired}");
    }
}

/// ★ A lease running out is not a write: no ledger stamp moves, so the index half of the stalled
/// token stands still, and only the stalled rows themselves can tell the page. Claim with a
/// short lease, read, wait past it with no write, read again: it moved; a third read is still.
#[test]
fn a_lease_lapsing_with_no_write_moves_the_stalled_token() {
    let (runtime, hub, http, _config) = served(2);
    write(
        &runtime,
        &hub,
        "urn:iki:ledger:default:claim",
        &[("item", "1"), ("content", "worker-1"), ("lease", "1s")],
    );
    let live = aggregate(&runtime, &http, STALLED, &reader());
    let live_index = aggregate(&runtime, &http, INDEX, &reader());
    std::thread::sleep(std::time::Duration::from_millis(1600));
    let lapsed = aggregate(&runtime, &http, STALLED, &reader());
    assert_ne!(live, lapsed, "a lapsed lease is news with no write");
    assert_eq!(
        live_index,
        aggregate(&runtime, &http, INDEX, &reader()),
        "the index half did not move: only the stalled rows can have"
    );
    assert!(lapsed.contains("|default#1:"), "the row is in it: {lapsed}");
    assert_eq!(
        lapsed,
        aggregate(&runtime, &http, STALLED, &reader()),
        "no change after that, no news"
    );
}

/// ⚠ A source check: a Dashboard tab switch restarts the poll, a redraw keeps the tab panel's
/// script-given role, and an index with nothing to show is redrawn as the page's own content.
#[test]
fn the_tab_switch_restarts_the_poll_and_a_redraw_keeps_the_panel_role() {
    const JS: &str = include_str!("../web/gonk.js");
    for wired in [
        "    pageRestart();\n  }",
        "function pageRestart(seen = null) {",
        "if (gen !== pageGen) return;",
        "const role = part.elt.getAttribute(\"role\");",
        "next.setAttribute(\"role\", role);",
        "if (!next && part.aggregate) {",
        "part.elt.replaceWith(...drawn);",
    ] {
        assert!(JS.contains(wired), "web/gonk.js: {wired}");
    }
}

// ------------------------------------------------------------------- group 2: the facet counts

/// ★ The facet counts are asked again whenever their list is redrawn. On the ledger page they
/// are inside `#ledger`, and the items fragment its redraw fetches carries their placeholder,
/// which asks on load; the counts it had stay on screen, inert, until the new ones arrive, and
/// their arrival is not said a second time. Their own page polls the ledger token, part
/// `#listing-facet`. A label made elsewhere moves that token (stage 2's test); this holds the
/// wiring.
#[test]
fn the_facet_counts_are_asked_again_when_their_list_is_redrawn() {
    let (runtime, _hub, http, _config) = served(2);
    let fragment = runtime
        .block_on(http.issue(
            request(Verb::Source, "urn:iki:gonk:fragment:items:default", &[]),
            &reader(),
        ))
        .expect("the items fragment answers a reader");
    let fragment = String::from_utf8(fragment.bytes).unwrap();
    // The page's markup is serialized with single quotes and attributes in name order.
    let section = fragment
        .find("<section class='ledger' data-rev-at='")
        .expect("the redraw's part, which names its draw-time token");
    assert!(fragment[section..].contains("data-rev-src='/l/default/rev' id='ledger'>"));
    let asks = fragment
        .find("id='listing-facet'")
        .expect("the counts' placeholder");
    let tag = &fragment[fragment[..asks].rfind('<').unwrap()..];
    let tag = &tag[..tag.find('>').unwrap()];
    assert!(
        tag.contains("hx-trigger='load'") && !tag.contains("data-loaded"),
        "the placeholder asks on load: {tag}"
    );
    assert!(
        section < asks,
        "the placeholder is inside the part a redraw takes"
    );

    const JS: &str = include_str!("../web/gonk.js");
    for wired in [
        "const had = part.elt.querySelector(\"#listing-facet[data-loaded]\");",
        "asks.replaceChildren(...Array.from(had.childNodes));",
        "asks.inert = true;",
        "if (!facetQuiet) announce(\"Labels and priority counts loaded.\");",
        "if (window.htmx) window.htmx.process(elt);",
    ] {
        assert!(JS.contains(wired), "web/gonk.js: {wired}");
    }
}

// ------------------------------------------------- group 6: the Feeds page and the inquiry

/// ⚠ A source check: the Feeds page and the inquiry client's pages poll the layers' tokens
/// (`/rev/feed`, `/rev/inquiry`; their movement is tested in `feeds_3285.rs`) and redraw their
/// one part.
#[test]
fn the_feed_and_inquiry_pages_are_wired_to_the_same_redraw() {
    const XSL: &str = include_str!("../web/gonk.xsl");
    for part in [
        "<section id=\"feeds\" class=\"panel layers\" aria-labelledby=\"feeds-title\">",
        "<section id=\"inquiry\" class=\"panel inquiry\" aria-labelledby=\"inquiry-title\">",
    ] {
        assert!(XSL.contains(part), "web/gonk.xsl: {part}");
    }
    const JS: &str = include_str!("../web/gonk.js");
    for wired in [
        "const LAYER_ROUTE = /^\\/(feed|inquiry(?:\\/view\\/name\\/(?:pending|spam|confirmed))?)\\/?$/;",
        "rev: l[1] === \"feed\" ? \"/rev/feed\" : \"/rev/inquiry\"",
    ] {
        assert!(JS.contains(wired), "web/gonk.js: {wired}");
    }
}
