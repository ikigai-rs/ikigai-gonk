//! The three doors, each driven the way a real client drives it.
//!
//! - [`a_write_through_a_door_cuts_the_hubs_cache`] — the reason the doors forward to one
//!   hub rather than each owning a kernel.
//! - [`the_socket_door_serves_the_hub`] — a real Unix socket and a real `ikigai-ipc` client,
//!   which is where a nested executor would panic.
//! - [`the_quic_door_admits_by_grant_and_refuses_a_stranger`] — mutual TLS, an enrolled
//!   certificate under a one-ledger grant, and a trusted-but-unenrolled one.
//! - [`the_http_door_grants_its_ledgers_to_loopback_and_nothing_more`] — raw HTTP against
//!   the served door, and the capability function on a non-loopback peer.
//! - [`the_http_door_takes_the_librarys_edge_bounds`] — `ikigai-web` 0.1.30's time and
//!   connection bounds, taken as they are, and why.

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod ready;

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Error, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::{compose, doors, quic, system};
use ikigai_resolve::Resolver;
use ikigai_store::DurableStore;

fn hub() -> Arc<Kernel> {
    Arc::new(compose(
        DurableStore::in_memory().expect("an in-memory store"),
    ))
}

fn hub_with_system(dir: &std::path::Path) -> Arc<Kernel> {
    let store = DurableStore::in_memory().expect("an in-memory store");
    let system = system::System::new(dir.into(), dir.into(), None, store.time_budget());
    Arc::new(ikigai_gonk::compose_with(
        store,
        None,
        Vec::new(),
        vec![Arc::new(system.space())],
        None,
        None,
        None,
    ))
}

fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).expect("a test IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

fn text(result: Result<ikigai_core::Representation, Error>) -> String {
    String::from_utf8_lossy(&result.unwrap_or_else(|e| panic!("{e}")).bytes).into_owned()
}

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready() {
        assert!(Instant::now() < deadline, "{what} never became ready");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Resolve under root through the kernel's own async `issue`.
///
/// ⚠ Named in full on purpose: with `ikigai_resolve::Resolver` in scope, `hub.issue(…)` on an
/// `Arc<Kernel>` resolves to the SYNCHRONOUS `Resolver::issue` (through `impl Resolver for
/// Arc<R>`) before auto-deref reaches the inherent method.
fn root_issue(kernel: &Kernel, request: Request) -> String {
    text(block_on(Kernel::issue(
        kernel,
        request,
        &Capability::root(),
    )))
}

#[test]
fn the_door_preserves_the_hubs_projected_meta_contract() {
    let hub = hub();
    let door = doors::door_kernel(Arc::clone(&hub));
    let meta = || {
        request(
            Verb::Meta,
            "urn:iki:ledger:items",
            &[("as", "application/json")],
        )
    };
    assert_eq!(root_issue(&door, meta()), root_issue(&hub, meta()));
}

#[test]
fn a_write_through_a_door_cuts_the_hubs_cache() {
    let hub = hub();
    let door = doors::door_kernel(Arc::clone(&hub));
    let root = Capability::root();
    let items = || request(Verb::Source, "urn:iki:ledger:items", &[]);
    let append = |content| request(Verb::Sink, "urn:iki:ledger:append", &[("content", content)]);

    root_issue(&hub, append("first"));
    assert!(root_issue(&hub, items()).contains("first"));
    assert!(
        Kernel::is_cached(&hub, &items(), &root),
        "the hub caches a ledger read"
    );

    root_issue(&door, append("second"));
    assert!(
        !Kernel::is_cached(&hub, &items(), &root),
        "a write through a door must cut the hub's threads — a door that owned its own kernel \
         would leave this read cached and stale"
    );
    assert!(root_issue(&hub, items()).contains("second"));

    assert!(root_issue(&door, items()).contains("second"));
    assert!(
        !Kernel::is_cached(&door, &items(), &root),
        "a door kernel stores nothing"
    );
}

#[test]
fn the_socket_door_serves_the_hub() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("gonk.sock");
    let hub = hub();
    let (door, path) = (doors::door_kernel(Arc::clone(&hub)), socket.clone());
    std::thread::spawn(move || ikigai_ipc::serve(door, &path));
    let client = ready::socket(&socket);
    let (filed, _) = client
        .issue(request(
            Verb::Sink,
            "urn:iki:ledger:append",
            &[("content", "over the socket")],
        ))
        .expect("append over the socket");
    assert!(String::from_utf8_lossy(&filed.bytes).starts_with("#1 "));
    let (listed, _) = client
        .issue(request(Verb::Source, "urn:iki:ledger:items", &[]))
        .expect("list over the socket");
    assert!(String::from_utf8_lossy(&listed.bytes).contains("over the socket"));
    // The same bytes are in the hub, not in some other kernel's store.
    assert!(
        root_issue(&hub, request(Verb::Source, "urn:iki:ledger:items", &[]))
            .contains("over the socket")
    );
}

#[test]
fn headroom_requires_system_read_at_the_socket() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("gonk.sock");
    let path = socket.clone();
    let door = doors::door_kernel(hub_with_system(dir.path()));
    std::thread::spawn(move || ikigai_ipc::serve(door, &path));
    let client = ready::socket(&socket);
    let read = || request(Verb::Source, system::HEADROOM, &[]);
    let denied = client.issue_as(read(), &Capability::scoped(["urn:cap:ledger:read:default"]));
    assert!(matches!(denied, Err(Error::Denied(_))), "{denied:?}");
    let (answer, _) = client
        .issue_as(read(), &Capability::scoped([system::CAP_READ]))
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&answer.bytes).unwrap();
    assert_eq!(json["rows"].as_array().unwrap().len(), 8);
}

