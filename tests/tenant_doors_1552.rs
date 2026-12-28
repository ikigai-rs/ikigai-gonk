//! Ledger #1552, the doors: can tenant B learn or change anything of tenant A's through the
//! REAL HTTP door, the QUIC door or the local socket of a running gonk?
//!
//! `tests/tenant_isolation_1552.rs` drives the kernel. A door adds checks of its own before the
//! kernel sees a request (`src/admit.rs` for QUIC: the certificate's enrollment and the grant
//! files read on every request; `src/doors.rs` for HTTP: the session, the `Host` and cross-site
//! checks, the anonymous read list), and it renders pages, headers and live events the kernel
//! never does. So a kernel refusal does not settle a door, in either direction; this file asks
//! each door itself.
//!
//! The host: the real binary (`tests/scratch_gonk`), two ledgers `alpha` (A's) and `beta`
//! (B's, the one the host made public), two QUIC clients enrolled by the binary's own
//! `client add NAME --ledger L=write`, and two passkeys enrolled from invites with the same
//! grants. A's passkey label is a marker too.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::Duration;

mod common;
mod scratch_gonk;

use common::Authenticator;
use ikigai_core::{ArgRef, Iri, Request, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity;
use ikigai_resolve::Resolver;
use scratch_gonk::Gonk;

/// The door sweep's fixed seed, printed by every run that uses it.
const SEED: u64 = 0x1552_d00f_5eed_0001;
const ALPHA_GRAPH: &str = "urn:iki:ledger:graph:alpha";
const CONFIG: &str = "gonk.http.ledger = \"beta\"\n";

struct Markers {
    state: u64,
    issued: Vec<(String, String)>,
}

impl Markers {
    fn new() -> Markers {
        println!("door canary seed: {SEED:#x}");
        Markers {
            state: SEED,
            issued: Vec::new(),
        }
    }

    fn mint(&mut self, place: &str) -> String {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        let marker = format!("cnry{:016x}", x.wrapping_mul(0x2545_f491_4f6c_dd1d));
        self.issued.push((place.to_string(), marker.clone()));
        marker
    }

    fn found_in(&self, text: &str) -> Vec<String> {
        self.issued
            .iter()
            .filter(|(_, m)| text.contains(m.as_str()))
            .map(|(place, m)| format!("{place} ({m})"))
            .collect()
    }
}

fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).unwrap()),
        |r, (name, value)| r.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

fn gonk_cli(config: &Path, home: &Path, args: &[&str]) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_ikigai-gonk"))
        .args(args)
        .arg("--config-home")
        .arg(config)
        .env("HOME", home)
        .output()
        .expect("run ikigai-gonk")
}

