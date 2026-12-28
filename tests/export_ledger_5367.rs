//! Ledger [#5367](http://localhost:1062/l/default/item/5367): a whole ledger as one file.
//!
//! The reproduction is the first test: before #5367 a complete copy was three exports through
//! `urn:iki:gonk:export:graph`, one per graph, and the ledger's own graph alone holds neither
//! the sessions nor the deleted items. The rest is `urn:iki:gonk:export:ledger:{ledger}`: one
//! file holding every graph, loaded into a new store graph by graph; a reader told what its
//! copy leaves out; another ledger's caller refused in the same words for a ledger that exists
//! and one that does not; and the three faces holding the same quads.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use futures::executor::block_on;
use futures::StreamExt as _;
use ikigai_core::{ArgRef, Body, Capability, Error, Iri, Kernel, Request, Verb};
use ikigai_gonk::backup::{self, Backups};
use ikigai_gonk::compose_with;
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_store::{DurableStore, SharerWrites};
use oxigraph::io::{RdfFormat, RdfParser};
use oxigraph::model::{GraphNameRef, NamedNodeRef};

const LEDGER: &str = "urn:iki:ledger:graph:default";
const SESSIONS: &str = "urn:iki:ledger:graph:default:session";
const GRAVEYARD: &str = "urn:iki:ledger:graph:default:deleted";

const SUMMARY: &str = r#"{
  "session": "5e55105e",
  "machineName": "lawnboy",
  "harness": "claude",
  "model": "claude-opus-5-5",
  "exitStatus": 0,
  "wallClockMs": 60000,
  "turns": 3,
  "toolCalls": 7,
  "inputTokens": 100,
  "cachedInputTokens": 1000,
  "cacheCreationTokens": 10,
  "outputTokens": 50
}"#;

struct Hub {
    kernel: Arc<Kernel>,
    handle: Arc<ikigai_store::Store>,
}

fn hub() -> Hub {
    let (store, handle) =
        DurableStore::in_memory_shared_declaring(SharerWrites::only_the_default_graph())
            .expect("an in-memory store");
    let dataset = backup::Dataset::new(&store, Arc::clone(&handle));
    let dir = tempfile::tempdir().expect("tempdir").keep();
    let kernel = Arc::new(compose_with(
        store,
        None,
        Vec::new(),
        Vec::new(),
        Some(Backups {
            settings: Arc::new(backup::Settings {
                dir,
                keep: 5,
                every: None,
                store_path: PathBuf::from("/nonexistent/live/store"),
                scripts: None,
                rehearse: None,
            }),
            jobs: None,
            next: Default::default(),
            dataset,
        }),
        None,
        None,
    ));
    Hub { kernel, handle }
}

fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).unwrap()),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

fn owner(hub: &Hub, verb: Verb, iri: &str, args: &[(&str, &str)]) {
    block_on(
        hub.kernel
            .issue(request(verb, iri, args), &Capability::root()),
    )
    .unwrap_or_else(|e| panic!("{iri}: {e:?}"));
}

/// A ledger with comments, a link, a closed item, a deleted item and a session.
fn seeded() -> Hub {
    let hub = hub();
    for title in ["Fix the widget", "Write the docs", "Misfiled"] {
        owner(
            &hub,
            Verb::Sink,
            "urn:iki:ledger:append",
            &[("content", title)],
        );
    }
    owner(
        &hub,
        Verb::Sink,
        "urn:iki:ledger:comment",
        &[("item", "1"), ("content", "seen")],
    );
    owner(
        &hub,
        Verb::Sink,
        "urn:iki:ledger:link",
        &[("item", "1"), ("type", "blocks"), ("content", "2")],
    );
    owner(&hub, Verb::Sink, "urn:iki:ledger:close", &[("item", "2")]);
    owner(
        &hub,
        Verb::Sink,
        "urn:iki:ledger:claim",
        &[("item", "1"), ("content", "w1"), ("lease", "1h")],
    );
    owner(
        &hub,
        Verb::Sink,
        "urn:iki:ledger:comment",
        &[("item", "1"), ("content", "done"), ("handback", "true")],
    );
    owner(
        &hub,
        Verb::Sink,
        "urn:iki:ledger:item:1:sessions",
        &[("content", SUMMARY)],
    );
    owner(
        &hub,
        Verb::Delete,
        "urn:iki:ledger:item:3",
        &[("reason", "wrong place")],
    );
    hub
}

fn caller(ledger: &str, authority: Authority) -> Capability {
    Capability::scoped(grants_for(ledger, authority).unwrap())
}

fn export(ledger: &str, format: Option<&str>) -> Request {
    let args: Vec<(&str, &str)> = format.map(|f| ("format", f)).into_iter().collect();
    request(
        Verb::Source,
        &format!("urn:iki:gonk:export:ledger:{ledger}"),
        &args,
    )
}

