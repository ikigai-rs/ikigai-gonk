//! `ikigai-conformance` over the kernel this binary serves — and over a door onto it.
//!
//! # The walk is scoped to gonk's OWN endpoints (`Suite::own`)
//!
//! Most of what gonk serves is `ikigai-store`'s (thirteen resources) or `ikigai-ledger`'s
//! (twenty-two), and each of those crates walks its own suite. gonk's own are the five hub
//! resources ([`HUB_IDS`]) and the HTTP door's pages ([`WEB_IDS`]), so each walk here names
//! them with `Suite::own` and pins what it left out, `report.declared.inherited`, EXACTLY:
//! a dependency that quietly gains an endpoint turns the test red instead of joining the
//! inherited pile unseen (conformance 0.8, ledger #328). What else is gonk's to get wrong is
//! the composition and the doors, so this file checks exactly those:
//!
//! - [`the_served_catalog_is_exactly_the_store_and_the_ledger`] — linkage-gating as a
//!   machine-checked fact: a dependency bump that puts one more resource behind the ports is
//!   a red test, and so is one that silently binds one fewer.
//! - [`the_hub_conforms`] — the suite over [`ikigai_gonk::compose`], the function `main`
//!   calls, walking gonk's own resources.
//! - [`a_door_kernel_conforms_like_the_hub`] — the same walk through
//!   [`ikigai_gonk::doors::door_kernel`], which is what the socket and QUIC transports
//!   actually serve. A forwarding space that lost a contract, a verb or a declared
//!   capability would be clean on the hub and dirty here.
//! - [`every_entry_answers_meta_in_json_through_a_door`] — a mounting client reads every
//!   contract through the JSON Meta face, and when that fails it degrades silently.
//!
//! ⚠ **This file walks the composition with NO browse roots** — the store and the ledgers,
//! which is what `main` builds when nothing names a root. The browse composition adds twenty
//! more resources and a shared store handle, and it has its own file (`tests/browse.rs`):
//! keeping them apart is what lets this one keep asserting the catalog exactly.
//!
//! The store's and the ledger's resources are inherited, not walked: `ikigai-store`'s suite
//! walks the store with real SPARQL and `ikigai-ledger`'s walks the ledger with its own
//! fixtures. Before conformance 0.8 this file opted the store out by hand and walked the
//! ledger with a copy of the ledger's fixtures.

#[path = "support/body_conformance.rs"]
mod body_conformance;
#[allow(dead_code)]
mod common;

use std::collections::BTreeSet;
use std::sync::Arc;

use futures::executor::block_on;
use ikigai_conformance::{Check, Fixture, Report, Suite};
use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Space, Verb};
use ikigai_gonk::{compose_serving_with_space, doors};
use ikigai_store::DurableStore;

// ikigai-store 0.2.24 adds `store-graph-info` (needs the graph's read token) and `store-dump`
// (needs the broad `urn:cap:store:read`, which gonk grants no client: only the owner holds it).
// Store 0.5 adds the per-graph freshness marker, writable with that graph's token.
const STORE_IDS: [&str; 16] = [
    "store-select",
    "store-ask",
    "store-construct",
    "store-describe",
    "store-graph-select",
    "store-graph-ask",
    "store-graph-construct",
    "store-graph-describe",
    "store-graph-info",
    "store-info",
    "store-graphs",
    "store-dump",
    "store-update",
    "store-graph-update",
    "store-graph-written",
    "store-load",
];

const LEDGER_IDS: [&str; 47] = [
    // ikigai-ledger 0.28.6, additive: a holder's checkpoint, and an item's latest one (ledger #5456).
    "ledger-checkpoint",
    "ledger-item-checkpoint",
    // ikigai-ledger 0.27.7 and 0.27.8, additive: the revisit read for deferred items (ledger
    // #4916, #4935) and the stuck close-condition read (ledger #4830).
    "ledger-revisit",
    "ledger-condition-stuck",
    // ikigai-ledger 0.27.6, additive: the declared close condition (ledger #4825), its `met`
    // question, the acknowledgment Sink and the evidence-kind read.
    "ledger-acknowledgment",
    "ledger-condition",
    "ledger-condition-met",
    "ledger-evidence-kind",
    // ikigai-ledger 0.26.x to 0.27.1, additive: the wait and offers reads, the transition action
    // and the sweep-replays read now served here (moved to ikigai-core 0.5.7, ledger #4677).
    "ledger-offers",
    "ledger-sweep-replays",
    "ledger-transition",
    "ledger-wait",
    "alias",
    "alias-scheme",
    "ledger-append",
    "ledger-backfill-closed-at",
    "ledger-claim",
    "ledger-close",
    "ledger-comment",
    "ledger-count",
    "ledger-counts",
    "ledger-decision",
    "ledger-defer",
    "ledger-doctor",
    "ledger-history",
    "ledger-item",
    "ledger-item-about",
    "ledger-item-closed",
    "ledger-item-history",
    // ikigai-ledger 0.23.0: dispatch notes (ledger #3718) and stalled claims (ledger #3709).
    "ledger-item-notes",
    "ledger-note",
    "ledger-stalled",
    "ledger-lapse",
    "ledger-item-sessions",
    "ledger-item-holder-is",
    "ledger-item-state",
    "ledger-item-state-is",
    "ledger-items",
    "ledger-label",
    "ledger-ledgers",
    "ledger-lifecycle",
    "ledger-link",
    "ledger-next",
    "ledger-policy",
    "ledger-purge",
    "ledger-reopen",
    "ledger-sessions",
];

