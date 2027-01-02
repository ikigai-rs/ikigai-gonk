//! Ledger [#2967](http://localhost:1062/l/default/item/2967): an open Dashboard refreshes each chart
//! and agent table by polling its own fragment, with a validator, and a person can pause it.
//!
//! These read the door over real HTTP. What a browser does with it (a close updating the chart, focus
//! staying put, the pause surviving a reload) is `tests/browser/dashboard_poll_2967.mjs`. The ledger
//! names are neutral samples.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, TraceEvent, Tracer, Verb};
use ikigai_gonk::grants::{grants_for_all, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{compose_with, dashboard, doors, quic, web};
use ikigai_ledger::Ledger;
use ikigai_store::DurableStore;

const CSS: &str = include_str!("../web/gonk.css");
const JS: &str = include_str!("../web/gonk.js");

struct Server {
    addr: SocketAddr,
    hub: Arc<Kernel>,
    http: Arc<Kernel>,
    _config: tempfile::TempDir,
}

/// One HTTP answer.
struct Answer {
    status: u16,
    head: String,
    body: String,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    fn etag(&self) -> String {
        self.header("etag")
            .unwrap_or_else(|| panic!("no ETag: {}", self.head))
            .to_string()
    }
}

fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).expect("a test IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

impl Server {
    /// A server configured with `configured` ledgers, whose anonymous caller reads `readable`.
    fn readers(configured: &[&str], readable: &[&str]) -> Server {
        Self::readers_with(configured, readable, Vec::new())
    }

    fn readers_with(
        configured: &[&str],
        readable: &[&str],
        mounted: Vec<Arc<dyn ikigai_core::Space>>,
    ) -> Server {
        Self::readers_with_clock(configured, readable, mounted, None)
    }

    fn readers_with_clock(
        configured: &[&str],
        readable: &[&str],
        mounted: Vec<Arc<dyn ikigai_core::Space>>,
        clock: Option<Arc<dyn ikigai_core::Clock>>,
    ) -> Server {
        let names: Vec<String> = readable.iter().map(|s| s.to_string()).collect();
        let anonymous = grants_for_all(&names, Authority::Read).unwrap();
        // The door's stacks, as `main` builds them: the agent questions go deep.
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
        let hub = compose_with(
            DurableStore::in_memory().unwrap(),
            None,
            mounted,
            Vec::new(),
            None,
            None,
            None,
        );
        let hub = Arc::new(if let Some(clock) = clock {
            hub.with_clock(clock)
        } else {
            hub
        });
        let passkeys = Arc::new(Passkeys::new(layout, addr.port()));
        let face = Arc::new(web::Web {
            hub: Arc::clone(&hub),
            ledgers: configured.iter().map(|s| s.to_string()).collect(),
            browse_roots: Vec::new().into(),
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
            decision: Default::default(),
        });
        let http = Arc::new(doors::http_kernel(Arc::clone(&hub), web::space(face)));
        let door = doors::HttpDoor {
            anonymous,
            bind: addr,
            passkeys: Some(passkeys),
            public: Vec::new(),
            anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
            public_origin: None,
            workspaces: None,
        };
        let serving = Arc::clone(&http);
        std::thread::spawn(move || {
            runtime.block_on(ikigai_web::serve_with_listener(
                serving,
                doors::http_cap(door.clone()),
                listener,
                doors::edge_config(door),
            ))
        });
        Server {
            addr,
            hub,
            http,
            _config: config,
        }
    }

    /// A GET from this page's own script, with whatever `extra` header lines it adds.
    fn get(&self, path: &str, extra: &str) -> Answer {
        let mut stream = TcpStream::connect(self.addr).expect("connect");
        let head = format!(
            "GET {path} HTTP/1.1\r\nHost: localhost:{}\r\nAccept: text/html,*/*;q=0.8\r\n\
             Sec-Fetch-Site: same-origin\r\nHX-Request: true\r\n{extra}Connection: close\r\n\r\n",
            self.addr.port()
        );
        stream.write_all(head.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
        Answer {
            status: head.split_whitespace().nth(1).unwrap().parse().unwrap(),
            head: head.to_string(),
            body: body.to_string(),
        }
    }

    fn if_none_match(&self, path: &str, tag: &str) -> Answer {
        self.get(path, &format!("If-None-Match: {tag}\r\n"))
    }

    fn ok(&self, path: &str) -> Answer {
        let answer = self.get(path, "");
        assert_eq!(answer.status, 200, "{path}: {}", answer.body);
        answer
    }

    /// A browser's navigation to the page.
    fn page(&self) -> String {
        self.page_at("/dashboard")
    }

    /// A browser's navigation to `path`.
    fn page_at(&self, path: &str) -> String {
        let mut stream = TcpStream::connect(self.addr).expect("connect");
        let head = format!(
            "GET {path} HTTP/1.1\r\nHost: localhost:{}\r\nAccept: text/html,*/*;q=0.8\r\n\
             Sec-Fetch-Site: none\r\nConnection: close\r\n\r\n",
            self.addr.port()
        );
        stream.write_all(head.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        body.replace('\'', "\"")
    }

    fn act(&self, ledger: &str, action: &str, args: &[(&str, &str)]) {
        let iri = format!("{}{action}", Ledger::parse(ledger).unwrap().prefix());
        futures::executor::block_on(Kernel::issue(
            &self.hub,
            request(Verb::Sink, &iri, args),
            &Capability::root(),
        ))
        .unwrap_or_else(|e| panic!("{iri}: {e}"));
    }

    fn file(&self, ledger: &str, title: &str) {
        self.act(ledger, "append", &[("content", title)]);
    }

    fn item_iri(&self, ledger: &str, id: &str) -> String {
        let iri = Ledger::parse(ledger).unwrap().item(id);
        let answer = futures::executor::block_on(self.hub.issue(
            request(Verb::Source, &iri, &[("as", "application/json")]),
            &Capability::root(),
        ))
        .unwrap();
        let doc: serde_json::Value = serde_json::from_slice(&answer.bytes).unwrap();
        doc["item"]["iri"].as_str().unwrap().to_string()
    }

    fn load(&self, ledger: &str, turtle: &str) {
        let graph = Ledger::parse(ledger).unwrap().graph();
        futures::executor::block_on(self.hub.issue(
            request(
                Verb::Sink,
                "urn:iki:store:load",
                &[
                    ("graph", &graph),
                    ("format", "text/turtle"),
                    ("content", turtle),
                ],
            ),
            &Capability::root(),
        ))
        .unwrap();
    }

    /// Lose every `closedAt` in `ledger`, the state `counts` refuses until a backfill.
    fn undate_closes(&self, ledger: &str) {
        let graph = Ledger::parse(ledger).unwrap().graph();
        let update = format!(
            "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>\n\
             WITH <{graph}> DELETE {{ ?item ledger:closedAt ?at }} \
             WHERE {{ ?item ledger:closedAt ?at }}"
        );
        futures::executor::block_on(Kernel::issue(
            &self.hub,
            request(
                Verb::Sink,
                "urn:iki:store:graph-update",
                &[("graph", graph.as_str()), ("content", &update)],
            ),
            &Capability::root(),
        ))
        .expect("the update applies");
    }
}

#[test]
fn a_fragment_answers_304_while_unchanged_and_200_after_a_write() {
    let server = Server::readers(&["default"], &["default"]);
    server.file("default", "sample item");
    for path in ["/dashboard/chart/default", "/dashboard/agents/default"] {
        let first = server.ok(path);
        assert!(first.body.contains("data-live"), "{}", first.body);
        // ★ No browser cache holds a viewer's numbers: the page's script sends the validator.
        assert_eq!(first.header("cache-control"), Some("no-store"), "{path}");
        let unchanged = server.if_none_match(path, &first.etag());
        assert_eq!(unchanged.status, 304, "{path}");
        assert_eq!(unchanged.body, "", "{path}: a 304 costs no body");
        assert_eq!(unchanged.etag(), first.etag(), "{path}");
        // A validator it never handed out is not a match.
        assert_eq!(
            server.if_none_match(path, "\"other\"").status,
            200,
            "{path}"
        );
    }

    let chart = "/dashboard/chart/default";
    let before = server.ok(chart).etag();
    assert!(server.ok(chart).body.contains(": 1 open, 0 closed."));
    server.act("default", "close", &[("item", "1"), ("reason", "done")]);
    let after = server.if_none_match(chart, &before);
    assert_eq!(after.status, 200, "a write changes the chart");
    assert_ne!(after.etag(), before);
    assert!(after.body.contains(": 0 open, 1 closed."), "{}", after.body);
    assert_eq!(server.if_none_match(chart, &after.etag()).status, 304);

    // An agent who claims is a new row in that ledger's table.
    let table = "/dashboard/agents/default";
    let before = server.ok(table).etag();
    server.file("default", "another");
    server.act(
        "default",
        "claim",
        &[("item", "2"), ("content", "sample-agent")],
    );
    let after = server.if_none_match(table, &before);
    assert_eq!(after.status, 200);
    assert!(after.body.contains("sample-agent"), "{}", after.body);
}

/// The poll fetches the view the page composed, not a second drawing of it.
#[test]
fn the_page_is_made_of_the_fragments_it_polls() {
    let server = Server::readers(&["default", "alpha"], &["default", "alpha"]);
    server.file("alpha", "sample item");
    for (tab, path) in [
        ("/dashboard/ledgers", "/dashboard/chart/default"),
        ("/dashboard/ledgers", "/dashboard/chart/alpha"),
        ("/dashboard/agents", "/dashboard/agents/default"),
        ("/dashboard/agents", "/dashboard/agents/alpha"),
    ] {
        let page = server.page_at(tab);
        let fragment = server.ok(path).body.replace('\'', "\"");
        assert!(page.contains(&fragment), "{path}: {fragment}\n\n{page}");
        for wired in [
            format!("hx-get=\"{path}\""),
            format!(
                "hx-trigger=\"every {}, gonk:refresh\"",
                dashboard::POLL_EVERY
            ),
            "hx-swap=\"outerHTML\"".to_string(),
            "hx-sync=\"this:drop\"".to_string(),
            "data-ui-quiet=\"\"".to_string(),
        ] {
            assert!(fragment.contains(&wired), "{wired}: {fragment}");
        }
    }
    // The sentence that names the tables' minute moves with them, and is not news.
    let page = server.page_at("/dashboard/agents");
    assert!(page.contains("data-live=\"note\""), "{page}");
    assert!(page.contains("hx-get=\"/dashboard/agents-note\""), "{page}");
    assert!(server.ok("/dashboard/agents-note").body.contains("As of "));
}

#[test]
fn the_page_names_its_pause_control_and_is_honest_with_no_script() {
    let server = Server::readers(&["default"], &["default"]);
    let page = server.page();
    let button =
        "<button hidden=\"hidden\" id=\"dashboard-pause\" type=\"button\">Pause updates</button>";
    assert!(page.contains(button), "{page}");
    // Before what it pauses, so nobody has to get past the updates to reach it.
    assert!(page.find(button).unwrap() < page.find("id=\"dashboard-ledgers\"").unwrap());
    // With no script nothing polls, so there is nothing to pause and the sentence says so…
    assert!(
        page.contains(">These numbers are as of when this page loaded.</span>"),
        "{page}"
    );
    // …and the script has the running sentence from the server, with the cadence in it.
    assert!(
        page.contains("data-running=\"These numbers update every 30 seconds"),
        "{page}"
    );
    assert_eq!(dashboard::POLL_EVERY, "30s");
    // One live region: an update is said in #status, and the fragments carry none of their own.
    assert_eq!(page.matches("aria-live").count(), 1, "{page}");
    // Nothing to pause on a page with no chart.
    let nobody = Server::readers(&["default"], &[]);
    assert!(!nobody.page().contains("dashboard-pause"));
}

/// ★ `counts` refuses until an operator runs `backfill-closed-at`, and no poll can change that.
#[test]
fn a_chart_whose_counts_refuse_keeps_its_sentence_and_is_not_polled() {
    let server = Server::readers(&["default", "alpha"], &["default", "alpha"]);
    server.file("default", "sample item");
    server.file("alpha", "sample item");
    server.act("default", "close", &[("item", "1"), ("reason", "done")]);
    let healthy = server.ok("/dashboard/chart/default");
    assert!(healthy.body.contains("hx-get"), "{}", healthy.body);
    server.undate_closes("default");

    let page = server.page();
    assert!(page.contains("backfill-closed-at"), "{page}");
    assert!(
        !page.contains("hx-get=\"/dashboard/chart/default\""),
        "{page}"
    );
    assert!(page.contains("hx-get=\"/dashboard/chart/alpha\""), "{page}");
    // Its agent table is still good, and the other chart still draws.
    let agents = server.page_at("/dashboard/agents");
    assert!(
        agents.contains("hx-get=\"/dashboard/agents/default\""),
        "{agents}"
    );
    // A page open across the moment it began refusing: its answer brings the sentence and no timer.
    let refused = server.if_none_match("/dashboard/chart/default", &healthy.etag());
    assert_eq!(refused.status, 200);
    assert!(
        refused.body.contains("backfill-closed-at"),
        "{}",
        refused.body
    );
    assert!(!refused.body.contains("hx-get"), "{}", refused.body);
}

/// ★ The read runs under the viewer's capability before any validator is compared, so a viewer who
/// lost the grant is refused, not told their old numbers still stand.
#[test]
fn a_ledger_the_viewer_may_not_read_is_refused_whatever_the_validator() {
    let server = Server::readers(&["default", "secret"], &["default"]);
    server.file("secret", "sample item");
    assert!(!server.page().contains("/dashboard/chart/secret"));
    assert!(!server
        .page_at("/dashboard/agents")
        .contains("/dashboard/agents/secret"));
    for path in ["/dashboard/chart/secret", "/dashboard/agents/secret"] {
        assert_eq!(server.get(path, "").status, 403, "{path}");
        assert_eq!(server.if_none_match(path, "*").status, 403, "{path}");
    }
}

/// The ledger page's chart has its own request to be drawn by: only the Dashboard polls.
#[test]
fn the_ledger_page_does_not_poll_its_chart() {
    let server = Server::readers(&["default"], &["default"]);
    server.file("default", "sample item");
    let page = server.ok("/l/default").body;
    assert!(page.contains("<figure"), "{page}");
    assert!(!page.contains("data-live"), "{page}");
}

#[derive(Default)]
struct Collect(Mutex<Vec<TraceEvent>>);

impl Tracer for Collect {
    fn record(&self, event: TraceEvent) {
        self.0.lock().unwrap().push(event);
    }
}

/// The hub's work for one poll of `iri`: store queries, and transforms that ran rather than hit.
fn one_poll(server: &Server, iri: &str, reader: &Capability) -> (usize, usize) {
    let trace = Arc::new(Collect::default());
    server.hub.set_tracer(trace.clone());
    futures::executor::block_on(server.http.issue_traced(
        request(Verb::Source, iri, &[]),
        reader,
        Arc::new(Collect::default()),
    ))
    .expect("the fragment answers");
    server.hub.clear_tracer();
    let events = std::mem::take(&mut *trace.0.lock().unwrap());
    (
        events
            .iter()
            .filter(|e| e.target.starts_with("urn:iki:store:"))
            .count(),
        events
            .iter()
            .filter(|e| e.target == ikigai_gonk::render::RENDER_IRI && !e.cache_hit)
            .count(),
    )
}

/// Cheap by construction, the numbers the pull request quotes with its timings: between writes a
/// poll asks the store nothing and transforms nothing.
#[test]
fn a_poll_between_writes_asks_the_store_nothing() {
    let names = ["default".to_string()];
    let server = Server::readers(&["default"], &["default"]);
    server.file("default", "sample item");
    let reader = Capability::scoped(grants_for_all(&names, Authority::Read).unwrap());
    let chart = "urn:iki:gonk:fragment:dashboard-chart:default";
    let table = "urn:iki:gonk:fragment:dashboard-agents:default";

    assert_eq!(one_poll(&server, chart, &reader), (9, 1), "cold");
    assert_eq!(one_poll(&server, table, &reader), (1, 1), "cold");
    for _ in 0..3 {
        assert_eq!(one_poll(&server, chart, &reader), (0, 0), "idle");
        assert_eq!(one_poll(&server, table, &reader), (0, 0), "idle");
    }
    // As on a cold load, one daily series and eight inventory reads for the written ledger. A table
    // with no agents is read again and its document has not changed, so it is not drawn.
    server.file("default", "another");
    assert_eq!(one_poll(&server, chart, &reader), (9, 1), "after a write");
    assert_eq!(one_poll(&server, table, &reader), (1, 0), "after a write");
    assert_eq!(one_poll(&server, chart, &reader), (0, 0), "idle again");
}

#[test]
fn one_chart_does_not_read_another_ledger() {
    let server = Server::readers(&["default", "other"], &["default", "other"]);
    server.file("default", "one");
    server.file("other", "two");
    let reader = Capability::scoped(
        grants_for_all(&["default".into(), "other".into()], Authority::Read).unwrap(),
    );
    let trace = Arc::new(Collect::default());
    server.hub.set_tracer(trace.clone());
    futures::executor::block_on(server.http.issue_traced(
        request(
            Verb::Source,
            "urn:iki:gonk:fragment:dashboard-chart:default",
            &[],
        ),
        &reader,
        Arc::new(Collect::default()),
    ))
    .unwrap();
    server.hub.clear_tracer();
    let events = trace.0.lock().unwrap();
    let store = events
        .iter()
        .filter(|e| e.target.starts_with("urn:iki:store:"))
        .count();
    assert_eq!(store, 9, "one chart should read only one ledger");
    let reads: Vec<_> = events
        .iter()
        .filter(|e| e.target == "urn:iki:ledger:ledgers")
        .collect();
    assert_eq!(reads.len(), 1, "{reads:?}");
    let scopes = reads[0].capability.as_ref().unwrap();
    assert_eq!(scopes.len(), 2, "{scopes:?}");
    assert!(scopes.contains(&"urn:cap:ledger:read:default".to_string()));
    assert!(scopes.contains(&ikigai_store::cap_read_graph(
        &Ledger::parse("default").unwrap().graph()
    )));
}

#[test]
#[ignore = "timing measurement"]
fn measure_thirty_one_chart_polls() {
    use std::time::Instant;
    let names: Vec<String> = (0..31).map(|n| format!("bench{n:02}")).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let server = Arc::new(Server::readers(&refs, &refs));
    for name in &names {
        server.file(name, "sample item");
    }
    let mut data = String::from("@prefix l: <https://ikigai-rs.dev/ns/ledger#> . @prefix d: <http://purl.org/dc/terms/> .\n");
    for n in 2..=5000 {
        let item = format!("urn:iki:ledger:bench00:item:budget{n:05}");
        data.push_str(&format!("<{item}> a l:Item; l:number {n}; l:status l:open; d:title \"Budget item {n}\"; d:created \"2026-01-01T00:00:00Z\"^^<http://www.w3.org/2001/XMLSchema#dateTime> .\n"));
        if n <= 501 {
            data.push_str(&format!("<{item}> l:closeWhen <{item}:condition> . <{item}:condition> a l:Condition; l:requires <{item}:requirement> . <{item}:requirement> a l:Requirement; l:partyLink l:parent; l:onItem <{item}> .\n"));
        }
    }
    server.load("bench00", &data);
    for name in &names {
        let chart = server.ok(&format!("/dashboard/chart/{name}"));
        assert!(!chart
            .body
            .contains("Close condition counts are unavailable"));
    }
    server.file(&names[0], "write before measurement");
    let start = Instant::now();
    for batch in names.chunks(6) {
        std::thread::scope(|scope| {
            for name in batch {
                let server = &server;
                scope.spawn(move || {
                    let chart = server.ok(&format!("/dashboard/chart/{name}"));
                    assert!(!chart
                        .body
                        .contains("Close condition counts are unavailable"));
                });
            }
        });
    }
    eprintln!(
        "31 polls, 6 at once after one write: {} ms",
        start.elapsed().as_millis()
    );
}

#[test]
fn a_condition_with_too_many_parties_shows_the_ledgers_reason() {
    let server = Server::readers(&["default"], &["default"]);
    server.file("default", "Parent");
    let parent = server.item_iri("default", "1");
    server.act("default", "item:1:condition", &[("content", CONDITION)]);
    let mut data = String::from("@prefix l: <https://ikigai-rs.dev/ns/ledger#> .\n");
    for n in 0..199 {
        data.push_str(&format!("<urn:iki:ledger:default:item:child{n:04}{}> a l:Item; l:status l:open; l:parent <{parent}> .\n", "x".repeat(200)));
    }
    server.load("default", &data);
    let result = futures::executor::block_on(server.hub.issue(
        request(
            Verb::Source,
            "urn:iki:ledger:default:item:1:condition",
            &[("as", "application/json")],
        ),
        &Capability::root(),
    ));
    let error = match result {
        Err(error) => error,
        Ok(_) => panic!("expected ledger refusal"),
    };
    let ikigai_core::Error::Conflict(reason) = error else {
        panic!("expected ledger refusal: {error}")
    };
    assert!(reason.contains("host's bound"), "{reason}");
    let page = server.page_at("/l/default/item/1");
    assert!(page.contains("close condition cannot be checked"), "{page}");
    assert!(page.contains("host&apos;s bound"), "{page}");
}

#[test]
fn missing_unreadable_party_shows_iri_and_explanation() {
    let server = Server::readers(&["default", "secret"], &["default"]);
    server.file("default", "Parent");
    server.file("secret", "Private title must stay private");
    let parent = server.item_iri("default", "1");
    let secret = server.item_iri("secret", "1");
    let related = CONDITION.replace("ledger:parent", "ledger:related");
    server.act("default", "item:1:condition", &[("content", &related)]);
    server.load(
        "default",
        &format!(
            "@prefix l: <https://ikigai-rs.dev/ns/ledger#> . <{parent}> l:related <{secret}> ."
        ),
    );
    let page = server.page_at("/l/default/item/1");
    assert!(page.contains(&secret), "{page}");
    assert!(!page.contains("Private title must stay private"), "{page}");
    assert!(page.contains("An item in a ledger you cannot read is shown by its IRI, with the state this ledger recorded."), "{page}");
    assert!(!page.contains("href=\"/l/secret/item/"), "{page}");
    let reader = Capability::scoped(grants_for_all(&["default".into()], Authority::Read).unwrap());
    let answer = futures::executor::block_on(server.hub.issue(
        request(
            Verb::Source,
            "urn:iki:ledger:default:item:1:condition",
            &[("as", "application/json")],
        ),
        &reader,
    ))
    .unwrap();
    let condition: serde_json::Value = serde_json::from_slice(&answer.bytes).unwrap();
    let why = condition["close"]["missing"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gap| gap["party"] == secret)
        .unwrap()["why"]
        .as_str()
        .unwrap();
    assert!(page.contains(why), "{page}");
}

#[test]
fn requirement_markup_is_escaped_on_doctor_and_item() {
    let server = Server::readers(&["default"], &["default"]);
    server.file("default", "Parent");
    let condition = CONDITION
        .replace("child work", "&lt;not XML&gt;")
        .replace("&lt;not XML&gt;", r#"<script> \"quote\""#);
    server.act("default", "item:1:condition", &[("content", &condition)]);
    for path in ["/l/default/doctor", "/l/default/item/1"] {
        let page = server.page_at(path);
        assert!(page.contains("&lt;script&gt;"), "{path}: {page}");
        assert!(page.contains("quote"), "{path}: {page}");
        assert!(!page.contains("<script> &quot;quote"), "{path}: {page}");
    }
}

struct RefusedCondition;
#[async_trait::async_trait]
impl ikigai_core::Endpoint for RefusedCondition {
    async fn invoke(
        &self,
        _: &ikigai_core::Invocation<'_>,
    ) -> ikigai_core::Result<ikigai_core::Representation> {
        Err(ikigai_core::Error::Conflict(
            "condition has too many parties <script> & \"quote\"".into(),
        ))
    }
    fn name(&self) -> &str {
        "refused-condition"
    }
    fn describe(&self) -> ikigai_core::Description {
        ikigai_core::Description::new(self.name()).verb(Verb::Source)
    }
}

#[test]
fn the_item_page_explains_a_refused_condition() {
    let overlay = ikigai_core::EndpointSpace::new().bind(
        ikigai_core::Exact::new("urn:iki:ledger:default:item:1:condition"),
        RefusedCondition,
    );
    let server = Server::readers_with(&["default"], &["default"], vec![Arc::new(overlay)]);
    server.file("default", "parent");
    let page = server.page_at("/l/default/item/1");
    assert!(
        page.contains("condition has too many parties &lt;script&gt; &amp;"),
        "{page}"
    );
    assert!(!page.contains("<script> &"));
}

struct MovingClock(AtomicU64);
impl ikigai_core::Clock for MovingClock {
    fn now(&self) -> ikigai_core::Time {
        ikigai_core::Time::from_millis(self.0.load(Ordering::SeqCst))
    }
}

struct BrokenInventory(Arc<AtomicUsize>);

#[async_trait::async_trait]
impl ikigai_core::Endpoint for BrokenInventory {
    async fn invoke(
        &self,
        inv: &ikigai_core::Invocation<'_>,
    ) -> ikigai_core::Result<ikigai_core::Representation> {
        if inv.capability.allows("urn:cap:ledger:read:other") {
            self.0.fetch_add(1, Ordering::SeqCst);
            return Err(ikigai_core::Error::Endpoint("injected failure".into()));
        }
        let body = r#"{"schema":1,"ledgers":[{"name":"default","graph":"urn:iki:ledger:graph:default","open":2,"total":2,"condition_stuck":2}]}"#;
        Ok(ikigai_core::Representation::new(
            ikigai_core::ReprType::new("application/json"),
            body.as_bytes().to_vec(),
        )
        .cacheable())
    }
    fn name(&self) -> &str {
        "broken-inventory"
    }
    fn describe(&self) -> ikigai_core::Description {
        ikigai_core::Description::new(self.name()).verb(Verb::Source)
    }
}

#[test]
fn a_failed_inventory_is_isolated_and_cached_until_a_write() {
    let calls = Arc::new(AtomicUsize::new(0));
    let overlay = ikigai_core::EndpointSpace::new().bind(
        ikigai_core::Exact::new("urn:iki:ledger:ledgers"),
        BrokenInventory(calls.clone()),
    );
    let server = Server::readers_with(
        &["default", "other"],
        &["default", "other"],
        vec![Arc::new(overlay)],
    );
    server.file("default", "one");
    server.file("other", "two");
    assert!(server
        .ok("/dashboard/chart/default")
        .body
        .contains("2 items cannot be closed"));
    assert!(server
        .ok("/dashboard/chart/other")
        .body
        .contains("Close condition counts are unavailable"));
    assert!(server
        .ok("/dashboard/chart/other")
        .body
        .contains("Close condition counts are unavailable"));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let reader = Capability::scoped(
        grants_for_all(&["default".into(), "other".into()], Authority::Read).unwrap(),
    );
    one_poll(
        &server,
        "urn:iki:gonk:fragment:dashboard-chart:other",
        &reader,
    );
    let before = calls.load(Ordering::SeqCst);
    server.file("default", "another ledger changed");
    assert!(server
        .ok("/dashboard/chart/other")
        .body
        .contains("Close condition counts are unavailable"));
    assert_eq!(calls.load(Ordering::SeqCst), before);
    assert_eq!(
        one_poll(
            &server,
            "urn:iki:gonk:fragment:dashboard-chart:other",
            &reader
        )
        .0,
        0
    );
    assert_eq!(calls.load(Ordering::SeqCst), before);
    server.file("other", "changed");
    assert!(server
        .ok("/dashboard/chart/other")
        .body
        .contains("Close condition counts are unavailable"));
    assert_eq!(calls.load(Ordering::SeqCst), before + 1);
}

#[test]
fn a_failed_inventory_is_retried_after_one_minute() {
    let calls = Arc::new(AtomicUsize::new(0));
    let clock = Arc::new(MovingClock(AtomicU64::new(1_798_070_400_000)));
    let overlay = ikigai_core::EndpointSpace::new().bind(
        ikigai_core::Exact::new("urn:iki:ledger:ledgers"),
        BrokenInventory(calls.clone()),
    );
    let server = Server::readers_with_clock(
        &["other"],
        &["other"],
        vec![Arc::new(overlay)],
        Some(clock.clone()),
    );
    server.file("other", "one");
    server.ok("/dashboard/chart/other");
    clock.0.fetch_add(59_999, Ordering::SeqCst);
    server.ok("/dashboard/chart/other");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    clock.0.fetch_add(1, Ordering::SeqCst);
    server.ok("/dashboard/chart/other");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

/// The script's half is run by `tests/browser/dashboard_poll_2967.mjs`; this pins it as WIRING, so
/// CI notices the parts going missing.
#[test]
fn the_script_holds_the_polls_and_sends_the_validator() {
    for wired in [
        // WCAG 2.2.2: paused, the hidden tab and a focused panel are all held, before asking…
        "livePaused || liveStopped || document.hidden || elt.contains(document.activeElement)",
        "document.addEventListener(\"htmx:confirm\"",
        "document.addEventListener(\"visibilitychange\", liveRefresh)",
        // …remembered per browser…
        "window.localStorage.setItem(LIVE_PAUSED, \"true\")",
        // …conditional, with a 304 told not to swap, as htmx's rule for `[23]..` would…
        "e.detail.headers[\"If-None-Match\"] = tag",
        "detail.xhr.status === 304",
        "detail.shouldSwap = false",
        // …and a real update said politely, without touching focus.
        "announce(\"Counts updated.\")",
    ] {
        assert!(JS.contains(wired), "web/gonk.js: {wired}");
    }
    // No focus call anywhere in the polling section.
    let section = &JS[JS.find("the Dashboard's polling (ledger #2967)").unwrap()
        ..JS.find("function wireDashboard()").unwrap()];
    assert!(!section.contains(".focus("), "{section}");
    // ★ Canceled any later than `htmx:confirm`, a poll would leave the shell's `aria-busy` set for
    // good. (`tests/web.rs` holds the whole file to no listener on the event after it.)
    assert!(section.contains("htmx:confirm"), "{section}");
}

/// `prefers-reduced-motion`: an update has no motion in it to reduce. The element adds no box.
#[test]
fn an_update_has_no_motion_and_the_fragment_adds_no_box() {
    assert!(CSS.contains(".dashboard-live { display: contents; }"));
    for line in CSS.lines() {
        if line.contains(".dashboard-live") || line.contains(".chart") {
            assert!(
                !line.contains("transition") && !line.contains("animation"),
                "{line}"
            );
        }
    }
    assert!(!CSS.contains(".htmx-swapping"), "no swap transition");
    assert!(!CSS.contains(".htmx-settling"), "no settle transition");
    assert!(CSS.contains("@media (prefers-reduced-motion: reduce)"));
}

const CONDITION: &str = include_str!("fixtures/close_condition_4831.ttl");

#[test]
fn stuck_conditions_follow_the_ledger_on_the_page_and_each_chart_poll() {
    let server = Server::readers(&["default", "secret"], &["default"]);
    for ledger in ["default", "secret"] {
        server.file(ledger, "Parent");
        server.file(ledger, "Child");
    }
    server.act("secret", "item:1:condition", &[("content", CONDITION)]);
    let path = "/dashboard/chart/default";
    let initial = server.ok(path);
    assert!(!server.page().contains("cannot be closed"));
    assert_eq!(server.get("/l/secret/doctor", "").status, 403);
    assert_eq!(server.get("/dashboard/chart/secret", "").status, 403);
    assert!(!server
        .page_at("/l/default/item/1")
        .contains("Close condition"));

    server.act("default", "item:1:condition", &[("content", CONDITION)]);
    let one = server.if_none_match(path, &initial.etag());
    assert_eq!(one.status, 200);
    let sentence = "1 item cannot be closed as things stand";
    assert!(one.body.contains(sentence));
    let page = server.page();
    assert_eq!(page.matches(sentence).count(), 1);
    assert!(page.contains("href=\"/l/default/doctor#stuck\""));
    let item = server.page_at("/l/default/item/1");
    assert!(item.contains("cannot be met as things stand"));
    assert!(item.contains("href=\"#close-missing\""));
    assert!(item.contains("id=\"close-missing\""));
    assert!(item.contains("child work"));

    server.act("default", "item:2:condition", &[("content", CONDITION)]);
    let two = server.if_none_match(path, &one.etag());
    assert_eq!(two.status, 200);
    assert!(two
        .body
        .contains("2 items cannot be closed as things stand"));
    let doctor = server.page_at("/l/default/doctor");
    let list = doctor
        .split_once("id=\"stuck\"")
        .unwrap()
        .1
        .split_once("</ol>")
        .unwrap()
        .0;
    assert_eq!(list.matches("<li").count(), 2);
    assert_eq!(list.matches("has too few parties.").count(), 2);
    let reader = Capability::scoped(grants_for_all(&["default".into()], Authority::Read).unwrap());
    let json = |iri| {
        let answer = futures::executor::block_on(Kernel::issue(
            &server.hub,
            request(Verb::Source, iri, &[("as", "application/json")]),
            &reader,
        ))
        .unwrap();
        serde_json::from_slice::<serde_json::Value>(&answer.bytes).unwrap()
    };
    let inventory = json("urn:iki:ledger:ledgers");
    assert_eq!(
        inventory["ledgers"][0]["condition_stuck"],
        list.matches("<li").count()
    );
    let diagnosis = json("urn:iki:ledger:default:doctor");
    for problem in diagnosis["problems"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["check"] == "condition-stuck")
    {
        let id = problem["item"]["iri"]
            .as_str()
            .unwrap()
            .rsplit(':')
            .next()
            .unwrap();
        assert!(list.contains(&format!("href=\"/l/default/item/{id}\"")));
        assert!(
            list.replace("&apos;", "'")
                .replace("&quot;", "\"")
                .contains(problem["detail"].as_str().unwrap()),
            "{list}"
        );
    }
    server.act(
        "default",
        "link",
        &[("item", "#2"), ("content", "#1"), ("type", "parent")],
    );
    let freed = server.if_none_match(path, &two.etag());
    assert_eq!(freed.status, 200);
    assert!(freed.body.contains(sentence));
    assert_eq!(server.if_none_match(path, &freed.etag()).status, 304);
    let item = server.page_at("/l/default/item/1");
    assert!(item.contains("Close condition is waiting"));
    assert!(item.contains("/l/default/item/"), "{item}");
    assert!(item.contains(">#2</a>"), "{item}");
    futures::executor::block_on(Kernel::issue(
        &server.hub,
        request(Verb::Delete, "urn:iki:ledger:default:item:2:condition", &[]),
        &Capability::root(),
    ))
    .unwrap();
    let none = server.if_none_match(path, &freed.etag());
    assert_eq!(none.status, 200);
    assert!(!none.body.contains("cannot be closed"));
    assert!(!server.page_at("/l/default/doctor").contains("id=\"stuck\""));
    server.act("default", "close", &[("item", "2"), ("reason", "done")]);
    let met = server.page_at("/l/default/item/1");
    assert!(met.contains("Close condition is met."));
    assert!(!met.contains("#close-missing"));
}

/// The graph writes its values in text order, where the eleventh would come before the third.
#[test]
fn more_than_ten_missing_items_keep_the_ledgers_order() {
    let server = Server::readers(&["default"], &["default"]);
    server.file("default", "Parent");
    let parent = server.item_iri("default", "1");
    let mut data = String::from("@prefix l: <https://ikigai-rs.dev/ns/ledger#> .\n");
    for n in 2..=13 {
        server.file("default", "Child");
        let child = server.item_iri("default", &n.to_string());
        data.push_str(&format!("<{child}> l:parent <{parent}> .\n"));
    }
    server.load("default", &data);
    server.act("default", "item:1:condition", &[("content", CONDITION)]);
    let answer = futures::executor::block_on(server.hub.issue(
        request(
            Verb::Source,
            "urn:iki:ledger:default:item:1:condition",
            &[("as", "application/json")],
        ),
        &Capability::root(),
    ))
    .unwrap();
    let condition: serde_json::Value = serde_json::from_slice(&answer.bytes).unwrap();
    let close = &condition["close"];
    let wanted: Vec<String> = close["missing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|gap| {
            close["requirements"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|row| row["parties"].as_array().unwrap())
                .find(|row| row["party"] == gap["party"])
                .unwrap()["display"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(wanted.len(), 12, "{close}");
    let page = server.page_at("/l/default/item/1");
    let list = page.split_once("class=\"close-missing\"").unwrap().1;
    let list = list.split_once("</ul>").unwrap().0;
    let shown: Vec<String> = list
        .split("</a>")
        .filter_map(|part| part.rsplit_once('>'))
        .map(|(_, words)| words.to_string())
        .take(12)
        .collect();
    assert_eq!(shown, wanted, "{list}");
}
