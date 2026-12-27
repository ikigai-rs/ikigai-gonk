//! Ledger [#5269](http://localhost:1062/l/default/item/5269), the rework of the decision page's
//! second step: the review Queue's part drives the real `queue::decision_input`, over findings
//! resources whose time and outcome each test sets.
//!
//! - [`a_slow_root_beside_a_good_one_draws_the_row_and_names_the_gap`]: past the wait, the row
//!   is drawn from the ready root's counts, the part says how many are still counted, and the
//!   slow root's read goes on and lands for the next load.
//! - [`a_slow_failing_root_reaches_could_not_be_read_and_is_not_read_again_at_once`].
//! - [`an_unwatched_root_reaches_an_answer`]: a root with no epoch is remembered too.
//! - [`every_cold_root_is_read_eight_at_a_time_past_the_wait`]: 20 cold roots, all read, never
//!   more than 8 at once.
//! - [`two_loads_at_once_read_a_root_once`].
//! - [`a_write_that_changes_nothing_listed_keeps_the_digest`]: the token moves, the digest
//!   does not; a new hand-back moves both.
//! - [`a_cross_site_navigation_gives_no_all_clear`]: a real passkey session over HTTP, typed
//!   and from another site.

mod common;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use ikigai_core::{
    ArgRef, ArgSpec, Capability, Description, Endpoint, EndpointSpace, Exact, Invocation, Iri,
    Kernel, Representation, Request, Space, Verb,
};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::{self, Passkeys};
use ikigai_gonk::{compose, compose_with, decision, doors, quic, web};
use ikigai_ledger::Ledger;
use ikigai_store::DurableStore;
use serde_json::Value;

/// How one root's findings answer.
#[derive(Clone, Copy)]
struct Plan {
    delay: Duration,
    fails: bool,
    /// Held until the test opens [`Server::gate`]: slower than any wait, for as long as the
    /// test needs, however loaded the machine is.
    gated: bool,
    /// Answers no finding at all.
    empty: bool,
    /// The read panics.
    panics: bool,
}

/// Every root's findings, as one endpoint, counting its reads.
#[derive(Default)]
struct Log {
    plans: HashMap<String, Plan>,
    /// Reads started, per root.
    calls: HashMap<String, usize>,
    active: usize,
    most_at_once: usize,
}

struct Findings(Arc<Mutex<Log>>, Arc<tokio::sync::Semaphore>);

#[async_trait]
impl Endpoint for Findings {
    async fn invoke(&self, inv: &Invocation<'_>) -> ikigai_core::Result<Representation> {
        let target = inv.request.target.to_string();
        let root = target
            .strip_prefix("urn:repo:")
            .and_then(|r| r.strip_suffix(":findings"))
            .unwrap()
            .to_string();
        let plan = {
            let mut log = self.0.lock().unwrap();
            *log.calls.entry(root.clone()).or_default() += 1;
            log.active += 1;
            log.most_at_once = log.most_at_once.max(log.active);
            log.plans[&root]
        };
        if plan.gated {
            let _open = self.1.acquire().await;
        }
        tokio::time::sleep(plan.delay).await;
        self.0.lock().unwrap().active -= 1;
        if plan.panics {
            panic!("{root} panics while it is read");
        }
        if plan.fails {
            return Err(ikigai_core::Error::Unavailable(format!("{root} is down")));
        }
        let id = format!("{:0>24}", root.len());
        let found = if plan.empty {
            serde_json::json!([])
        } else {
            serde_json::json!([{"id": id, "severity": "critical", "created": "2026-12-20T00:00:00Z"}])
        };
        let rows = serde_json::json!({
            "rows": found,
            "next": null,
        });
        Ok(Representation::new(
            ikigai_core::ReprType::new("application/json"),
            rows.to_string().into_bytes(),
        ))
    }

    fn name(&self) -> &str {
        "findings-5269"
    }

    fn describe(&self) -> Description {
        Description::new("findings-5269").verb(Verb::Source)
    }
}

/// The finding contract's severity words, as the Queue asks them.
struct Contract;

