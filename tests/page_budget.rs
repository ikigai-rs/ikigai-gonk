//! Ledger #5258. Exercise a scratch HTTP door once per page in the normal test build.

use html5ever::tokenizer::{
    BufferQueue, StartTag, TagToken, Token, TokenSink, TokenSinkResult, Tokenizer,
};
use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::{browse_graph_grants, grants_for_all, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{browse, compose_with, doors, quic, web};
use ikigai_store::DurableStore;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

// Bulk-load fixed Turtle like facet_4140. Minting through append would put
// random IDs and the current time into the compressed representation.
fn load(hub: &Kernel, graph: &str, ttl: &str) {
    let mut request = Request::new(Verb::Sink, Iri::parse("urn:iki:store:load").unwrap());
    for (key, value) in [
        ("content", ttl),
        ("format", "text/turtle"),
        ("graph", graph),
    ] {
        request = request.with_arg(key, ArgRef::Inline(value.as_bytes().to_vec()));
    }
    futures::executor::block_on(hub.issue(request, &Capability::root())).unwrap();
}

fn seed(hub: &Kernel, graph: &browse::Graph) {
    let mut data = String::from("@prefix l: <https://ikigai-rs.dev/ns/ledger#> .\n@prefix d: <http://purl.org/dc/terms/> .\n");
    // The ledger inventory recognizes a ledger by the counter append creates.
    data.push_str("<urn:iki:ledger:default:counter> a l:Counter ; l:lastNumber 5000 .\n");
    for n in 1..=5000 {
        data.push_str(&format!(
            r#"<urn:iki:ledger:item:{n}> a l:Item; l:number {n}; d:title "Budget item {n}";
            l:status l:open; l:label "team-{}"; l:priority {};
            d:created "2026-09-{:02}T12:00:00Z"^^<http://www.w3.org/2001/XMLSchema#dateTime> .
"#,
            n % 20,
            n % 5,
            1 + n % 28
        ));
    }
    for n in 1..=100 {
        data.push_str(&format!(
            r#"<urn:comment:{n}> a l:Comment; l:onItem <urn:iki:ledger:item:1>;
            l:body "Progress note {n} on the measured item.";
            d:created "2026-10-01T12:{:02}:{:02}Z"^^<http://www.w3.org/2001/XMLSchema#dateTime> .
"#,
            n / 60,
            n % 60
        ));
    }
    data.push_str(&format!(
        "<urn:iki:ledger:item:1> l:body \"{}End of long body\" .",
        "A paragraph describing the work and its acceptance criteria.\\n\\n".repeat(500)
    ));
    load(hub, "urn:iki:ledger:graph:default", &data);

    for name in ["alpha", "beta"] {
        let data = format!(
            r#"@prefix l: <https://ikigai-rs.dev/ns/ledger#> .
@prefix d: <http://purl.org/dc/terms/> .
<urn:iki:ledger:{name}:counter> a l:Counter ; l:lastNumber 1 .
<urn:iki:ledger:{name}:item:1> a l:Item ; l:number 1 ; d:title "Budget item in {name}" ; l:status l:open ; d:created "2026-09-01T12:00:00Z"^^<http://www.w3.org/2001/XMLSchema#dateTime> ."#
        );
        load(hub, &format!("urn:iki:ledger:graph:{name}"), &data);
    }

    // Pending, serious findings with selectors, as in tests/queue.rs.
    let mut findings = String::from(
        r#"@prefix oa: <http://www.w3.org/ns/oa#> .
@prefix prov: <http://www.w3.org/ns/prov#> .
@prefix dcterms: <http://purl.org/dc/terms/> .
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ik: <https://ikigai-rs.dev/ns#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
"#,
    );
    for n in 1..=ikigai_gonk::rows::ROWS {
        let id = format!("{n:024x}");
        findings.push_str(&format!(
            r#"
  <urn:iki:finding:{id}> a prov:Entity ;
    dcterms:description "Budget finding {n}" ;
    dcterms:creator "a-test-reviewer" ;
    dcterms:created "2026-09-19T12:00:00Z"^^xsd:dateTime ;
    prov:wasGeneratedBy <urn:ikigai:browse:review:demo:src/lib.rs> ;
    sh:resultSeverity <urn:iki:severity:major> ;
    ik:annotates <urn:repo:demo:file:src/lib.rs> ;
    ik:repo "demo" ;
    ik:path "src/lib.rs" ;
    ik:contentHash "sha256:planted" ;
    oa:hasSelector <urn:iki:finding:{id}:selector:quote> ,
                   <urn:iki:finding:{id}:selector:position> .
  <urn:iki:finding:{id}:selector:quote> a oa:TextQuoteSelector ;
    oa:exact "first version" .
  <urn:iki:finding:{id}:selector:position> a oa:TextPositionSelector ;
    oa:start "4"^^xsd:nonNegativeInteger ;
    oa:end "17"^^xsd:nonNegativeInteger .
 "#
        ));
    }
    load(hub, graph.named().unwrap().as_str(), &findings);
}

#[test]
fn page_budget() {
    let start = Instant::now();
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join("src")).unwrap();
    std::fs::write(home.path().join("src/lib.rs"), "the first version\n").unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .thread_stack_size(ikigai_gonk::stack::THREAD_STACK_BYTES)
        .enable_all()
        .build()
        .unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let config = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(config.path());
    let graph = browse::Graph::chosen();
    let (store, _handle) = DurableStore::in_memory_shared_declaring(graph.sharer_writes()).unwrap();
    let wired = browse::wire(
        vec![("demo".into(), home.path().to_owned())],
        store.shared_writer().unwrap(),
        None,
        None,
        &graph,
        None,
    );
    let trigger = ikigai_gonk::trigger::Trigger {
        space: "reviews".into(),
        grant: None,
        root: config.path().to_owned(),
        arm: false,
    };
    ikigai_gonk::trigger::prepare(&trigger).unwrap();
    let spaces =
        ikigai_gonk::trigger::space(&trigger, Default::default(), false, Default::default());
    let clock = Arc::new(ikigai_core::FixedClock::at(1_798_070_400_000)); // 2026-12-24 UTC
    let hub = Arc::new(
        compose_with(
            store,
            Some(Arc::new(wired.space)),
            vec![],
            spaces,
            None,
            None,
            None,
        )
        .with_clock(clock.clone()),
    );
    seed(&hub, &graph);
    let names = [
        "default".to_string(),
        "alpha".to_string(),
        "beta".to_string(),
    ];
    let mut grants = grants_for_all(&names, Authority::Write).unwrap();
    grants.extend(browse_graph_grants(Authority::Write).unwrap());
    grants.extend([
        ikigai_browse::CAP_WILDCARD.to_string(),
        ikigai_browse::CAP_ANNOTATE.to_string(),
    ]);
    let passkeys = Arc::new(Passkeys::new(layout, addr.port()));
    let face = Arc::new(web::Web {
        hub: Arc::clone(&hub),
        ledgers: names.to_vec(),
        browse_roots: vec!["demo".to_string()].into(),
        passkeys: Arc::clone(&passkeys),
        rules: ikigai_gonk::rules::DEFAULT_RULES.into(),
        queue: ikigai_gonk::config::QueuePolicy::default(),
        epochs: Some(Arc::new(ikigai_gonk::watch::Epochs::new(["demo".into()]))),
        holder_aliases: Default::default(),
        display: Default::default(),
        page_assets: Default::default(),
        projects: Default::default(),
        toolbox: false,
        faces: Vec::new(),
        inquiry: None,
        workspaces: None,
        revs: web::rev::Revs::with_epoch(0xbe4631dd643c02da),
        decision: Default::default(),
    });
    let http = Arc::new(doors::http_kernel(Arc::clone(&hub), web::space(face)).with_clock(clock));
    let door = doors::HttpDoor {
        anonymous: grants,
        bind: addr,
        passkeys: Some(passkeys),
        public: Vec::new(),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        workspaces: None,
    };
    let _server = runtime.spawn(ikigai_web::serve_with_listener(
        http,
        doors::http_cap(door.clone()),
        listener,
        doors::edge_config(door),
    ));

    // Also cover the files linked only by a deployment, a face or a workspace.
    let mut static_files = BTreeSet::from([
        format!("/static/{}", ikigai_gonk::page_assets::GATE),
        format!("/static/{}", ikigai_gonk::face_frame::SHEET),
        "/static/workspace.js".to_string(),
    ]);
    let mut results = BTreeMap::new();
    let mut baseline = BTreeMap::new();
    let calls = Arc::new(Calls::default());
    hub.set_tracer(calls.clone());
    for (name, path, marker) in [
        ("ledger", "/l/default", "5000 open items"),
        ("item", "/l/default/item/1", "End of long body"),
        ("queue", "/queue", "Budget finding"),
        ("dashboard", "/dashboard", "5000 open"),
        // Ledger #5269: after the Queue, so the Queue's part reads the counts it left.
        (
            "decision",
            "/decision",
            "Decide 50 findings in the review Queue",
        ),
    ] {
        let mut totals = Totals::default();
        let response = totals.get(addr, path, "", 200);
        assert!(response.body.contains(marker), "{path}: missing {marker}");
        match name {
            "ledger" => assert_eq!(response.body.matches("Budget item ").count(), 50),
            "item" => assert_eq!(response.body.matches("Progress note ").count(), 100),
            "queue" => assert_eq!(
                response.body.matches(marker).count(),
                ikigai_gonk::rows::ROWS
            ),
            _ => (),
        }
        let loads = loads(&response.body);
        assert!(loads.values().any(|kind| *kind == "js"));
        assert!(loads.values().any(|kind| *kind == "css"));
        assert!(loads.contains_key("/queue/depth"));
        if name == "ledger" {
            assert!(loads
                .keys()
                .any(|path| path.starts_with("/l/default/facet?")));
        }
        for (url, kind) in loads {
            if url.starts_with("/static/") {
                static_files.insert(url.clone());
            }
            let asset = totals.get(addr, &url, if kind == "load" { HX } else { "" }, 200);
            match kind {
                "js" => totals.js += asset.body.len(),
                "css" => totals.css += asset.body.len(),
                "load" if url == "/queue/depth" => {
                    baseline.insert("queue_poll", asset.body);
                }
                _ => (),
            }
        }
        // web/gonk.js init (localhost with passkeys) and pagePoll.
        let session = totals.get(addr, "/auth/session", "", 200);
        for answer in [&response, &session] {
            assert!(
                answer.cache_control.contains("no-store"),
                "{path}: {}",
                answer.cache_control
            );
        }
        if matches!(name, "ledger" | "item") {
            let key = if name == "ledger" {
                "ledger_poll"
            } else {
                "item_poll"
            };
            baseline.insert(key, totals.get(addr, REV, HX, 200).body);
        }
        if name == "decision" {
            baseline.insert(
                "decision_poll",
                totals.get(addr, DECISION_REV, HX, 200).body,
            );
        }
        results.insert(name, totals.figures(&response, &calls));
    }
    // The Dashboard stores the first chart response's ETag in JS.
    let chart = Totals::default().get(addr, CHART, HX, 200);
    assert!(!chart.etag.is_empty());
    calls.take();
    for (name, path) in [
        ("ledger_poll", REV),
        ("item_poll", REV),
        ("queue_poll", "/queue/depth"),
        ("dashboard_poll", CHART),
        ("instance_poll", "/instance"),
        ("decision_poll", DECISION_REV),
    ] {
        let mut totals = Totals::default();
        let response = if path == CHART {
            totals.get(
                addr,
                path,
                &format!("{HX}If-None-Match: {}\r\n", chart.etag),
                304,
            )
        } else {
            totals.get(addr, path, if path == "/instance" { "" } else { HX }, 200)
        };
        if let Some(first) = baseline.get(name) {
            assert_eq!(&response.body, first, "{name} changed without a write");
        }
        match path {
            REV | DECISION_REV => assert!(response.body.contains("data-rev=")),
            "/queue/depth" => assert!(response.body.contains("50 serious findings")),
            "/instance" => assert_eq!(response.body, ikigai_gonk::instance::id()),
            _ => (),
        }
        results.insert(name, totals.figures(&response, &calls));
    }
    check(results, start);
    // Keep repeat requests out of the first-load measurements (ledger #5273).
    check_static_files(addr, static_files);
}

