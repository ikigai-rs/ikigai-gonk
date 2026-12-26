//! The access log, driven the way each door is really driven (ledger #739): raw HTTP against
//! the served door, and a real `ikigai-ipc` client against a real socket. Every line goes to
//! a collector instead of stderr; the line itself is the one `main` writes.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod ready;

use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Verb};
use ikigai_gonk::access::{AccessLog, Door};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_resolve::Resolver;
use ikigai_store::DurableStore;

/// A sink that keeps every door line.
fn collector() -> (Arc<Mutex<Vec<String>>>, ikigai_gonk::access::Sink) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let keep = Arc::clone(&lines);
    (
        lines,
        // Door lines only: the segment's own `log:ProcessStart` is not a request.
        Arc::new(move |line: &str| {
            if line.contains(" log:Access ") {
                keep.lock().unwrap().push(line.to_string())
            }
        }),
    )
}

fn hub() -> Arc<Kernel> {
    Arc::new(compose(
        DurableStore::in_memory().expect("an in-memory store"),
    ))
}

fn web_face(hub: &Arc<Kernel>, config: &tempfile::TempDir, port: u16) -> Arc<web::Web> {
    Arc::new(web::Web {
        hub: Arc::clone(hub),
        ledgers: vec!["default".to_string()],
        browse_roots: Vec::new().into(),
        passkeys: Arc::new(Passkeys::new(
            quic::Layout::in_config_home(config.path()),
            port,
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
    })
}

/// The HTTP door `main` serves, with the access log on and pointed at `sink`.
fn serve_http(sink: ikigai_gonk::access::Sink) -> (SocketAddr, tempfile::TempDir) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let config = tempfile::tempdir().unwrap();
    let hub = hub();
    let face = web_face(&hub, &config, addr.port());
    let log = AccessLog::to(Door::Http, sink);
    let http = Arc::new(doors::http_kernel_with(
        hub,
        web::space(face),
        Some(log.clone()),
    ));
    let door = doors::HttpDoor {
        anonymous: grants_for("default", Authority::Write).unwrap(),
        bind: addr,
        passkeys: None,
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
            doors::edge_config_with(door, Some(log)),
        ))
    });
    (addr, config)
}