/// A client that MOUNTS the socket door — the shape of every config-home `mount` line, and so
/// of `ikigai mcp`, the daemon, `ikigai serve` and `ikigai-web` — must never be told it may
/// cache an answer only the hub can invalidate.
///
/// Golden threads are kernel-local and do not cross a wire (ledger
/// [#92](http://localhost:1060/l/default/item/92)), so an answer that arrives cacheable
/// arrives with nothing that can ever cut it, and a long-lived client serves it until the
/// process restarts. Measured on plasma 2026-10-07 before this test existed: a watched
/// `urn:repo:{root}:tree` read through a `prefer` mount of gonk's socket came back
/// `[cached]` and still listed the tree as it was after a file was added under the root, while
/// gonk itself answered fresh.
#[test]
fn a_mounting_client_never_caches_what_only_the_hub_can_cut() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("gonk.sock");
    let hub = hub();
    let (door, path) = (doors::door_kernel(Arc::clone(&hub)), socket.clone());
    std::thread::spawn(move || ikigai_ipc::serve(door, &path));
    // The client: a default-cache kernel whose `urn:iki:ledger:` is the socket, mounted the
    // way the cli composes an `override`/`prefer` line.
    let resolver = ready::socket(&socket);
    let client = Kernel::with_meta_renderer(
        Arc::new(ikigai_resolve::MountedRemote::overriding(
            Arc::new(resolver),
            "urn:iki:ledger:",
            socket.display().to_string(),
        )),
        Arc::new(ikigai_vocab::TurtleRenderer),
    );
    let root = Capability::root();
    let items = || request(Verb::Source, "urn:iki:ledger:items", &[]);
    let append = |content| request(Verb::Sink, "urn:iki:ledger:append", &[("content", content)]);

    root_issue(&hub, append("first"));
    assert!(root_issue(&client, items()).contains("first"));
    assert!(
        Kernel::is_cached(&hub, &items(), &root),
        "the HUB still caches the read: the wire answer is uncacheable, the hub's is not, so \
         the mount costs a round trip and never a recompute"
    );
    assert!(
        !Kernel::is_cached(&client, &items(), &root),
        "a mounting client was told it may cache a ledger read; nothing in it can ever cut that"
    );

    // Another writer — a second session, a page, a hook — changes the ledger in the hub.
    root_issue(&hub, append("second"));
    assert!(
        root_issue(&client, items()).contains("second"),
        "the mounting client served the ledger as it was before another writer changed it"
    );
}

