//! Ledger #4729 (the gonk half of #4721's access wait): a door line carries `wait=`, the
//! milliseconds its request's store evaluations queued, summed.
//!
//! - an HTTP page whose hub reads queue behind the store's one held slot writes ONE door line,
//!   whose `wait` covers the hold and whose `dur` is at least it;
//! - a read that did not queue writes `wait=0`, and the same read answered from the hub's cache
//!   (no store evaluation) writes no `wait=` at all;
//! - the socket and QUIC doors write it too.
//!
//! Everything is in process on loopback over scratch homes; nothing touches a live service.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Verb};
use ikigai_gonk::access::{AccessLog, Door};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_resolve::Resolver;
use ikigai_store::budget::TimeBudget;
use ikigai_store::DurableStore;

mod ready;
mod slow;

type Lines = Arc<Mutex<Vec<String>>>;

fn collector() -> (Lines, ikigai_gonk::access::Sink) {
    let lines: Lines = Arc::default();
    let into = Arc::clone(&lines);
    (
        lines,
        Arc::new(move |line: &str| into.lock().unwrap().push(line.to_string())),
    )
}

/// The door lines (`log:Access`) written so far.
fn access_lines(lines: &Lines) -> Vec<String> {
    lines
        .lock()
        .unwrap()
        .iter()
        .filter(|l| l.contains(" log:Access "))
        .cloned()
        .collect()
}

/// A column's value in a line, `None` when the line has no such column.
fn column<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let prefix = format!("{key}=");
    line.split(' ')
        .find_map(|c| c.strip_prefix(prefix.as_str()))
}

fn ms(line: &str, key: &str) -> u64 {
    column(line, key)
        .unwrap_or_else(|| panic!("no {key}= in {line}"))
        .parse()
        .unwrap()
}

/// A hub over an in-memory store with ONE evaluation slot (so a read queues behind any other),
/// holding one item, so the default ledger's graph exists.
fn hub() -> Arc<Kernel> {
    let store = DurableStore::in_memory()
        .unwrap()
        .with_time_budget(TimeBudget::default().with_max_overdue(1));
    let hub = Arc::new(compose(store));
    block_on(Kernel::issue(
        &hub,
        Request::new(Verb::Sink, Iri::parse("urn:iki:ledger:append").unwrap())
            .with_arg("content", ArgRef::Inline(b"seed".to_vec())),
        &Capability::root(),
    ))
    .expect("a seed item");
    hub
}

fn append(hub: &Kernel, text: &str) {
    block_on(Kernel::issue(
        hub,
        Request::new(Verb::Sink, Iri::parse("urn:iki:ledger:append").unwrap())
            .with_arg("content", ArgRef::Inline(text.as_bytes().to_vec())),
        &Capability::root(),
    ))
    .expect("an append");
}

/// Hold the store's one slot for about `hold`: a read only the clock stops, with its own
/// `budget=`, issued on the hub (no door, so no line) on another thread.
fn hold_the_slot(hub: &Arc<Kernel>, hold: Duration) -> std::thread::JoinHandle<()> {
    let hub = Arc::clone(hub);
    std::thread::spawn(move || {
        let read = Request::new(Verb::Source, Iri::parse("urn:sparql:select").unwrap())
            .with_arg("query", ArgRef::Inline(slow::rows().into_bytes()))
            .with_arg(
                "budget",
                ArgRef::Inline(hold.as_millis().to_string().into_bytes()),
            );
        // Refused at its budget: the hold is the point, not the answer.
        let _ = block_on(Kernel::issue(&hub, read, &Capability::root()));
    })
}

