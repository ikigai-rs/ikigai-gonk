//! Ledger #5258. Exercise a scratch HTTP door once per page in the normal test build.
use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::{browse_graph_grants, grants_for_all, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{browse, compose_with, doors, quic, web};
use ikigai_store::DurableStore;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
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
    for n in 1..=5000 {
        data.push_str(&format!(r#"<urn:iki:ledger:item:{n}> a l:Item; l:number {n}; d:title "Budget item {n}"; l:status l:open; l:label "team-{}"; l:priority {}; d:created "2026-09-{:02}T12:00:00Z"^^<http://www.w3.org/2001/XMLSchema#dateTime> .
"#,n%20,n%5,1+n%28));
    }
    for n in 1..=100 {
        data.push_str(&format!(r#"<urn:comment:{n}> a l:Comment; l:onItem <urn:iki:ledger:item:1>; l:body "Progress note {n} on the measured item."; d:created "2026-10-01T12:{:02}:{:02}Z"^^<http://www.w3.org/2001/XMLSchema#dateTime> .
"#, n/60,n%60));
    }
    data.push_str(&format!(
        "<urn:iki:ledger:item:1> l:body \"{}End of long body\" .",
        "A paragraph describing the work and its acceptance criteria.\\n\\n".repeat(500)
    ));
    load(hub, "urn:iki:ledger:graph:default", &data);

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
    sh:resultSeverity <urn:iki:severity:major> ;     ik:annotates <urn:repo:demo:file:src/lib.rs> ;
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
    let hub = Arc::new(compose_with(
        store,
        Some(Arc::new(wired.space)),
        vec![],
        vec![],
        None,
        None,
        None,
    ));
    seed(&hub, &graph);
    let names = ["default".to_string()];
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
    });
    let http = Arc::new(doors::http_kernel(Arc::clone(&hub), web::space(face)));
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

    for (name, path) in [
        ("ledger", "/l/default"),
        ("item", "/l/default/item/1"),
        ("queue", "/queue"),
        ("dashboard", "/dashboard"),
    ] {
        let data = get(addr, path);
        println!("{name} {} {:?}", data.len(), start.elapsed());
        assert!(data.starts_with(b"HTTP/1.1 200 "), "{path}");
    }
}

fn get(addr: SocketAddr, path: &str) -> Vec<u8> {
    let mut stream = TcpStream::connect(addr).unwrap();
    write!(stream,"GET {path} HTTP/1.1\r\nHost: localhost:{}\r\nAccept: text/html\r\nAccept-Encoding: gzip\r\nSec-Fetch-Site: same-origin\r\nConnection: close\r\n\r\n",addr.port()).unwrap();
    let mut data = vec![];
    stream.read_to_end(&mut data).unwrap();
    data
}
