//! Ledger [#2972](http://localhost:1062/l/default/item/2972): the Dashboard's Cache and System tabs,
//! which only an operator's grant sees.
//!
//! These read the door over real HTTP. What a browser does with them (the keys, axe in both themes
//! at 320 and 1280 px, only the shown panel polling) is `tests/browser/dashboard_operator_2972.mjs`.
//! The ledger names and the workers' lines are neutral samples.

mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;

use ikigai_core::{ArgRef, Capability, Error, Iri, Kernel, Request, Verb};
use ikigai_gonk::backup::{self, Backups};
use ikigai_gonk::dashboard::Tab;
use ikigai_gonk::grants::{grants_for_all, Authority};
use ikigai_gonk::identity::{self, Passkeys, Purpose};
use ikigai_gonk::operator::{self, Part};
use ikigai_gonk::system::{self, System};
use ikigai_gonk::{compose_with, doors, quic, web};
use ikigai_ledger::Ledger;
use ikigai_store::{DurableStore, SharerWrites};

const JS: &str = include_str!("../web/gonk.js");

const INSPECT: &str = "urn:cap:kernel:inspect";

struct Server {
    addr: SocketAddr,
    hub: Arc<Kernel>,
    http: Arc<Kernel>,
    layout: quic::Layout,
    passkeys: Arc<Passkeys>,
    _dirs: Vec<tempfile::TempDir>,
}

fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).expect("a test IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

impl Server {
    /// A server configured with `configured` ledgers, whose anonymous caller reads `readable` and
    /// holds `extra`, with the System family bound.
    fn start(configured: &[&str], readable: &[&str], extra: &[&str]) -> Server {
        Server::start_rehearsing(configured, readable, extra, None)
    }

    /// [`Server::start`] with `gonk.backup.rehearse` at `rehearse`, as `main` wires it into the
    /// backup settings and the System family.
    fn start_rehearsing(
        configured: &[&str],
        readable: &[&str],
        extra: &[&str],
        rehearse: Option<backup::rehearse::Cadence>,
    ) -> Server {
        let names: Vec<String> = readable.iter().map(|s| s.to_string()).collect();
        let mut anonymous = grants_for_all(&names, Authority::Read).unwrap();
        anonymous.extend(extra.iter().map(|s| s.to_string()));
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
        let store_dir = tempfile::tempdir().unwrap();
        let backups = tempfile::tempdir().unwrap();
        std::fs::write(store_dir.path().join("sample"), [0; 2048]).unwrap();
        // Shared with a declaration, and read through a handle, as `main` opens the live one.
        let (store, handle) =
            DurableStore::in_memory_shared_declaring(SharerWrites::only_the_default_graph())
                .unwrap();
        let budget = store
            .time_budget()
            .with_max_overdue(8)
            .with_reserve(2)
            .with_caller_share(5);
        let store = store.with_time_budget(budget);
        let dataset = backup::Dataset::new(&store, handle);
        let every = std::time::Duration::from_secs(86_400);
        let system = System::new(
            store_dir.path().to_path_buf(),
            backups.path().to_path_buf(),
            Some(every),
            store.time_budget(),
        );
        system.set_rehearsing(rehearse.is_some());
        system.listening("HTTP", addr.to_string());
        let hub = Arc::new(compose_with(
            store,
            None,
            Vec::new(),
            vec![Arc::new(system.space())],
            Some(Backups {
                settings: Arc::new(backup::Settings {
                    dir: backups.path().to_path_buf(),
                    keep: 5,
                    every: Some(every),
                    store_path: "/nonexistent/live/store".into(),
                    scripts: None,
                    rehearse,
                }),
                jobs: None,
                next: Default::default(),
                dataset,
            }),
            None,
            None,
        ));
        system.attach(&hub);
        let layout = quic::Layout::in_config_home(config.path());
        let passkeys = Arc::new(Passkeys::new(layout.clone(), addr.port()));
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
            passkeys: Some(Arc::clone(&passkeys)),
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
            layout,
            passkeys,
            _dirs: vec![config, store_dir, backups],
        }
    }

    fn operator() -> Server {
        Server::start(
            &["default", "alpha"],
            &["default", "alpha"],
            &[INSPECT, system::CAP_READ],
        )
    }

    fn get(&self, path: &str, site: &str) -> (u16, String) {
        self.get_with(path, site, "")
    }

    /// [`Server::get`] with `extra` header lines, each ending in `\r\n`.
    fn get_with(&self, path: &str, site: &str, extra: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(self.addr).expect("connect");
        let head = format!(
            "GET {path} HTTP/1.1\r\nHost: localhost:{}\r\nAccept: text/html\r\n\
             Sec-Fetch-Site: {site}\r\n{extra}Connection: close\r\n\r\n",
            self.addr.port()
        );
        stream.write_all(head.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
        (
            head.split_whitespace().nth(1).unwrap().parse().unwrap(),
            body.replace('\'', "\""),
        )
    }

    fn page(&self, path: &str) -> String {
        let (status, body) = self.get(path, "none");
        assert_eq!(status, 200, "{path}: {body}");
        body
    }

    fn fragment(&self, path: &str) -> String {
        let (status, body) = self.get(path, "same-origin");
        assert_eq!(status, 200, "{path}: {body}");
        body
    }

    /// A browser signed in on a passkey whose grant reads `default` and holds `extra`, binding
    /// [`common::ProofKey::new`] as the page does: the session's token.
    fn signed_in(&self, extra: &[&str]) -> String {
        let auth = common::Authenticator::new();
        let now = identity::now_seconds();
        let mut scopes = grants_for_all(&["default".to_string()], Authority::Read).unwrap();
        scopes.extend(extra.iter().map(|s| s.to_string()));
        let code = identity::invite(&self.layout, "operator", &scopes, false, 30, now).unwrap();
        let challenge = self.passkeys.challenge(Purpose::Register, now).unwrap();
        let origin = self.passkeys.origin().to_string();
        self.passkeys
            .register(
                auth.register_body(&challenge, &code, &origin).as_bytes(),
                now,
            )
            .expect("enrolls");
        let challenge = self.passkeys.challenge(Purpose::Login, now).unwrap();
        self.passkeys
            .login(auth.login_body(&challenge, &origin, 1).as_bytes(), now)
            .expect("signs in")
            .0
    }

    /// A GET of `path` from the browser signed in with `token`: with the proof of possession
    /// `web/gonk.js` signs when `signed`, the cookie alone otherwise.
    fn get_signed_in(&self, token: &str, path: &str, signed: bool) -> (u16, String) {
        let mut extra = format!("Cookie: {}={token}\r\n", identity::SESSION_COOKIE);
        if signed {
            let (name, value) = common::ProofKey::new().header(
                self.addr,
                token,
                "GET",
                path.split('?').next().unwrap(),
            );
            extra.push_str(&format!("{name}: {value}\r\n"));
        }
        self.get_with(path, "same-origin", &extra)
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

    fn hub_read(&self, iri: &str, args: &[(&str, &str)]) {
        futures::executor::block_on(Kernel::issue(
            &self.hub,
            request(Verb::Source, iri, args),
            &Capability::root(),
        ))
        .unwrap_or_else(|e| panic!("{iri}: {e}"));
    }
}

fn tab_link(name: &str) -> String {
    format!("id=\"dashboard-tab-{name}\"")
}

#[test]
fn system_shows_headroom_before_a_backup_outgrows_its_restore_frame() {
    let server = Server::operator();
    let dir = server._dirs[2].path();
    let name = "gonk-store-2026-11-01T000000Z.nq.gz";
    std::fs::File::create(dir.join(name))
        .unwrap()
        .set_len(60 * 1024 * 1024)
        .unwrap();
    std::fs::write(
        dir.join(format!("{name}.meta.json")),
        r#"{"taken_at_ms":1793491200000,"quads":42,"nquads_bytes":2600}"#,
    )
    .unwrap();
    let page = server.page("/dashboard/system");
    assert!(
        page.contains("Piped restore frame"),
        "no warning before the frame fills"
    );
    assert!(page.contains("act now (93.8%)"));
    let fragment = server.fragment(&Part::Headroom.path());
    for marker in [
        "data-live=\"readout\"",
        "hx-get=\"/dashboard/part/headroom\"",
        "role=\"region\" tabindex=\"0\" aria-label=\"Headroom against host limits\"",
        "<th scope=\"col\">State</th>",
        "<th scope=\"row\">Piped restore frame</th>",
        "act now (93.8%)",
        "Not enough history (1 backup with this measurement).",
    ] {
        assert!(fragment.contains(marker), "Missing {marker}: {fragment}");
    }
    assert_eq!(fragment.matches("<th scope=\"row\">").count(), 8);
    assert!(!fragment.contains(name));

    let path = "/k?c=source%20urn:iki:gonk:system:headroom";
    assert_eq!(server.get(path, "same-origin").0, 200);
    let no_token = Server::start(&["default"], &["default"], &[]);
    assert_eq!(no_token.get(path, "same-origin").0, 403);
    assert_eq!(server.get(path, "cross-site").0, 403);

    for (face, needle) in [
        (
            "text/plain",
            "Piped restore frame: 62914560 bytes [limit 67108864 bytes",
        ),
        ("application/json", r#""current":62914560"#),
    ] {
        let path = format!("{path}%20as={face}");
        let (status, body) = server.get(&path, "same-origin");
        assert_eq!(status, 200, "{body}");
        assert!(body.contains(needle), "{body}");
    }
}

#[test]
fn each_panel_renders_alone() {
    let server = Server::operator();
    let cache = server.fragment(&Tab::Cache.panel_path());
    for part in ["entries", "threads", "uncached"] {
        assert!(
            cache.contains(&format!("hx-get=\"/dashboard/part/{part}\"")),
            "{cache}"
        );
    }
    for part in ["headroom", "disk", "store", "gonk", "workers", "claimed"] {
        assert!(
            !cache.contains(&format!("/dashboard/part/{part}")),
            "{cache}"
        );
    }
    let system = server.fragment(&Tab::System.panel_path());
    for part in ["headroom", "disk", "store", "gonk", "workers", "claimed"] {
        assert!(
            system.contains(&format!("hx-get=\"/dashboard/part/{part}\"")),
            "{system}"
        );
    }
    assert!(!system.contains("/dashboard/part/entries"), "{system}");
    for (panel, heading) in [(&cache, "Cache</h2>"), (&system, "System</h2>")] {
        assert!(panel.contains(heading), "{panel}");
        assert!(!panel.contains("<html"), "{panel}");
        assert!(!panel.contains("aria-live"), "{panel}");
        assert!(!panel.contains("<figure"), "{panel}");
    }

    // With no script a URL is a tab, and the other three are empty and hidden.
    for (path, shown, title) in [
        ("/dashboard/cache", "cache", "Dashboard: Cache · gonk"),
        ("/dashboard/system", "system", "Dashboard: System · gonk"),
    ] {
        let page = server.page(path);
        assert!(page.contains(&format!("<title>{title}</title>")), "{page}");
        assert!(page.contains(&format!("aria-labelledby=\"dashboard-tab-{shown}\"")));
        for name in ["ledgers", "agents", "cache", "system"] {
            assert!(page.contains(&tab_link(name)), "{name}: {page}");
        }
        assert!(!page.contains("hx-get=\"/dashboard/chart"), "{page}");
        assert_eq!(page.matches("<h1").count(), 1, "{path}");
    }
}

#[test]
fn a_viewer_without_the_grant_never_sees_them_and_is_refused_them() {
    let server = Server::start(&["default"], &["default"], &[]);
    for path in ["/dashboard", "/dashboard/ledgers", "/dashboard/agents"] {
        let page = server.page(path);
        assert!(page.contains(&tab_link("ledgers")), "{page}");
        assert!(!page.contains(&tab_link("cache")), "{page}");
        assert!(!page.contains(&tab_link("system")), "{page}");
        assert!(!page.contains("/dashboard/cache"), "{page}");
        assert!(!page.contains("/dashboard/system"), "{page}");
    }
    let mut paths: Vec<String> = vec![
        Tab::Cache.path(),
        Tab::System.path(),
        Tab::Cache.panel_path(),
        Tab::System.panel_path(),
    ];
    paths.extend(Part::ALL.iter().map(|part| part.path()));
    for path in paths {
        assert_eq!(server.get(&path, "same-origin").0, 403, "{path}");
    }
}

/// One tab's grant is that tab's alone.
#[test]
fn each_grant_opens_its_own_tab() {
    let cache_only = Server::start(&["default"], &["default"], &[INSPECT]);
    let page = cache_only.page("/dashboard/ledgers");
    assert!(page.contains(&tab_link("cache")), "{page}");
    assert!(!page.contains(&tab_link("system")), "{page}");
    assert_eq!(cache_only.get("/dashboard/system", "none").0, 403);
    assert_eq!(cache_only.get(&Part::Disk.path(), "same-origin").0, 403);

    let system_only = Server::start(&["default"], &["default"], &[system::CAP_READ]);
    let page = system_only.page("/dashboard/ledgers");
    assert!(page.contains(&tab_link("system")), "{page}");
    assert!(!page.contains(&tab_link("cache")), "{page}");
    assert_eq!(system_only.get("/dashboard/cache", "none").0, 403);
    assert_eq!(system_only.get(&Part::Entries.path(), "same-origin").0, 403);

    // An operator with no ledger still has their tabs.
    let no_ledger = Server::start(&["default"], &[], &[INSPECT]);
    let page = no_ledger.page("/dashboard/cache");
    assert!(page.contains(&tab_link("cache")), "{page}");
}

/// ★ A page another site navigated to keeps a ledger's read and none of this.
#[test]
fn another_sites_navigation_loses_both() {
    let server = Server::operator();
    let (status, page) = server.get("/dashboard/ledgers", "cross-site");
    assert_eq!(status, 200, "{page}");
    assert!(!page.contains(&tab_link("cache")), "{page}");
    assert!(!page.contains(&tab_link("system")), "{page}");
    assert_eq!(server.get("/dashboard/cache", "cross-site").0, 403);
    assert_eq!(server.get("/dashboard/system", "cross-site").0, 403);
}

#[test]
fn each_new_resource_declares_and_enforces_its_capability() {
    let server = Server::start(&["default"], &["default"], &[]);
    let reader =
        Capability::scoped(grants_for_all(&["default".to_string()], Authority::Read).unwrap());
    let mut resources: Vec<(String, &str, &Arc<Kernel>)> = vec![
        (system::HEADROOM.to_string(), system::CAP_READ, &server.hub),
        (system::DISK.to_string(), system::CAP_READ, &server.hub),
        (system::STORE.to_string(), system::CAP_READ, &server.hub),
        (system::GONK.to_string(), system::CAP_READ, &server.hub),
        (
            operator::WORKERS.to_string(),
            system::CAP_READ,
            &server.http,
        ),
    ];
    // ★ The Cache tab's PAGE declares nothing (ledger #4731): `urn:cap:kernel:inspect` is
    // proof-bound, and a browser's navigation carries no proof, so the page answers it with a note
    // and no readout. It still refuses a caller who does not hold the scope, as checked below.
    let page = Iri::parse(ikigai_gonk::dashboard::CACHE_PAGE_IRI).unwrap();
    assert!(Tab::Cache.proof_bound() && !Tab::System.proof_bound());
    assert!(server.http.describe(&page).unwrap().requires.is_empty());
    let refused = futures::executor::block_on(Kernel::issue(
        &server.http,
        request(Verb::Source, ikigai_gonk::dashboard::CACHE_PAGE_IRI, &[]),
        &reader,
    ));
    assert!(matches!(refused, Err(Error::Denied(_))), "{refused:?}");
    for (iri, tab) in [
        (ikigai_gonk::dashboard::CACHE_PANEL_IRI, Tab::Cache),
        (ikigai_gonk::dashboard::SYSTEM_PAGE_IRI, Tab::System),
        (ikigai_gonk::dashboard::SYSTEM_PANEL_IRI, Tab::System),
    ] {
        resources.push((iri.to_string(), tab.capability().unwrap(), &server.http));
    }
    for part in Part::ALL {
        resources.push((part.iri(), part.tab().capability().unwrap(), &server.http));
    }
    for (iri, needed, kernel) in resources {
        let parsed = Iri::parse(&iri).unwrap();
        let described = kernel.describe(&parsed).unwrap_or_else(|| panic!("{iri}"));
        assert!(
            described.requires.iter().any(|c| c == needed),
            "{iri} declares {:?}",
            described.requires
        );
        let refused = futures::executor::block_on(Kernel::issue(
            kernel,
            request(Verb::Source, &iri, &[]),
            &reader,
        ));
        assert!(
            matches!(refused, Err(Error::Denied(_))),
            "{iri}: {refused:?}"
        );
    }
    // The hub's own answers to a holder, as JSON.
    let holder = Capability::scoped([system::CAP_READ]);
    for iri in [system::HEADROOM, system::DISK, system::STORE, system::GONK] {
        let answer = futures::executor::block_on(Kernel::issue(
            &server.hub,
            request(Verb::Source, iri, &[]),
            &holder,
        ))
        .unwrap_or_else(|e| panic!("{iri}: {e}"));
        let _: serde_json::Value = serde_json::from_slice(&answer.bytes).unwrap();
    }
    // ★ The two tokens the Store row reads under stay ones no grant may hold.
    let scopes: Vec<String> = system::store_scopes()
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert!(!ikigai_gonk::grants::gonk_admin_scopes(&scopes).is_empty());
}

/// ★ The HUB's cache: a door kernel's is empty. These readouts' grammar is read from a real kernel,
/// so a change of it goes red here rather than blanking the tab.
#[test]
fn the_cache_tab_reads_the_hubs_cache_and_names_entries() {
    let server = Server::operator();
    server.act("default", "append", &[("content", "sample item")]);
    // The Ledgers tab fills the hub's cache: the counts' name is what to find.
    server.page("/dashboard/ledgers");
    let part = server.fragment(&Part::Entries.path());
    assert!(part.contains("urn:iki:ledger:default:counts"), "{part}");
    assert!(part.contains(">live<"), "{part}");
    assert!(part.contains("Hits and misses"), "{part}");
    // Core's counts (ikigai-core 0.5.10 and later), read rather than shown as unknown.
    assert!(part.contains(" hits. Misses: never "), "{part}");
    assert!(!part.contains("could not be read"), "{part}");
    assert!(!part.contains("Entries</dt><dd>0 of"), "{part}");
    let (entries, table) = (
        part.find("<dt>Entries").unwrap(),
        part.find("<table").unwrap(),
    );
    assert!(entries < table, "totals first: {part}");

    // A write cuts threads, and a stale entry is marked.
    server.act("default", "append", &[("content", "another")]);
    let threads = server.fragment(&Part::Threads.path());
    assert!(threads.contains("urn:"), "{threads}");
    assert!(!threads.contains("could not be read"), "{threads}");
    let part = server.fragment(&Part::Entries.path());
    assert!(part.contains(">cut<"), "{part}");

    // Nothing above went uncached, so this asks for something that always does.
    let quiet = server.fragment(&Part::Uncached.path());
    assert!(
        quiet.contains("Every read computed lately was cached."),
        "{quiet}"
    );
    server.hub_read(system::GONK, &[]);
    let uncached = server.fragment(&Part::Uncached.path());
    assert!(
        uncached.contains(&format!(
            "<th scope=\"row\">{}</th><td>1</td>",
            system::GONK
        )),
        "{uncached}"
    );
    assert!(!uncached.contains("could not be read"), "{uncached}");
}

/// ★ A query's text is an argument. It must not reach a page, whoever asked it.
#[test]
fn the_cache_tab_shows_names_and_never_an_arguments_value() {
    let server = Server::operator();
    server.act("default", "append", &[("content", "sample item")]);
    let query = "SELECT ?s WHERE { ?s ?p \"NEVER-SHOW-THIS\" }";
    let graph = Ledger::parse("default").unwrap().graph();
    for _ in 0..2 {
        server.hub_read("urn:sparql:select", &[("query", query), ("graph", &graph)]);
    }
    for part in [Part::Entries, Part::Threads, Part::Uncached] {
        let body = server.fragment(&part.path());
        assert!(!body.contains("NEVER-SHOW-THIS"), "{part:?}: {body}");
    }
}

#[test]
fn the_system_tab_says_what_each_row_is_and_what_to_do() {
    let server = Server::operator();
    server.act("default", "append", &[("content", "sample item")]);

    let disk = server.fragment(&Part::Disk.path());
    for said in ["Store", "Backups", "Free", "Total", "GiB"] {
        assert!(disk.contains(said), "{said}: {disk}");
    }
    assert!(disk.contains("floor"), "{disk}");

    let gonk = server.fragment(&Part::Gonk.path());
    for said in [
        env!("CARGO_PKG_VERSION"),
        "Commit",
        "Built",
        "Up for",
        "HTTP at 127.0.0.1",
        "ikigai-ledger",
        "ikigai-browse",
    ] {
        assert!(gonk.contains(said), "{said}: {gonk}");
    }

    // No backup: the row says so in words, and what to do.
    let store = server.fragment(&Part::Store.path());
    assert!(store.contains("needs-attention"), "{store}");
    assert!(store.contains("Needs attention:"), "{store}");
    assert!(store.contains("Source urn:iki:gonk:backup"), "{store}");
    assert!(store.contains("2.0 KiB"), "the size on disk: {store}");
    assert!(store.contains("<dt>Quads</dt><dd>"), "{store}");
    for (label, value) in [
        ("Evaluation slot cap", 8),
        ("Host-only slots", 2),
        ("Slots per caller", 5),
        ("Agent lane slots", 0),
        ("Grants holding the agent lane", 0),
    ] {
        assert!(
            store.contains(&format!("<dt>{label}</dt><dd>{value}</dd>")),
            "{store}"
        );
    }
    assert!(!store.contains("<dd>could not be read"), "{store}");
    // Ledger #5079: the starvation sentence in gonk's keys, never the store's Rust setters.
    assert!(
        store.contains("There is no agent lane")
            && store.contains("set gonk.store.agent_lane, or raise gonk.store.max_overdue"),
        "{store}"
    );
    assert!(!store.contains("TimeBudget::"), "{store}");

    // One backup: fine, its time and age, and the quads per graph it recorded.
    futures::executor::block_on(Kernel::issue(
        &server.hub,
        request(Verb::Source, backup::BACKUP, &[]),
        &Capability::root(),
    ))
    .expect("a backup");
    let store = server.fragment(&Part::Store.path());
    assert!(!store.contains("needs-attention"), "{store}");
    assert!(store.contains("<strong>OK:</strong>"), "{store}");
    assert!(store.contains(" UTC, "), "{store}");
    assert!(store.contains("urn:iki:ledger:graph:default"), "{store}");
    assert!(store.contains("Quads per graph"), "{store}");
}

/// Ledger #3039: `urn:cap:gonk:system:read` says how the store is, not what its ledgers are called.
/// A graph's name names a project, so the name goes with the read of its ledger and the rest are
/// one count, in the page and in the JSON both.
#[test]
fn a_viewer_without_a_ledgers_read_token_never_sees_its_name() {
    let server = Server::start(&["default", "secret"], &["default"], &[system::CAP_READ]);
    server.act("default", "append", &[("content", "sample item")]);
    server.act("secret", "append", &[("content", "hidden title")]);
    futures::executor::block_on(Kernel::issue(
        &server.hub,
        request(Verb::Source, backup::BACKUP, &[]),
        &Capability::root(),
    ))
    .expect("a backup");

    let store_as = |capability: &Capability| -> serde_json::Value {
        let answer = futures::executor::block_on(Kernel::issue(
            &server.hub,
            request(Verb::Source, system::STORE, &[]),
            capability,
        ))
        .expect("the store's row");
        serde_json::from_slice(&answer.bytes).unwrap()
    };
    let everything = store_as(&Capability::root());
    let every_graph = everything["graphs"].as_object().unwrap();
    assert!(
        every_graph.contains_key("urn:iki:ledger:graph:secret"),
        "the backup recorded it: {everything}"
    );

    let mut scopes = grants_for_all(&["default".to_string()], Authority::Read).unwrap();
    scopes.push(system::CAP_READ.to_string());
    let viewer = store_as(&Capability::scoped(scopes));
    let shown = viewer["graphs"].as_object().unwrap();
    assert!(!viewer.to_string().contains("secret"), "{viewer}");
    assert_eq!(everything["graphs_hidden"], 0);
    assert!(
        shown.contains_key("urn:iki:ledger:graph:default"),
        "{viewer}"
    );
    let hidden = (every_graph.len() - shown.len()) as u64;
    assert!(hidden >= 1, "{viewer}");
    assert_eq!(viewer["graphs_hidden"], hidden, "{viewer}");

    let part = server.fragment(&Part::Store.path());
    assert!(part.contains("urn:iki:ledger:graph:default"), "{part}");
    let more = if hidden == 1 {
        "And 1 more graph this grant cannot read.".to_string()
    } else {
        format!("And {hidden} more graphs this grant cannot read.")
    };
    assert!(part.contains(&more), "{part}");
    for path in [
        Part::Store.path(),
        Tab::System.panel_path(),
        Tab::System.path(),
    ] {
        let (status, body) = server.get(&path, "same-origin");
        assert_eq!(status, 200, "{path}: {body}");
        assert!(!body.contains("secret"), "{path}: {body}");
    }

    // A holder of the token and of no ledger has a count, and no table of nothing.
    let no_ledger = store_as(&Capability::scoped([system::CAP_READ]));
    assert_eq!(no_ledger["graphs"], serde_json::json!({}), "{no_ledger}");
    assert_eq!(no_ledger["graphs_hidden"], every_graph.len() as u64);
}

/// Ledger #4837, first review: a rehearsal's failure sentence can name a graph and an absolute
/// path. `urn:iki:gonk:system:store` and the System tab carry only the result, the times and the
/// failure's class in words, so a holder of system read and of one ledger never reads another
/// ledger's graph name (or the backup host's paths) there, and is pointed at the backup status.
#[test]
fn a_failed_rehearsal_shows_its_class_and_never_a_graph_it_names() {
    let server = Server::start_rehearsing(
        &["default", "secret"],
        &["default"],
        &[system::CAP_READ],
        Some(backup::rehearse::Cadence::Every),
    );
    server.act("default", "append", &[("content", "sample item")]);
    futures::executor::block_on(Kernel::issue(
        &server.hub,
        request(Verb::Source, backup::BACKUP, &[]),
        &Capability::root(),
    ))
    .expect("a backup");
    // The newest sidecar gains a failed rehearsal whose sentence names the secret ledger's graph
    // and a path, as a restore's mismatch does.
    let dir = server._dirs[2].path();
    let sidecar = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.to_string_lossy().ends_with(backup::META_SUFFIX))
        .expect("a sidecar");
    let meta = std::fs::read_to_string(&sidecar).unwrap();
    let record = serde_json::json!({
        "result": "failed",
        "class": "restore",
        "at": "2026-12-16T13:00:00Z",
        "at_ms": 1_797_426_000_000_u64,
        "took_ms": 4_000,
        "sentence": "FAILED 2026-12-16T13:00:00Z: gonk-store-x.nq.gz did not restore: the \
                     restored dataset did not match the archive. The restored dataset does not \
                     match the archive: urn:iki:ledger:graph:secret archive 16, restored 12 \
                     (/home/operator/.ikigai/backups/.rehearsal/store)",
    });
    let open = meta.trim_end().strip_suffix('}').unwrap();
    std::fs::write(&sidecar, format!("{open},\"rehearsal\":{record}}}\n")).unwrap();

    let mut scopes = grants_for_all(&["default".to_string()], Authority::Read).unwrap();
    scopes.push(system::CAP_READ.to_string());
    let viewer = Capability::scoped(scopes);
    assert!(
        !system::may_see_graph(&viewer, "urn:iki:ledger:graph:secret"),
        "the caller cannot read the graph the failure names"
    );
    let answer = futures::executor::block_on(Kernel::issue(
        &server.hub,
        request(Verb::Source, system::STORE, &[]),
        &viewer,
    ))
    .expect("the store's row");
    let store: serde_json::Value = serde_json::from_slice(&answer.bytes).unwrap();
    let text = store.to_string();
    for never in [
        "secret",
        "/home/operator",
        ".rehearsal",
        "restored 12",
        "sentence",
    ] {
        assert!(!text.contains(never), "{never}: {text}");
    }
    assert_eq!(
        store["backup"]["rehearsal"],
        serde_json::json!({
            "result": "failed",
            "at": "2026-12-16T13:00:00Z",
            "at_ms": 1_797_426_000_000_u64,
            "took_ms": 4_000,
            "cause": "the restored dataset did not match the archive",
        }),
        "{text}"
    );
    assert_eq!(store["backup"]["attention"], true, "{text}");

    let part = server.fragment(&operator::Part::Store.path());
    for never in ["secret", "/home/operator", ".rehearsal", "restored 12"] {
        assert!(!part.contains(never), "{never}: {part}");
    }
    assert!(
        part.contains("<strong>Needs attention:</strong> the last rehearsal of a scheduled backup"),
        "{part}"
    );
    assert!(
        part.contains(
            " ago: the restored dataset did not match the archive. Read \
             urn:iki:gonk:backup:status over the owner&#39;s socket for the detail."
        ),
        "{part}"
    );

    // A newer backup taken by hand is never rehearsed: the failure the rehearsal's own file
    // keeps still needs attention, and the newest archive reads as never rehearsed.
    let state = serde_json::json!({
        "last": ["gonk-store-x.nq.gz", record],
        "since": 0,
        "failing": ["gonk-store-x.nq.gz", record],
    });
    std::fs::write(dir.join(backup::rehearse::STATE_FILE), format!("{state}\n")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    futures::executor::block_on(Kernel::issue(
        &server.hub,
        request(Verb::Source, backup::BACKUP, &[]),
        &Capability::root(),
    ))
    .expect("a backup by hand");
    let answer = futures::executor::block_on(Kernel::issue(
        &server.hub,
        request(Verb::Source, system::STORE, &[]),
        &viewer,
    ))
    .expect("the store's row");
    let store: serde_json::Value = serde_json::from_slice(&answer.bytes).unwrap();
    let text = store.to_string();
    assert_eq!(
        store["backup"]["rehearsal"],
        serde_json::Value::Null,
        "{text}"
    );
    assert_eq!(
        store["backup"]["rehearsal_failing"]["cause"],
        "the restored dataset did not match the archive",
        "{text}"
    );
    assert_eq!(store["backup"]["attention"], true, "{text}");
    for never in [
        "secret",
        "/home/operator",
        ".rehearsal",
        "restored 12",
        "sentence",
    ] {
        assert!(!text.contains(never), "{never}: {text}");
    }
}

/// A server at `rehearse` with one backup taken, whose newest sidecar carries a failed rehearsal
/// record (`sidecar_failed`) and whose state file holds the same failure (`state_failed`); the
/// store's row as root reads it, and the System tab's store panel.
fn failed_rehearsal_fixture(
    rehearse: Option<backup::rehearse::Cadence>,
    sidecar_failed: bool,
    state_failed: bool,
) -> (serde_json::Value, String) {
    let server =
        Server::start_rehearsing(&["default"], &["default"], &[system::CAP_READ], rehearse);
    server.act("default", "append", &[("content", "sample item")]);
    futures::executor::block_on(Kernel::issue(
        &server.hub,
        request(Verb::Source, backup::BACKUP, &[]),
        &Capability::root(),
    ))
    .expect("a backup");
    let dir = server._dirs[2].path();
    let sidecar = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.to_string_lossy().ends_with(backup::META_SUFFIX))
        .expect("a sidecar");
    let archive = sidecar
        .file_name()
        .unwrap()
        .to_string_lossy()
        .strip_suffix(backup::META_SUFFIX)
        .unwrap()
        .to_string();
    // Two days ago, so the panel's "ago" reads "2d0h" however long the test takes.
    let at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
        - 2 * 86_400_000;
    let record = serde_json::json!({
        "result": "failed",
        "class": "restore",
        "at": "2026-12-16T13:00:00Z",
        "at_ms": at_ms,
        "took_ms": 4_000,
        "sentence": format!("FAILED 2026-12-16T13:00:00Z: {archive} did not restore"),
    });
    if sidecar_failed {
        let meta = std::fs::read_to_string(&sidecar).unwrap();
        let open = meta.trim_end().strip_suffix('}').unwrap();
        std::fs::write(&sidecar, format!("{open},\"rehearsal\":{record}}}\n")).unwrap();
    }
    if state_failed {
        let state = serde_json::json!({
            "last": [archive, record],
            "since": 0,
            "failing": [archive, record],
        });
        std::fs::write(dir.join(backup::rehearse::STATE_FILE), format!("{state}\n")).unwrap();
    }
    let answer = futures::executor::block_on(Kernel::issue(
        &server.hub,
        request(Verb::Source, system::STORE, &[]),
        &Capability::root(),
    ))
    .expect("the store's row");
    let store: serde_json::Value = serde_json::from_slice(&answer.bytes).unwrap();
    let part = server.fragment(&operator::Part::Store.path());
    (store, part)
}

/// Ledger #4837, third review: with `gonk.backup.rehearse` off, the newest archive's own failed
/// record still needs attention (it is the backup an operator would restore from), and the
/// panel says what is true: rehearsal is off, no later backup will be checked, and what to do.
/// It never promises a rehearsal. With the key on, the same fixture reads as before; and with
/// the key on and no state file, the newest sidecar's failure alone needs attention.
#[test]
fn a_failed_newest_rehearsal_says_what_is_true_with_the_key_off_or_on() {
    // (a) Key off; the newest sidecar and the state file hold the same failure.
    let (store, part) = failed_rehearsal_fixture(None, true, true);
    assert_eq!(store["backup"]["attention"], true, "{store}");
    assert_eq!(store["backup"]["rehearsing"], false, "{store}");
    assert!(
        part.contains(
            "<strong>Needs attention:</strong> the newest backup failed its restore rehearsal \
             2d0h ago: the restored dataset did not match the archive. Read \
             urn:iki:gonk:backup:status over the owner&#39;s socket for the detail. Rehearsal is \
             now off (gonk.backup.rehearse), so no later backup will be checked. Take a new \
             backup with Source urn:iki:gonk:backup, or set gonk.backup.rehearse again to \
             rehearse the next scheduled one.</p>"
        ),
        "{part}"
    );
    assert!(
        !part.contains("is rehearsed whatever the cadence says"),
        "{part}"
    );
    // (b) The same fixture with the key on: today's sentence.
    let (store, part) =
        failed_rehearsal_fixture(Some(backup::rehearse::Cadence::Every), true, true);
    assert_eq!(store["backup"]["attention"], true, "{store}");
    assert!(
        part.contains(
            "<strong>Needs attention:</strong> the last rehearsal of a scheduled backup failed \
             2d0h ago: the restored dataset did not match the archive. Read \
             urn:iki:gonk:backup:status over the owner&#39;s socket for the detail. The next \
             scheduled backup is rehearsed whatever the cadence says, and this stays until a \
             rehearsal passes.</p>"
        ),
        "{part}"
    );
    // (c) Key off, a clean newest sidecar and a failing state file: no attention (also
    // `a_failure_in_the_state_file_needs_attention_only_with_the_key_on`).
    let (store, part) = failed_rehearsal_fixture(None, false, true);
    assert_eq!(store["backup"]["attention"], false, "{store}");
    assert!(
        !part.contains("<strong>Needs attention:</strong>"),
        "{part}"
    );
    // (d) Key on, a failed newest sidecar and no state file: attention.
    let (store, part) =
        failed_rehearsal_fixture(Some(backup::rehearse::Cadence::Every), true, false);
    assert_eq!(store["backup"]["attention"], true, "{store}");
    assert_eq!(
        store["backup"]["rehearsal_failing"]["cause"],
        "the restored dataset did not match the archive",
        "{store}"
    );
    assert!(
        part.contains("<strong>Needs attention:</strong> the last rehearsal of a scheduled backup"),
        "{part}"
    );
}

/// Ledger #4837, second review: with `gonk.backup.rehearse` off, a failure the rehearsal's state
/// file still holds asks for no attention (no rehearsal will run to clear it) and is no
/// `rehearsal_failing`; with the key on, the same file does both.
#[test]
fn a_failure_in_the_state_file_needs_attention_only_with_the_key_on() {
    let record = serde_json::json!({
        "result": "failed",
        "class": "restore",
        "at": "2026-12-16T13:00:00Z",
        "at_ms": 1_797_426_000_000_u64,
        "took_ms": 4_000,
        "sentence": "FAILED 2026-12-16T13:00:00Z: gonk-store-x.nq.gz did not restore",
    });
    let state = serde_json::json!({
        "last": ["gonk-store-x.nq.gz", record],
        "since": 0,
        "failing": ["gonk-store-x.nq.gz", record],
    });
    for (rehearse, attention) in [
        (None, false),
        (Some(backup::rehearse::Cadence::EveryNth(7)), true),
    ] {
        let server =
            Server::start_rehearsing(&["default"], &["default"], &[system::CAP_READ], rehearse);
        server.act("default", "append", &[("content", "sample item")]);
        futures::executor::block_on(Kernel::issue(
            &server.hub,
            request(Verb::Source, backup::BACKUP, &[]),
            &Capability::root(),
        ))
        .expect("a backup");
        let dir = server._dirs[2].path();
        std::fs::write(dir.join(backup::rehearse::STATE_FILE), format!("{state}\n")).unwrap();
        let answer = futures::executor::block_on(Kernel::issue(
            &server.hub,
            request(Verb::Source, system::STORE, &[]),
            &Capability::root(),
        ))
        .expect("the store's row");
        let store: serde_json::Value = serde_json::from_slice(&answer.bytes).unwrap();
        let text = store.to_string();
        assert_eq!(
            store["backup"]["attention"], attention,
            "{rehearse:?}: {text}"
        );
        assert_eq!(store["backup"]["failures_in_a_row"], 0, "{text}");
        if attention {
            assert_eq!(
                store["backup"]["rehearsal_failing"]["cause"],
                "the restored dataset did not match the archive",
                "{text}"
            );
        } else {
            assert_eq!(
                store["backup"]["rehearsal_failing"],
                serde_json::Value::Null,
                "{text}"
            );
        }
        let part = server.fragment(&operator::Part::Store.path());
        assert_eq!(
            part.contains("<strong>Needs attention:</strong>"),
            attention,
            "{rehearse:?}: {part}"
        );
        // The file is kept either way: turning the key back on rehearses the next backup.
        assert!(dir.join(backup::rehearse::STATE_FILE).exists());
    }
}

#[test]
fn the_workers_rows_are_each_status_items_latest_lines_as_data() {
    let server = Server::start(&["default", "secret"], &["default"], &[system::CAP_READ]);
    // A row with no line yet says what to do.
    server.act("default", "append", &[("content", "status of sample-a")]);
    server.act(
        "default",
        "label",
        &[("item", "1"), ("content", "worker-status:sample-a")],
    );
    let workers = server.fragment(&Part::Workers.path());
    assert!(workers.contains("sample-a"), "{workers}");
    assert!(workers.contains("needs-attention"), "{workers}");

    for line in [
        "Worker: holder=old",
        "Worker: holder=sample-a labels=worker:pool <script>x</script>",
        "Disk: 2 GB free, under the 30 GB floor",
        "Usage: agent=sample",
    ] {
        server.act("default", "comment", &[("item", "1"), ("content", line)]);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let workers = server.fragment(&Part::Workers.path());
    assert!(
        workers.contains("labels=worker:pool"),
        "the latest: {workers}"
    );
    assert!(!workers.contains("holder=old"), "{workers}");
    assert!(!workers.contains("<script>"), "as text: {workers}");
    assert!(workers.contains("&lt;script&gt;"), "{workers}");
    assert!(workers.contains("Disk: 2 GB free"), "{workers}");
    assert!(!workers.contains("Usage:"), "{workers}");
    assert!(!workers.contains("needs-attention"), "{workers}");
    assert!(workers.contains("href=\"/l/default/item/1\""), "{workers}");
    let disk = server.fragment(&Part::Disk.path());
    assert!(
        disk.contains("<strong>sample-a</strong>: Disk: 2 GB free"),
        "{disk}"
    );

    // What is claimed now, and nothing from a ledger this viewer may not read.
    server.act(
        "default",
        "claim",
        &[("item", "1"), ("content", "sample-holder")],
    );
    server.act("secret", "append", &[("content", "hidden title")]);
    server.act(
        "secret",
        "label",
        &[("item", "1"), ("content", "worker-status:hidden")],
    );
    server.act(
        "secret",
        "claim",
        &[("item", "1"), ("content", "hidden-holder")],
    );
    let claimed = server.fragment(&Part::Claimed.path());
    assert!(claimed.contains("sample-holder"), "{claimed}");
    assert!(!claimed.contains("hidden"), "{claimed}");
    let workers = server.fragment(&Part::Workers.path());
    assert!(!workers.contains("hidden"), "{workers}");
}

/// The script's half is run by `tests/browser/dashboard_operator_2972.mjs`; this pins it as wiring.
#[test]
fn a_readout_says_only_a_change_in_what_needs_attention() {
    assert!(JS.contains("if (kind === \"readout\") liveSayAttention(elt, next);"));
    assert!(JS.contains("\" needs attention.\""));
    assert!(JS.contains("\" no longer needs attention.\""));
}

/// ★ Ledger #4731: `urn:cap:kernel:inspect` is proof-bound. A browser that signed in opens the
/// Cache tab through a navigation, whose page holds no cache name and loads its panel with the
/// proof of possession `web/gonk.js` signs; the panel and each part asked with the cookie alone
/// (a copied session cookie) are refused, and the same asks signed are answered.
#[test]
fn the_cache_tab_opens_for_a_signed_in_browser_and_never_for_its_cookie_alone() {
    let server = Server::start(&["default"], &[], &[]);
    let token = server.signed_in(&[INSPECT]);

    // The navigation: the tab is there, and says it needs this browser's sign-in.
    let (status, page) = server.get_signed_in(&token, "/dashboard/cache", false);
    assert_eq!(status, 200, "{page}");
    assert!(page.contains(&tab_link("cache")), "{page}");
    assert!(page.contains("data-proof-pending"), "{page}");
    assert!(page.contains("needs this browser"), "{page}");
    assert!(
        !page.contains("Cache entries"),
        "no readout without the proof: {page}"
    );
    assert!(!page.contains("/dashboard/part/"), "{page}");
    let (status, ledgers) = server.get_signed_in(&token, "/dashboard/ledgers", false);
    assert_eq!(status, 200, "{ledgers}");
    assert!(ledgers.contains(&tab_link("cache")), "{ledgers}");

    // The readouts: refused to the cookie alone, answered to the signed ask.
    let mut paths = vec![Tab::Cache.panel_path()];
    paths.extend(
        Part::ALL
            .iter()
            .filter(|part| part.tab() == Tab::Cache)
            .map(|part| part.path()),
    );
    for path in &paths {
        let (status, body) = server.get_signed_in(&token, path, false);
        assert_eq!(status, 403, "{path} without the proof: {body}");
        let (status, body) = server.get_signed_in(&token, path, true);
        assert_eq!(status, 200, "{path} signed: {body}");
    }
    let (_, panel) = server.get_signed_in(&token, &Tab::Cache.panel_path(), true);
    assert!(panel.contains("Cache entries"), "{panel}");

    // Another site's navigation with the same cookie gets nothing of it.
    let cookie = format!("Cookie: {}={token}\r\n", identity::SESSION_COOKIE);
    assert_eq!(
        server.get_with("/dashboard/cache", "cross-site", &cookie).0,
        403
    );

    // A sign-in whose grant does not hold it is refused the page, and is not offered the tab.
    let viewer = Server::start(&["default"], &[], &[]);
    let token = viewer.signed_in(&[]);
    let (status, _) = viewer.get_signed_in(&token, "/dashboard/cache", false);
    assert_eq!(status, 403);
    let (_, ledgers) = viewer.get_signed_in(&token, "/dashboard/ledgers", false);
    assert!(!ledgers.contains(&tab_link("cache")), "{ledgers}");
}