fn check_static_files(addr: SocketAddr, paths: BTreeSet<String>) {
    let mut probe = Totals::default();
    for path in paths {
        let first = probe.get(addr, &path, "", 200);
        assert_eq!(first.cache_control, "public, no-cache", "{path}");
        assert!(!first.etag.is_empty(), "{path}");
        let condition = format!("If-None-Match: {}\r\n", first.etag);
        let repeat = probe.get(addr, &path, &condition, 304);
        assert!(repeat.body.is_empty(), "{path}");
        assert_eq!(repeat.etag, first.etag, "{path}");
        assert_eq!(repeat.cache_control, first.cache_control, "{path}");
    }

    // Captured by serving web/gonk.js from ec34463 at this same URL. A browser
    // with that build cached must receive today's complete script and a new tag.
    let old = r#""9c57948d6e04979dcb732339c44269e30491ca028038202d6bba0c008e605184""#;
    let updated = probe.get(
        addr,
        "/static/gonk.js",
        &format!("If-None-Match: {old}\r\n"),
        200,
    );
    assert_ne!(updated.etag, old);
    assert_eq!(updated.body, include_str!("../web/gonk.js"));
}

const REV: &str = "/l/default/rev";
const DECISION_REV: &str = "/rev/decision";
const CHART: &str = "/dashboard/chart/default";
const HX: &str = "HX-Request: true\r\n";