#[test]
fn the_quic_door_admits_by_grant_and_refuses_a_stranger() {
    let dir = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(dir.path());
    let (server, _) = quic::server_identity(&layout).unwrap();
    let alpha = quic::add_client(&layout, "alpha", None, false).unwrap();
    quic::enrol(
        &layout,
        "alpha",
        &alpha.fingerprint,
        &grants_for("default", Authority::Write)
            .unwrap()
            .into_iter()
            .chain([system::CAP_READ.to_string()])
            .collect::<Vec<_>>(),
        false,
    )
    .unwrap();
    // Trusted at the TLS layer, enrolled nowhere.
    let beta = quic::add_client(&layout, "beta", None, false).unwrap();
    let trusted: Vec<String> = quic::trusted_client_certs(&layout)
        .unwrap()
        .into_iter()
        .map(|(_, pem)| pem)
        .collect();
    assert_eq!(trusted.len(), 2);

    // Bound here and handed to the door, so the port is the one the kernel chose and nothing
    // picks one by bind-and-release (ledger #1300, field guide 9h).
    let udp = ikigai_quic::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr: SocketAddr = udp.local_addr().unwrap();
    let (door, minter) = (
        doors::quic_kernel_with(hub_with_system(dir.path()), None, layout.clone()),
        quic::minter(layout.clone()),
    );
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

    let identity = |bundle: &quic::Bundle| ikigai_quic::Identity {
        cert_pem: std::fs::read_to_string(bundle.dir.join("client.crt")).unwrap(),
        key_pem: std::fs::read_to_string(bundle.dir.join("client.key")).unwrap(),
    };
    let mut connected = None;
    wait_for("the QUIC door", || {
        connected = ikigai_quic::connect(addr, &identity(&alpha), &server.cert_pem).ok();
        connected.is_some()
    });
    let client = connected.unwrap();

    let (filed, _) = client
        .issue(request(
            Verb::Sink,
            "urn:iki:ledger:append",
            &[("content", "over quic")],
        ))
        .expect("an enrolled certificate may write its ledger");
    assert!(String::from_utf8_lossy(&filed.bytes).starts_with("#1 "));
    let (listed, _) = client
        .issue(request(Verb::Source, "urn:iki:ledger:items", &[]))
        .unwrap();
    assert!(String::from_utf8_lossy(&listed.bytes).contains("over quic"));

    // The grant is ONE ledger: another ledger and the store's broad door are both refused.
    for (verb, iri, args) in [
        (
            Verb::Sink,
            "urn:iki:ledger:acme:append",
            vec![("content", "elsewhere")],
        ),
        (
            Verb::Source,
            "urn:iki:store:select",
            vec![("query", "SELECT * WHERE { ?s ?p ?o }")],
        ),
    ] {
        match client.issue(request(verb, iri, &args)) {
            Err(Error::Denied(_)) => {}
            other => panic!("{iri} under a default-ledger grant must be Denied, got {other:?}"),
        }
    }

    let read = || request(Verb::Source, system::HEADROOM, &[("as", "text/plain")]);
    let denied = client.issue_as(
        read(),
        &Capability::scoped(grants_for("default", Authority::Read).unwrap()),
    );
    assert!(matches!(denied, Err(Error::Denied(_))), "{denied:?}");
    let (answer, _) = client
        .issue_as(read(), &Capability::scoped([system::CAP_READ]))
        .unwrap();
    assert!(String::from_utf8(answer.bytes)
        .unwrap()
        .contains("Piped restore frame"));

    // Trusted by TLS, enrolled nowhere: refused at the connection.
    match ikigai_quic::connect(addr, &identity(&beta), &server.cert_pem) {
        Err(_) => {}
        Ok(stranger) => assert!(
            stranger
                .issue(request(Verb::Source, "urn:iki:ledger:items", &[]))
                .is_err(),
            "an unenrolled certificate must get nothing"
        ),
    }
}

fn http(addr: SocketAddr, method: &str, path: &str, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).expect("connect");
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let status = response
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("no status line: {response}"));
    (status, response)
}

