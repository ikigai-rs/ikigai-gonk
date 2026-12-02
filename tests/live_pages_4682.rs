//! Ledger [#4682](http://localhost:1062/l/default/item/4682): a ledger page and an item page
//! update themselves. Each carries its view's revision token and polls it; a write made
//! elsewhere (here, straight through the hub, as the CLI's socket would) moves the token, and a
//! poll between writes asks the store nothing and renders nothing.
//!
//! These read the door over real HTTP. What the browser does with the token (the compare, the
//! held redraw, focus and scroll left alone) is `web/gonk.js`, pinned as wiring below. The
//! ledger names and titles are neutral samples.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, TraceEvent, Tracer, Verb};
use ikigai_gonk::grants::{grants_for_all, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_ledger::Ledger;
use ikigai_store::DurableStore;

const JS: &str = include_str!("../web/gonk.js");
const XSL: &str = include_str!("../web/gonk.xsl");

struct Server {
    addr: SocketAddr,
    hub: Arc<Kernel>,
    http: Arc<Kernel>,
    _config: tempfile::TempDir,
}

/// One HTTP answer.
struct Answer {
    status: u16,
    body: String,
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
        let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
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
        });
        let http = Arc::new(doors::http_kernel(Arc::clone(&hub), web::space(face)));
        let door = doors::HttpDoor {
            anonymous,
            bind: addr,
            passkeys: Some(passkeys),
            public: Vec::new(),
            anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
            public_origin: None,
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
            body: body.to_string(),
        }
    }

    fn ok(&self, path: &str) -> Answer {
        let answer = self.get(path, "");
        assert_eq!(answer.status, 200, "{path}: {}", answer.body);
        answer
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

/// The token a page was drawn with: its `.live-poll`'s `data-rev`.
fn drawn_rev(page: &str) -> String {
    let poll = &page[page.find("class=\"live-poll\"").expect("the page polls")..];
    let poll = &poll[..poll.find('>').unwrap()];
    let at = poll
        .find("data-rev=\"")
        .expect("the poll carries the token")
        + "data-rev=\"".len();
    poll[at..at + poll[at..].find('"').unwrap()].to_string()
}

/// The URL a page's poll asks: its `.live-poll`'s `hx-get`.
fn poll_url(page: &str) -> String {
    let poll = &page[page.find("class=\"live-poll\"").expect("the page polls")..];
    let poll = &poll[..poll.find('>').unwrap()];
    let at = poll.find("hx-get=\"").unwrap() + "hx-get=\"".len();
    poll[at..at + poll[at..].find('"').unwrap()].replace("&amp;", "&")
}

/// What one poll of `path` answers: the token.
fn polled_rev(server: &Server, path: &str) -> String {
    let body = server.ok(path).body;
    let at = body
        .find("data-rev=\"")
        .unwrap_or_else(|| panic!("{path}: {body}"))
        + 10;
    assert!(!body.contains("<li"), "a poll renders nothing: {body}");
    body[at..at + body[at..].find('"').unwrap()].to_string()
}

#[test]
fn a_ledger_page_learns_of_a_write_made_elsewhere_within_one_poll() {
    let server = Server::readers(&["default"], &["default"]);
    server.file("default", "first sample");
    let page = server.page_at("/l/default");
    let drawn = drawn_rev(&page);
    let poll = poll_url(&page);
    assert!(poll.starts_with("/l/default/rev?status=open"), "{poll}");
    assert!(
        page.contains("hx-trigger=\"every 10s, gonk:refresh\""),
        "{page}"
    );
    assert!(page.contains("data-live=\"rev\""), "{page}");
    // Nothing changed: the poll answers the token the page was drawn with.
    assert_eq!(polled_rev(&server, &poll), drawn);
    assert_eq!(polled_rev(&server, &poll), drawn, "and again");
    // A write through the hub (the CLI's socket, a worker's QUIC) moves it…
    server.file("default", "second sample");
    let after = polled_rev(&server, &poll);
    assert_ne!(after, drawn, "a new item is news");
    // …and the redraw the page fetches carries the new token for the next compare.
    let redraw = server
        .ok(&poll.replace("/rev?", "/items?"))
        .body
        .replace('\'', "\"");
    assert!(redraw.contains("second sample"), "{redraw}");
    assert_eq!(drawn_rev(&redraw), after);
    // A comment, a close and a claim are news too.
    for (action, args) in [
        (
            "comment",
            &[("item", "1"), ("content", "a sample note")][..],
        ),
        ("claim", &[("item", "1"), ("content", "sample-agent")][..]),
        ("close", &[("item", "2"), ("reason", "done")][..]),
    ] {
        let before = polled_rev(&server, &poll);
        server.act("default", action, args);
        assert_ne!(polled_rev(&server, &poll), before, "{action}");
    }
    // A write to ANOTHER ledger is not.
    let other = Server::readers(&["default", "alpha"], &["default", "alpha"]);
    other.file("default", "sample");
    let poll = poll_url(&other.page_at("/l/default"));
    let before = polled_rev(&other, &poll);
    other.file("alpha", "elsewhere");
    assert_eq!(polled_rev(&other, &poll), before);
}

#[test]
fn the_token_is_the_pages_own_listing() {
    let server = Server::readers(&["default"], &["default"]);
    server.file("default", "open sample");
    server.file("default", "closing sample");
    let closed = poll_url(&server.page_at("/l/default?status=closed"));
    assert!(closed.contains("status=closed"), "{closed}");
    let open = poll_url(&server.page_at("/l/default?status=open&labels=x"));
    assert!(open.contains("labels=x"), "{open}");
    let (closed_before, open_before) = (polled_rev(&server, &closed), polled_rev(&server, &open));
    // A title search keeps its words in the poll, so the token is the searched list's.
    let searched = poll_url(&server.page_at("/l/default?text=closing"));
    assert!(searched.contains("text=closing"), "{searched}");
    server.act("default", "close", &[("item", "2"), ("reason", "done")]);
    assert_ne!(
        polled_rev(&server, &closed),
        closed_before,
        "the closed list gained a row"
    );
    // A list the write did not touch keeps its token: no redraw for nothing.
    assert_eq!(
        polled_rev(&server, &open),
        open_before,
        "labels=x matches neither"
    );
}

#[test]
fn an_item_page_learns_of_a_comment_made_elsewhere() {
    let server = Server::readers(&["default"], &["default"]);
    server.file("default", "sample item");
    let page = server.page_at("/l/default/item/1");
    let drawn = drawn_rev(&page);
    let poll = poll_url(&page);
    assert_eq!(poll, "/l/default/item/1/rev");
    assert!(page.contains("hx-get=\"/l/default/item/1/card\""), "{page}");
    assert!(page.contains("hx-target=\"#item\""), "{page}");
    assert_eq!(polled_rev(&server, &poll), drawn);
    server.act(
        "default",
        "comment",
        &[("item", "1"), ("content", "from elsewhere")],
    );
    let after = polled_rev(&server, &poll);
    assert_ne!(after, drawn);
    let card = server.ok("/l/default/item/1/card").body.replace('\'', "\"");
    assert!(card.contains("from elsewhere"), "{card}");
    assert_eq!(drawn_rev(&card), after);
    // Another item's write is not this item's news.
    server.file("default", "another item");
    assert_eq!(polled_rev(&server, &poll), after);
}

#[test]
fn a_viewer_who_may_not_read_the_ledger_gets_no_token() {
    let server = Server::readers(&["default", "alpha"], &["default"]);
    server.file("alpha", "not yours");
    for path in ["/l/alpha/rev", "/l/alpha/item/1/rev"] {
        let answer = server.get(path, "");
        assert!(
            answer.status >= 400,
            "{path}: {} {}",
            answer.status,
            answer.body
        );
        assert!(!answer.body.contains("data-rev"), "{path}: {}", answer.body);
    }
}

/// Cheap by construction: between writes a poll asks the store nothing and transforms nothing,
/// on a ledger page and on an item page.
#[test]
fn a_poll_between_writes_asks_the_store_nothing_and_renders_nothing() {
    let names = ["default".to_string()];
    let server = Server::readers(&["default"], &["default"]);
    server.file("default", "sample item");
    let reader = Capability::scoped(grants_for_all(&names, Authority::Read).unwrap());
    let ledger = "urn:iki:gonk:fragment:rev:ledger:default";
    let item = "urn:iki:gonk:fragment:rev:item:default:1";
    for iri in [ledger, item] {
        let (_, renders) = one_poll(&server, iri, &reader);
        assert_eq!(renders, 0, "{iri}: a token is never rendered, cold or not");
        for _ in 0..3 {
            assert_eq!(one_poll(&server, iri, &reader), (0, 0), "{iri}: idle");
        }
    }
    server.file("default", "another");
    let (reads, renders) = one_poll(&server, ledger, &reader);
    assert!(reads > 0, "a write is read again");
    assert_eq!(renders, 0, "and still nothing is rendered");
    assert_eq!(one_poll(&server, ledger, &reader), (0, 0), "idle again");
}

/// The cost the pull request quotes: one poll of the ledger page's token on a ledger of 4,700
/// items, idle and after a write. Ignored: filing 4,700 items takes a while. Run with
/// `cargo test --test live_pages_4682 -- --ignored --nocapture`.
#[test]
#[ignore]
fn measure_one_poll_on_a_ledger_of_4700_items() {
    let names = ["default".to_string()];
    let server = Server::readers(&["default"], &["default"]);
    for n in 0..4700 {
        server.file("default", &format!("sample item {n}"));
    }
    let reader = Capability::scoped(grants_for_all(&names, Authority::Read).unwrap());
    let iri = "urn:iki:gonk:fragment:rev:ledger:default";
    let time = |label: &str| {
        let start = Instant::now();
        let (reads, renders) = one_poll(&server, iri, &reader);
        println!(
            "{label}: {:?}, {reads} store reads, {renders} renders",
            start.elapsed()
        );
    };
    time("cold");
    for _ in 0..3 {
        time("idle");
    }
    server.file("default", "one more");
    time("after a write");
    time("idle");
    let start = Instant::now();
    server.page_at("/l/default");
    println!("the whole page, for scale: {:?}", start.elapsed());
}

/// The script's half, pinned as wiring so CI notices a part going missing: the token compared,
/// never swapped; the redraw held while the person is mid-decision, said once; focus never
/// moved; the scroll position kept; and the Dashboard's pause applying.
#[test]
fn the_script_compares_holds_and_redraws() {
    for wired in [
        "if (elt.getAttribute(\"data-live\") === \"rev\") {",
        "liveRev(elt, detail.serverResponse);",
        "if (answer.getAttribute(\"data-rev\") === poll.getAttribute(\"data-rev\")) return;",
        "if (midDecision(view, own ? active : null)) return true;",
        "if (active && active !== document.body && !own && view.contains(active)) return true;",
        "!sel.isCollapsed && sel.anchorNode && view.contains(sel.anchorNode)",
        "const typed = (input) => input.value !== input.defaultValue;",
        "if (notice && notice.hidden) {",
        "window.htmx.trigger(redraw, NEWS);",
        "window.scrollTo(liveScrollAt.x, liveScrollAt.y);",
        "path.split(\"?\")[0] !== liveRedrawPath.split(\"?\")[0]",
        "now - liveUpdatedSaid > LIVE_UPDATED_QUIET_MS",
        "e.target.closest(\"#dashboard-pause, #live-pause\")",
        "document.addEventListener(\"htmx:afterSettle\", liveDraw);",
    ] {
        assert!(JS.contains(wired), "web/gonk.js: {wired}");
    }
    let section = &JS[JS
        .find("a ledger or item page that updates itself (#4682)")
        .unwrap()..JS.find("a ticked finding needs a word").unwrap()];
    // A redraw never moves focus: the one focus call puts it back on the pause control the
    // person pressed (which the redraw replaced with its twin), and only if it was lost.
    assert_eq!(section.matches(".focus(").count(), 1, "{section}");
    assert!(section.contains("if (again && lost) again.focus({ preventScroll: true });"));
    assert!(JS.contains("(t) => t.value !== t.defaultValue"));
    for drawn in [
        "data-live=\"rev\"",
        "hx-swap=\"none\"",
        "hx-trigger=\"gonk:news\"",
        "id=\"live-pause\" hidden=\"hidden\"",
        "class=\"stale live-stale\" hidden=\"hidden\"",
    ] {
        assert!(XSL.contains(drawn), "web/gonk.xsl: {drawn}");
    }
}