/// gonk's own resources in the HUB — behind every door, socket and QUIC included. Seven:
/// the page renderer's chunk transform and a layer entry's Markdown, bound where the process's
/// one cache is (`ikigai_gonk::render::rendered_chunks` says why), which read nothing and are
/// gated by nothing; and the four `urn:sparql:*` forms (`ikigai_gonk::sparql`, ledger #836), each one
/// hop onto the store's graph-scoped twin under the caller's capability.
const HUB_IDS: [&str; 7] = [
    "gonk-dispatch",
    "gonk-render",
    "gonk-render-markdown",
    "sparql-select",
    "sparql-ask",
    "sparql-construct",
    "sparql-describe",
];

/// A real query per `urn:sparql:*` form — the synthesized `"x"` the walk would otherwise
/// send is not SPARQL. Each reads the seeded ledger graph through an explicit read grant.
/// Conformance 0.12.0 loses root authority on the bounded BODIES call (ledger #2599);
/// a scoped fixture preserves the same authority across every call, including that probe.
/// ENFORCED and AUTHORITY still use an empty capability, independently of the fixture.
const SPARQL_FIXTURES: [(&str, &str); 4] = [
    ("sparql-select", "SELECT * WHERE { ?s ?p ?o } LIMIT 1"),
    ("sparql-ask", "ASK { ?s ?p ?o }"),
    (
        "sparql-construct",
        "CONSTRUCT { ?s ?p ?o } WHERE { ?s ?p ?o } LIMIT 1",
    ),
    ("sparql-describe", "DESCRIBE ?s WHERE { ?s ?p ?o } LIMIT 1"),
];

fn hub() -> Arc<Kernel> {
    Arc::new(hub_with_space().0)
}

fn hub_with_space() -> (Kernel, Arc<dyn Space>) {
    compose_serving_with_space(
        DurableStore::in_memory().expect("an in-memory store"),
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        None,
        None,
    )
}