#[async_trait]
impl Endpoint for Contract {
    async fn invoke(&self, _inv: &Invocation<'_>) -> ikigai_core::Result<Representation> {
        Err(ikigai_core::Error::Endpoint("a contract only".to_string()))
    }

    fn name(&self) -> &str {
        "contract-5269"
    }

    fn describe(&self) -> Description {
        Description::new("contract-5269")
            .verb(Verb::Sink)
            .input(ArgSpec::new("severity").one_of(["critical", "major", "minor", "info"]))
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
    log: Arc<Mutex<Log>>,
    gate: Arc<tokio::sync::Semaphore>,
    epochs: Arc<ikigai_gonk::watch::Epochs>,
    _config: tempfile::TempDir,
}

impl Server {
    /// Ledgers `a` (one hand-back) and `bee`, and `roots`, each with its plan; the roots in
    /// `watched` have epochs.
    fn start(roots: &[(&str, Plan)], watched: &[&str]) -> Server {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let config = tempfile::tempdir().unwrap();
        let log = Arc::new(Mutex::new(Log {
            plans: roots.iter().map(|(r, p)| (r.to_string(), *p)).collect(),
            ..Default::default()
        }));
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        let epochs = Arc::new(ikigai_gonk::watch::Epochs::new(
            watched.iter().map(|r| r.to_string()),
        ));
        let mut space = EndpointSpace::new().bind(
            Exact::new("urn:iki:finding:000000000000000000000000"),
            Contract,
        );
        for (root, _) in roots {
            space = space.bind(
                Exact::new(format!("urn:repo:{root}:findings")),
                Findings(Arc::clone(&log), Arc::clone(&gate)),
            );
        }
        let space: Arc<dyn Space> = Arc::new(space);
        let hub = Arc::new(compose_with(
            DurableStore::in_memory().unwrap(),
            None,
            vec![space],
            Vec::new(),
            None,
            None,
            None,
        ));
        let face = Arc::new(web::Web {
            hub: Arc::clone(&hub),
            ledgers: vec!["a".to_string(), "bee".to_string()],
            browse_roots: roots
                .iter()
                .map(|(r, _)| r.to_string())
                .collect::<Vec<_>>()
                .into(),
            passkeys: Arc::new(Passkeys::new(
                quic::Layout::in_config_home(config.path()),
                1,
            )),
            rules: ikigai_gonk::rules::DEFAULT_RULES.into(),
            queue: ikigai_gonk::config::QueuePolicy::default(),
            epochs: Some(Arc::clone(&epochs)),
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
            log,
            gate,
            epochs,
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

    fn get(&self, iri: &str) -> String {
        let answer = self
            .runtime
            .block_on(self.http.issue(request(Verb::Source, iri, &[]), &reader()))
            .unwrap_or_else(|e| panic!("{iri}: {e}"));
        String::from_utf8(answer.bytes).unwrap()
    }

    /// The page's JSON face: the real `decision_input` behind it.
    fn load(&self) -> Value {
        serde_json::from_str(&self.get(decision::DATA_IRI)).unwrap()
    }

    fn calls(&self, root: &str) -> usize {
        self.log
            .lock()
            .unwrap()
            .calls
            .get(root)
            .copied()
            .unwrap_or(0)
    }

    /// Change how `root` answers from now on.
    fn plan(&self, root: &str, plan: Plan) {
        self.log
            .lock()
            .unwrap()
            .plans
            .insert(root.to_string(), plan);
    }

    /// The change token `/rev/decision` answers now.
    fn token(&self) -> String {
        attribute(&self.get(decision::REV_IRI), "data-rev")
    }

    /// Let the gated roots answer.
    fn open(&self) {
        self.gate.add_permits(1_000);
    }

    /// Load until `test` holds of the page (at most 30 s): what a reader who checks again sees.
    fn load_until(&self, test: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            let data = self.load();
            if test(&data) || Instant::now() > until {
                return data;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Read and close on `a`, read on `bee`, every repository and the grant to decide findings.
fn reader() -> Capability {
    let mut scopes = grants_for("a", Authority::Read).unwrap();
    scopes.push(Ledger::parse("a").unwrap().cap_close());
    scopes.extend(grants_for("bee", Authority::Read).unwrap());
    scopes.push(ikigai_browse::CAP_WILDCARD.to_string());
    scopes.push(ikigai_browse::CAP_ANNOTATE.to_string());
    Capability::scoped(scopes)
        .with_principal("urn:test:reader")
        .unwrap()
}

const QUICK: Plan = Plan {
    delay: Duration::from_millis(0),
    fails: false,
    gated: false,
    empty: false,
    panics: false,
};
const SLOW: Plan = Plan {
    delay: Duration::from_millis(800),
    fails: false,
    gated: true,
    empty: false,
    panics: false,
};
const SLOW_FAILING: Plan = Plan {
    delay: Duration::from_millis(800),
    fails: true,
    gated: true,
    empty: false,
    panics: false,
};

fn queue_part(data: &Value) -> &Value {
    data["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["part"] == decision::QUEUE_PART)
        .unwrap_or_else(|| panic!("no Queue part: {data}"))
}

fn queue_row(data: &Value) -> Option<&Value> {
    data["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "queue")
}

/// ★ Point 1: a good root holding a critical finding beside a root slower than any wait. A load
/// answers with the good root's row, priority 0, and says one repository is still being
/// counted, never "still counting" alone; the slow read is not started again by later loads,
/// and once it lands the next load has both.
#[test]
fn a_slow_root_beside_a_good_one_draws_the_row_and_names_the_gap() {
    let server = Server::start(&[("good", QUICK), ("slow", SLOW)], &["good", "slow"]);
    let first = server.load_until(|data| queue_row(data).is_some());
    let row = queue_row(&first).unwrap_or_else(|| panic!("no Queue row: {first}"));
    assert_eq!(row["priority"], 0, "{first}");
    assert_eq!(row["findings"], 1, "{first}");
    assert_eq!(row["since_is"], "oldest-finding");
    assert_eq!(row["since"], "2026-12-20T00:00:00.000Z");
    let part = queue_part(&first);
    assert_eq!(part["outcome"], "partly read", "{first}");
    assert_eq!(
        part["gaps"],
        serde_json::json!(["still counting the findings of 1 of its 2 repositories"])
    );
    assert!(
        !first.to_string().contains("slow"),
        "a root is never named: {first}"
    );
    // A load past the wait answers without the held root.
    let started = Instant::now();
    let again = server.load();
    assert_eq!(queue_part(&again)["outcome"], "partly read", "{again}");
    assert!(started.elapsed() < Duration::from_secs(10));
    server.open();
    let second = server.load_until(|data| queue_part(data)["outcome"] == "read");
    assert_eq!(queue_part(&second)["outcome"], "read", "{second}");
    assert_eq!(queue_row(&second).unwrap()["findings"], 2);
    assert_eq!(
        server.calls("slow"),
        1,
        "one read, however many loads asked"
    );
}

/// ★ Point 1: a root whose read fails slowly ends as "could not be read", is remembered, and is
/// not read again by the next loads.
#[test]
fn a_slow_failing_root_reaches_could_not_be_read_and_is_not_read_again_at_once() {
    let server = Server::start(
        &[("good", QUICK), ("down", SLOW_FAILING)],
        &["good", "down"],
    );
    let first = server.load_until(|data| queue_row(data).is_some());
    assert!(queue_row(&first).is_some(), "{first}");
    assert_eq!(queue_part(&first)["outcome"], "partly read");
    server.open();
    let unread = serde_json::json!(["the findings of 1 of its 2 repositories could not be read"]);
    let ended = server.load_until(|data| queue_part(data)["gaps"] == unread);
    assert_eq!(queue_part(&ended)["gaps"], unread, "{ended}");
    for _ in 0..3 {
        let next = server.load();
        assert!(queue_row(&next).is_some(), "{next}");
        assert_eq!(queue_part(&next)["gaps"], unread, "{next}");
        assert!(!next.to_string().contains("still counting"), "{next}");
    }
    assert_eq!(
        server.calls("down"),
        1,
        "a remembered failure is not read again at once"
    );
}

/// ★ Point 1: a root the platform watch refused has no epoch, so the memo keeps nothing for it;
/// its read still lands, and is answered from for a bounded time.
#[test]
fn an_unwatched_root_reaches_an_answer() {
    let server = Server::start(&[("good", QUICK), ("loose", SLOW)], &["good"]);
    let first = server.load();
    assert_ne!(queue_part(&first)["outcome"], "read", "{first}");
    server.open();
    let read = server.load_until(|data| queue_part(data)["outcome"] == "read");
    assert_eq!(queue_part(&read)["outcome"], "read", "{read}");
    for _ in 0..3 {
        let next = server.load();
        assert_eq!(queue_part(&next)["outcome"], "read", "{next}");
        assert_eq!(queue_row(&next).unwrap()["findings"], 2, "{next}");
    }
    assert_eq!(server.calls("loose"), 1);
}

/// ★ Point 7: past the wait every cold root is still read, once, never more than 8 at once.
#[test]
fn every_cold_root_is_read_eight_at_a_time_past_the_wait() {
    let names: Vec<String> = (0..20).map(|n| format!("cold{n:02}")).collect();
    let plan = Plan {
        delay: Duration::from_millis(300),
        ..QUICK
    };
    let roots: Vec<(&str, Plan)> = names.iter().map(|n| (n.as_str(), plan)).collect();
    let watched: Vec<&str> = names.iter().map(String::as_str).collect();
    let server = Server::start(&roots, &watched);
    // 20 reads of 300 ms, 8 at once, take 900 ms at least: more than the wait.
    let first = server.load();
    assert_ne!(queue_part(&first)["outcome"], "read", "{first}");
    // No other load: the reads the first one started go on by themselves.
    let until = Instant::now() + Duration::from_secs(30);
    while names.iter().any(|n| server.calls(n) == 0) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
    for name in &names {
        assert_eq!(server.calls(name), 1, "{name}");
    }
    assert!(server.log.lock().unwrap().most_at_once <= 8);
    let next = server.load_until(|data| queue_part(data)["outcome"] == "read");
    assert_eq!(queue_part(&next)["outcome"], "read", "{next}");
    assert_eq!(queue_row(&next).unwrap()["findings"], 20);
    for name in &names {
        assert_eq!(server.calls(name), 1, "{name}: read once");
    }
}

/// ★ Point 1: two loads at once start one read of a root, and with nothing ready the part says
/// "still counting".
#[test]
fn two_loads_at_once_read_a_root_once() {
    let server = Arc::new(Server::start(&[("slow", SLOW)], &["slow"]));
    let loads: Vec<_> = (0..2)
        .map(|_| {
            let server = Arc::clone(&server);
            std::thread::spawn(move || server.load())
        })
        .collect();
    for load in loads {
        let data = load.join().unwrap();
        assert_eq!(queue_part(&data)["outcome"], "counting", "{data}");
        assert_eq!(
            queue_part(&data)["gaps"],
            serde_json::json!(["still counting"])
        );
        assert!(!data.to_string().contains("Nothing waits"), "{data}");
    }
    server.open();
    let read = server.load_until(|data| queue_part(data)["outcome"] == "read");
    assert_eq!(queue_part(&read)["outcome"], "read", "{read}");
    assert_eq!(server.calls("slow"), 1);
}

fn attribute(html: &str, name: &str) -> String {
    let start = html
        .find(&format!("{name}=\""))
        .unwrap_or_else(|| panic!("no {name}: {html}"))
        + name.len()
        + 2;
    html[start..start + html[start..].find('"').unwrap()].to_string()
}

/// ★ Point 2: a comment on an item the page does not list moves the token (it is a write to a
/// readable ledger) but not the digest; a new hand-back moves both. And point 4: the section
/// carries the token taken before its reads.
#[test]
fn a_write_that_changes_nothing_listed_keeps_the_digest() {
    let server = Server::start(&[("good", QUICK)], &["good"]);
    server.load_until(|data| queue_part(data)["outcome"] == "read");
    let before = server.get(decision::ROWS_IRI);
    let token = |s: &Server| {
        let answer = s.get(decision::REV_IRI);
        attribute(&answer, "data-rev")
    };
    assert_eq!(
        attribute(&before, "data-rev-at").replace("&amp;", "&"),
        token(&server)
    );
    server.act("bee", "comment", &[("item", "1"), ("content", "A remark.")]);
    let after = server.get(decision::ROWS_IRI);
    assert_ne!(
        attribute(&before, "data-rev-at"),
        attribute(&after, "data-rev-at")
    );
    assert_eq!(
        attribute(&before, "data-digest"),
        attribute(&after, "data-digest")
    );

    server.act(
        "bee",
        "claim",
        &[("item", "1"), ("content", "w"), ("lease", "PT30M")],
    );
    server.act(
        "bee",
        "comment",
        &[("item", "1"), ("content", "Done."), ("handback", "true")],
    );
    // `bee` is read-only for this reader: still nothing it may decide, so still the same list.
    let unlisted = server.get(decision::ROWS_IRI);
    assert_eq!(
        attribute(&before, "data-digest"),
        attribute(&unlisted, "data-digest")
    );

    server.act("a", "append", &[("content", "A second in alpha")]);
    server.act(
        "a",
        "claim",
        &[("item", "2"), ("content", "w"), ("lease", "PT30M")],
    );
    server.act(
        "a",
        "comment",
        &[("item", "2"), ("content", "Done."), ("handback", "true")],
    );
    let listed = server.get(decision::ROWS_IRI);
    assert_ne!(
        attribute(&before, "data-digest"),
        attribute(&listed, "data-digest")
    );
}

// ------------------------------------------------------------ point 3, over real HTTP

struct Gonk {
    addr: SocketAddr,
    layout: quic::Layout,
    hub: Arc<Kernel>,
    _config: tempfile::TempDir,
}

fn gonk() -> Gonk {
    let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let config = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(config.path());
    let passkeys = Arc::new(Passkeys::new(layout.clone(), addr.port()));
    let face = Arc::new(web::Web {
        hub: Arc::clone(&hub),
        ledgers: vec!["default".to_string()],
        browse_roots: Vec::<String>::new().into(),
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
        anonymous: Vec::new(),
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
    Gonk {
        addr,
        layout,
        hub,
        _config: config,
    }
}

impl Gonk {
    fn origin(&self) -> String {
        format!("http://localhost:{}", self.addr.port())
    }

    fn raw(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, String)],
        body: &str,
    ) -> (u16, String) {
        let mut stream = TcpStream::connect(self.addr).unwrap();
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost:{}\r\n",
            self.addr.port()
        );
        for (k, v) in headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str(&format!(
            "Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        ));
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(body.as_bytes()).unwrap();
        let mut raw = Vec::new();
        let _ = stream.read_to_end(&mut raw);
        let response = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse().ok())
            .unwrap();
        (status, body.to_string())
    }

    fn post_json(&self, path: &str, body: &str) -> (u16, String) {
        self.raw(
            "POST",
            path,
            &[
                ("Accept", "application/json".to_string()),
                ("Content-Type", "application/json".to_string()),
                ("Origin", self.origin()),
                ("Sec-Fetch-Site", "same-origin".to_string()),
            ],
            body,
        )
    }

    fn challenge(&self, op: &str) -> String {
        let (status, body) = self.post_json(&format!("/auth/{op}"), "{}");
        assert_eq!(status, 200, "{body}");
        let v: Value = serde_json::from_str(&body).unwrap();
        v["challenge"].as_str().unwrap().to_string()
    }

    /// Enroll a passkey with write on `default` and sign in: the session's token.
    fn sign_in(&self) -> String {
        let scopes = grants_for("default", Authority::Write).unwrap();
        let authenticator = common::Authenticator::named("decider");
        let invite = identity::invite(
            &self.layout,
            "decider",
            &scopes,
            false,
            30,
            identity::now_seconds(),
        )
        .unwrap();
        let c = self.challenge("register-options");
        let (status, body) = self.post_json(
            "/auth/register",
            &authenticator.register_body(&c, &invite, &self.origin()),
        );
        assert_eq!(status, 200, "{body}");
        let c = self.challenge("login-options");
        common::post_page(
            self.addr,
            "/auth/login",
            &authenticator.login_body(&c, &self.origin(), 1),
        )
        .session()
    }

    /// A navigation to the page with `session`, typed or from another site.
    fn page(&self, session: &str, site: &str) -> (u16, String) {
        let mut headers = vec![
            ("Accept", "text/html".to_string()),
            ("Sec-Fetch-Site", site.to_string()),
            ("Sec-Fetch-Mode", "navigate".to_string()),
            ("Sec-Fetch-Dest", "document".to_string()),
            ("Cookie", format!("{}={session}", identity::SESSION_COOKIE)),
        ];
        if site == "cross-site" {
            headers.push(("Referer", "https://elsewhere.example/".to_string()));
        }
        self.raw("GET", decision::PAGE_PATH, &headers, "")
    }
}

/// ★ Point 3: the same session, typed and from another site's link. Typed, the waiting item is
/// listed; from another site the page says it cannot tell, offers "Check again", and never says
/// "Nothing waits".
#[test]
fn a_cross_site_navigation_gives_no_all_clear() {
    let gonk = gonk();
    gonk.runtime_act();
    let session = gonk.sign_in();
    let (status, typed) = gonk.page(&session, "none");
    assert_eq!(status, 200, "{typed}");
    assert!(typed.contains("Decide #1: Needs a word"), "{typed}");
    let (status, foreign) = gonk.page(&session, "cross-site");
    assert_eq!(status, 200, "{foreign}");
    assert!(!foreign.contains("Nothing waits"), "{foreign}");
    assert!(
        foreign.contains(
            "This page was opened from another site, so it cannot tell what waits for you. \
             <a href=\"/decision\">Check again</a> to see it."
        ),
        "{foreign}"
    );
}

/// Ledger #5283: the plural a person types answers `308` to the page, keeping the query, and is
/// no route of its own: a write to it is not redirected.
#[test]
fn the_plural_redirects_to_the_page() {
    let gonk = gonk();
    let head = |method: &str, path: &str| {
        let mut stream = TcpStream::connect(gonk.addr).unwrap();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: localhost:{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            gonk.addr.port()
        )
        .unwrap();
        let mut raw = Vec::new();
        let _ = stream.read_to_end(&mut raw);
        String::from_utf8_lossy(&raw).to_ascii_lowercase()
    };
    let plain = head("GET", "/decisions");
    assert!(plain.starts_with("http/1.1 308 "), "{plain}");
    assert!(plain.contains("\r\nlocation: /decision\r\n"), "{plain}");
    let query = head("GET", "/decisions?as=application/json");
    assert!(
        query.contains("\r\nlocation: /decision?as=application/json\r\n"),
        "{query}"
    );
    let write = head("POST", "/decisions");
    assert!(!write.contains("\r\nlocation:"), "{write}");
}

impl Gonk {
    /// One open item labeled `needs-person` on `default`.
    fn runtime_act(&self) {
        let prefix = Ledger::parse("default").unwrap().prefix();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime
            .block_on(self.hub.issue(
                request(
                    Verb::Sink,
                    &format!("{prefix}append"),
                    &[("content", "Needs a word"), ("labels", "needs-person")],
                ),
                &Capability::root(),
            ))
            .unwrap();
    }
}

const FAILING: Plan = Plan {
    fails: true,
    ..QUICK
};
const EMPTY: Plan = Plan {
    empty: true,
    ..QUICK
};

/// What the Queue's part says while one of its two repositories shows a count that is old.
fn stale_gap() -> Value {
    serde_json::json!([
        "the findings of 1 of its 2 repositories could not be read again, so their last count is \
         shown"
    ])
}

/// ★ Rework 2, point 2: a root counted once (one finding), then its read fails after its epoch
/// moves. Its last count still draws the row, the part says it is old, the root is read once
/// however many loads come, the token stands still, and a good read after the next epoch move
/// clears the gap.
#[test]
fn a_root_counted_once_whose_read_then_fails_keeps_its_count_and_names_the_gap() {
    let server = Server::start(&[("good", QUICK), ("flaky", QUICK)], &["good", "flaky"]);
    let first = server.load_until(|data| queue_part(data)["outcome"] == "read");
    assert_eq!(queue_row(&first).unwrap()["findings"], 2, "{first}");
    assert_eq!(server.calls("flaky"), 1);
    server.plan("flaky", FAILING);
    server.epochs.touch("flaky");
    let stale = server.load_until(|data| queue_part(data)["gaps"] == stale_gap());
    assert_eq!(queue_part(&stale)["outcome"], "partly read", "{stale}");
    assert_eq!(queue_part(&stale)["gaps"], stale_gap(), "{stale}");
    assert_eq!(queue_row(&stale).unwrap()["findings"], 2, "{stale}");
    assert!(
        !stale.to_string().contains("flaky"),
        "never by name: {stale}"
    );
    assert_eq!(server.calls("flaky"), 2);
    let token = server.token();
    for _ in 0..5 {
        let next = server.load();
        assert_eq!(queue_part(&next)["gaps"], stale_gap(), "{next}");
        assert_eq!(queue_row(&next).unwrap()["findings"], 2, "{next}");
        assert_eq!(server.token(), token, "the token stands still");
    }
    assert_eq!(server.calls("flaky"), 2, "one read, however many loads");
    // Recovery: the epoch moves past the failed read, and the next read is good.
    server.plan("flaky", QUICK);
    server.epochs.touch("flaky");
    let read = server.load_until(|data| queue_part(data)["outcome"] == "read");
    assert_eq!(queue_part(&read)["outcome"], "read", "{read}");
    assert!(queue_part(&read).get("gaps").is_none(), "{read}");
    assert_eq!(queue_row(&read).unwrap()["findings"], 2, "{read}");
    assert_eq!(server.calls("flaky"), 3);
}

/// ★ Rework 2, point 2: the same with an old count of zero. With nothing else waiting the page
/// gave the all-clear while every count was fresh; once a count is old it never does.
#[test]
fn an_old_count_of_zero_gives_no_all_clear() {
    let server = Server::start(&[("quiet", EMPTY), ("flaky", EMPTY)], &["quiet", "flaky"]);
    server.act("a", "close", &[("item", "1"), ("reason", "done")]);
    let first = server.load_until(|data| queue_part(data)["outcome"] == "read");
    assert!(
        first.to_string().contains(decision::NOTHING_WAITS),
        "the all-clear, while every count is fresh: {first}"
    );
    server.plan(
        "flaky",
        Plan {
            fails: true,
            ..EMPTY
        },
    );
    server.epochs.touch("flaky");
    let stale = server.load_until(|data| queue_part(data)["gaps"] == stale_gap());
    let token = server.token();
    for data in [stale, server.load(), server.load()] {
        assert_eq!(queue_part(&data)["gaps"], stale_gap(), "{data}");
        assert!(queue_row(&data).is_none(), "{data}");
        assert!(!data.to_string().contains("Nothing waits"), "{data}");
        let html = server.get(decision::PAGE_IRI);
        assert!(!html.contains("Nothing waits"), "{html}");
        assert_eq!(server.token(), token);
    }
    assert_eq!(server.calls("flaky"), 2);
}

/// ★ Rework 2, point 3: a read that panics is a failed read, remembered like one: the root
/// reaches "could not be read", is read once, and the token stands still.
#[test]
fn a_read_that_panics_is_remembered_as_a_failed_read() {
    let server = Server::start(
        &[
            ("good", QUICK),
            (
                "boom",
                Plan {
                    panics: true,
                    ..QUICK
                },
            ),
        ],
        &["good", "boom"],
    );
    let unread = serde_json::json!(["the findings of 1 of its 2 repositories could not be read"]);
    let ended = server.load_until(|data| queue_part(data)["gaps"] == unread);
    assert_eq!(queue_part(&ended)["gaps"], unread, "{ended}");
    let token = server.token();
    for _ in 0..3 {
        let next = server.load();
        assert_eq!(queue_part(&next)["gaps"], unread, "{next}");
        assert!(!next.to_string().contains("still counting"), "{next}");
        assert_eq!(server.token(), token);
    }
    assert_eq!(
        server.calls("boom"),
        1,
        "a panicked read is not started again"
    );
}