fn drain(body: Body) -> Vec<u8> {
    let mut stream = body.into_stream();
    let mut out = Vec::new();
    block_on(async {
        while let Some(chunk) = stream.next().await {
            out.extend_from_slice(&chunk.expect("the export streams to its end"));
        }
    });
    out
}

/// The quads `bytes` hold in `format`, per graph, each written as N-Quads terms.
fn quads(bytes: &[u8], format: RdfFormat) -> BTreeMap<String, BTreeSet<String>> {
    let mut graphs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for quad in RdfParser::from_format(format).for_slice(bytes) {
        let quad = quad.expect("the export parses");
        graphs
            .entry(quad.graph_name.to_string())
            .or_default()
            .insert(format!(
                "{} {} {}",
                quad.subject, quad.predicate, quad.object
            ));
    }
    graphs
}

/// What `store` holds in `graph`.
fn held(store: &oxigraph::store::Store, graph: &str) -> BTreeSet<String> {
    store
        .quads_for_pattern(
            None,
            None,
            None,
            Some(GraphNameRef::NamedNode(NamedNodeRef::new(graph).unwrap())),
        )
        .map(|q| {
            let q = q.unwrap();
            format!("{} {} {}", q.subject, q.predicate, q.object)
        })
        .collect()
}

/// ★ The reproduction: the one-graph export of the ledger's graph holds no session and no
/// deleted item, and nothing in it says so.
#[test]
fn the_ledgers_own_graph_is_not_the_whole_ledger() {
    let hub = seeded();
    for graph in [SESSIONS, GRAVEYARD] {
        assert!(!held(&hub.handle, graph).is_empty(), "{graph} is seeded");
    }
    let one = request(
        Verb::Source,
        "urn:iki:gonk:export:graph",
        &[("graph", LEDGER)],
    );
    let answer = block_on(
        hub.kernel
            .issue_body(one, &caller("default", Authority::Audit)),
    )
    .expect("the graph export");
    let bytes = drain(answer.bytes);
    let graphs = quads(&bytes, RdfFormat::NQuads);
    assert_eq!(graphs.keys().collect::<Vec<_>>(), [&format!("<{LEDGER}>")]);
    assert!(
        !String::from_utf8_lossy(&bytes)
            .lines()
            .any(|l| l.starts_with('#')),
        "nothing says more exist"
    );
}

/// ★ The whole ledger in one file, loaded into a NEW store: the same quads, graph by graph.
#[test]
fn a_whole_ledger_loads_into_a_new_store_graph_by_graph() {
    let hub = seeded();
    let answer = block_on(hub.kernel.issue_body(
        export("default", None),
        &caller("default", Authority::Audit),
    ))
    .expect("the ledger export");
    assert_eq!(answer.repr_type.media_type, "application/n-quads");
    assert!(answer.bytes.is_one_shot(), "the N-Quads face is streamed");
    assert_eq!(
        answer.repr_type.params.get("complete").map(String::as_str),
        Some("yes")
    );
    let bytes = drain(answer.bytes);
    let text = String::from_utf8_lossy(&bytes);
    assert!(
        text.starts_with("# gonk export of the ledger default, complete"),
        "{}",
        text.lines().next().unwrap_or_default()
    );
    let fresh = oxigraph::store::Store::new().unwrap();
    fresh
        .load_from_slice(RdfFormat::NQuads, &bytes[..])
        .expect("the export loads");
    for graph in [LEDGER, SESSIONS, GRAVEYARD] {
        let there = held(&hub.handle, graph);
        assert!(!there.is_empty(), "{graph} is seeded");
        assert_eq!(held(&fresh, graph), there, "{graph}");
    }
    assert_eq!(
        fresh.len().unwrap(),
        hub.handle
            .quads_for_pattern(None, None, None, None)
            .filter(|q| {
                let g = q.as_ref().unwrap().graph_name.to_string();
                [LEDGER, SESSIONS, GRAVEYARD]
                    .iter()
                    .any(|n| g == format!("<{n}>"))
            })
            .count()
    );
}

/// ★ A reader holds no graveyard read: its copy says so in the header and the first line, and
/// holds nothing of the graveyard.
#[test]
fn a_reader_is_told_what_its_copy_leaves_out() {
    let hub = seeded();
    let answer = block_on(
        hub.kernel
            .issue_body(export("default", None), &caller("default", Authority::Read)),
    )
    .expect("a reader's export");
    let params = &answer.repr_type.params;
    assert_eq!(params.get("complete").map(String::as_str), Some("no"));
    assert_eq!(params.get("omitted").map(String::as_str), Some(GRAVEYARD));
    assert_eq!(
        params.get("needs").map(String::as_str),
        Some("urn:cap:store:read:graph:urn:iki:ledger:graph:default:deleted")
    );
    let bytes = drain(answer.bytes);
    let text = String::from_utf8_lossy(&bytes);
    let first = text.lines().next().unwrap();
    assert!(
        first.starts_with("# gonk export of the ledger default, NOT complete"),
        "{first}"
    );
    assert!(
        first.contains(GRAVEYARD) && first.contains("a ledger `audit` or `purge` grant"),
        "{first}"
    );
    let graphs = quads(&bytes, RdfFormat::NQuads);
    assert!(!graphs.contains_key(&format!("<{GRAVEYARD}>")));
    assert_eq!(
        graphs[&format!("<{SESSIONS}>")],
        held(&hub.handle, SESSIONS)
    );
}

