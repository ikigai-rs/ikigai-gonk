//! Ledger [#5269](http://localhost:1062/l/default/item/5269), the decision page's second step:
//! the review Queue as one more part, `/decision/rows` and `/rev/decision`.
//!
//! - [`the_change_token_asks_the_store_nothing_and_moves_on_a_write`]: `/rev/decision` makes no
//!   store request, idle or after a write, and moves only when something it covers moved.
//! - [`the_queue_part_shows_only_to_a_reader_who_may_open_the_queue`]: a reader the header offers
//!   the Queue to gets its part (here not read: the fixture binds no review family); anyone else
//!   gets no trace of it.
//! - [`the_rows_are_the_page_body_without_the_frame`].
//! - [`the_header_offers_the_page_to_whoever_may_decide_something`] (ledger #5283).
//!
//! The Queue row's ranks and the "still counting" part are in `src/decision.rs`'s unit tests,
//! over the same `compose_with_queue` the page draws from.

use std::sync::{Arc, Mutex};

use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, TraceEvent, Tracer, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_ledger::Ledger;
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

struct Server {
    runtime: tokio::runtime::Runtime,
    hub: Arc<Kernel>,
    http: Kernel,
    _config: tempfile::TempDir,
}

impl Server {
    /// Ledgers `a` and `bee`, and one repository, `demo`, whose root epochs the server holds.
    fn start() -> Server {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let config = tempfile::tempdir().unwrap();
        let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
        let face = Arc::new(web::Web {
            hub: Arc::clone(&hub),
            ledgers: vec!["a".to_string(), "bee".to_string()],
            browse_roots: vec!["demo".to_string()].into(),
            passkeys: Arc::new(Passkeys::new(
                quic::Layout::in_config_home(config.path()),
                1,
            )),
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
            revs: Default::default(),
            decision: Default::default(),
        });
        let http = doors::http_kernel(Arc::clone(&hub), web::space(face));
        let server = Server {
            runtime,
            hub,
            http,
            _config: config,
        };
        server.act("a", "append", &[("content", "Hand-back in alpha ledger")]);
        server.act(
            "a",
            "claim",
            &[("item", "1"), ("content", "worker-7"), ("lease", "PT30M")],
        );
        server.act(
            "a",
            "comment",
            &[("item", "1"), ("content", "Done."), ("handback", "true")],
        );
        server.act("bee", "append", &[("content", "Filed in bee")]);
        server
    }

    fn act(&self, ledger: &str, action: &str, args: &[(&str, &str)]) {
        let prefix = Ledger::parse(ledger).unwrap().prefix();
        self.runtime
            .block_on(self.hub.issue(
                request(Verb::Sink, &format!("{prefix}{action}"), args),
                &Capability::root(),
            ))
            .unwrap_or_else(|e| panic!("{ledger} {action}: {e}"));
    }

    fn get(&self, cap: &Capability, iri: &str) -> String {
        let answer = self
            .runtime
            .block_on(self.http.issue(request(Verb::Source, iri, &[]), cap))
            .unwrap_or_else(|e| panic!("{iri}: {e}"));
        String::from_utf8(answer.bytes).unwrap()
    }

    fn token(&self, cap: &Capability) -> String {
        let answer = self.get(cap, ikigai_gonk::decision::REV_IRI);
        let start = answer.find("data-rev=\"").expect(&answer) + "data-rev=\"".len();
        answer[start..start + answer[start..].find('"').unwrap()].to_string()
    }
}

/// Read and close on `a`, read on `bee`.
fn ledgers_only() -> Vec<String> {
    let mut scopes = grants_for("a", Authority::Read).unwrap();
    scopes.push(Ledger::parse("a").unwrap().cap_close());
    scopes.extend(grants_for("bee", Authority::Read).unwrap());
    scopes
}

fn reader() -> Capability {
    Capability::scoped(ledgers_only())
        .with_principal("urn:test:reader")
        .unwrap()
}

/// The same, and the Queue: every repository and the grant to decide findings.
fn queue_reader() -> Capability {
    let mut scopes = ledgers_only();
    scopes.push(ikigai_browse::CAP_WILDCARD.to_string());
    scopes.push(ikigai_browse::CAP_ANNOTATE.to_string());
    Capability::scoped(scopes)
        .with_principal("urn:test:reader")
        .unwrap()
}

/// ★ The Rust test the item asks for: `/rev/decision` makes no store request, for a reader with
/// the Queue and one without, idle and after a write; and it moves when a ledger the reader may
/// read is written, and stands while nothing is.
#[test]
fn the_change_token_asks_the_store_nothing_and_moves_on_a_write() {
    let server = Server::start();
    let trace = Arc::new(Collect::default());
    let mut tokens = Vec::new();
    for cap in [reader(), queue_reader()] {
        // The first ask registers the ledgers' listener; every ask after it is counted.
        server.token(&cap);
        server.hub.set_tracer(trace.clone());
        let before = server.token(&cap);
        let idle = server.token(&cap);
        server.hub.clear_tracer();
        assert_eq!(before, idle, "nothing was written");
        let events = std::mem::take(&mut *trace.0.lock().unwrap());
        assert!(
            events.is_empty(),
            "an idle /rev/decision asked the hub {:?}",
            events.iter().map(|e| &e.target).collect::<Vec<_>>()
        );
        tokens.push(before);
    }
    assert!(!tokens[0].contains("queue="), "{}", tokens[0]);
    assert!(tokens[1].contains("queue=demo:"), "{}", tokens[1]);

    server.act("bee", "append", &[("content", "Filed elsewhere")]);
    server.hub.set_tracer(trace.clone());
    let after = server.token(&reader());
    server.hub.clear_tracer();
    assert_ne!(after, tokens[0], "a write to bee is news");
    let events = std::mem::take(&mut *trace.0.lock().unwrap());
    let store: Vec<_> = events
        .iter()
        .filter(|e| e.target.starts_with("urn:iki:store:") || e.target.starts_with("urn:sparql"))
        .map(|e| e.target.clone())
        .collect();
    assert!(store.is_empty(), "after a write: {store:?}");
    assert!(events.is_empty(), "after a write: {events:?}");
}