fn issue(kernel: &Kernel, verb: Verb, iri: &str, args: &[(&str, &str)]) -> String {
    let request = args.iter().fold(
        Request::new(verb, Iri::parse(iri).expect("a test IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    );
    let repr = block_on(kernel.issue(request, &Capability::root()))
        .unwrap_or_else(|e| panic!("{verb:?} {iri} {args:?}: {e}"));
    String::from_utf8_lossy(&repr.bytes).into_owned()
}

/// One item, filed through `kernel`, and its id: the `urn:sparql:*` fixtures read the union
/// default and want it non-empty, and the item page fixtures name it.
fn seed(kernel: &Kernel) -> String {
    let answer = issue(
        kernel,
        Verb::Sink,
        "urn:iki:ledger:append",
        &[("content", "The fixture item\n\nWhat the walk reads.")],
    );
    let iri = answer
        .split_whitespace()
        .nth(1)
        .unwrap_or_else(|| panic!("append answers `#N <iri>`: {answer}"));
    iri.rsplit(':')
        .next()
        .expect("an item IRI ends in its id")
        .to_string()
}

/// The walk scoped to gonk's hub resources, with their fixtures. Everything else in the
/// composition is inherited: the store's and the ledger's, each walked by its own crate.
fn fixtures() -> Suite {
    let suite = HUB_IDS
        .iter()
        .fold(Suite::new(), |suite, id| suite.own(*id));
    SPARQL_FIXTURES
        .iter()
        .fold(suite, |suite, (id, query)| {
            suite.fixture(
                Fixture::new(*id, Verb::Source)
                    .arg("query", *query)
                    // A ledger's graph needs that ledger's read at a raw door (ledger #2836).
                    .capability(Capability::scoped([
                        "urn:cap:ledger:read:default".to_string(),
                        ikigai_store::cap_read_graph("urn:iki:ledger:graph:default"),
                    ])),
            )
        })
        // ★ The `urn:sparql:*` faces echo the DATA, which is the ledger's, and its terms are
        // under the ledger namespace. ⚠ Not `sign#` any more: the ledger stamps
        // `sig:contentHash` (`ikigai-sign`'s term, its `vocabulary::CONTENT_HASH`) only on a
        // purge's TOMBSTONE, and the walk purged an item only while it walked the ledger with
        // the ledger's fixtures. Scoped to gonk's own resources it files one item and purges
        // nothing, so conformance 0.8 reports the registration as inert. A face that ever
        // carries the term again is a VOCABULARY finding naming it, not a silent pass.
        .namespace("https://ikigai-rs.dev/ns/ledger#")
        .fixture(Fixture::new("gonk-dispatch", Verb::Source)
            .binding("ledger", "default").binding("id", "1"))
        .opt_out("gonk-dispatch", Some(Verb::Sink),
            "acknowledgment consumes a private single-use preview token; dispatch_3712 tests the real Source/Sink lifecycle, isolation, races and persistence")
        // The chunk renderer wants a chunk document, which no ArgSpec can shape.
        .fixture(
            Fixture::new("gonk-render", Verb::Source)
                .arg("content", ikigai_gonk::render::chunk("")),
        )
        // Its linking context is `render::layer_refs`'s value, which no ArgSpec can shape.
        .fixture(
            Fixture::new("gonk-render-markdown", Verb::Source)
                .arg("content", "# heading")
                .arg("refs", ikigai_gonk::render::layer_refs(None, &[])),
        )
}

/// The fixtures plus what the reads PROMISE about caching — for a kernel that caches.
fn suite() -> Suite {
    fixtures()
        .live("gonk-dispatch")
        // FAILURES (conformance 0.10, ledger #1546): an action that states its failure classes
        // (`Description::fails`) is held to them. Opt-in for this one minor and the default from
        // 0.11.0, so opting in now means the flip changes nothing here. gonk's own actions
        // declare none yet; the check then judges nothing and the report says it ran.
        .check_failures()
        // A chunk's HTML is a function of the document alone; the content-addressed
        // request is the cache key and nothing needs a thread to cut.
        .pure("gonk-render")
        .pure("gonk-render-markdown")
        // The store's answer, forwarded whole: cacheable under its write threads, keyed on
        // the capability fingerprint, and the readable-set read beside it on the same threads.
        .cacheable("sparql-select")
        .cacheable("sparql-ask")
        .cacheable("sparql-construct")
        .cacheable("sparql-describe")
}

/// Every non-kernel entry's description id.
fn served_ids(kernel: &Kernel) -> BTreeSet<String> {
    kernel
        .entries()
        .expect("an enumerable root")
        .iter()
        .filter(|entry| !entry.pattern.starts_with("urn:kernel:"))
        .map(|entry| {
            kernel
                .describe_pattern(&entry.pattern)
                .unwrap_or_else(|| panic!("`{}` describes itself", entry.pattern))
                .id
        })
        .collect()
}

/// What a walk scoped by `Suite::own` walked, sorted and deduplicated.
fn walked(report: &Report) -> Vec<&str> {
    let mut walked: Vec<&str> = report.walked.iter().map(String::as_str).collect();
    walked.sort_unstable();
    walked.dedup();
    walked
}

/// What it left out (`report.declared.inherited`), sorted: the walk lists it in walk order,
/// once per id.
fn inherited(report: &Report) -> Vec<&str> {
    let mut inherited: Vec<&str> = report
        .declared
        .inherited
        .iter()
        .map(String::as_str)
        .collect();
    inherited.sort_unstable();
    inherited
}

/// The store's and the ledger's ids, sorted: every walk here inherits exactly these.
fn store_and_ledger() -> Vec<&'static str> {
    let mut ids: Vec<&str> = STORE_IDS.iter().chain(LEDGER_IDS.iter()).copied().collect();
    ids.sort_unstable();
    ids
}

fn sorted<'a>(ids: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut ids: Vec<&str> = ids.into_iter().collect();
    ids.sort_unstable();
    ids
}

#[test]
fn the_served_catalog_is_exactly_the_store_and_the_ledger() {
    let expected: BTreeSet<String> = STORE_IDS
        .iter()
        .chain(LEDGER_IDS.iter())
        .chain(HUB_IDS.iter())
        .map(|id| id.to_string())
        .collect();
    let hub = hub();
    assert_eq!(
        served_ids(&hub),
        expected,
        "the served catalog changed: a linked crate gained or lost a resource, and it is now \
         behind every door this binary opens"
    );
    let door = doors::door_kernel(Arc::clone(&hub));
    assert_eq!(
        served_ids(&door),
        expected,
        "a door serves exactly the hub's catalog"
    );
}

#[test]
fn the_hub_conforms() {
    let (hub, space) = hub_with_space();
    let (hub, suite) = body_conformance::wire(hub, space, suite());
    seed(&hub);
    let report = suite.run_blocking(&hub);
    println!("--- hub ---\n{report}");
    assert!(report.is_clean(), "{report}");
    body_conformance::assert_probed(&report);
    assert_eq!(walked(&report), sorted(HUB_IDS), "{report}");
    assert_eq!(inherited(&report), store_and_ledger(), "{report}");
}

/// The same walk through a door. Every check runs except `CACHEABLE` on the five hub reads
/// (all cacheable in the hub; the chunk renderer is a pure function of its document), and
/// that one is waived because the door is BUILT not to cache: `CACHEABLE` watches the
/// walked kernel's own trace for a hit, and a door kernel stores nothing by design
/// ([`doors::NoCache`]) — its caching happens one hop in, in the hub, which
/// [`the_hub_conforms`] walks with the check on and `tests/doors.rs` proves is invalidated
/// by a write through a door.
#[test]
fn a_door_kernel_conforms_like_the_hub() {
    let (door, space) = doors::door_kernel_with_space(hub(), None);
    let (door, suite) = body_conformance::wire(door, space, fixtures());
    seed(&door);
    let report = HUB_IDS
        .iter()
        .fold(suite, |suite, id| {
            suite.opt_out_check(
                *id,
                Check::Cacheable,
                "a door kernel stores nothing by design; the hub it forwards to caches, and \
                 the hub walk runs this check",
            )
        })
        .run_blocking(&door);
    println!("--- door ---\n{report}");
    assert!(report.is_clean(), "{report}");
    body_conformance::assert_probed(&report);
    assert_eq!(walked(&report), sorted(HUB_IDS), "{report}");
    assert_eq!(inherited(&report), store_and_ledger(), "{report}");
}

/// The HTTP door's own resources: bound only in [`doors::http_kernel`].
const WEB_IDS: [&str; 69] = [
    "gonk-k",
    "gonk-browse-page",
    "gonk-browse-roots",
    "gonk-page-queue",
    "gonk-fragment-queue",
    "gonk-queue-decide",
    "gonk-queue-batch",
    "gonk-queue-badge",
    "gonk-page-home",
    "gonk-page-ledgers",
    "gonk-page-dashboard",
    // The decision page and its rows as data (ledger #5268).
    "gonk-page-decision",
    "gonk-decision",
    // Its body without the frame, and its change token (ledger #5269).
    "gonk-fragment-decision",
    "gonk-fragment-rev-decision",
    "gonk-fragment-dashboard-panel",
    // The operator's two tabs and what they read that needs a ledger's name (ledger #2972).
    "gonk-page-dashboard-cache",
    "gonk-page-dashboard-system",
    "gonk-fragment-dashboard-panel-cache",
    "gonk-fragment-dashboard-panel-system",
    "gonk-fragment-dashboard-cache",
    "gonk-fragment-dashboard-system",
    "gonk-system-workers",
    "gonk-fragment-dashboard-chart",
    "gonk-fragment-dashboard-agents",
    "gonk-fragment-dashboard-agents-note",
    // The agents' summaries on the Dashboard (ledger #2820).
    "gonk-question",
    "gonk-agents",
    "gonk-agent",
    "gonk-agent-answer",
    // The same question asked once of every holder, the totals row (ledger #3178).
    "gonk-agents-answer",
    "gonk-view-agent",
    "gonk-page-ledger",
    "gonk-fragment-items",
    "gonk-fragment-facet",
    // A ledger's revision token, polled by its pages (ledger #4682).
    "gonk-fragment-rev",
    "gonk-fragment-rev-browse",
    "gonk-fragment-rev-ledgers",
    "gonk-fragment-rev-harness",
    "gonk-fragment-rev-stalled",
    "gonk-fragment-rev-views",
    "gonk-page-item",
    "gonk-fragment-item",
    "gonk-page-doctor",
    "gonk-page-lifecycle",
    "gonk-act",
    "gonk-sparql",
    "gonk-fragment-sparql",
    "gonk-passkey",
    "gonk-asset",
    // This process's instance id (ledger #375).
    "gonk-instance",
    "gonk-render-rules",
    "gonk-display-rule",
    "gonk-page-group",
    // The Views page and its form adapter (ledger #2099).
    "gonk-page-views",
    "gonk-views-save",
    // A repository's harness and its page (ledger #3721).
    "gonk-harness-control",
    "gonk-harness-guide",
    "gonk-harness-incident",
    "gonk-harness-coverage",
    "gonk-harness-firing-date",
    "gonk-harness-page",
    // A browse root's description, which harness packs' shapes are checked against (#3786).
    "gonk-root-description",
    // The item lens and the Dashboard lens, the item type's lens list (ledger #3959).
    "gonk-lens-type-item",
    "gonk-lens-gonk-item",
    "gonk-lens-gonk-item-query",
    "gonk-lens-gonk-dashboard",
    "gonk-lens-gonk-dashboard-query",
    // The workspace store, every version kept (ledger #3960).
    "gonk-workspace-store",
];

/// `ikigai_ui::space()` in the HTTP door (ledger #2834): the shared UI artifacts, inherited like
/// the store's and the ledger's, and walked by `ikigai-ui`'s own suite.
// 0.4.1 adds the family-aware chooser resolver (ledger #2902).
const UI_IDS: [&str; 15] = [
    // The workspace page (ledger #4577): the routed endpoints of `workspace_page::DOOR`, the
    // only names of its level the door lists (the rest resolve only from inside the level, and
    // `tests/workspace_page_4577.rs` asks for each from outside).
    "gonk-workspace-artifact-css",
    "gonk-workspace-artifact-js",
    "gonk-workspace-lens",
    "gonk-workspace-page",
    "gonk-workspace-region",
    "gonk-workspace-sink",
    "gonk-workspace-view",
    "ui-chooser",
    "ui-htmx",
    "ui-shell-js",
    "ui-template-shell",
    "ui-template-tokens",
    "ui-tokens-css",
    "ui-palette",
    "ui-theme-chooser",
];

/// A live passkey session's token in the config home at `config`: a software authenticator
/// enrolled on a read grant and signed in, through the same `Passkeys` steps the `/auth/*`
/// door takes. `sessions.json` keeps it, so the door opened after this restores it.
fn live_session(config: &std::path::Path) -> String {
    use ikigai_gonk::identity::{self, Passkeys, Purpose};
    let layout = ikigai_gonk::quic::Layout::in_config_home(config);
    let passkeys = Passkeys::new(layout.clone(), 1060);
    let now = identity::now_seconds();
    let scopes =
        ikigai_gonk::grants::grants_for("default", ikigai_gonk::grants::Authority::Read).unwrap();
    let invite = identity::invite(&layout, "conformance", &scopes, false, 30, now).unwrap();
    let authenticator = common::Authenticator::new();
    let origin = passkeys.origin().to_string();
    let c = passkeys.challenge(Purpose::Register, now).unwrap();
    passkeys
        .register(
            authenticator.register_body(&c, &invite, &origin).as_bytes(),
            now,
        )
        .unwrap();
    let c = passkeys.challenge(Purpose::Login, now).unwrap();
    let (token, _) = passkeys
        .login(authenticator.login_body(&c, &origin, 1).as_bytes(), now)
        .unwrap();
    token
}

/// The probe person's workspace the walk reads and saves (ledger #3960): the `rest` binding's
/// example, `urn:person:probe:name:probe`.
const PROBE_WORKSPACE: &str = "urn:iki:ui:workspace:person:urn:person:probe:name:probe";

/// A workspace atom `ikigai_ui::workspace::validate` accepts.
const PROBE_ATOM: &str = r#"{"label":"Probe","layout":{"pane":"item"},"panes":{"item":{"label":"Item","content":"lens:gonk-item:resource:urn:iki:ledger:default:item:1"}}}"#;

/// An in-memory workspace store holding version 1 of [`PROBE_WORKSPACE`].
fn probe_workspaces() -> ikigai_gonk::workspace_store::Versions {
    let versions = ikigai_gonk::workspace_store::Versions::in_memory();
    versions
        .save(
            PROBE_WORKSPACE,
            PROBE_ATOM.as_bytes(),
            chrono::Utc::now(),
            None,
        )
        .expect("the probe atom is a workspace");
    versions
}

fn http_door(hub: Arc<Kernel>, config: &std::path::Path) -> Kernel {
    http_door_with_space(hub, config).0
}

fn http_door_with_space(hub: Arc<Kernel>, config: &std::path::Path) -> (Kernel, Arc<dyn Space>) {
    let passkeys = Arc::new(ikigai_gonk::identity::Passkeys::new(
        ikigai_gonk::quic::Layout::in_config_home(config),
        1060,
    ));
    let face = Arc::new(ikigai_gonk::web::Web {
        hub: Arc::clone(&hub),
        ledgers: vec!["default".to_string()],
        browse_roots: Vec::new().into(),
        passkeys,
        rules: ikigai_gonk::rules::DEFAULT_RULES.into(),
        queue: ikigai_gonk::config::QueuePolicy::default(),
        epochs: None,
        holder_aliases: Default::default(),
        display: ikigai_gonk::display::Rules::parse("@prefix d: <urn:iki:gonk:display#> . <urn:iki:gonk:display-rule:test> a d:Rule; d:prefix \"test:\"; d:group true .").unwrap(),
        page_assets: Default::default(),
        projects: Default::default(),
        toolbox: false,
        faces: Vec::new(),
        inquiry: None,
        // Bound here so the walk checks the workspace store (ledger #3960), with one version
        // of the probe's workspace already saved for its Source to read.
        workspaces: Some(probe_workspaces()),
        revs: Default::default(),
        decision: Default::default(),
    });
    doors::http_kernel_serving_with_space(hub, ikigai_gonk::web::space(face), Vec::new(), None)
}

/// ★ The HTTP door serves the hub's catalog PLUS its pages, and nothing else — and the
/// socket and QUIC doors do not serve the pages at all.
#[test]
fn the_http_door_adds_exactly_its_pages() {
    let config = tempfile::tempdir().unwrap();
    let hub = hub();
    let expected: BTreeSet<String> = STORE_IDS
        .iter()
        .chain(LEDGER_IDS.iter())
        .chain(HUB_IDS.iter())
        .chain(WEB_IDS.iter())
        .chain(UI_IDS.iter())
        .map(|id| id.to_string())
        .collect();
    assert_eq!(
        served_ids(&http_door(Arc::clone(&hub), config.path())),
        expected
    );
    let socket = served_ids(&doors::door_kernel(hub));
    assert!(
        UI_IDS.iter().all(|id| !socket.contains(*id)),
        "the shared UI artifacts are the HTTP door's alone: {socket:?}"
    );
    assert!(
        WEB_IDS.iter().all(|id| !socket.contains(*id)),
        "the pages are the HTTP door's alone: {socket:?}"
    );
}

/// The suite over the HTTP door's kernel: gonk's hub resources as in the door walk, and the
/// page resources walked for real.
#[test]
fn the_http_door_conforms() {
    let config = tempfile::tempdir().unwrap();
    let session = live_session(config.path());
    let (door, space) = http_door_with_space(hub(), config.path());
    let (door, suite) = body_conformance::wire(door, space, fixtures());
    let a = seed(&door);
    let suite = WEB_IDS.iter().fold(suite, |suite, id| suite.own(*id));
    let report = HUB_IDS
        .iter()
        .fold(suite, |suite, id| {
            suite.opt_out_check(
                *id,
                Check::Cacheable,
                "the HTTP door's kernel stores nothing by design; the hub it forwards to \
                 caches, and the hub walk runs this check",
            )
        })
        .fixture(Fixture::new("gonk-act", Verb::Sink).arg(
            "content",
            "_ledger=default&_action=append&_then=items&content=Filed+by+the+walk",
        ))
        // The mark is for the browser, which may keep a static file and revalidate it (ledger
        // #5273). `tests/page_budget.rs` checks that over HTTP.
        .opt_out_check(
            "gonk-asset",
            Check::Cacheable,
            "the HTTP door's kernel stores nothing by design, so a second read always \
             recomputes; the bytes are compiled in, and only a new build changes them",
        )
        // ★ The `/k/` adapter, walked through a target this composition actually binds. Its
        // command grammar is `ikigai-browse`'s, so a fixture is the only way the walk can
        // resolve it at all — the IRI it reads is inside an argument, not in its own name.
        //
        // ⚠ Its SINK is left unprobed here, deliberately and with the reason the report asks
        // for: the one family a sink may reach is `urn:iki:annotation`, which this
        // composition does not bind (no browse root, by design — `the_http_door_adds_exactly
        // _its_pages` pins that catalog). The AUTHORITY question it would answer — can a
        // caller holding no grants mutate through an adapter that declares no `requires`? —
        // is answered where the family IS bound and over real HTTP, by
        // `tests/browse.rs::a_cross_site_post_cannot_annotate_through_the_adapter` (an empty
        // capability writes nothing) and `…::the_adapter_sinks_the_annotation_family_and_
        // nothing_else` (the surface it can reach at all).
        .fixture(
            Fixture::new("gonk-k", Verb::Source)
                .arg("c", "source urn:iki:ledger:items")
                // As above, keep the target's actual grant on 0.12.0's bounded call.
                .capability(Capability::scoped([
                    "urn:cap:ledger:read:default".to_string(),
                    ikigai_store::cap_read_graph("urn:iki:ledger:graph:default"),
                ])),
        )
        // ★ Three waivers, and they are ONE fact about pass-through adapters rather than
        // three excuses: this resource's capability floor, its faces and its cache validity
        // all belong to whatever the command names, which is not known until the command is
        // read. Reported to the hub, because `gonk-act`, a mount's forwarding endpoint and
        // this are the same shape and the suite cannot currently tell any of them from an
        // endpoint that enforces what it did not declare.
        .opt_out_check(
            "gonk-k",
            Check::Enforced,
            "a pass-through adapter enforces NOTHING of its own: the refusal the walk sees \
             is the kernel refusing the TARGET's declared floor, one hop in, under the \
             caller's own capability. Declaring a floor here would be a promise about every \
             resource a command could name — and `gonk-act` can declare one only because \
             every action it can reach shares it",
        )
        .opt_out_check(
            "gonk-k",
            Check::Outputs,
            "its face is its target's face. `source urn:repo:…:file:… as=text/html` serves \
             HTML and `source urn:iki:ledger:items` serves plain text, from ONE action, so \
             any declared list would be a face list for resources this endpoint does not \
             own. The sink is unprobed for a second reason: the one family it may reach \
             (`urn:iki:annotation`) is not bound in this composition — see `tests/browse.rs`, \
             where it is, and where an empty capability is shown to write nothing through it",
        )
        .opt_out_check(
            "gonk-k",
            Check::Cacheable,
            "the same waiver as the five reads above, reached the other way: the adapter \
             forwards the target's representation WHOLE — its bytes, its media type, its \
             cache validity and its golden threads — so a cacheable read stays cacheable to \
             the hub that caches it, and recomputes here because this door kernel stores \
             nothing by design",
        )
        .fixture(
            Fixture::new("gonk-browse-page", Verb::Source).binding("start", "urn:repo:demo:tree"),
        )
        // ★ The Queue's form adapter, walked in a composition that binds NO browse family
        // (this door has no root, by design — `the_http_door_adds_exactly_its_pages` pins
        // that catalog). So the fixture's finding resolves to nothing, and what the walk
        // observes is the half that matters here: the action DECLARES `urn:cap:annotate`, so
        // the ENFORCED check sees the kernel refuse it under an empty capability before the
        // target is ever consulted. What it could not observe — the face a successful
        // decision serves — the report lists as unprobed, which is the honest word for it.
        // A repository's harness (ledger #3721): read through the browse family, which this
        // composition does not bind, so each answers a typed NotFound. Its faces are exercised
        // where a root exists, by `tests/harness_3721.rs`.
        .fixture(
            Fixture::new("gonk-harness-firing-date", Verb::Source).binding("date", "2026-11-15"),
        )
        .opt_out_check(
            "gonk-harness-control",
            Check::Resolves,
            "it reads `.gonk/harness/` through the browse family, and this composition binds NO \
             browse root, so it answers a typed NotFound; `tests/harness_3721.rs` resolves it \
             where a root exists",
        )
        .opt_out_check(
            "gonk-harness-control",
            Check::Outputs,
            "it reads `.gonk/harness/` through the browse family, and this composition binds NO \
             browse root, so the minimal resolution is a typed NotFound rather than a face; \
             `tests/harness_3721.rs` reads every face where a root exists",
        )
        .opt_out_check(
            "gonk-harness-guide",
            Check::Resolves,
            "it reads `.gonk/harness/` through the browse family, and this composition binds NO \
             browse root, so it answers a typed NotFound; `tests/harness_3721.rs` resolves it \
             where a root exists",
        )
        .opt_out_check(
            "gonk-harness-guide",
            Check::Outputs,
            "it reads `.gonk/harness/` through the browse family, and this composition binds NO \
             browse root, so the minimal resolution is a typed NotFound rather than a face; \
             `tests/harness_3721.rs` reads every face where a root exists",
        )
        .opt_out_check(
            "gonk-root-description",
            Check::Resolves,
            "a root's description is refused as `Denied` for any root the caller cannot read, \
             and for a root this server does not browse alike, so a caller learns nothing of a \
             root it may not read, not even that it exists (ledger #3786); this composition binds \
             NO browse root, so every probe is that refusal. `tests/harness_packs_3786.rs` \
             resolves it where roots exist",
        )
        .opt_out_check(
            "gonk-page-dashboard-cache",
            Check::Enforced,
            "the gate is `urn:cap:kernel:inspect` held OR held back behind the door's unproven \
             marker (ledger #4731): the scope is proof-bound, and a browser's navigation carries \
             no proof, so the page answers it with a note and no readout and its panel and parts \
             declare and enforce the scope. Declared, the kernel would refuse the navigation \
             before the page could say what it needs. \
             `tests/dashboard_operator_2972.rs::each_new_resource_declares_and_enforces_its_capability` \
             checks the gate",
        )
        .opt_out_check(
            "gonk-root-description",
            Check::Enforced,
            "the gate is `urn:cap:browse:read:{root}`, a capability keyed by the binding, which an \
             action cannot declare as one fixed token; it answers `Denied` alike for an unread \
             and an unbrowsed root so that existence does not leak (ledger #3786). \
             `tests/harness_packs_3786.rs::a_caller_without_read_on_a_root_sees_nothing_of_it` \
             checks the gate",
        )
        .opt_out_check(
            "gonk-harness-incident",
            Check::Resolves,
            "it reads `.gonk/harness/` through the browse family, and this composition binds NO \
             browse root, so it answers a typed NotFound; `tests/harness_3721.rs` resolves it \
             where a root exists",
        )
        .opt_out_check(
            "gonk-harness-incident",
            Check::Outputs,
            "it reads `.gonk/harness/` through the browse family, and this composition binds NO \
             browse root, so the minimal resolution is a typed NotFound rather than a face; \
             `tests/harness_3721.rs` reads every face where a root exists",
        )
        .opt_out_check(
            "gonk-harness-coverage",
            Check::Resolves,
            "it reads `.gonk/harness/` through the browse family, and this composition binds NO \
             browse root, so it answers a typed NotFound; `tests/harness_3721.rs` resolves it \
             where a root exists",
        )
        .opt_out_check(
            "gonk-harness-coverage",
            Check::Outputs,
            "it reads `.gonk/harness/` through the browse family, and this composition binds NO \
             browse root, so the minimal resolution is a typed NotFound rather than a face; \
             `tests/harness_3721.rs` reads every face where a root exists",
        )
        .opt_out_check(
            "gonk-harness-firing-date",
            Check::Resolves,
            "it reads `.gonk/harness/` through the browse family, and this composition binds NO \
             browse root, so it answers a typed NotFound; `tests/harness_3721.rs` resolves it \
             where a root exists",
        )
        .opt_out_check(
            "gonk-harness-firing-date",
            Check::Outputs,
            "it reads `.gonk/harness/` through the browse family, and this composition binds NO \
             browse root, so the minimal resolution is a typed NotFound rather than a face; \
             `tests/harness_3721.rs` reads every face where a root exists",
        )
        .fixture(Fixture::new("gonk-queue-decide", Verb::Sink).arg(
            "content",
            "id=0123456789abcdef01234567&decision=publish&severity=minor",
        ))
        .opt_out_check(
            "gonk-queue-decide",
            Check::Outputs,
            "every call this adapter can make is `Sink urn:iki:finding:{id}`, and this \
             composition binds NO browse family — `the_http_door_adds_exactly_its_pages` pins \
             that catalog — so its target is absent and the minimal resolution is a typed \
             NotFound rather than a face. The half that IS observable here is the one worth \
             checking, and it ran: the action declares `urn:cap:annotate`, so ENFORCED saw \
             the kernel refuse it under no grants before the target was ever consulted. The \
             face a successful decision serves is exercised where a browse root exists, by \
             `tests/queue.rs::a_planted_finding_renders_the_contracts_menu_and_publishes`",
        )
        // The batch decline (ledger #506), on the same terms as the single decision above: no
        // browse family is bound here, so its target is absent; what IS observable is that the
        // action declares `urn:cap:annotate`, and ENFORCED sees the kernel refuse it first.
        .fixture(
            Fixture::new("gonk-queue-batch", Verb::Sink)
                .arg("content", "member=0123456789abcdef01234567&reason=whenever"),
        )
        .opt_out_check(
            "gonk-queue-batch",
            Check::Outputs,
            "every call this adapter makes is `Sink urn:iki:finding:{id}`, and this composition \
             binds NO browse family, so the minimal resolution is a typed NotFound rather than \
             a face. Its action declares `urn:cap:annotate` and the browse wildcard, so ENFORCED \
             saw the kernel refuse it under no grants. The face a batch serves is exercised \
             where a browse root exists, by `tests/queue.rs`'s batch tests",
        )
        .fixture(
            Fixture::new("gonk-fragment-facet", Verb::Source)
                .binding("ledger", "default")
                .capability(Capability::scoped([
                    "urn:cap:ledger:read:default".to_string(),
                    ikigai_store::cap_read_graph("urn:iki:ledger:graph:default"),
                ])),
        )
        .fixture(Fixture::new("gonk-page-item", Verb::Source).binding("id", &a))
        .fixture(Fixture::new("gonk-fragment-item", Verb::Source).binding("id", &a))
        // The RDF faces of the SPARQL page answer a CONSTRUCT, so that is what it is walked
        // with; the SELECT faces are the store's own, walked by ikigai-store's suite.
        .fixture(
            Fixture::new("gonk-sparql", Verb::Source).arg("query", "CONSTRUCT WHERE { ?s ?p ?o }"),
        )
        // The SPARQL 1.1 Protocol's POST (ledger #836): the transport maps every POST to Sink,
        // so this Sink is a read whose query is the body.
        .fixture(
            Fixture::new("gonk-sparql", Verb::Sink)
                .arg("content", "CONSTRUCT WHERE { ?s ?p ?o }")
                .arg("content-type", "application/sparql-query"),
        )
        .fixture(
            Fixture::new("gonk-fragment-sparql", Verb::Source)
                .arg("query", "SELECT ?s WHERE { ?s ?p ?o } LIMIT 1"),
        )
        // ★ `urn:iki:gonk:render#` is gonk's own, and gonk SERVES it: the rule table at
        // `urn:iki:gonk:render-rules` is both the data and its documentation. It is
        // deliberately not in `ikigai-vocab` — it says nothing about work, only about how
        // this face renders a result cell, and a published vocabulary is a promise to
        // everyone rather than to one server's stylesheet.
        .namespace(ikigai_gonk::rules::RENDER_NS)
        .namespace(ikigai_gonk::display::NS)
        .fixture(
            Fixture::new("gonk-page-group", Verb::Source)
                .binding("ledger", "default")
                .binding("label", ikigai_gonk::display::group_key("test:group")),
        )
        // ★ `session` is the one passkey step that is also a Source (ledger #3841): the shell's
        // GET /auth/session. The default `op` is a Sink step, so the walk is given this one.
        // With no session cookie it answers `{}`, the shell's "nothing changes". A binding
        // names the ENTRY for every verb, so the Sink walk is at `session` too: it is given a
        // live session's token, minted before the door opened, and answers that session.
        // The workspace store (ledger #3960): its Source reads the probe's version 1, saved
        // before the door opened; its Sink saves a real atom, which the suite's generic `x` is
        // not. Each is given the probe person's own grant, the one the door gives a session.
        .fixture(
            Fixture::new("gonk-workspace-store", Verb::Source)
                .binding("rest", "urn:person:probe:name:probe")
                .capability(Capability::scoped(
                    ikigai_gonk::grants::workspace_grants("urn:person:probe"),
                )),
        )
        .fixture(
            Fixture::new("gonk-workspace-store", Verb::Sink)
                .binding("rest", "urn:person:probe:name:probe")
                .arg("content", PROBE_ATOM)
                .capability(Capability::scoped(
                    ikigai_gonk::grants::workspace_grants("urn:person:probe"),
                )),
        )
        .fixture(Fixture::new("gonk-passkey", Verb::Source).binding("op", "session"))
        .fixture(
            Fixture::new("gonk-passkey", Verb::Sink)
                .binding("op", "session")
                .arg("content", &session),
        )
        .opt_out_check(
            "gonk-passkey",
            Check::Authority,
            "a sign-in door is public by design: minting a challenge and presenting an \
             assertion are what a caller with no grant does to get one. What it can write is \
             bounded — a challenge that expires, or an enrolment that needs a one-time invite \
             code — and every other mutation on this door is gated by the ledger it reaches",
        )
        .run_blocking(&door);
    println!("--- http door ---\n{report}");
    assert!(report.is_clean(), "{report}");
    body_conformance::assert_probed(&report);
    // The pages, and the hub's own resources behind them: the chunk renderer and the query
    // face. Nothing else is gonk's, and the rest is pinned exactly.
    assert_eq!(
        walked(&report),
        sorted(WEB_IDS.iter().chain(HUB_IDS.iter()).copied()),
        "{report}"
    );
    assert_eq!(
        inherited(&report),
        sorted(store_and_ledger().into_iter().chain(UI_IDS)),
        "{report}"
    );
}

#[test]
fn every_entry_answers_meta_in_json_through_a_door() {
    let door = doors::door_kernel(hub());
    let entries = door.entries().expect("an enumerable root");
    let concrete: Vec<&str> = entries
        .iter()
        .map(|entry| entry.pattern.as_str())
        .filter(|pattern| !pattern.starts_with("urn:kernel:") && !pattern.contains('{'))
        .collect();
    assert!(concrete.len() >= STORE_IDS.len(), "{concrete:?}");
    for pattern in concrete {
        let id = door.describe_pattern(pattern).expect("described").id;
        let body = issue(&door, Verb::Meta, pattern, &[("as", "application/json")]);
        assert!(
            body.trim_start().starts_with('{') && body.contains(&id),
            "`{pattern}`: the JSON Meta face must be JSON naming `{id}`:\n{body}"
        );
    }
}