/// ★ Another ledger's caller is refused, in the same words for a ledger that exists and one
/// that does not.
#[test]
fn another_ledgers_caller_is_refused_alike_whether_or_not_it_exists() {
    let hub = seeded();
    let other = caller("other", Authority::Purge);
    let why = |name: &str| match block_on(hub.kernel.issue_body(export(name, None), &other)) {
        Err(Error::Denied(why)) => why.into_message().replace(name, "{ledger}"),
        answer => panic!("{name}: expected Denied, got {:?}", answer.map(|_| ())),
    };
    let exists = why("default");
    assert_eq!(exists, why("nosuch"));
    assert!(exists.contains("urn:cap:ledger:read:{ledger}"), "{exists}");
}

/// ★ The three faces hold the same quads.
#[test]
fn the_three_faces_hold_the_same_quads() {
    let hub = seeded();
    let auditor = caller("default", Authority::Audit);
    let face = |format: Option<&str>| {
        let answer = block_on(hub.kernel.issue_body(export("default", format), &auditor))
            .unwrap_or_else(|e| panic!("{format:?}: {e:?}"));
        (answer.repr_type.media_type.clone(), drain(answer.bytes))
    };
    let (media, nquads) = face(Some("nquads"));
    assert_eq!(media, "application/n-quads");
    let (media, trig) = face(Some("trig"));
    assert_eq!(media, "application/trig");
    let (media, jsonld) = face(Some("jsonld"));
    assert_eq!(media, "application/ld+json");
    let expected = quads(&nquads, RdfFormat::NQuads);
    assert_eq!(expected.len(), 3, "{:?}", expected.keys());
    assert_eq!(quads(&trig, RdfFormat::TriG), expected, "TriG");
    assert_eq!(
        quads(
            &jsonld,
            RdfFormat::JsonLd {
                profile: Default::default()
            }
        ),
        expected,
        "JSON-LD"
    );
}

/// The ledger page's header for one signed-in caller, rendered as a browser gets it.
fn ledger_head(authority: Authority) -> String {
    use ikigai_gonk::render::{envelope, render};
    let acme = ikigai_ledger::Ledger::parse("acme").unwrap();
    let signed_in = caller("acme", authority)
        .with_principal("urn:test:reader")
        .unwrap();
    let link = ikigai_gonk::web::download_link(&signed_in, &acme);
    render(
        &envelope(
            "page",
            &[
                ("view", "ledger"),
                ("full", "true"),
                ("ledger", "acme"),
                ("title", "Ledger acme"),
            ],
            &link,
        ),
        true,
    )
    .unwrap()
    .replace('\'', "\"")
}

/// ★ The link is a plain `<a href>` in the ledger's header: reached by Tab, followed by Enter,
/// with no script, and text that wraps at 320 px. The file it saves is named for its ledger,
/// `acme.nq`, so two ledgers' downloads are told apart, and it stands after the status
/// filters, not among them.
#[test]
fn the_download_link_renders_as_a_plain_link() {
    let html = ledger_head(Authority::Audit);
    let link = "<a download=\"acme.nq\" href=\"/l/acme/export\">Download this ledger</a>";
    assert!(html.contains(link), "{html}");
    assert!(!html.contains("tabindex=\"-1\""), "{html}");
    let filters = html
        .find("aria-label=\"Status\"")
        .expect("the status filters");
    let after = html[filters..].find("</nav>").expect("their end") + filters;
    let at = html.find(link).unwrap();
    assert!(
        at > after,
        "the link stands after the status filters: {html}"
    );
}

/// ★ A reader whose copy would leave the deleted items out is told so beside the link, in the
/// same paragraph, by the export's own rule; the link's text does not change.
#[test]
fn a_reader_is_told_beside_the_link_that_the_copy_leaves_deleted_items_out() {
    let html = ledger_head(Authority::Read);
    assert!(
        html.contains(
            "<p class=\"note download\"><a download=\"acme.nq\" href=\"/l/acme/export\">\
             Download this ledger</a> (deleted items are left out)</p>"
        ),
        "{html}"
    );
}

/// ★ A reader whose copy is complete sees only the link.
#[test]
fn a_reader_whose_copy_is_complete_sees_only_the_link() {
    for authority in [Authority::Audit, Authority::Purge] {
        let html = ledger_head(authority);
        assert!(
            html.contains(
                "<p class=\"note download\"><a download=\"acme.nq\" \
                 href=\"/l/acme/export\">Download this ledger</a></p>"
            ),
            "{authority:?}: {html}"
        );
        assert!(!html.contains("left out"), "{authority:?}: {html}");
    }
}