/// The Queue's part is there for a reader the header offers the Queue to, and leaves no trace
/// for anyone else, not even a part. (This fixture binds no review family, so the part is not
/// read, and says so by count.)
#[test]
fn the_queue_part_shows_only_to_a_reader_who_may_open_the_queue() {
    let server = Server::start();
    let without = server.get(&reader(), ikigai_gonk::decision::DATA_IRI);
    let page = server.get(&reader(), ikigai_gonk::decision::ROWS_IRI);
    for text in [&without, &page] {
        assert!(!text.contains("queue"), "{text}");
        assert!(!text.contains("Queue"), "{text}");
    }
    let data: serde_json::Value = serde_json::from_str(&without).unwrap();
    assert_eq!(data["parts"].as_array().unwrap().len(), 2);

    let with = server.get(&queue_reader(), ikigai_gonk::decision::DATA_IRI);
    let data: serde_json::Value = serde_json::from_str(&with).unwrap();
    let parts = data["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 3, "{with}");
    assert_eq!(parts[2]["part"], ikigai_gonk::decision::QUEUE_PART);
    assert_ne!(parts[2]["outcome"], "read", "{with}");
    assert_eq!(data["ledgers"], 2);
    let rows = server.get(&queue_reader(), ikigai_gonk::decision::ROWS_IRI);
    assert!(rows.contains("review Queue</a> was"), "{rows}");
    assert!(!rows.contains("Nothing waits"), "{rows}");
}

/// `/decision/rows` is the page's body in the section the page draws, without the frame, and the
/// page's section names the token it answers to.
#[test]
fn the_rows_are_the_page_body_without_the_frame() {
    let server = Server::start();
    let rows = server.get(&reader(), ikigai_gonk::decision::ROWS_IRI);
    assert!(
        rows.starts_with(
            "<section id=\"decision\" class=\"decision-page\" aria-labelledby=\"decision-title\" \
             data-rev-src=\"/rev/decision\" data-rev-at=\""
        ),
        "{rows}"
    );
    assert!(rows.ends_with("</section>"), "{rows}");
    assert!(
        rows.contains("Close or send back a#1: Hand-back in alpha ledger"),
        "{rows}"
    );
    for frame in ["<html", "<header", "<nav", "<main"] {
        assert!(!rows.contains(frame), "{frame}: {rows}");
    }
    let page = server.get(&reader(), ikigai_gonk::decision::PAGE_IRI);
    assert!(
        page.contains(
            "<section id=\"decision\" class=\"decision-page\" aria-labelledby=\"decision-title\" \
             data-rev-src=\"/rev/decision\" data-rev-at=\""
        ),
        "{page}"
    );
    assert!(
        rows.contains("data-scroll-hold=\"\"><h1 id=\"decision-title\">"),
        "{rows}"
    );
}

fn header(page: &str) -> &str {
    &page[page.find("<header").expect(page)..page.find("</header>").expect(page)]
}

/// Ledger #5283: the header links the page for a reader who may decide in one ledger, for one
/// whose close arrives only as an unproven marker (what a browser's navigation carries), and for
/// one who may only decide findings. A reader who can decide nothing is offered no link, except
/// on the page itself, where it is the current page's.
#[test]
fn the_header_offers_the_page_to_whoever_may_decide_something() {
    const LINK: &str = "<a class='navlink' href='/decision'>Decisions</a>";
    const CURRENT: &str = "<a aria-current='page' class='navlink' href='/decision'>Decisions</a>";
    let server = Server::start();
    let reads = || {
        let mut scopes = grants_for("a", Authority::Read).unwrap();
        scopes.extend(grants_for("bee", Authority::Read).unwrap());
        scopes
    };
    let with = |more: &[String]| {
        let mut scopes = reads();
        scopes.extend(more.iter().cloned());
        Capability::scoped(scopes)
    };
    let close = Ledger::parse("bee").unwrap().cap_close();
    let unproven = format!("{}{close}", ikigai_gonk::admit::UNPROVEN_PREFIX);
    let browse = ikigai_browse::CAP_WILDCARD.to_string();
    let annotate = ikigai_browse::CAP_ANNOTATE.to_string();
    let offered = [
        ("close", with(&[close])),
        ("unproven close", with(&[unproven])),
        ("the Queue", with(&[browse.clone(), annotate])),
    ];
    for (who, cap) in &offered {
        let page = server.get(cap, "urn:iki:gonk:page:home");
        assert!(header(&page).contains(LINK), "{who}: {}", header(&page));
        let page = server.get(cap, ikigai_gonk::decision::PAGE_IRI);
        assert!(header(&page).contains(CURRENT), "{who}: {}", header(&page));
    }
    for (who, cap) in [
        ("read only", with(&[])),
        ("read and browse", with(&[browse])),
    ] {
        let page = server.get(&cap, "urn:iki:gonk:page:home");
        assert!(
            !header(&page).contains("/decision"),
            "{who}: {}",
            header(&page)
        );
        let page = server.get(&cap, ikigai_gonk::decision::PAGE_IRI);
        assert!(header(&page).contains(CURRENT), "{who}: {}", header(&page));
    }
}