#[test]
fn the_http_door_grants_its_ledgers_to_loopback_and_nothing_more() {
    let grants = grants_for("default", Authority::Write).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let config = tempfile::tempdir().unwrap();
    let hub = hub();
    let passkeys = Arc::new(ikigai_gonk::identity::Passkeys::new(
        quic::Layout::in_config_home(config.path()),
        addr.port(),
    ));
    let face = Arc::new(ikigai_gonk::web::Web {
        hub: Arc::clone(&hub),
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
    let kernel = Arc::new(doors::http_kernel(hub, ikigai_gonk::web::space(face)));
    let door = doors::HttpDoor {
        anonymous: grants.clone(),
        bind: addr,
        passkeys: Some(passkeys),
        public: Vec::new(),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        workspaces: None,
    };
    let cap = doors::http_cap(door.clone());
    let edge = doors::edge_config(door.clone());
    std::thread::spawn(move || {
        runtime.block_on(ikigai_web::serve_with_listener(kernel, cap, listener, edge))
    });

    let (status, response) = http(addr, "POST", "/iki/ledger/append", "Filed over http");
    assert_eq!(status, 200, "{response}");
    assert!(response.contains("#1 "), "{response}");
    let (status, response) = http(addr, "GET", "/iki/ledger/items", "");
    assert_eq!(status, 200, "{response}");
    assert!(response.contains("Filed over http"), "{response}");

    // Outside the grant: another ledger, and the store's whole-dataset door.
    let (status, response) = http(addr, "GET", "/iki/ledger/acme/items", "");
    assert_eq!(status, 403, "{response}");
    let (status, response) = http(
        addr,
        "GET",
        "/iki/store/select?query=ASK%7B%3Fs%20%3Fp%20%3Fo%7D",
        "",
    );
    assert_eq!(status, 403, "{response}");

    // The principal is a function of the cookie alone, and a cookie that names no live
    // session is nobody: no `Cookie`, a forged token, and a door without passkeys all
    // stamp nothing — the transport then attaches no `principal` at all.
    let with_cookie = |cookie: Option<&str>| ikigai_web::HttpRequest {
        method: "POST".into(),
        path: "/iki/ledger/append".into(),
        raw_target: "/iki/ledger/append".into(),
        query: Vec::new(),
        headers: cookie
            .map(|c| vec![("cookie".to_string(), format!("gonk_session={c}"))])
            .unwrap_or_default(),
        body: Vec::new(),
        peer: Some("127.0.0.1".parse::<IpAddr>().unwrap()),
    };
    assert_eq!(doors::http_principal_of(&door, &with_cookie(None), 0), None);
    assert_eq!(
        doors::http_principal_of(&door, &with_cookie(Some("not-a-session")), 0),
        None
    );
    let no_passkeys = doors::HttpDoor {
        passkeys: None,
        ..door.clone()
    };
    assert_eq!(
        doors::http_principal_of(&no_passkeys, &with_cookie(Some("anything")), 0),
        None
    );

    // The capability is a function of the peer: a non-loopback one gets nothing.
    let at = |peer: &str| {
        Capability::scoped(doors::http_scopes(
            &door,
            &ikigai_web::HttpRequest {
                method: "GET".into(),
                path: "/iki/ledger/items".into(),
                raw_target: "/iki/ledger/items".into(),
                query: Vec::new(),
                headers: vec![("host".into(), "localhost".into())],
                body: Vec::new(),
                peer: Some(peer.parse::<IpAddr>().unwrap()),
            },
            0,
        ))
    };
    assert!(at("127.0.0.1").allows("urn:cap:ledger:write:default"));
    assert!(at("::1").allows("urn:cap:ledger:write:default"));
    assert!(
        at("::ffff:127.0.0.1").allows("urn:cap:ledger:write:default"),
        "IPv4-mapped loopback"
    );
    assert!(!at("192.168.1.20").allows("urn:cap:ledger:read:default"));
}

/// ★★ **The backup family is not reachable from the public door, and this is the proof the
/// brief asked for.** `urn:iki:gonk:backup` reads every graph in the dataset and
/// `urn:iki:gonk:restore` builds a store from bytes a caller supplies: between them they are
/// the two most dangerous grants in this server. The posture that must survive the feature
/// is the one the ledger recorded on 2026-09-16 — the loopback HTTP door would not serve
/// even `urn:iki:store:info` — and it survives structurally rather than carefully, because
/// the HTTP door's capability is exactly a list of per-ledger tokens.
#[test]
fn the_public_http_door_cannot_reach_the_backup_family() {
    let backups = tempfile::tempdir().unwrap();
    let grants = ikigai_gonk::grants::grants_for_all(
        &["default".to_string()],
        ikigai_gonk::grants::Authority::Write,
    )
    .unwrap();
    // Every token an anonymous loopback caller holds, and a signed-in passkey's grant can
    // only be another ledger's: none of these three is mintable by this server at all.
    for token in [
        ikigai_gonk::backup::CAP_BACKUP,
        ikigai_gonk::backup::CAP_RESTORE,
        ikigai_store::CAP_READ,
    ] {
        assert!(
            !grants.contains(&token.to_string()),
            "`{token}` must never be in what the HTTP door hands out: {grants:?}"
        );
    }

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let config = tempfile::tempdir().unwrap();
    let (store, handle) = ikigai_store::DurableStore::in_memory_shared_declaring(
        ikigai_store::SharerWrites::only_the_default_graph(),
    )
    .expect("an in-memory store");
    let dataset = ikigai_gonk::backup::Dataset::new(&store, handle);
    let hub = Arc::new(ikigai_gonk::compose_with(
        store,
        None,
        Vec::new(),
        Vec::new(),
        Some(ikigai_gonk::backup::Backups {
            settings: Arc::new(ikigai_gonk::backup::Settings {
                dir: backups.path().to_path_buf(),
                keep: 5,
                every: Some(Duration::from_secs(86_400)),
                store_path: backups.path().join("nonexistent-store"),
                scripts: None,
                workspaces: None,
            }),
            jobs: None,
            next: Default::default(),
            dataset,
        }),
        None,
        None,
    ));
    let passkeys = Arc::new(ikigai_gonk::identity::Passkeys::new(
        quic::Layout::in_config_home(config.path()),
        addr.port(),
    ));
    let face = Arc::new(ikigai_gonk::web::Web {
        hub: Arc::clone(&hub),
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
    let kernel = Arc::new(doors::http_kernel(
        Arc::clone(&hub),
        ikigai_gonk::web::space(face),
    ));
    let door = doors::HttpDoor {
        anonymous: grants,
        bind: addr,
        passkeys: Some(passkeys),
        public: Vec::new(),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        workspaces: None,
    };
    std::thread::spawn(move || {
        runtime.block_on(ikigai_web::serve_with_listener(
            kernel,
            doors::http_cap(door.clone()),
            listener,
            doors::edge_config(door),
        ))
    });

    // The ledger still works over the public door — otherwise "denied" would prove nothing.
    let (status, response) = http(addr, "GET", "/iki/ledger/items", "");
    assert_eq!(status, 200, "{response}");

    for (method, path) in [
        ("GET", "/iki/gonk/backup"),
        ("GET", "/iki/gonk/backup/status"),
        ("GET", "/iki/gonk/backup/chunks"),
        ("GET", "/iki/gonk/backup/archive/anything.nq.gz"),
        ("POST", "/iki/gonk/restore"),
        ("POST", "/iki/gonk/restore/scripts"),
        ("POST", "/iki/gonk/restore/chunks"),
        // The posture the ledger recorded, re-checked with the family bound.
        ("GET", "/iki/store/info"),
    ] {
        let (status, response) = http(
            addr,
            method,
            path,
            "into=/tmp/gonk-restore-should-not-happen",
        );
        assert_eq!(
            status, 403,
            "{method} {path} must be denied on the public door, got {status}: {response}"
        );
    }
    assert!(
        !std::path::Path::new("/tmp/gonk-restore-should-not-happen").exists(),
        "a denied restore must not have built a store"
    );
    assert!(
        ikigai_gonk::backup::archives(backups.path()).is_empty(),
        "a denied backup must not have written an archive"
    );
}

/// And the same two tokens cannot be attached to an identity either: `grants.json` is
/// refused at startup and again per connection, so no certificate and no passkey can carry
/// them onto a network door.
#[test]
fn a_grant_naming_the_backup_tokens_is_refused() {
    for token in [
        ikigai_gonk::backup::CAP_BACKUP,
        ikigai_gonk::backup::CAP_RESTORE,
    ] {
        let grants = std::collections::BTreeMap::from([(
            "laptop".to_string(),
            vec!["urn:cap:ledger:read:default".to_string(), token.to_string()],
        )]);
        let refusal = quic::check_grants(&grants)
            .expect_err(&format!("`{token}` must not be grantable to an identity"));
        assert!(refusal.contains(token), "{refusal}");
        assert!(refusal.contains("owner-only socket"), "{refusal}");
    }
}

/// ★ **The HTTP door takes `ikigai-web`'s edge bounds as they are, on purpose.**
///
/// 0.1.30 gave `EdgeConfig` four finite bounds (ledger #80, #591): the request line and headers
/// within 10 s, the declared body within 30 s (both answered `408`), the response written
/// within 30 s, and 256 connections at once (one more is answered `503` with `Retry-After`).
/// `doors::edge_config` spreads `..EdgeConfig::default()` and names none of them, and that is a
/// decision rather than an omission, for this door's traffic:
///
/// - it binds loopback only, and its callers are a browser or two, `curl`, and scripts — a
///   handful, one request per connection, so a connection lives as long as one request;
/// - its bodies are forms and JSON posts (a comment, a passkey assertion), far inside the
///   1 MiB default body at 35 KB/s;
/// - the deadlines bound the CLIENT, never the handler: an Explain or a Review through `/k` is
///   a model call (a whole-file review pass is ~34 s over a large file) that runs between
///   reading the request and writing the answer, and no bound here covers that span, so none
///   of them can cut a slow answer short;
/// - the one thing that multiplies connections is the Queue badge, one poll every
///   `queue::BADGE_EVERY` per open tab — nowhere near 256.
///
/// So the defaults fit, and a later override has to change this test and say why.
#[test]
fn the_http_door_takes_the_librarys_edge_bounds() {
    let config = doors::edge_config(doors::HttpDoor {
        anonymous: grants_for("default", Authority::Write).unwrap(),
        bind: "127.0.0.1:1060".parse().unwrap(),
        passkeys: None,
        public: Vec::new(),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        workspaces: None,
    });
    assert_eq!(config.header_timeout, ikigai_web::DEFAULT_HEADER_TIMEOUT);
    assert_eq!(config.body_timeout, ikigai_web::DEFAULT_BODY_TIMEOUT);
    assert_eq!(config.write_timeout, ikigai_web::DEFAULT_WRITE_TIMEOUT);
    assert_eq!(config.max_connections, ikigai_web::DEFAULT_MAX_CONNECTIONS);
    assert_eq!(config.max_body_bytes, ikigai_web::DEFAULT_MAX_BODY_BYTES);
    // The values those names carry today, so a library that moves them is noticed here too.
    assert_eq!(config.header_timeout, Duration::from_secs(10));
    assert_eq!(config.body_timeout, Duration::from_secs(30));
    assert_eq!(config.write_timeout, Duration::from_secs(30));
    assert_eq!(config.max_connections, 256);
    assert_eq!(
        ikigai_gonk::queue::BADGE_EVERY,
        "10s",
        "the badge poll is the reasoning above"
    );
}

/// ★ Ledger #879: a QUIC client that carries a capability NARROWER than its grant — the shape
/// `ikigai mcp --grant …` sends, and so every write Hermes makes — is still NAMED, and its
/// writes are attributed to it.
///
/// Through ikigai-quic 0.1.40 the only channel for the client's name was a scope gonk added to
/// the session capability, and the per-call clamp intersected it away: the access log read
/// `principal=-` and the item and comment recorded no author (verified live on item 885).
/// 0.1.41 carried the name beside the capability, as a stamped argument. Since core 0.1.93
/// (ledger #1077) the name is back IN the capability — `urn:cap:principal:<client iri>`, minted
/// by `quic::authority` — and survives, because `clamp` keeps the ceiling's principal; every
/// reader (the author fill, the author rule, the access log) now reads it there. So this test
/// is the proof: the client below carries a capability narrower than its grant, AND one that
/// names a different principal, and it is still attributed to itself.
#[test]
fn a_narrowed_quic_client_is_still_named_and_authors_its_writes() {
    let dir = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(dir.path());
    let (server, _) = quic::server_identity(&layout).unwrap();
    let hermes = quic::add_client(&layout, "hermes", None, false).unwrap();
    // Enrolled under DELETE; the client carries only WRITE — narrower than its grant.
    quic::enrol(
        &layout,
        "hermes",
        &hermes.fingerprint,
        &grants_for("default", Authority::Delete).unwrap(),
        false,
    )
    .unwrap();
    let trusted: Vec<String> = quic::trusted_client_certs(&layout)
        .unwrap()
        .into_iter()
        .map(|(_, pem)| pem)
        .collect();
    let lines: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let sink = Arc::clone(&lines);
    let door = doors::quic_kernel_with(
        hub(),
        Some(ikigai_gonk::access::AccessLog::to(
            ikigai_gonk::access::Door::Quic,
            Arc::new(move |line: &str| sink.lock().unwrap().push(line.to_string())),
        )),
        layout.clone(),
    );
    // Bound here and handed to the door, so the port is the one the kernel chose and nothing
    // picks one by bind-and-release (ledger #1300, field guide 9h).
    let udp = ikigai_quic::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr: SocketAddr = udp.local_addr().unwrap();
    let minter = quic::minter(layout.clone());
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
        cert_pem: std::fs::read_to_string(hermes.dir.join("client.crt")).unwrap(),
        key_pem: std::fs::read_to_string(hermes.dir.join("client.key")).unwrap(),
    };
    let mut connected = None;
    wait_for("the QUIC door", || {
        connected = ikigai_quic::connect(addr, &identity, &server.cert_pem).ok();
        connected.is_some()
    });
    let client = connected.unwrap();
    let me = quic::client_iri(&hermes.fingerprint);
    // Narrower than its grant, and naming someone else: a carried principal never enters.
    let narrowed = Capability::scoped(grants_for("default", Authority::Write).unwrap())
        .with_principal("urn:iki:gonk:passkey:Q1JFRC1CUklBTg")
        .unwrap();

    let (filed, _) = client
        .issue_as(
            request(
                Verb::Sink,
                "urn:iki:ledger:append",
                &[("content", "from hermes")],
            ),
            &narrowed,
        )
        .expect("a narrowed client may still write its ledger");
    let filed = String::from_utf8_lossy(&filed.bytes).into_owned();
    assert!(filed.starts_with("#1 "), "{filed}");
    client
        .issue_as(
            request(
                Verb::Sink,
                "urn:iki:ledger:comment",
                &[("item", "1"), ("content", "a comment from hermes")],
            ),
            &narrowed,
        )
        .expect("and comment on it");

    let (read, _) = client
        .issue_as(
            request(
                Verb::Source,
                "urn:iki:ledger:item:1",
                &[("as", "application/json")],
            ),
            &narrowed,
        )
        .expect("and read it back");
    let item: serde_json::Value = serde_json::from_slice(&read.bytes).expect("the JSON face");
    assert_eq!(
        item["item"]["author"].as_str(),
        Some(me.as_str()),
        "the item's author is the client the door authenticated: {item:#}"
    );
    assert_eq!(
        item["item"]["comments"][0]["author"].as_str(),
        Some(me.as_str()),
        "and so is the comment's: {item:#}"
    );

    let logged = lines.lock().unwrap().clone();
    assert_eq!(logged.len(), 3, "{logged:#?}");
    for line in &logged {
        assert!(
            line.contains(" door=quic ") && line.contains(&format!(" principal={me} ")),
            "every QUIC line names the client: {logged:#?}"
        );
    }
    // The exact line a narrowed client's append produces, for the record.
    eprintln!("access line: {}", logged[0]);
    eprintln!("item author: {}", item["item"]["author"]);
}

/// Every row of the HTTP door's route table is one of `doors::GONK_PATHS`, which decides which
/// stored links at gonk's OLD port (1060, the default until 2026-10-12) `render::rehome` points
/// back at this server. A route added to the table and forgotten in the list would leave its
/// old links pointing at the old port; this fails instead. The table is read with the RDF
/// Toolbox's rows added (`gonk.toolbox.dist` set), the largest table the door serves.
#[test]
fn every_route_the_http_door_serves_is_a_gonk_path() {
    let config = ikigai_gonk::toolbox::route(doors::edge_config(doors::HttpDoor {
        anonymous: grants_for("default", Authority::Write).unwrap(),
        bind: "127.0.0.1:1062".parse().unwrap(),
        passkeys: None,
        public: Vec::new(),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        workspaces: None,
    }));
    assert!(!config.routes.routes.is_empty());
    for route in &config.routes.routes {
        // `{ledger}`, `{+p3}`: any one segment stands for a capture.
        let concrete: String = route
            .pattern
            .split('/')
            .map(|segment| {
                if segment.starts_with('{') {
                    "x"
                } else {
                    segment
                }
            })
            .collect::<Vec<_>>()
            .join("/");
        assert!(
            doors::is_gonk_path(&concrete),
            "route `{}` ({concrete}) is not in doors::GONK_PATHS",
            route.pattern
        );
    }
}