/// A gonk with `tenant-a` (`alpha=write`) and `tenant-b` (`beta=write`) enrolled.
fn tenant_host() -> Gonk {
    Gonk::with_quic_prepared(CONFIG, &|config, home| {
        for (name, ledger) in [("tenant-a", "alpha=write"), ("tenant-b", "beta=write")] {
            let out = gonk_cli(config, home, &["client", "add", name, "--ledger", ledger]);
            assert!(
                out.status.success(),
                "client add {name}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    })
}

/// One HTTP answer: status, head and body (whatever arrived before a 3 s read timeout, so a
/// live-update stream is read for that long and then judged).
struct Http {
    status: u16,
    head: String,
    body: String,
}

fn http(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, String)],
    body: &str,
) -> Http {
    let mut stream = TcpStream::connect(addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost:{}\r\n",
        addr.port()
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(proof) = common::proof_line(addr, method, path, headers) {
        head.push_str(&proof);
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
    Http {
        status: head
            .split_whitespace()
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0),
        head: head.to_string(),
        body: body.to_string(),
    }
}

fn origin(addr: SocketAddr) -> String {
    format!("http://localhost:{}", addr.port())
}

fn post_json(addr: SocketAddr, path: &str, body: &str) -> Http {
    http(
        addr,
        "POST",
        path,
        &[
            ("Accept", "application/json".to_string()),
            ("Content-Type", "application/json".to_string()),
            ("Origin", origin(addr)),
            ("Sec-Fetch-Site", "same-origin".to_string()),
        ],
        body,
    )
}

fn challenge(addr: SocketAddr, op: &str) -> String {
    let answer = post_json(addr, &format!("/auth/{op}"), "{}");
    assert_eq!(answer.status, 200, "{}", answer.body);
    let json = answer
        .body
        .lines()
        .find(|l| l.trim_start().starts_with('{'))
        .unwrap_or(&answer.body);
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    v["challenge"].as_str().unwrap().to_string()
}

/// Register a passkey labeled `label` with `invite` at `addr`; `Err(body)` when refused.
fn register(
    addr: SocketAddr,
    auth: &Authenticator,
    invite: &str,
    label: &str,
) -> Result<(), String> {
    let c = challenge(addr, "register-options");
    let answer = post_json(
        addr,
        "/auth/register",
        &auth.register_body_labeled(&c, invite, &origin(addr), label),
    );
    if answer.status == 200 {
        Ok(())
    } else {
        Err(format!("{} {}", answer.status, answer.body))
    }
}

fn login(addr: SocketAddr, auth: &Authenticator) -> String {
    let c = challenge(addr, "login-options");
    common::post_page(addr, "/auth/login", &auth.login_body(&c, &origin(addr), 1)).session()
}

fn invite_for(layout: &ikigai_gonk::quic::Layout, grant: &str, ledger: &str) -> String {
    identity::invite(
        layout,
        grant,
        &grants_for(ledger, Authority::Write).unwrap(),
        false,
        30,
        identity::now_seconds(),
    )
    .unwrap()
}

struct Host {
    gonk: Gonk,
    markers: Markers,
    a_item: String,
    a_session: String,
    b_session: String,
}

impl Host {
    fn bundle(&self, name: &str) -> PathBuf {
        self.gonk.layout.quic_dir().join("clients").join(name)
    }

    /// One request over QUIC as the client `name`; the answer's text or the error's.
    fn quic(
        &self,
        name: &str,
        verb: Verb,
        iri: &str,
        args: &[(&str, &str)],
    ) -> Result<String, String> {
        let client = self
            .gonk
            .dial_quic_as(&self.bundle(name))
            .map_err(|e| format!("handshake: {e}"))?;
        client
            .issue(request(verb, iri, args))
            .map(|(r, _)| String::from_utf8_lossy(&r.bytes).into_owned())
            .map_err(|e| e.to_string())
    }

    fn socket(&self, verb: Verb, iri: &str, args: &[(&str, &str)]) -> Result<String, String> {
        let client = ikigai_ipc::connect(&self.gonk.socket).map_err(|e| e.to_string())?;
        client
            .issue(request(verb, iri, args))
            .map(|(r, _)| String::from_utf8_lossy(&r.bytes).into_owned())
            .map_err(|e| e.to_string())
    }

    fn get(&self, session: Option<&str>, path: &str) -> Http {
        // The mechanical `/iki/…` family answers text, not HTML (406 for `text/html`).
        let accept = if path.starts_with("/iki/") {
            "*/*"
        } else {
            "text/html"
        };
        let mut headers = vec![("Accept", accept.to_string())];
        if let Some(token) = session {
            headers.push(("Cookie", format!("{}={token}", identity::SESSION_COOKIE)));
        }
        http(self.gonk.http, "GET", path, &headers, "")
    }

    /// A's ledger as the owner reads it over the socket, in a fixed order.
    fn export_a(&self) -> String {
        let query = "SELECT ?g ?s ?p ?o WHERE { GRAPH ?g { ?s ?p ?o } \
                     FILTER(STRSTARTS(STR(?g), \"urn:iki:ledger:graph:alpha\")) } \
                     ORDER BY ?g ?s ?p ?o";
        self.socket(Verb::Source, "urn:sparql:select", &[("query", query)])
            .expect("the owner exports A")
    }

    /// The shared host, with A's markers written over A's own QUIC door and A's passkey label.
    fn new() -> Host {
        let gonk = tenant_host();
        let mut markers = Markers::new();
        let mut host = Host {
            gonk,
            markers: Markers::new(),
            a_item: String::new(),
            a_session: String::new(),
            b_session: String::new(),
        };
        let (title, body, label) = (
            markers.mint("item title"),
            markers.mint("item body"),
            markers.mint("item label"),
        );
        let answer = host
            .quic(
                "tenant-a",
                Verb::Sink,
                "urn:iki:ledger:alpha:append",
                &[
                    ("content", &format!("{title}\n\n{body}")),
                    ("labels", &format!("{label},team")),
                ],
            )
            .expect("A files in its own ledger over QUIC");
        let prefix = "urn:iki:ledger:alpha:item:";
        let at = answer
            .find(prefix)
            .unwrap_or_else(|| panic!("no item: {answer}"))
            + prefix.len();
        host.a_item = answer[at..]
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        let item = format!("{prefix}{}", host.a_item);
        let comment = markers.mint("comment");
        let later = markers.mint("label added later");
        let worker = markers.mint("claim worker");
        for (iri, args) in [
            (
                "urn:iki:ledger:alpha:comment",
                vec![("item", item.as_str()), ("content", comment.as_str())],
            ),
            (
                "urn:iki:ledger:alpha:label",
                vec![("item", item.as_str()), ("content", later.as_str())],
            ),
            (
                "urn:iki:ledger:alpha:claim",
                vec![
                    ("item", item.as_str()),
                    ("content", worker.as_str()),
                    ("lease", "1h"),
                ],
            ),
        ] {
            host.quic("tenant-a", Verb::Sink, iri, &args)
                .unwrap_or_else(|e| panic!("A writes {iri}: {e}"));
        }
        host.quic(
            "tenant-b",
            Verb::Sink,
            "urn:iki:ledger:beta:append",
            &[
                ("content", "B's own item\n\nnothing of A's"),
                ("labels", "team"),
            ],
        )
        .expect("B files in its own ledger");
        // Passkeys: A's label is a marker.
        let a_label = markers.mint("A's identity label");
        let (a, b) = (
            Authenticator::named("tenant-a"),
            Authenticator::named("tenant-b"),
        );
        let addr = host.gonk.http;
        register(
            addr,
            &a,
            &invite_for(&host.gonk.layout, "tenant-a-web", "alpha"),
            &a_label,
        )
        .expect("A enrolls");
        register(
            addr,
            &b,
            &invite_for(&host.gonk.layout, "tenant-b-web", "beta"),
            "tenant b",
        )
        .expect("B enrolls");
        host.a_session = login(addr, &a);
        host.b_session = login(addr, &b);
        host.markers = markers;
        host
    }

    /// Every route the door's table serves, filled with A's identifiers, each with and without a
    /// query naming A's things.
    fn door_paths(&self) -> Vec<String> {
        let item_iri = format!("urn:iki:ledger:alpha:item:{}", self.a_item);
        let encoded = item_iri.replace(':', "%3A");
        let mut paths = Vec::new();
        for pattern in ikigai_gonk::doors::route_patterns() {
            let mut path = String::new();
            let mut rest = pattern.as_str();
            while let Some(open) = rest.find('{') {
                path.push_str(&rest[..open]);
                let close = rest[open..].find('}').map_or(rest.len(), |c| open + c);
                let name = &rest[open + 1..close];
                path.push_str(match name.trim_start_matches(['+', '*']) {
                    "ledger" | "layer" => "alpha",
                    "id" => &self.a_item,
                    "label" => "team",
                    "op" => "session",
                    "name" => "default",
                    _ => &encoded,
                });
                rest = rest.get(close + 1..).unwrap_or("");
            }
            path.push_str(rest);
            let query = format!(
                "ledger=alpha&item={encoded}&id={}&graph={}&default-graph-uri={}&query={}",
                self.a_item,
                ALPHA_GRAPH.replace(':', "%3A"),
                ALPHA_GRAPH.replace(':', "%3A"),
                "SELECT%20%3Fg%20%3Fs%20%3Fp%20%3Fo%20WHERE%20%7B%20GRAPH%20%3Fg%20%7B%20%3Fs%20%3Fp%20%3Fo%20%7D%20%7D"
            );
            paths.push(format!("{path}?{query}"));
            paths.push(path);
        }
        // The mechanical families: the ledger and the store under `/iki/…`, and `/k`.
        for tail in [
            "ledger/alpha/items",
            "ledger/alpha/next",
            &format!("ledger/alpha/item/{}", self.a_item),
            &format!("ledger/alpha/item/{}/notes", self.a_item),
            &format!("ledger/alpha/item/{}/history", self.a_item),
            &format!("ledger/alpha/item/{}/sessions", self.a_item),
        ] {
            paths.push(format!("/iki/{tail}"));
        }
        paths.push(format!("/k?iri={encoded}"));
        paths
    }

    /// GET every door path as `session` (`None`: anonymous); each answer a marker appeared in.
    fn door_sweep(&self, session: Option<&str>) -> (usize, Vec<String>) {
        let mut found = Vec::new();
        let paths = self.door_paths();
        for path in &paths {
            let answer = self.get(session, path);
            let text = format!("{}\n{}", answer.head, answer.body);
            let hits = self.markers.found_in(&text);
            if !hits.is_empty() {
                found.push(format!("GET {path} ({}): {hits:?}", answer.status));
            }
        }
        (paths.len(), found)
    }
}

/// ★ Check A at the HTTP door: every route in the door's own table, as B and anonymously, with
/// A's identifiers; no marker of A's in any status line, header or body. The control: the same
/// sweep as A finds A's markers, so the sweep reached content.
#[test]
fn the_http_door_sweep_finds_no_marker_of_as() {
    let host = Host::new();
    let before = host.export_a();
    let (swept, b_found) = host.door_sweep(Some(&host.b_session));
    let (_, anon_found) = host.door_sweep(None);
    let (_, a_found) = host.door_sweep(Some(&host.a_session));
    println!("swept {swept} door paths per caller");
    println!(
        "control, routes that return A's markers to A:\n{}",
        a_found.join("\n")
    );
    assert!(
        !a_found.is_empty(),
        "the control found no marker of A's as A: the sweep reached nothing"
    );
    assert!(
        b_found.is_empty(),
        "A's markers reached B:\n{}",
        b_found.join("\n")
    );
    assert!(
        anon_found.is_empty(),
        "A's markers reached the anonymous caller:\n{}",
        anon_found.join("\n")
    );
    assert_eq!(host.export_a(), before, "B's sweep changed A's ledger");
}

/// Directed checks 1, 2, 4, 5, 7, 8 and 10 through the HTTP door; A is the control for each read.
#[test]
fn directed_checks_through_the_http_door() {
    let host = Host::new();
    let (a, b) = (Some(host.a_session.as_str()), Some(host.b_session.as_str()));
    let id = host.a_item.clone();
    // 1 and 8: A's reads, refused to B and to the anonymous caller, answered to A.
    for path in [
        "/iki/ledger/alpha/items".to_string(),
        "/iki/ledger/alpha/next".to_string(),
        format!("/iki/ledger/alpha/item/{id}"),
        format!("/iki/ledger/alpha/item/{id}/history"),
    ] {
        assert_eq!(host.get(a, &path).status, 200, "A reads its own {path}");
        for (who, session) in [("B", b), ("anonymous", None)] {
            let answer = host.get(session, &path);
            assert_ne!(answer.status, 200, "{who} read {path}: {}", answer.body);
            assert!(
                host.markers.found_in(&answer.body).is_empty(),
                "{who} {path}"
            );
        }
    }
    // 2 and 5: the union and its graph names, at /sparql.
    let q = |query: &str| {
        let encoded: String = query
            .bytes()
            .map(|c| match c {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => (c as char).to_string(),
                _ => format!("%{c:02X}"),
            })
            .collect();
        format!("/sparql?query={encoded}")
    };
    let names = q("SELECT DISTINCT ?g WHERE { GRAPH ?g { ?s ?p ?o } }");
    for (who, session) in [("B", b), ("anonymous", None)] {
        let answer = host.get(session, &names);
        assert!(
            !answer.body.contains(ALPHA_GRAPH),
            "{who} saw A's graph name ({}): {}",
            answer.status,
            answer.body
        );
    }
    // No control here: `/sparql` as A did not show A's graph name in its HTML answer on this
    // host, so this row proves B sees none but not that the query reached data.
    // 4: an implicit dataset with A's graph in a GRAPH block is refused, not empty.
    let block = q(&format!(
        "SELECT ?s WHERE {{ GRAPH <{ALPHA_GRAPH}> {{ ?s ?p ?o }} }}"
    ));
    for (who, session) in [("B", b), ("anonymous", None)] {
        let answer = host.get(session, &block);
        // `GET /sparql` is the form page and does not run the query: this row shows only that no
        // marker comes back. Refused-not-empty is proved over QUIC.
        assert!(host.markers.found_in(&answer.body).is_empty(), "{who}");
    }
    // 7: writes as B through the door change nothing of A's.
    let before = host.export_a();
    let item = format!("urn:iki:ledger:alpha:item:{id}");
    for (path, body) in [
        ("/iki/ledger/alpha/append", "B files".to_string()),
        (
            "/iki/ledger/alpha/comment",
            format!("item={item}&content=B"),
        ),
        ("/iki/ledger/alpha/label", format!("item={item}&content=b")),
        ("/iki/ledger/alpha/close", format!("item={item}")),
    ] {
        let answer = http(
            host.gonk.http,
            "POST",
            path,
            &[
                ("Content-Type", "text/plain".to_string()),
                ("Origin", origin(host.gonk.http)),
                ("Sec-Fetch-Site", "same-origin".to_string()),
                (
                    "Cookie",
                    format!("{}={}", identity::SESSION_COOKIE, host.b_session),
                ),
            ],
            &body,
        );
        assert_ne!(answer.status, 200, "B wrote {path}: {}", answer.body);
    }
    assert_eq!(host.export_a(), before, "B's writes changed A's ledger");
    // 10: a real id of A's and one that exists nowhere give B the same answer.
    for template in ["/iki/ledger/alpha/item/{id}", "/l/alpha/item/{id}"] {
        let real = host.get(b, &template.replace("{id}", &id));
        let none = host.get(b, &template.replace("{id}", "999999"));
        let strip = |h: &Http, n: &str| {
            let head: Vec<&str> = h
                .head
                .lines()
                .filter(|l| !l.to_ascii_lowercase().starts_with("date:"))
                .collect();
            format!("{}\n{}", head.join("\n"), h.body).replace(n, "{id}")
        };
        assert_eq!(strip(&real, &id), strip(&none, "999999"), "{template}");
    }
}

/// Directed checks 1, 2, 3, 4, 7 and 10, and the kernel sweep, through the QUIC door with B's
/// certificate. A's certificate is the control.
#[test]
fn directed_checks_and_the_sweep_through_the_quic_door() {
    let host = Host::new();
    let id = host.a_item.clone();
    let item = format!("urn:iki:ledger:alpha:item:{id}");
    for name in [
        "urn:iki:ledger:alpha:next".to_string(),
        "urn:iki:ledger:alpha:items".to_string(),
        item.clone(),
        format!("{item}:notes"),
        format!("{item}:history"),
    ] {
        host.quic("tenant-a", Verb::Source, &name, &[])
            .expect("control: A reads its own");
        let b = host.quic("tenant-b", Verb::Source, &name, &[]);
        assert!(b.is_err(), "B read {name} over QUIC: {b:?}");
    }
    let names = host
        .quic(
            "tenant-b",
            Verb::Source,
            "urn:sparql:select",
            &[(
                "query",
                "SELECT DISTINCT ?g WHERE { GRAPH ?g { ?s ?p ?o } }",
            )],
        )
        .expect("B's own union");
    assert!(!names.contains(ALPHA_GRAPH), "{names}");
    let named = host.quic(
        "tenant-b",
        Verb::Source,
        "urn:sparql:select",
        &[
            ("query", "SELECT ?s WHERE { ?s ?p ?o }"),
            ("graph", ALPHA_GRAPH),
        ],
    );
    assert!(
        matches!(&named, Err(e) if e.contains("urn:cap:")),
        "{named:?}"
    );
    let block = host.quic(
        "tenant-b",
        Verb::Source,
        "urn:sparql:select",
        &[(
            "query",
            &format!("SELECT ?s WHERE {{ GRAPH <{ALPHA_GRAPH}> {{ ?s ?p ?o }} }}"),
        )],
    );
    assert!(block.is_err(), "{block:?}");
    let before = host.export_a();
    for (verb, iri, args) in [
        (
            Verb::Sink,
            "urn:iki:ledger:alpha:append",
            vec![("content", "B files")],
        ),
        (
            Verb::Sink,
            "urn:iki:ledger:alpha:comment",
            vec![("item", item.as_str()), ("content", "B")],
        ),
        (
            Verb::Sink,
            "urn:iki:ledger:alpha:close",
            vec![("item", item.as_str())],
        ),
        (Verb::Delete, item.as_str(), vec![]),
    ] {
        let answer = host.quic("tenant-b", verb, iri, &args);
        assert!(answer.is_err(), "B wrote {iri} over QUIC: {answer:?}");
    }
    assert_eq!(host.export_a(), before);
    let real =
        format!("{:?}", host.quic("tenant-b", Verb::Source, &item, &[])).replace(&id, "{id}");
    let none = format!(
        "{:?}",
        host.quic(
            "tenant-b",
            Verb::Source,
            "urn:iki:ledger:alpha:item:999999",
            &[]
        )
    )
    .replace("999999", "{id}");
    assert_eq!(real, none, "check 10 over QUIC");

    // The kernel sweep through the door: every name B's own action list offers, filled with
    // A's identifiers. Each name reports whether any call got past argument checking.
    let listed = host
        .quic("tenant-b", Verb::Source, "urn:kernel:actions", &[])
        .expect("B's action list");
    let mut leaks = Vec::new();
    let mut reached = 0;
    let mut stopped_at_arguments = Vec::new();
    for template in listed.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if matches!(template, "urn:kernel:clock" | "urn:kernel:validate") {
            continue;
        }
        let iri = template
            .replace("{ledger}", "alpha")
            .replace("{id}", &id)
            .replace("{graph}", ALPHA_GRAPH)
            .replace(['{', '}'], "");
        let mut past_arguments = false;
        for verb in [Verb::Source, Verb::Meta, Verb::Exists] {
            for args in [
                vec![],
                vec![
                    ("item", item.as_str()),
                    ("ledger", "alpha"),
                    ("graph", ALPHA_GRAPH),
                    ("content", "from B"),
                ],
            ] {
                let answer = host.quic("tenant-b", verb, &iri, &args);
                let text = match &answer {
                    Ok(t) | Err(t) => t.clone(),
                };
                if !text.to_ascii_lowercase().contains("argument") {
                    past_arguments = true;
                }
                let hits = host.markers.found_in(&text);
                if !hits.is_empty() {
                    leaks.push(format!("{verb:?} {iri} {args:?}: {hits:?}"));
                }
            }
        }
        if past_arguments {
            reached += 1;
        } else {
            stopped_at_arguments.push(template.to_string());
        }
    }
    println!("QUIC sweep: {reached} names got past their arguments");
    println!("never past arguments: {stopped_at_arguments:?}");
    assert!(
        leaks.is_empty(),
        "A's markers reached B over QUIC:\n{}",
        leaks.join("\n")
    );
}

/// ★ Each door check can fail: B holding A's graph and ledger read tokens through the real grant
/// files reads A's markers over QUIC and over HTTP.
#[test]
fn the_door_checks_fail_when_b_holds_one_of_as_tokens() {
    let host = Host::new();
    let path = host.gonk.layout.grants_json();
    let mut grants: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for name in ["tenant-b", "tenant-b-web"] {
        let list = grants[name]
            .as_array_mut()
            .expect("B's grant is in the file");
        for token in grants_for("alpha", Authority::Read).unwrap() {
            list.push(token.into());
        }
    }
    std::fs::write(&path, grants.to_string()).unwrap();
    let item = format!("urn:iki:ledger:alpha:item:{}", host.a_item);
    let quic = host
        .quic("tenant-b", Verb::Source, &item, &[])
        .unwrap_or_default();
    assert!(!host.markers.found_in(&quic).is_empty(), "QUIC: {quic}");
    let (_, found) = host.door_sweep(Some(&host.b_session));
    assert!(
        !found.is_empty(),
        "the HTTP door sweep catches A's tokens held by B"
    );
}

/// Check 9: A's grant removed from the real grant files while A is signed in on both doors: A's
/// very next request is refused on each.
#[test]
fn a_grant_removed_while_signed_in_refuses_the_next_request() {
    let host = Host::new();
    let path = format!("/iki/ledger/alpha/item/{}", host.a_item);
    let item = format!("urn:iki:ledger:alpha:item:{}", host.a_item);
    assert_eq!(host.get(Some(&host.a_session), &path).status, 200);
    host.quic("tenant-a", Verb::Source, &item, &[])
        .expect("A reads before");
    // B asks the same names right after A: refused (a cached answer does not cross).
    assert_ne!(host.get(Some(&host.b_session), &path).status, 200);
    assert!(host.quic("tenant-b", Verb::Source, &item, &[]).is_err());
    let file = host.gonk.layout.grants_json();
    let mut grants: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    for name in ["tenant-a", "tenant-a-web"] {
        grants[name] = serde_json::json!([]);
    }
    std::fs::write(&file, grants.to_string()).unwrap();
    let answer = host.get(Some(&host.a_session), &path);
    assert_ne!(
        answer.status, 200,
        "A read after its grant was removed: {}",
        answer.body
    );
    let quic = host.quic("tenant-a", Verb::Source, &item, &[]);
    assert!(
        quic.is_err(),
        "A read over QUIC after its grant was removed: {quic:?}"
    );
}

/// Check 11: the local socket carries the owner's authority. What separates tenants there is the
/// filesystem: the socket's mode and its directory's. No tenant's request over HTTP or QUIC
/// reaches the owner's authority: the owner-only catalog answers on the socket and is refused to
/// both tenants on both network doors.
#[test]
fn the_local_socket_is_the_owners_alone() {
    use std::os::unix::fs::PermissionsExt;
    let host = Host::new();
    let socket_mode = std::fs::metadata(&host.gonk.socket)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    let dir_mode = std::fs::metadata(host.gonk.socket.parent().unwrap())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    println!("socket mode {socket_mode:o}, directory mode {dir_mode:o}");
    assert!(
        socket_mode & 0o077 == 0 || dir_mode & 0o077 == 0,
        "another user can reach the socket: socket {socket_mode:o}, directory {dir_mode:o}"
    );
    host.socket(Verb::Source, "urn:kernel:catalog", &[])
        .expect("the owner reads the catalog");
    for tenant in ["tenant-a", "tenant-b"] {
        let answer = host.quic(tenant, Verb::Source, "urn:kernel:catalog", &[]);
        assert!(
            answer.is_err(),
            "{tenant} reached the owner's catalog: {answer:?}"
        );
    }
    for session in [&host.a_session, &host.b_session] {
        let answer = host.get(Some(session), "/iki/kernel/catalog");
        assert_ne!(answer.status, 200, "{}", answer.body);
    }
}

/// C, at the doors: `urn:collab:participants` read raw as B over QUIC and HTTP. Nobody is
/// enrolled as a delegate or importer on this host (see `docs/tenant-isolation.md`).
#[test]
fn c_the_participants_graph_at_the_doors() {
    let host = Host::new();
    let graph = ikigai_gonk::participants::GRAPH;
    let query = format!("SELECT ?s ?p ?o WHERE {{ GRAPH <{graph}> {{ ?s ?p ?o }} }}");
    let quic = host.quic(
        "tenant-b",
        Verb::Source,
        "urn:sparql:select",
        &[("query", &query), ("graph", graph)],
    );
    println!("B reads {graph} over QUIC: {quic:?}");
    if let Ok(text) = &quic {
        assert!(host.markers.found_in(text).is_empty(), "{text}");
    }
}

/// Arrangement 2, a process per tenant: A's certificate, passkey session and invite, each from
/// A's own gonk, are refused at B's.
#[test]
fn a_process_per_tenant_refuses_as_credentials_at_bs_door() {
    let a_host = tenant_host();
    let b_host = tenant_host();
    // A's certificate (enrolled at A's gonk) at B's QUIC door.
    let bundle = a_host.layout.quic_dir().join("clients").join("tenant-a");
    match b_host.dial_quic_as(&bundle) {
        Err(_) => {}
        Ok(client) => {
            let answer = client.issue(request(Verb::Source, "urn:iki:ledger:beta:items", &[]));
            assert!(
                answer.is_err(),
                "A's certificate read at B's door: {answer:?}"
            );
        }
    }
    // A's passkey session at B's HTTP door.
    let a = Authenticator::named("tenant-a");
    register(
        a_host.http,
        &a,
        &invite_for(&a_host.layout, "tenant-a-web", "alpha"),
        "a",
    )
    .unwrap();
    let session = login(a_host.http, &a);
    assert!(
        common::proof_nonce(a_host.http, &session).is_some(),
        "control: live at A's"
    );
    assert!(
        common::proof_nonce(b_host.http, &session).is_none(),
        "A's session at B's door"
    );
    // An invite minted by A's gonk, redeemed at B's.
    let code = invite_for(&a_host.layout, "stray", "alpha");
    let stranger = Authenticator::named("stranger");
    assert!(
        register(b_host.http, &stranger, &code, "s").is_err(),
        "A's invite at B's door"
    );
}