fn http(addr: SocketAddr, method: &str, path: &str, body: &str) -> u16 {
    let mut stream = TcpStream::connect(addr).expect("connect");
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost:{}\r\n\
         Accept: text/html,*/*;q=0.8\r\nCookie: gonk_session=not-a-real-session\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        addr.port(),
        body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("no status line: {response}"))
}

/// The line about `subject`, once it has been written: a line is written when its request
/// ENDS, which is after the response bytes this side reads were produced.
fn line_for(lines: &Mutex<Vec<String>>, subject: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(found) = lines
            .lock()
            .unwrap()
            .iter()
            .find(|l| l.split(' ').nth(2) == Some(subject))
        {
            return found.clone();
        }
        assert!(
            Instant::now() < deadline,
            "no line for {subject}: {lines:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The columns of a line after the subject, as `(key, value)` in order.
fn columns(line: &str) -> Vec<(String, String)> {
    line.split(' ')
        .skip(3)
        .map(|c| {
            let (k, v) = c.split_once('=').expect("key=value");
            (k.to_string(), v.to_string())
        })
        .collect()
}

fn value(line: &str, key: &str) -> String {
    column(line, key).unwrap_or_else(|| panic!("no {key} in {line}"))
}

fn column(line: &str, key: &str) -> Option<String> {
    columns(line)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v)
}

/// ★ One line per HTTP request, in `ikigai-log`'s grammar, carrying what the door can see —
/// and NOT carrying what it must never write: the cookie this client sent, or a form body.
#[test]
fn the_http_door_writes_one_line_per_request() {
    let (lines, sink) = collector();
    let (addr, _config) = serve_http(sink);

    // A page that issues sub-requests of its own: still ONE line.
    assert_eq!(http(addr, "GET", "/l/default?status=all", ""), 200);
    let page = line_for(&lines, "urn:iki:gonk:page:ledger:default");
    eprintln!("example (page):  {page}");

    // An anonymous write through the mechanical mapping, with a body that must not appear.
    assert_eq!(
        http(addr, "POST", "/iki/ledger/append", "a body that stays out"),
        200
    );
    let write = line_for(&lines, "urn:iki:ledger:append");
    eprintln!("example (write): {write}");

    // A ledger this grant does not name: refused by the page, logged with its kind.
    assert_eq!(http(addr, "GET", "/l/acme", ""), 403);
    let refused = line_for(&lines, "urn:iki:gonk:page:ledger:acme");

    let lines = lines.lock().unwrap().clone();
    assert_eq!(
        lines.len(),
        3,
        "exactly one line per request, sub-requests included in their page's: {lines:#?}"
    );
    for line in &lines {
        let parts: Vec<&str> = line.splitn(3, ' ').collect();
        assert!(
            parts[0].len() == 24 && parts[0].ends_with('Z') && parts[0].as_bytes()[19] == b'.',
            "RFC 3339 with milliseconds first: {line}"
        );
        assert_eq!(parts[1], "log:Access", "{line}");
        // `bytes` only on an answer, `q` only with arguments and `wait` only when the request
        // made a store evaluation (ledger #4729); the rest on every line, in the helper's order.
        let keys: Vec<String> = columns(line)
            .into_iter()
            .map(|(k, _)| k)
            .filter(|k| k != "bytes" && k != "q" && k != "wait")
            .collect();
        assert_eq!(
            keys,
            [
                "seq",
                "door",
                "verb",
                "outcome",
                "dur",
                "principal",
                "credential"
            ],
            "every line, these keys, this order: {line}"
        );
        assert!(
            !line.contains("not-a-real-session") && !line.contains("stays out"),
            "no cookie and no body: {line}"
        );
        assert_eq!(value(line, "door"), "http");
        value(line, "dur")
            .parse::<u64>()
            .expect("dur is milliseconds");
    }

    // The ledger page's hub reads are store evaluations: its line says how long they queued.
    value(&page, "wait")
        .parse::<u64>()
        .expect("wait is milliseconds");
    assert_eq!(value(&page, "verb"), "source");
    assert_eq!(value(&page, "outcome"), "ok");
    assert!(
        value(&page, "bytes").parse::<usize>().unwrap() > 0,
        "{page}"
    );
    assert_eq!(
        value(&page, "principal"),
        "anon",
        "an anonymous read is named anon, never left blank (ledger #383): {page}"
    );
    assert_eq!(
        value(&page, "credential"),
        "https://ikigai-rs.dev/ns/log#anonymous",
        "{page}"
    );
    // The face the door negotiated is an argument too, so it is in `q` beside the query — and
    // so are the page's declared defaults (`limit`, `offset`), which the kernel fills in before
    // dispatch since core 0.1.104 (ledger #19) as the inline argument a caller spelling them out
    // would send: the line is the request AS SERVED, and nothing below the trace tells a filled
    // default from a typed value. Before 0.1.104 this read `as=text/html&status=all`.
    assert_eq!(
        value(&page, "q"),
        "as=text/html&limit=50&offset=0&status=all",
        "{page}"
    );

    assert_eq!(value(&write, "verb"), "sink");
    assert_eq!(value(&write, "principal"), "anon", "{write}");
    // The body is `content`, never logged; what IS in `q` is the append's one declared default
    // (`as=text/plain`), filled by the kernel before dispatch (core 0.1.104, ledger #19). Before
    // 0.1.104 a write with no query logged `q=-`.
    assert_eq!(
        value(&write, "q"),
        "as=text/plain",
        "the body is `content`, never logged: {write}"
    );

    assert_eq!(value(&refused, "outcome"), "denied", "{refused}");
    assert_eq!(column(&refused, "bytes"), None, "{refused}");
}

/// The socket door: `owner`, no `q`, and the IRI the client asked for.
#[test]
fn the_socket_door_writes_one_line_per_call() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("g.sock");
    let (lines, sink) = collector();
    let door = doors::door_kernel_with(hub(), Some(AccessLog::to(Door::Socket, sink)));
    let path = socket.clone();
    std::thread::spawn(move || ikigai_ipc::serve(door, &path));
    let client = ready::socket(&socket);
    let iri = |s: &str| Iri::parse(s).unwrap();
    client
        .issue(
            Request::new(Verb::Sink, iri("urn:iki:ledger:append"))
                .with_arg("content", ArgRef::Inline(b"over the socket".to_vec())),
        )
        .expect("append");
    client
        .issue(Request::new(Verb::Source, iri("urn:iki:ledger:items")))
        .expect("list");

    let listed = line_for(&lines, "urn:iki:ledger:items");
    eprintln!("example (socket): {listed}");
    let filed = line_for(&lines, "urn:iki:ledger:append");
    for line in [&listed, &filed] {
        assert_eq!(value(line, "door"), "socket", "{line}");
        assert_eq!(value(line, "outcome"), "ok", "{line}");
        assert_eq!(
            value(line, "principal"),
            ikigai_gonk::access::OWNER_PRINCIPAL,
            "{line}"
        );
        assert_eq!(
            value(line, "credential"),
            "https://ikigai-rs.dev/ns/log#socketOwner",
            "{line}"
        );
        assert_eq!(column(line, "q"), None, "{line}");
        assert!(!line.contains("over the socket"), "{line}");
    }
    assert_eq!(value(&filed, "verb"), "sink");
    assert_eq!(value(&listed, "verb"), "source");
}

/// The log is an overlay with no identity: the arrangement a door reports is the same with it
/// on or off, so `urn:kernel:topology` never shows a node that is only there to time things.
#[test]
fn the_log_changes_no_doors_arrangement() {
    let topology = |kernel: &Kernel| {
        let answer = futures::executor::block_on(Kernel::issue(
            kernel,
            Request::new(Verb::Source, Iri::parse("urn:kernel:topology").unwrap()),
            &Capability::root(),
        ))
        .expect("the topology");
        String::from_utf8(answer.bytes).unwrap()
    };
    let hub = hub();
    let (_, sink) = collector();
    assert_eq!(
        topology(&doors::door_kernel(Arc::clone(&hub))),
        topology(&doors::door_kernel_with(
            Arc::clone(&hub),
            Some(AccessLog::to(Door::Socket, Arc::clone(&sink)))
        )),
    );
    let config = tempfile::tempdir().unwrap();
    let page = |log: Option<AccessLog>| {
        doors::http_kernel_with(
            Arc::clone(&hub),
            web::space(web_face(&hub, &config, 1060)),
            log,
        )
    };
    assert_eq!(
        topology(&page(None)),
        topology(&page(Some(AccessLog::to(Door::Http, sink)))),
    );
}

/// One raw exchange with exactly the headers given (a `Host` among them, or none).
fn http_raw(addr: SocketAddr, method: &str, path: &str, headers: &[(&str, String)]) -> u16 {
    let mut stream = TcpStream::connect(addr).expect("connect");
    let mut head = format!("{method} {path} HTTP/1.1\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("Content-Length: 1\r\nConnection: close\r\n\r\nx");
    stream.write_all(head.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("no status line: {response}"))
}

/// ★ Ledger [#894](http://localhost:1062/l/default/item/894): a request the EDGE refuses (a
/// foreign `Host`, a cross-site write, a read another page loads) writes a line too, so probing
/// stays visible. Since ledger #879 moved those refusals ahead of the kernel they wrote none.
#[test]
fn an_edge_refusal_writes_a_denied_line() {
    let (lines, sink) = collector();
    let (addr, _config) = serve_http(sink);
    let ours = format!("localhost:{}", addr.port());

    assert_eq!(
        http_raw(
            addr,
            "GET",
            "/l/default?status=all",
            &[("Host", "evil.example".to_string())]
        ),
        421
    );
    let foreign = line_for(&lines, "urn:iki:gonk:page:ledger:default");
    assert_eq!(
        http_raw(
            addr,
            "POST",
            "/iki/ledger/append",
            &[
                ("Host", ours.clone()),
                ("Origin", "http://attacker.example".to_string()),
                ("Cookie", "gonk_session=not-a-real-session".to_string()),
            ]
        ),
        403
    );
    let cross = line_for(&lines, "urn:iki:ledger:append");
    assert_eq!(
        http_raw(
            addr,
            "GET",
            "/iki/ledger/items",
            &[
                ("Host", ours),
                ("Sec-Fetch-Site", "cross-site".to_string()),
                ("Sec-Fetch-Mode", "no-cors".to_string()),
                ("Sec-Fetch-Dest", "image".to_string()),
            ]
        ),
        403
    );
    let load = line_for(&lines, "urn:iki:ledger:items");

    for line in [&foreign, &cross, &load] {
        assert_eq!(value(line, "door"), "http", "{line}");
        assert_eq!(value(line, "outcome"), "denied", "{line}");
        assert_eq!(column(line, "bytes"), None, "{line}");
        assert!(!line.contains("not-a-real-session"), "no cookie: {line}");
    }
    assert_eq!(value(&foreign, "verb"), "source");
    assert_eq!(value(&foreign, "q"), "status=all", "{foreign}");
    assert_eq!(value(&cross, "verb"), "sink");
    assert_eq!(value(&cross, "principal"), "anon", "{cross}");
    assert_eq!(value(&load, "principal"), "anon", "{load}");
    assert_eq!(lines.lock().unwrap().len(), 3, "one line per refusal");
}

/// A repository facade in the shape ikigai-repo 0.6 gives `urn:repo:status`: it declares
/// `urn:cap:exec:read:git` (no longer `urn:cap:exec:git`), and refuses at run time whatever
/// the `refuse` argument names, with nothing declared missing.
struct RepoStatus;

#[async_trait::async_trait]
impl ikigai_core::Endpoint for RepoStatus {
    async fn invoke(
        &self,
        inv: &ikigai_core::Invocation<'_>,
    ) -> ikigai_core::Result<ikigai_core::Representation> {
        if inv.request.args.contains_key("refuse") {
            return Err(ikigai_core::Error::Denied(
                "the endpoint's own rule refuses this path".into(),
            ));
        }
        Ok(ikigai_core::Representation::new(
            ikigai_core::ReprType::new("text/plain"),
            "clean\n",
        ))
    }

    fn name(&self) -> &str {
        "repo-status"
    }

    fn describe(&self) -> ikigai_core::Description {
        ikigai_core::Description::new(self.name())
            .verb(Verb::Source)
            .requires("urn:cap:exec:read:git")
            .input(ikigai_core::ArgSpec::new("refuse").optional())
    }
}

/// A hub that binds [`RepoStatus`] at `urn:repo:status`.
fn repo_hub() -> Arc<Kernel> {
    let space = ikigai_core::EndpointSpace::new()
        .bind(ikigai_core::Exact::new("urn:repo:status"), RepoStatus);
    Arc::new(Kernel::new(Arc::new(space)))
}

/// A socket door over [`repo_hub`], with the access log on.
fn repo_door(sink: ikigai_gonk::access::Sink) -> Kernel {
    doors::door_kernel_with(repo_hub(), Some(AccessLog::to(Door::Socket, sink)))
}

fn issue(door: &Kernel, request: Request, capability: &Capability) -> ikigai_core::Result<()> {
    futures::executor::block_on(Kernel::issue(door, request, capability)).map(|_| ())
}

/// ★ Ledger #3830: a grant that still says `urn:cap:exec:git` asking a facade that needs
/// `urn:cap:exec:read:git` is refused, and the refusal's line says what it lacked.
#[test]
fn a_denied_line_names_the_capability_it_lacked() {
    let (lines, sink) = collector();
    let door = repo_door(sink);
    let old = Capability::scoped(["urn:cap:exec:git"]);
    let refused = issue(
        &door,
        Request::new(Verb::Source, Iri::parse("urn:repo:status").unwrap()),
        &old,
    );
    assert!(
        matches!(refused, Err(ikigai_core::Error::Denied(_))),
        "{refused:?}"
    );
    let line = line_for(&lines, "urn:repo:status");
    eprintln!("example (needs): {line}");
    assert!(
        line.contains(" outcome=denied ") && line.ends_with(" needs=urn:cap:exec:read:git"),
        "{line}"
    );
}

/// ★ Ledger #3830: an endpoint that refuses on its own rule, with every declared requirement
/// held, writes `outcome=denied` and no `needs` column: nothing declared is missing, so the
/// line does not guess.
#[test]
fn a_runtime_refusal_with_nothing_declared_missing_names_no_need() {
    let (lines, sink) = collector();
    let door = repo_door(sink);
    let new = Capability::scoped(["urn:cap:exec:read:git"]);
    let refused = issue(
        &door,
        Request::new(Verb::Source, Iri::parse("urn:repo:status").unwrap())
            .with_arg("refuse", ArgRef::Inline(b"yes".to_vec())),
        &new,
    );
    assert!(
        matches!(refused, Err(ikigai_core::Error::Denied(_))),
        "{refused:?}"
    );
    let line = line_for(&lines, "urn:repo:status");
    assert_eq!(value(&line, "outcome"), "denied", "{line}");
    assert_eq!(column(&line, "needs"), None, "{line}");
}

/// ★ Ledger #3830: the refusal is the KERNEL's. A door refuses with the hub kernel's own
/// floor sentence, word for word, carrying the scopes it found missing, with the log on or
/// off; and the contract a caller reads (`Meta`) still declares what it requires.
#[test]
fn the_refusal_is_the_kernels_and_the_contract_is_whole() {
    let hub = repo_hub();
    let plain = doors::door_kernel(Arc::clone(&hub));
    let (_, sink) = collector();
    let logged = repo_door(sink);
    let status = Iri::parse("urn:repo:status").unwrap();
    let old = Capability::scoped(["urn:cap:exec:git"]);
    let refusal = |door: &Kernel| {
        futures::executor::block_on(Kernel::issue(
            door,
            Request::new(Verb::Source, status.clone()),
            &old,
        ))
        .expect_err("refused")
    };
    let own = refusal(&hub);
    for door in [&logged, &plain] {
        let refused = refusal(door);
        assert_eq!(refused.to_string(), own.to_string());
        assert_eq!(refused.lacking(), ["urn:cap:exec:read:git"]);
    }
    let contract = |door: &Kernel| {
        futures::executor::block_on(Kernel::issue(
            door,
            Request::new(Verb::Meta, status.clone()),
            &Capability::root(),
        ))
        .expect("the contract")
        .bytes
    };
    let read = String::from_utf8(contract(&logged)).unwrap();
    assert_eq!(contract(&logged), contract(&plain));
    assert!(read.contains("urn:cap:exec:read:git"), "{read}");
}

/// A writer in the shape ikigai-repo gives a repository write: Sink and Delete, declaring
/// `urn:cap:exec:write:git`.
struct RepoWrite;

#[async_trait::async_trait]
impl ikigai_core::Endpoint for RepoWrite {
    async fn invoke(
        &self,
        _inv: &ikigai_core::Invocation<'_>,
    ) -> ikigai_core::Result<ikigai_core::Representation> {
        Ok(ikigai_core::Representation::new(
            ikigai_core::ReprType::new("text/plain"),
            "written\n",
        ))
    }

    fn name(&self) -> &str {
        "repo-write"
    }

    fn describe(&self) -> ikigai_core::Description {
        ikigai_core::Description::new(self.name())
            .verb(Verb::Sink)
            .verb(Verb::Delete)
            .requires("urn:cap:exec:write:git")
    }
}

/// ★ Ledger #3830, round 3: a WRITE the door kernel's floor refuses is a line too, naming what
/// it lacked, on the socket door and the HTTP door, for a Sink and a Delete. The floor refuses
/// before dispatch, so the line comes from the kernel's denial trace, not from the endpoint
/// overlay; and it is exactly one line per refusal.
#[test]
fn a_refused_write_line_names_the_capability_it_lacked() {
    let space = ikigai_core::EndpointSpace::new()
        .bind(ikigai_core::Exact::new("urn:repo:write"), RepoWrite);
    let hub = Arc::new(Kernel::new(Arc::new(space)));
    let old = Capability::scoped(["urn:cap:exec:git"]);
    for (door_word, make) in [
        (
            "socket",
            Box::new(|hub: Arc<Kernel>, sink| {
                doors::door_kernel_with(hub, Some(AccessLog::to(Door::Socket, sink)))
            }) as Box<dyn Fn(Arc<Kernel>, ikigai_gonk::access::Sink) -> Kernel>,
        ),
        (
            "http",
            Box::new(|hub: Arc<Kernel>, sink| {
                doors::http_kernel_with(
                    hub,
                    ikigai_core::EndpointSpace::new(),
                    Some(AccessLog::to(Door::Http, sink)),
                )
            }),
        ),
    ] {
        for (verb, verb_word) in [(Verb::Sink, "sink"), (Verb::Delete, "delete")] {
            let (lines, sink) = collector();
            let door = make(Arc::clone(&hub), sink);
            let refused = issue(
                &door,
                Request::new(verb, Iri::parse("urn:repo:write").unwrap())
                    .with_arg("in", ArgRef::Inline(b"x".to_vec())),
                &old,
            );
            assert!(
                matches!(refused, Err(ikigai_core::Error::Denied(_))),
                "{door_word} {verb_word}: {refused:?}"
            );
            let line = line_for(&lines, "urn:repo:write");
            eprintln!("example ({door_word} {verb_word}): {line}");
            assert_eq!(value(&line, "door"), door_word, "{line}");
            assert_eq!(value(&line, "verb"), verb_word, "{line}");
            assert_eq!(value(&line, "outcome"), "denied", "{line}");
            assert_eq!(
                column(&line, "needs").as_deref(),
                Some("urn:cap:exec:write:git"),
                "{line}"
            );
            let written = lines
                .lock()
                .unwrap()
                .iter()
                .filter(|l| l.contains(" log:Access urn:repo:write "))
                .count();
            assert_eq!(written, 1, "one line per refusal");
        }
    }
}