/// gonk's HTTP door over `hub`, as `main` builds it, writing its lines to `sink`.
fn http_door(
    hub: &Arc<Kernel>,
    sink: ikigai_gonk::access::Sink,
) -> (SocketAddr, tempfile::TempDir) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let config = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(config.path());
    let passkeys = Arc::new(Passkeys::new(layout, addr.port()));
    let face = Arc::new(web::Web {
        hub: Arc::clone(hub),
        ledgers: vec!["default".to_string()],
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
    let http = Arc::new(doors::http_kernel_with(
        Arc::clone(hub),
        web::space(face),
        Some(AccessLog::to(Door::Http, sink)),
    ));
    let door = doors::HttpDoor {
        anonymous: grants_for("default", Authority::Write).unwrap(),
        bind: addr,
        passkeys: Some(passkeys),
        public: Vec::new(),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        workspaces: None,
    };
    std::thread::spawn(move || {
        runtime.block_on(ikigai_web::serve_with_listener(
            http,
            doors::http_cap(door.clone()),
            listener,
            doors::edge_config(door),
        ))
    });
    (addr, config)
}

/// GET `path` and return the status line.
fn get(addr: SocketAddr, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: localhost:{}\r\nAccept: text/html\r\nSec-Fetch-Site: none\r\nConnection: close\r\n\r\n",
        addr.port()
    )
    .unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    String::from_utf8_lossy(&response)
        .lines()
        .next()
        .unwrap_or("")
        .to_string()
}

/// ★ The reproduction: a ledger page (its hub reads are store evaluations) asked while the
/// store's one slot is held. Before this change its line had no `wait=` at all, and its `dur`
/// was the only sign it had queued.
#[test]
fn an_http_page_queued_behind_a_held_slot_writes_one_line_whose_wait_covers_the_hold() {
    const HOLD: Duration = Duration::from_millis(900);
    let hub = hub();
    let (lines, sink) = collector();
    let (addr, _config) = http_door(&hub, sink);
    // Warm the page's stylesheet with nothing held, then forget that line, and write an item
    // so the page's hub reads are not cache hits.
    assert!(get(addr, "/l/default").contains(" 200 "));
    append(&hub, "after the warm-up");
    lines.lock().unwrap().clear();

    let holder = hold_the_slot(&hub, HOLD);
    // Let the holder take the slot before the page asks for it.
    std::thread::sleep(Duration::from_millis(150));
    let asked = Instant::now();
    let status = get(addr, "/l/default");
    let took = asked.elapsed();
    holder.join().unwrap();

    let page: Vec<String> = access_lines(&lines)
        .into_iter()
        .filter(|l| l.contains(" log:Access urn:iki:gonk:page:ledger:default "))
        .collect();
    assert_eq!(
        page.len(),
        1,
        "one line for the page, not one per hub read: {page:?}"
    );
    let line = &page[0];
    let (wait, dur) = (ms(line, "wait"), ms(line, "dur"));
    // The page asked ~150 ms into a ~900 ms hold, so it queued for most of the rest. (With
    // ONE slot, the store refuses the queued read once the holder runs past its budget and turns
    // overdue, so the outcome may be `unavailable`: the line still says how long it waited.)
    let floor = 400;
    assert!(
        wait >= floor,
        "wait={wait} covers the hold the page queued behind ({status}, {took:?}): {line}"
    );
    assert!(
        dur >= floor,
        "dur={dur} is at least the hold the page queued behind: {line}"
    );
}

/// The socket door as `main` serves it, over `hub`, writing to `sink`.
fn socket_door(
    hub: &Arc<Kernel>,
    sink: ikigai_gonk::access::Sink,
) -> (ikigai_ipc::IpcResolver, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("g.sock");
    let door = doors::door_kernel_with(Arc::clone(hub), Some(AccessLog::to(Door::Socket, sink)));
    let path = socket.clone();
    std::thread::spawn(move || ikigai_ipc::serve(door, &path));
    (ready::socket(&socket), dir)
}

fn items() -> Request {
    Request::new(Verb::Source, Iri::parse("urn:iki:ledger:items").unwrap())
}

/// The lines for `urn:iki:ledger:items`, in order.
fn items_lines(lines: &Lines) -> Vec<String> {
    access_lines(lines)
        .into_iter()
        .filter(|l| l.contains(" log:Access urn:iki:ledger:items "))
        .collect()
}