#[derive(Default)]
struct Calls(AtomicUsize);
impl ikigai_core::Tracer for Calls {
    fn record(&self, _: ikigai_core::TraceEvent) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}
impl Calls {
    fn take(&self) -> usize {
        self.0.swap(0, Ordering::Relaxed)
    }
}

#[derive(Default)]
struct Totals {
    requests: usize,
    wire: usize,
    js: usize,
    css: usize,
}

struct Response {
    body: String,
    etag: String,
    cache_control: String,
}

impl Totals {
    fn get(&mut self, addr: SocketAddr, path: &str, extra: &str, status: u16) -> Response {
        assert!(
            path.starts_with('/') && !path.starts_with("//"),
            "unexpected resource {path}"
        );
        let mut stream = TcpStream::connect(addr).unwrap_or_else(|err| panic!("{path}: {err}"));
        let accept = if path == "/auth/session" {
            "application/json"
        } else if path.starts_with("/static/") || path == "/instance" || path == REV {
            "*/*"
        } else {
            "text/html"
        };
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: localhost:{}\r\nAccept: {accept}\r\n\
             Accept-Encoding: gzip\r\nSec-Fetch-Site: same-origin\r\n\
             {extra}Connection: close\r\n\r\n",
            addr.port()
        )
        .unwrap();
        let mut data = vec![];
        stream.read_to_end(&mut data).unwrap();
        self.requests += 1;
        self.wire += data.len();
        let (head, body) = std::str::from_utf8(&data)
            .unwrap()
            .split_once("\r\n\r\n")
            .unwrap();
        assert!(
            head.starts_with(&format!("HTTP/1.1 {status} ")),
            "{path}: {head}"
        );
        let header = |key: &str| {
            head.lines()
                .filter_map(|s| s.split_once(':'))
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v.trim())
        };
        assert!(
            header("Content-Encoding").is_none(),
            "update the gzip probe for encoded responses"
        );
        if status == 200 {
            assert!(!body.is_empty(), "{path}");
            let media = header("Content-Type").unwrap_or_default();
            if path.ends_with(".js") {
                assert!(media.contains("javascript"), "{path}: {media}");
            } else if path.ends_with(".css") {
                assert!(media.starts_with("text/css"), "{path}: {media}");
            }
            assert_eq!(
                header("Content-Length").unwrap().parse::<usize>().unwrap(),
                body.len(),
                "{path}"
            );
        }
        Response {
            body: body.into(),
            cache_control: header("Cache-Control").unwrap_or_default().into(),
            etag: header("etag").unwrap_or_default().into(),
        }
    }

    fn figures(&self, response: &Response, calls: &Calls) -> Figures {
        // The door currently sends identity even when offered gzip. Compress the
        // delivered body separately, fixing just the random 32-hex restart ID.
        // Neither the raw count nor the wire total uses the replacement.
        let body = response.body.replace(
            ikigai_gonk::instance::id(),
            "e4969a3448427ebfda9cbe12458e2010",
        );
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(body.as_bytes()).unwrap();
        let gzip = if body.is_empty() {
            0
        } else {
            encoder.finish().unwrap().len()
        };
        [
            ("raw", response.body.len()),
            ("gzip", gzip),
            ("js", self.js),
            ("css", self.css),
            ("wire", self.wire),
            ("requests", self.requests),
            ("calls", calls.take()),
        ]
    }
}