/// A first read evaluates (and did not queue: `wait=0`); the same read again is the hub's
/// cache hit, which evaluates nothing and writes no `wait=`.
fn assert_first_zero_then_cached(lines: &Lines, door: &str) {
    let items = items_lines(lines);
    assert_eq!(items.len(), 2, "{door}: {items:?}");
    assert!(items.iter().all(|l| l.contains(&format!(" door={door} "))));
    assert_eq!(
        column(&items[0], "wait"),
        Some("0"),
        "{door}: a read that did not queue: {}",
        items[0]
    );
    assert_eq!(
        column(&items[1], "wait"),
        None,
        "{door}: a cached read made no store evaluation: {}",
        items[1]
    );
}

#[test]
fn the_socket_door_writes_wait_zero_for_a_read_that_did_not_queue_and_none_for_a_cached_one() {
    let hub = hub();
    let (lines, sink) = collector();
    let (client, _dir) = socket_door(&hub, sink);
    client.issue(items()).expect("a first read");
    client.issue(items()).expect("the same read, cached");
    assert_first_zero_then_cached(&lines, "socket");
}

#[test]
fn the_socket_door_writes_the_wait_of_a_read_that_queued() {
    const HOLD: Duration = Duration::from_millis(900);
    let hub = hub();
    let (lines, sink) = collector();
    let (client, _dir) = socket_door(&hub, sink);
    let holder = hold_the_slot(&hub, HOLD);
    std::thread::sleep(Duration::from_millis(150));
    let _ = client.issue(items());
    holder.join().unwrap();
    let items = items_lines(&lines);
    assert_eq!(items.len(), 1, "{items:?}");
    assert!(ms(&items[0], "wait") >= 400, "{}", items[0]);
    assert!(ms(&items[0], "dur") >= 400, "{}", items[0]);
}

#[test]
fn the_quic_door_writes_wait_too() {
    let hub = hub();
    let (lines, sink) = collector();
    let home = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(home.path());
    let (server, _) = quic::server_identity(&layout).unwrap();
    let laptop = quic::add_client(&layout, "laptop", None, false).unwrap();
    quic::enrol(
        &layout,
        "laptop",
        &laptop.fingerprint,
        &grants_for("default", Authority::Read).unwrap(),
        false,
    )
    .unwrap();
    let trusted: Vec<String> = quic::trusted_client_certs(&layout)
        .unwrap()
        .into_iter()
        .map(|(_, pem)| pem)
        .collect();
    let door = doors::quic_kernel_with(
        Arc::clone(&hub),
        Some(AccessLog::to(Door::Quic, sink)),
        layout.clone(),
    );
    let minter = quic::minter(layout.clone());
    let udp = ikigai_quic::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr: SocketAddr = udp.local_addr().unwrap();
    let server_identity = ikigai_quic::Identity {
        cert_pem: server.cert_pem.clone(),
        key_pem: server.key_pem,
    };
    std::thread::spawn(move || {
        ikigai_quic::serve_bounded_on(
            door,
            udp,
            &server_identity,
            &trusted,
            minter,
            ikigai_quic::DEFAULT_IDLE_TIMEOUT,
            None,
        )
    });
    let identity = ikigai_quic::Identity {
        cert_pem: std::fs::read_to_string(laptop.dir.join("client.crt")).unwrap(),
        key_pem: std::fs::read_to_string(laptop.dir.join("client.key")).unwrap(),
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let client = loop {
        if let Ok(client) = ikigai_quic::connect(addr, &identity, &server.cert_pem) {
            break client;
        }
        assert!(
            Instant::now() < deadline,
            "the QUIC door never became ready"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    client.issue(items()).expect("a first read");
    client.issue(items()).expect("the same read, cached");
    assert_first_zero_then_cached(&lines, "quic");
}