type Figures = [(&'static str, usize); 7];

fn check(results: BTreeMap<&str, Figures>, start: Instant) {
    let mut budgets: BTreeMap<String, BTreeMap<String, [usize; 2]>> =
        toml::from_str(include_str!("page-budgets.toml")).unwrap();
    let mut failures = Vec::new();
    for (page, figures) in results {
        let mut limits = budgets
            .remove(page)
            .unwrap_or_else(|| panic!("missing budget for {page}"));
        print!("{page}");
        for (key, actual) in figures {
            let [last, limit] = limits
                .remove(key)
                .unwrap_or_else(|| panic!("missing {page}.{key} budget"));
            print!(" {key}={actual}/{limit}");
            if actual > limit {
                failures.push(format!(
                    "{page}.{key} measured {actual}, limit {limit}, last {last}"
                ));
            }
        }
        println!();
        assert!(
            limits.is_empty(),
            "unmeasured figures for {page}: {limits:?}"
        );
    }
    assert!(budgets.is_empty(), "unmeasured pages: {budgets:?}");
    println!(
        "Page budget elapsed (informational): {:.2?}",
        start.elapsed()
    );
    assert!(
        failures.is_empty(),
        "{}\nIf intentional, update [last, limit] and the reason in tests/page-budgets.toml, \
         then rerun cargo test --locked --test page_budget -- --nocapture",
        failures.join("\n")
    );
}

type Loads = BTreeMap<String, &'static str>;

#[derive(Default)]
struct Links(RefCell<Loads>);
impl TokenSink for Links {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        if let TagToken(tag) = token {
            if tag.kind == StartTag {
                let attr = |name: &str| {
                    tag.attrs
                        .iter()
                        .find(|a| &*a.name.local == name)
                        .map(|a| a.value.as_ref())
                        .unwrap_or("")
                };
                let (path, kind) = match tag.name.as_ref() {
                    "script" if !attr("src").is_empty() => (attr("src"), "js"),
                    "link" if attr("rel") == "stylesheet" => (attr("href"), "css"),
                    "img" => (attr("src"), "image"),
                    _ if attr("hx-trigger").starts_with("load") => (attr("hx-get"), "load"),
                    _ => return TokenSinkResult::Continue,
                };
                self.0.borrow_mut().insert(path.into(), kind);
            }
        }
        TokenSinkResult::Continue
    }
}

fn loads(html: &str) -> Loads {
    let input = BufferQueue::default();
    input.push_back(html.into());
    let tokenizer = Tokenizer::new(Links::default(), Default::default());
    let _ = tokenizer.feed(&input);
    assert!(input.is_empty(), "incomplete HTML scan");
    tokenizer.end();
    tokenizer.sink.0.into_inner()
}
