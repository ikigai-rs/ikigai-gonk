//! Ledger [#5011](http://localhost:1062/l/default/item/5011): snapshots of gonk's identity,
//! taken BEFORE it moves into the `ikigai-identity` library (`docs/design/identity-library.md`,
//! "Proof of no change in behavior"). Each test records what a person, a browser or a file sees
//! and compares it byte for byte with its expected file under `tests/snapshots/identity/`.
//!
//! - [`the_auth_routes_in_a_fixed_sequence`]: every `/auth/{op}` answer (status, headers, body),
//!   the identity files and their modes after each step, and the access-log lines.
//! - [`each_refusal_the_door_and_the_passkey_resource_make`]: one request per refusal.
//! - [`an_expired_challenge_at_the_passkeys_level`]: the route cannot reach it without waiting.
//! - [`the_identity_commands_as_a_subprocess`]: `passkey`, `client` and `grant set`.
//!
//! The random bytes a `Passkeys` method draws are fixed ([`Passkeys::with_random`]); the wall
//! clock is not. Every clock-derived value is replaced by a stable name, `<now+K>`: K is the
//! whole minute at or below the value minus the test's start, which holds while the run lasts
//! under a minute ([`Normal::apply`] asserts that). [`Normal::relations`] asserts what the names
//! stand for: a session's `expires - issued` is its bound exactly, and an invite expires the
//! minutes asked after its command started. Certificate fingerprints, the port and the CLI's
//! random invite codes are replaced by names as well.
//!
//! To write the expected files after an INTENDED change: `GONK_SNAPSHOTS=update cargo test
//! --test identity_snapshots_5011`. A diff in them in the extraction's pull requests is a
//! change of behavior.
//!
//! Unix only: the snapshots hold each file's and directory's mode.
#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use common::{Authenticator, ProofKey};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::{self, Passkeys, Purpose, Random};
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_store::DurableStore;

// ---------------------------------------------------------------------------------------------
// Snapshots
// ---------------------------------------------------------------------------------------------

fn snapshot_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots/identity")
}

/// Compare `actual` with `tests/snapshots/identity/{name}`, or write it when
/// `GONK_SNAPSHOTS=update`.
fn assert_snapshot(name: &str, actual: &str) {
    let path = snapshot_dir().join(name);
    if std::env::var("GONK_SNAPSHOTS").as_deref() == Ok("update") {
        std::fs::create_dir_all(snapshot_dir()).unwrap();
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "{}: {e}; write it with GONK_SNAPSHOTS=update\n--- actual ---\n{actual}",
            path.display()
        )
    });
    if expected != actual {
        let first = expected
            .lines()
            .zip(actual.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(expected.lines().count().min(actual.lines().count()));
        panic!(
            "{} differs from line {}:\n--- expected ---\n{}\n--- actual ---\n{}",
            path.display(),
            first + 1,
            expected
                .lines()
                .skip(first)
                .take(8)
                .collect::<Vec<_>>()
                .join("\n"),
            actual
                .lines()
                .skip(first)
                .take(8)
                .collect::<Vec<_>>()
                .join("\n"),
        );
    }
}

/// Fixed random bytes: each call fills its buffer from a counter, so the n-th draw of a run is
/// the same every run.
fn fixed_random() -> Random {
    let draws = Arc::new(AtomicU64::new(0));
    Arc::new(move |buf: &mut [u8]| {
        let n = draws.fetch_add(1, Ordering::SeqCst);
        for (i, b) in buf.iter_mut().enumerate() {
            *b = (n as u8).wrapping_mul(31).wrapping_add(i as u8);
        }
        Ok(())
    })
}

/// What turns a run's text into its stable form.
struct Normal {
    /// The wall clock when the test began: read before any value the test names by it.
    start: u64,
    /// How long the run may last, in seconds: a time `start + K + e` read `e` seconds into
    /// the run is named `<now+K>` only while `e` is under a minute, so [`Normal::apply`]
    /// fails the test once the run has lasted that long rather than name a time wrongly.
    slack: u64,
    /// Literal values replaced by names, longest first at use.
    names: Vec<(String, String)>,
    /// The invites [`Normal::relations`] has checked: each is checked once, when it is new.
    invites: std::collections::HashSet<String>,
}

impl Normal {
    fn new() -> Normal {
        Normal::since(identity::now_seconds())
    }

    /// A run that began at `start`, read before anything the run seeds.
    fn since(start: u64) -> Normal {
        Normal {
            start,
            slack: 60,
            names: Vec::new(),
            invites: Default::default(),
        }
    }

    /// Assert the relations the names `<now+K>` stand for, in the identity files under
    /// `config`: every session issued in this run lasts exactly `session_bound`
    /// (`expires - issued`), and every invite new since the last call expires the minutes it
    /// was asked for (`minutes`) after its command started, which lies in `window`.
    fn relations(&mut self, config: &Path, session_bound: u64, minutes: u64, window: (u64, u64)) {
        let read = |name: &str| -> Option<serde_json::Value> {
            let text = std::fs::read_to_string(config.join("gonk").join(name)).ok()?;
            serde_json::from_str(&text).ok()
        };
        if let Some(doc) = read("sessions.json") {
            for (key, session) in doc["sessions"].as_object().into_iter().flatten() {
                let issued = session["issued"].as_u64().unwrap();
                let expires = session["expires"].as_u64().unwrap();
                if issued >= self.start {
                    assert_eq!(
                        expires - issued,
                        session_bound,
                        "session {key}: expires - issued is not the session's bound"
                    );
                }
            }
        }
        if let Some(doc) = read("invites.json") {
            for (key, invite) in doc.as_object().into_iter().flatten() {
                let expires = invite["expires"].as_u64().unwrap();
                if expires < self.start || !self.invites.insert(key.clone()) {
                    continue;
                }
                let started = expires - minutes * 60;
                assert!(
                    window.0 <= started && started <= window.1,
                    "invite {key}: expires {expires} is not {minutes} minutes after a start \
                     in {window:?}"
                );
            }
        }
    }

    fn name(&mut self, value: impl Into<String>, name: impl Into<String>) {
        let value = value.into();
        if !value.is_empty() && !self.names.iter().any(|(v, _)| *v == value) {
            self.names.push((value, name.into()));
        }
    }

    /// `t`, a time this run's clock produced, as `<now+K>`: K is the multiple of 60 seconds the
    /// value lies past the test's start, within the run. A time not of this run (a seeded past
    /// time, a fixed fixture) stays as it is.
    fn time(&self, t: u64) -> Option<String> {
        let horizon = 400 * 24 * 3600;
        if t + horizon < self.start || t > self.start + horizon {
            return None;
        }
        let d = t as i64 - self.start as i64;
        // `d` is K plus the `e` seconds the run had lasted when the value was read, with K a
        // whole number of minutes and `e` under `slack` (a minute, asserted in `apply`): K is
        // the whole minute at or below `d`. The relations themselves are asserted by
        // `Normal::relations`.
        let k = d.div_euclid(60) * 60;
        Some(if k < 0 {
            format!("<now{k}>")
        } else {
            format!("<now+{k}>")
        })
    }

    fn apply(&self, text: &str) -> String {
        let lasted = identity::now_seconds() - self.start;
        assert!(
            lasted < self.slack,
            "the run has lasted {lasted} s, past the {} s its time names hold for",
            self.slack
        );
        let mut text = text.to_string();
        let mut names = self.names.clone();
        names.sort_by_key(|(v, _)| std::cmp::Reverse(v.len()));
        for (value, name) in &names {
            text = text.replace(value.as_str(), name);
        }
        let text = replace_stamps(&text);
        self.replace_times(&text)
    }

    /// Runs of 10 decimal digits standing alone (not inside a word, hash or token).
    fn replace_times(&self, text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i].is_ascii_digit() && (i == 0 || !is_word(bytes[i - 1])) {
                let mut j = i;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j - i == 10 && (j == bytes.len() || !is_word(bytes[j])) {
                    let t: u64 = text[i..j].parse().unwrap();
                    if let Some(name) = self.time(t) {
                        out.push_str(&name);
                        i = j;
                        continue;
                    }
                }
                out.push_str(&text[i..j]);
                i = j;
                continue;
            }
            let len = utf8_len(bytes[i]);
            out.push_str(&text[i..i + len]);
            i += len;
        }
        out
    }
}

fn utf8_len(first: u8) -> usize {
    match first {
        0xf0.. => 4,
        0xe0.. => 3,
        0xc0.. => 2,
        _ => 1,
    }
}

/// `sessions.json` with its `sessions` in sorted order: gonk keeps them in a `HashMap` and
/// writes them in its iteration order, which no run repeats. Everything else (each session's
/// field order, the indentation) is the file's own: only whole session entries are reordered.
fn sessions_sorted(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes).into_owned();
    let Some(open) = text.find("\"sessions\": {\n") else {
        return text;
    };
    let body_start = open + "\"sessions\": {\n".len();
    let Some(close) = text[body_start..].find("\n  }") else {
        return text;
    };
    let body = &text[body_start..body_start + close];
    // Each entry starts at a line indented four spaces and ends at `    }` or `    },`.
    let mut fixed: Vec<String> = Vec::new();
    for line in body.lines() {
        if line.starts_with("    \"") {
            fixed.push(String::new());
        }
        if let Some(e) = fixed.last_mut() {
            e.push_str(if line == "    }," { "    }" } else { line });
            e.push('\n');
        }
    }
    for e in &mut fixed {
        e.pop();
    }
    fixed.sort();
    format!(
        "{}{}{}",
        &text[..body_start],
        fixed.join(",\n"),
        &text[body_start + close..]
    )
}

/// The durations an answer counts down on the wall clock (`"seconds":43200`,
/// `"writeSeconds":3540`) as the whole minute they started from, `<about 43200>`: the bound,
/// less the seconds the run had lasted when the request landed, under a minute
/// ([`Normal::apply`] asserts it), so the whole minute at or above.
fn durations(text: &str) -> String {
    let mut out = text.to_string();
    for field in ["\"seconds\":", "\"writeSeconds\":"] {
        let mut done = String::new();
        let mut rest = out.as_str();
        while let Some(at) = rest.find(field) {
            let after = at + field.len();
            done.push_str(&rest[..after]);
            let digits = rest[after..].bytes().take_while(u8::is_ascii_digit).count();
            let n: i64 = rest[after..after + digits].parse().unwrap_or(0);
            let k = (n + 59).div_euclid(60) * 60;
            done.push_str(&format!("\"<about {k}>\""));
            rest = &rest[after + digits..];
        }
        done.push_str(rest);
        out = done;
    }
    out
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// RFC 3339 stamps (`2026-12-16T21:34:29.778Z`) as `<stamp>`, and a backup name's stamp too.
fn replace_stamps(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let digit = |k: usize| k < b.len() && b[k].is_ascii_digit();
    while i < b.len() {
        let date = (0..4).all(|k| digit(i + k))
            && b.get(i + 4) == Some(&b'-')
            && digit(i + 5)
            && digit(i + 6)
            && b.get(i + 7) == Some(&b'-')
            && digit(i + 8)
            && digit(i + 9)
            && b.get(i + 10) == Some(&b'T');
        if date {
            let mut j = i + 11;
            while j < b.len() && (b[j].is_ascii_digit() || b":.".contains(&b[j])) {
                j += 1;
            }
            if b.get(j) == Some(&b'Z') {
                j += 1;
            }
            out.push_str("<stamp>");
            i = j;
            continue;
        }
        let len = utf8_len(b[i]);
        out.push_str(&text[i..i + len]);
        i += len;
    }
    out
}

/// Every file and directory under `root`, its mode and (for a file) its text, sorted.
fn tree(root: &Path, normal: &Normal) -> String {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, (u32, Option<String>)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            let rel = path.strip_prefix(root).unwrap().display().to_string();
            let meta = std::fs::metadata(&path).unwrap();
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::PermissionsExt;
                meta.permissions().mode() & 0o777
            };
            #[cfg(not(unix))]
            let mode = 0;
            if meta.is_dir() {
                out.insert(format!("{rel}/"), (mode, None));
                walk(&path, root, out);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                let body = if [".pem", ".key", ".crt"]
                    .iter()
                    .any(|ext| rel.ends_with(ext))
                {
                    "<pem: compared by presence and mode>".to_string()
                } else if rel.ends_with("sessions.json") {
                    sessions_sorted(&bytes)
                } else {
                    String::from_utf8_lossy(&bytes).into_owned()
                };
                out.insert(rel, (mode, Some(body)));
            }
        }
    }
    let mut files = BTreeMap::new();
    walk(root, root, &mut files);
    let mut out = String::new();
    for (path, (mode, body)) in files {
        let path = normal.apply(&path);
        out.push_str(&format!("== {path} {mode:o}\n"));
        if let Some(body) = body {
            out.push_str(&normal.apply(&body));
            if !body.ends_with('\n') && !body.is_empty() {
                out.push_str("\n<no newline at end>\n");
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// An in-process server whose relying party draws fixed random bytes
// ---------------------------------------------------------------------------------------------

struct Server {
    addr: SocketAddr,
    config: PathBuf,
    layout: quic::Layout,
    passkeys: Arc<Passkeys>,
    /// The longest a session lasts (`with_max_seconds`): a writer's sessions last exactly this.
    max_seconds: u64,
    door: doors::HttpDoor,
    audit: Arc<Mutex<Vec<String>>>,
    _home: tempfile::TempDir,
}

impl Server {
    fn start(seed: impl FnOnce(&quic::Layout)) -> Server {
        Server::lasting(identity::SESSION_SECONDS, seed)
    }

    /// A server whose sessions last at most `max_seconds` (`gonk.http.session_max_hours`).
    fn lasting(max_seconds: u64, seed: impl FnOnce(&quic::Layout)) -> Server {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let home = tempfile::tempdir().unwrap();
        let config = home.path().canonicalize().unwrap();
        let layout = quic::Layout::in_config_home(&config);
        seed(&layout);
        let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
        let audit = Arc::new(Mutex::new(Vec::new()));
        let into = Arc::clone(&audit);
        let passkeys = Arc::new(
            Passkeys::with_random(
                layout.clone(),
                addr.port(),
                identity::now_seconds(),
                fixed_random(),
            )
            .with_max_seconds(max_seconds)
            .auditing(ikigai_gonk::access::Record::to(Arc::new(
                move |line: &str| into.lock().unwrap().push(line.to_string()),
            ))),
        );
        let face = Arc::new(web::Web {
            hub: Arc::clone(&hub),
            ledgers: vec!["default".to_string()],
            browse_roots: Vec::new().into(),
            passkeys: Arc::clone(&passkeys),
            rules: ikigai_gonk::rules::DEFAULT_RULES.into(),
            queue: ikigai_gonk::config::QueuePolicy::default(),
            decision: Default::default(),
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
            passkeys: Some(Arc::clone(&passkeys)),
            public: Vec::new(),
            anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
            public_origin: None,
            workspaces: None,
        };
        let kept = door.clone();
        std::thread::spawn(move || {
            runtime.block_on(ikigai_web::serve_with_listener(
                http,
                doors::http_cap(door.clone()),
                listener,
                doors::edge_config(door),
            ))
        });
        Server {
            addr,
            config,
            layout,
            passkeys,
            max_seconds,
            door: kept,
            audit,
            _home: home,
        }
    }

    fn origin(&self) -> String {
        format!("http://localhost:{}", self.addr.port())
    }

    /// One request, raw: `(status, head lines after the status line, body)`.
    fn raw(&self, request: &str) -> (u16, Vec<String>, String) {
        let mut stream = TcpStream::connect(self.addr).expect("connect");
        stream.write_all(request.as_bytes()).unwrap();
        let mut raw = Vec::new();
        let _ = stream.read_to_end(&mut raw);
        let text = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let mut lines = head.lines();
        let status = lines
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let headers = lines
            .filter(|l| !l.to_ascii_lowercase().starts_with("date:"))
            .map(str::to_string)
            .collect();
        (status, headers, body.to_string())
    }

    /// A same-origin JSON POST as the page makes one, with `extra` header lines.
    fn post(&self, path: &str, extra: &[String], body: &str) -> (u16, Vec<String>, String) {
        let mut head = format!(
            "POST {path} HTTP/1.1\r\nHost: localhost:{}\r\nAccept: application/json\r\n\
             Content-Type: application/json\r\nOrigin: {}\r\nSec-Fetch-Site: same-origin\r\n",
            self.addr.port(),
            self.origin()
        );
        for line in extra {
            head.push_str(line);
            head.push_str("\r\n");
        }
        head.push_str(&format!(
            "Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ));
        self.raw(&head)
    }

    fn get(&self, path: &str, extra: &[String]) -> (u16, Vec<String>, String) {
        let mut head = format!(
            "GET {path} HTTP/1.1\r\nHost: localhost:{}\r\nAccept: application/json\r\n",
            self.addr.port()
        );
        for line in extra {
            head.push_str(line);
            head.push_str("\r\n");
        }
        head.push_str("Connection: close\r\n\r\n");
        self.raw(&head)
    }

    /// A same-origin POST from a page signed in with `token`, carrying the page's proof.
    fn post_signed(&self, token: &str, path: &str, body: &str) -> (u16, Vec<String>, String) {
        let mut extra = vec![format!("Cookie: {}={token}", identity::SESSION_COOKIE)];
        if let Some(nonce) = common::proof_nonce(self.addr, token) {
            extra.push(format!(
                "{}: {}",
                identity::PROOF_HEADER,
                ProofKey::new().sign("POST", path, &nonce)
            ));
        }
        self.post(path, &extra, body)
    }
}

/// A snapshot under construction: each step's answer, files and new log lines.
struct Record<'a> {
    server: &'a Server,
    normal: Normal,
    out: String,
    logged: usize,
    challenges: usize,
}

impl<'a> Record<'a> {
    fn new(server: &'a Server) -> Record<'a> {
        Record::since(server, identity::now_seconds())
    }

    /// A record of a run that began at `start`, before the server's files were seeded.
    fn since(server: &'a Server, start: u64) -> Record<'a> {
        let mut normal = Normal::since(start);
        // The port only where it is one: after the host, never a number that equals it.
        for host in ["localhost", "127.0.0.1"] {
            normal.name(
                format!("{host}:{}", server.addr.port()),
                format!("{host}:<port>"),
            );
        }
        normal.name(server.config.display().to_string(), "<config>");
        Record {
            server,
            normal,
            out: String::new(),
            logged: 0,
            challenges: 0,
        }
    }

    /// Record one answer. A challenge an answer carries is sealed with the wall clock, so it is
    /// named; its value is returned.
    fn answer(
        &mut self,
        step: &str,
        (status, headers, body): (u16, Vec<String>, String),
    ) -> String {
        let mut challenge = String::new();
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
            if let Some(c) = v["challenge"].as_str() {
                challenge = c.to_string();
                self.challenges += 1;
                self.normal
                    .name(c, format!("<challenge-{}>", self.challenges));
            }
            // A proof nonce is sealed like a challenge, with the wall clock in it.
            if let Some(n) = v["proofNonce"].as_str() {
                self.challenges += 1;
                self.normal
                    .name(n, format!("<proof-nonce-{}>", self.challenges));
            }
        }
        self.out.push_str(&format!("### {step}\nstatus {status}\n"));
        for h in &headers {
            // An entity tag digests a body holding clock-derived values: its digest is named,
            // its form (weak or strong, quoted) kept.
            if h.to_ascii_lowercase().starts_with("etag:") {
                self.out.push_str(&etag_form(h));
                self.out.push('\n');
                continue;
            }
            self.out.push_str(&self.normal.apply(h));
            self.out.push('\n');
        }
        self.out.push_str("body:\n");
        self.out.push_str(&durations(&self.normal.apply(&body)));
        self.out.push('\n');
        challenge
    }

    /// The identity files and their modes now, and the access-log lines since the last step.
    fn files(&mut self) {
        // Every invite these tests make in their run asks for 30 minutes.
        let window = (self.normal.start, identity::now_seconds());
        self.normal
            .relations(&self.server.config, self.server.max_seconds, 30, window);
        self.out.push_str("files:\n");
        self.out.push_str(&tree(&self.server.config, &self.normal));
        let lines = self.server.audit.lock().unwrap().clone();
        self.out.push_str("access log:\n");
        for line in &lines[self.logged..] {
            self.out.push_str(&self.normal.apply(line));
            self.out.push('\n');
        }
        self.logged = lines.len();
        self.out.push('\n');
    }
}

/// An `Etag` header line with the digest between its quotes named `<digest>`, the rest kept:
/// `ETag: W/"abc"` is `ETag: W/"<digest>"`.
fn etag_form(line: &str) -> String {
    match (line.find('"'), line.rfind('"')) {
        (Some(open), Some(close)) if open < close => {
            format!("{}<digest>{}", &line[..=open], &line[close..])
        }
        _ => {
            let (name, _) = line.split_once(':').unwrap();
            format!("{name}: <digest, unquoted>")
        }
    }
}

fn json_body(body: &str) -> serde_json::Value {
    serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {body}"))
}

fn token_of(headers: &[String]) -> String {
    common::session_cookie(&headers.join("\r\n")).expect("a session cookie")
}

/// Enroll `auth` under `grant` and sign in, binding [`ProofKey::new`]: the session token.
fn enroll_and_sign_in(server: &Server, auth: &Authenticator, grant: &str) -> String {
    let now = identity::now_seconds();
    let scopes = grants_for("default", Authority::Write).unwrap();
    let code = identity::invite(&server.layout, grant, &scopes, true, 30, now).unwrap();
    let c = server.passkeys.challenge(Purpose::Register, now).unwrap();
    server
        .passkeys
        .register(
            auth.register_body(&c, &code, server.passkeys.origin())
                .as_bytes(),
            now,
        )
        .expect("enrolls");
    let c = server.passkeys.challenge(Purpose::Login, now).unwrap();
    let mut body = json_body(&auth.login_body(&c, server.passkeys.origin(), 1));
    body["proofKey"] = ProofKey::new().public().into();
    server
        .passkeys
        .login(body.to_string().as_bytes(), now)
        .expect("signs in")
        .0
}

// ---------------------------------------------------------------------------------------------
// The routes
// ---------------------------------------------------------------------------------------------

/// The fixed sequence: invite, register-options, register, login-options, login, session,
/// add-grant-options, add-grant, reassert-options, reassert, session (POST), logout, logout-all,
/// site.
#[test]
fn the_auth_routes_in_a_fixed_sequence() {
    let server = Server::start(|_| {});
    let mut r = Record::new(&server);
    let auth = Authenticator::new();
    let origin = server.origin();
    let now = identity::now_seconds();

    // Both invites draw from one generator, so each has its own code.
    let codes = fixed_random();
    let scopes = grants_for("default", Authority::Write).unwrap();
    let code =
        identity::invite_with_random(&server.layout, "writer", &scopes, false, 30, now, &codes)
            .unwrap();
    r.out.push_str(&format!("### invite\ncode {code}\n"));
    r.files();

    let c = r.answer(
        "register-options",
        server.post("/auth/register-options", &[], "{}"),
    );
    r.files();
    let c = r.answer(
        "register",
        server.post(
            "/auth/register",
            &[],
            &auth.register_body(&c, &code, &origin),
        ),
    );
    let _ = c;
    r.files();

    let c = r.answer(
        "login-options",
        server.post("/auth/login-options", &[], "{}"),
    );
    let mut login = json_body(&auth.login_body(&c, &origin, 1));
    login["proofKey"] = ProofKey::new().public().into();
    let answer = server.post("/auth/login", &[], &login.to_string());
    let token = token_of(&answer.1);
    r.answer("login", answer);
    r.files();

    let cookie = vec![format!("Cookie: {}={token}", identity::SESSION_COOKIE)];
    r.answer("session (GET)", server.get("/auth/session", &cookie));
    r.files();

    // A second grant for the same person: add-grant through an invite.
    let read = grants_for("default", Authority::Read).unwrap();
    let second =
        identity::invite_with_random(&server.layout, "reader", &read, false, 30, now, &codes)
            .unwrap();
    let c = r.answer(
        "add-grant-options",
        server.post_signed(
            &token,
            "/auth/add-grant-options",
            &serde_json::json!({ "invite": second }).to_string(),
        ),
    );
    let mut body = json_body(&auth.login_body(&c, &origin, 2));
    body["invite"] = second.clone().into();
    let answer = server.post_signed(&token, "/auth/add-grant", &body.to_string());
    let token = token_of(&answer.1);
    r.answer("add-grant", answer);
    r.files();

    let c = r.answer(
        "reassert-options",
        server.post_signed(&token, "/auth/reassert-options", "{}"),
    );
    let body = auth.login_body(&c, &origin, 3);
    let answer = server.post_signed(&token, "/auth/reassert", &body);
    // Reassert replaces the session: the page carries the new cookie from here on.
    let token = token_of(&answer.1);
    r.answer("reassert", answer);
    r.files();

    let cookie = vec![format!("Cookie: {}={token}", identity::SESSION_COOKIE)];
    r.answer("session (POST)", server.post("/auth/session", &cookie, ""));
    r.files();

    r.answer("logout", server.post_signed(&token, "/auth/logout", ""));
    r.files();

    // Sign in again, twice, and end both sessions at once.
    for count in [4, 5] {
        let c = json_body(&server.post("/auth/login-options", &[], "{}").2)["challenge"]
            .as_str()
            .unwrap()
            .to_string();
        let mut login = json_body(&auth.login_body(&c, &origin, count));
        login["proofKey"] = ProofKey::new().public().into();
        let answer = server.post("/auth/login", &[], &login.to_string());
        r.answer(&format!("login {count}"), answer);
    }
    let token = r
        .out
        .lines()
        .rev()
        .find_map(|l| {
            l.strip_prefix("Set-Cookie: gonk_session=")
                .or_else(|| l.strip_prefix("set-cookie: gonk_session="))
                .map(|v| v.split(';').next().unwrap().to_string())
        })
        .expect("the last sign-in's cookie");
    r.answer(
        "logout-all",
        server.post_signed(&token, "/auth/logout-all", ""),
    );
    r.files();

    r.answer("site (GET)", server.get("/auth/site", &[]));
    r.files();

    assert_snapshot("routes.txt", &r.out);
}

// ---------------------------------------------------------------------------------------------
// Refusals
// ---------------------------------------------------------------------------------------------

#[test]
fn each_refusal_the_door_and_the_passkey_resource_make() {
    let server = Server::start(|layout| {
        // Seeded in the past, so no test waits: an expired invite, and a session past its
        // idle bound, its write bound and its absolute end.
        let scopes = grants_for("default", Authority::Read).unwrap();
        identity::invite_with_random(layout, "stale", &scopes, false, 1, 1_000_000_000, &{
            let r: Random = Arc::new(|b: &mut [u8]| {
                b.fill(0xee);
                Ok(())
            });
            r
        })
        .unwrap();
    });
    let mut r = Record::new(&server);
    let auth = Authenticator::new();
    let origin = server.origin();
    r.files();

    // Invites: unknown, expired (seeded), spent.
    let c = r.answer(
        "register-options",
        server.post("/auth/register-options", &[], "{}"),
    );
    r.answer(
        "register with an unknown invite",
        server.post(
            "/auth/register",
            &[],
            &auth.register_body(&c, "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", &origin),
        ),
    );
    let c = json_body(&server.post("/auth/register-options", &[], "{}").2)["challenge"]
        .as_str()
        .unwrap()
        .to_string();
    r.normal.name(c.clone(), "<challenge-b>");
    let expired = "7u7u7u7u7u7u7u7u7u7u7u7u7u7u7u7u";
    r.answer(
        "register with an expired invite",
        server.post(
            "/auth/register",
            &[],
            &auth.register_body(&c, expired, &origin),
        ),
    );
    let now = identity::now_seconds();
    let scopes = grants_for("default", Authority::Write).unwrap();
    let codes = fixed_random();
    let code =
        identity::invite_with_random(&server.layout, "writer", &scopes, false, 30, now, &codes)
            .unwrap();
    let c = r.answer(
        "register-options 2",
        server.post("/auth/register-options", &[], "{}"),
    );
    r.answer(
        "register",
        server.post(
            "/auth/register",
            &[],
            &auth.register_body(&c, &code, &origin),
        ),
    );
    let other = Authenticator::named("other");
    let c2 = r.answer(
        "register-options 3",
        server.post("/auth/register-options", &[], "{}"),
    );
    r.answer(
        "register with a spent invite",
        server.post(
            "/auth/register",
            &[],
            &other.register_body(&c2, &code, &origin),
        ),
    );
    // Challenges: spent, foreign (another purpose); client data from another origin.
    r.answer(
        "register with a spent challenge",
        server.post(
            "/auth/register",
            &[],
            &other.register_body(&c, &code, &origin),
        ),
    );
    let c = r.answer(
        "register-options 4",
        server.post("/auth/register-options", &[], "{}"),
    );
    r.answer(
        "login with a register challenge",
        server.post("/auth/login", &[], &auth.login_body(&c, &origin, 1)),
    );
    let c = r.answer(
        "login-options",
        server.post("/auth/login-options", &[], "{}"),
    );
    r.answer(
        "login with client data from another origin",
        server.post(
            "/auth/login",
            &[],
            &auth.login_body(&c, "http://elsewhere.example", 1),
        ),
    );
    r.answer(
        "login with an unknown passkey",
        server.post(
            "/auth/login",
            &[],
            &Authenticator::named("stranger").login_body(&c, &origin, 1),
        ),
    );
    // A passkey registered for another site (`refuse_other_rp`): enrolled here, then its
    // stored `rp_id` names another relying party, as a file carried over from that site does.
    let elsewhere = Authenticator::named("elsewhere");
    {
        let now = identity::now_seconds();
        let code =
            identity::invite_with_random(&server.layout, "writer", &scopes, false, 30, now, &codes)
                .unwrap();
        let c = server.passkeys.challenge(Purpose::Register, now).unwrap();
        server
            .passkeys
            .register(
                elsewhere
                    .register_body(&c, &code, server.passkeys.origin())
                    .as_bytes(),
                now,
            )
            .expect("enrolls");
        let path = server.layout.clients_json();
        let mut doc = json_body(&std::fs::read_to_string(&path).unwrap());
        let label = elsewhere.label();
        let entry = doc["passkeys"]
            .as_object_mut()
            .unwrap()
            .values_mut()
            .find(|e| e["label"] == label.as_str())
            .expect("the enrolled passkey");
        entry["rp_id"] = "gonk.example.org".into();
        std::fs::write(&path, serde_json::to_string_pretty(&doc).unwrap() + "\n").unwrap();
    }
    let c = r.answer(
        "login-options 2",
        server.post("/auth/login-options", &[], "{}"),
    );
    r.answer(
        "login with a passkey registered for another site",
        server.post("/auth/login", &[], &elsewhere.login_body(&c, &origin, 1)),
    );
    r.files();

    // Cookies and tokens.
    let token = enroll_and_sign_in(&server, &Authenticator::named("writer2"), "writer");
    r.normal.name(token.clone(), "<token-a>");
    r.answer(
        "two session cookies",
        server.get(
            "/auth/session",
            &[format!(
                "Cookie: gonk_session={token}; gonk_session={token}"
            )],
        ),
    );
    r.answer(
        "a body token: the whole body of session",
        server.post("/auth/session", &[], &token),
    );
    r.answer(
        "a body token: a session field",
        server.post(
            "/auth/add-grant-options",
            &[],
            &serde_json::json!({ "session": token }).to_string(),
        ),
    );
    r.answer(
        "a token in the URL",
        server.get(&format!("/auth/session?content={token}"), &[]),
    );
    r.answer(
        "a cross-site write",
        server.raw(&format!(
            "POST /auth/logout HTTP/1.1\r\nHost: localhost:{}\r\nOrigin: http://evil.example\r\n\
             Sec-Fetch-Site: cross-site\r\nCookie: gonk_session={token}\r\nContent-Length: 2\r\n\
             Connection: close\r\n\r\n{{}}",
            server.addr.port()
        )),
    );
    r.answer(
        "a foreign host",
        server.raw("GET /auth/site HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n"),
    );

    // Proofs: none, a stale timestamp, a spent nonce, a wrong signature. What the door
    // grants a write to the ledger under each: the scopes, read at the door.
    const APPEND: &str = "/iki/ledger/append";
    let scopes = |proof: Option<String>| -> String {
        let mut headers = vec![
            (
                "host".to_string(),
                format!("localhost:{}", server.addr.port()),
            ),
            (
                "cookie".to_string(),
                format!("{}={token}", identity::SESSION_COOKIE),
            ),
        ];
        if let Some(proof) = proof {
            headers.push((identity::PROOF_HEADER.to_string(), proof));
        }
        let request = ikigai_web::HttpRequest {
            method: "POST".into(),
            path: APPEND.into(),
            raw_target: APPEND.into(),
            query: Vec::new(),
            headers,
            body: Vec::new(),
            peer: Some("127.0.0.1".parse().unwrap()),
        };
        doors::http_scopes(&server.door, &request, identity::now_seconds()).join("\n")
    };
    let sign = |key: &ProofKey, at: u64, nonce: &str| -> String {
        use base64::Engine;
        use p256::ecdsa::{signature::Signer, Signature};
        let message = identity::proof_message("POST", APPEND, at, nonce);
        let signature: Signature = key.key.sign(message.as_bytes());
        format!(
            "{at}.{nonce}.{}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(signature.to_bytes())
        )
    };
    let mut proofs = String::new();
    proofs.push_str(&format!("### a write with no proof\n{}\n", scopes(None)));
    let nonce = server
        .passkeys
        .proof_nonce(identity::now_seconds())
        .unwrap();
    let stale = sign(&ProofKey::new(), identity::now_seconds() - 121, &nonce);
    proofs.push_str(&format!(
        "### a write with a stale proof (121 s)\n{}\n",
        scopes(Some(stale))
    ));
    let nonce = server
        .passkeys
        .proof_nonce(identity::now_seconds())
        .unwrap();
    let fresh = sign(&ProofKey::new(), identity::now_seconds(), &nonce);
    proofs.push_str(&format!(
        "### a write with a fresh proof\n{}\n",
        scopes(Some(fresh.clone()))
    ));
    proofs.push_str(&format!(
        "### a write with a spent nonce\n{}\n",
        scopes(Some(fresh))
    ));
    let nonce = server
        .passkeys
        .proof_nonce(identity::now_seconds())
        .unwrap();
    let wrong = sign(&ProofKey::seeded(9), identity::now_seconds(), &nonce);
    proofs.push_str(&format!(
        "### a write with a wrong signature\n{}\n",
        scopes(Some(wrong))
    ));
    r.out.push_str(&r.normal.apply(&proofs));
    r.files();

    assert_snapshot("refusals.txt", &r.out);
}

/// The time-based refusals of a session, reached by SEEDING `sessions.json` with past times
/// (no test waits): past its idle bound, past its write bound, past its absolute end; and a
/// revoked passkey's session.
#[test]
fn a_session_past_each_bound_and_a_revoked_passkeys() {
    use sha2::{Digest, Sha256};
    let hash = |token: &str| -> String {
        Sha256::digest(token.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    let auth = Authenticator::new();
    let seeded_at = identity::now_seconds();
    // A lifetime above the 12 h write bound, so a session can be past the write bound and
    // still live, reading.
    const LIFETIME: u64 = 24 * 3600;
    let server = Server::lasting(LIFETIME, |layout| {
        let rp = Passkeys::with_random(layout.clone(), 1, seeded_at, fixed_random());
        let scopes = grants_for("default", Authority::Write).unwrap();
        let code = identity::invite_with_random(
            layout,
            "writer",
            &scopes,
            false,
            30,
            seeded_at,
            &fixed_random(),
        )
        .unwrap();
        let c = rp.challenge(Purpose::Register, seeded_at).unwrap();
        rp.register(
            auth.register_body(&c, &code, rp.origin()).as_bytes(),
            seeded_at,
        )
        .expect("enrolls");
        let now = seeded_at;
        let session = |issued: u64, last_seen: u64, expires: u64| {
            serde_json::json!({
                "principal": "urn:iki:gonk:passkey:c29mdHdhcmUtY3JlZGVudGlhbC0x",
                "grants": ["writer"],
                "issued": issued,
                "last_seen": last_seen,
                "expires": expires,
            })
        };
        let doc = serde_json::json!({
            "format": 2,
            "log_seen": 0,
            "sessions": {
                hash("past-idle"): session(now - 7200, now - 2 * 3600, now + 3600),
                // Past the 12 h write bound, inside the lifetime: reads only.
                hash("past-write"): session(now - 13 * 3600, now - 60, now + 3600),
                // Its stored end is still ahead, so the load keeps it; it was issued longer
                // ago than the lifetime, so the request ends it (`why=expired`).
                hash("past-end"): session(now - LIFETIME - 3600, now - 60, now + 3600),
                hash("live"): session(now - 60, now - 60, now + 3600),
            },
        });
        let path = layout.clients_json().with_file_name("sessions.json");
        std::fs::write(&path, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
    });
    let mut r = Record::since(&server, seeded_at);
    r.files();
    for token in ["past-idle", "past-write", "past-end", "live"] {
        r.answer(
            &format!("session ({token})"),
            server.get(
                "/auth/session",
                &[format!("Cookie: {}={token}", identity::SESSION_COOKIE)],
            ),
        );
    }
    r.files();
    let revoked = identity::revoke(
        &server.layout,
        identity::Which::Credential("c29mdHdhcmUtY3JlZGVudGlhbC0x"),
        identity::now_seconds() * 1000,
    )
    .expect("revokes");
    r.out.push_str(&format!(
        "### revoke\n{}\n",
        r.normal.apply(&format!("{revoked:?}"))
    ));
    r.answer(
        "session (live, after its passkey was revoked)",
        server.get(
            "/auth/session",
            &[format!("Cookie: {}=live", identity::SESSION_COOKIE)],
        ),
    );
    r.files();
    assert_snapshot("session-bounds.txt", &r.out);
}

/// A challenge past its end: unreachable at the route without waiting five minutes, so it is
/// taken one level down, with a `now` past the challenge's end.
#[test]
fn an_expired_challenge_at_the_passkeys_level() {
    let home = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(home.path());
    let now = 2_000_000_000;
    let rp = Passkeys::with_random(layout.clone(), 1062, now, fixed_random());
    let scopes = grants_for("default", Authority::Write).unwrap();
    let code =
        identity::invite_with_random(&layout, "writer", &scopes, false, 30, now, &fixed_random())
            .unwrap();
    let auth = Authenticator::new();
    let c = rp.challenge(Purpose::Register, now).unwrap();
    let later = now + 3600;
    let refused = rp
        .register(auth.register_body(&c, &code, rp.origin()).as_bytes(), later)
        .expect_err("an expired challenge is refused");
    let mut out = format!("challenge {c}\ncode {code}\nregister at now+3600: {refused}\n");
    let ok = rp
        .register(auth.register_body(&c, &code, rp.origin()).as_bytes(), now)
        .is_ok();
    out.push_str(&format!("the same challenge in time: enrolled {ok}\n"));
    out.push_str(&tree(home.path(), &Normal::new()));
    assert_snapshot("expired-challenge.txt", &out);
}

// ---------------------------------------------------------------------------------------------
// The CLI
// ---------------------------------------------------------------------------------------------

struct Homes {
    _tmp: tempfile::TempDir,
    root: PathBuf,
}

impl Homes {
    fn new() -> Homes {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for dir in ["home", "cfg", "data"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        Homes { _tmp: tmp, root }
    }

    fn run(&self, args: &[&str]) -> (i32, String, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_ikigai-gonk"))
            .args(args)
            .arg("--config-home")
            .arg(self.root.join("cfg"))
            .arg("--data-home")
            .arg(self.root.join("data"))
            .env("HOME", self.root.join("home"))
            .env_remove("NO_COLOR")
            .output()
            .expect("run ikigai-gonk");
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }
}

/// Words a CLI run prints that no seam fixes: invite codes (32 base64url characters after
/// `#invite=` or on a line of their own) and certificate fingerprints (64 hex digits).
fn name_cli_values(text: &str, normal: &mut Normal) {
    let mut word = String::new();
    let mut words = Vec::new();
    for ch in text.chars().chain(std::iter::once(' ')) {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            word.push(ch);
        } else {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
        }
    }
    for w in words {
        if w.len() == 64 && w.chars().all(|c| c.is_ascii_hexdigit()) {
            let k = normal.names.len();
            if !normal.names.iter().any(|(v, _)| *v == w) {
                normal.name(w, format!("<fingerprint-{k}>"));
            }
        } else if w.len() == 32
            && !w.starts_with("bak-")
            && w.chars()
                .any(|c| c.is_ascii_digit() || c.is_ascii_uppercase())
            && w.chars().any(|c| c.is_ascii_lowercase())
        {
            let k = normal.names.len();
            if !normal.names.iter().any(|(v, _)| *v == w) {
                normal.name(w, format!("<code-{k}>"));
            }
        }
    }
}

/// Where the usage text begins in a parser refusal's stderr, after its first line.
const USAGE_STARTS: &str = "\n\nikigai-gonk — a standalone ikigai work-ledger server\n";

#[test]
fn the_identity_commands_as_a_subprocess() {
    let homes = Homes::new();
    let mut normal = Normal::new();
    normal.name(homes.root.display().to_string(), "<root>");
    let steps: &[&[&str]] = &[
        &["passkey", "list"],
        &["grant", "set", "viewer", "--ledger", "default=read"],
        &["grant", "set", "viewer", "--ledger", "default=write"],
        &[
            "grant",
            "set",
            "viewer",
            "--ledger",
            "default=write",
            "--force",
        ],
        &["grant", "set"],
        &["passkey", "invite", "brian", "--ledger", "default=write"],
        &["passkey", "invite", "brian", "--ledger", "default=read"],
        &["passkey", "invite", "--person", "nobody"],
        &["passkey", "invite"],
        &["passkey", "list"],
        &["passkey", "revoke", "nobody"],
        // Each of these three once as the parser refuses it, once as the command does.
        &["passkey", "logout", "nobody"],
        &["passkey", "logout", "--all", "nobody"],
        &["passkey", "remove-grant", "nobody", "viewer"],
        &["passkey", "remove-grant", "nobody", "--grant", "viewer"],
        &["passkey", "attach", "nobody", "viewer"],
        &["passkey", "attach", "nobody", "--person", "viewer"],
        &["passkey", "grant", "add", "nobody", "viewer"],
        &["passkey", "grant", "remove", "nobody", "viewer"],
        &["client", "list"],
        &["client", "add", "laptop", "--ledger", "default=read"],
        &["client", "add", "laptop", "--ledger", "default=read"],
        &["client", "list"],
        &["client", "refresh"],
        &["client", "refresh", "--write"],
        &["client", "remove", "laptop"],
        &["client", "remove", "laptop"],
        &["client", "list"],
    ];
    let mut out = String::new();
    // The usage text a parser refusal prints after its first line, recorded once at the end:
    // an edit to gonk's usage text is not a change to its identity.
    let mut usage: Option<String> = None;
    for args in steps {
        let started = identity::now_seconds();
        let (code, stdout, stderr) = homes.run(args);
        // No command here signs in; `passkey invite` asks for its default, 30 minutes.
        normal.relations(
            &homes.root.join("cfg"),
            identity::SESSION_SECONDS,
            30,
            (started, identity::now_seconds()),
        );
        let stderr = match stderr.split_once(USAGE_STARTS) {
            Some((refusal, text)) => {
                let text = format!("{}{text}", &USAGE_STARTS[2..]);
                let seen = usage.get_or_insert_with(|| text.clone());
                assert_eq!(
                    *seen, text,
                    "every parser refusal prints the same usage text"
                );
                format!("{refusal}\n<the usage text, recorded once at the end>\n")
            }
            None => stderr,
        };
        name_cli_values(&stdout, &mut normal);
        name_cli_values(&stderr, &mut normal);
        let files = tree(&homes.root.join("cfg"), &normal);
        name_cli_values(&files, &mut normal);
        out.push_str(&format!(
            "$ ikigai-gonk {}\nexit {code}\nstdout:\n",
            args.join(" ")
        ));
        out.push_str(&normal.apply(&stdout));
        out.push_str("stderr:\n");
        out.push_str(&normal.apply(&stderr));
        out.push_str("files:\n");
        out.push_str(&tree(&homes.root.join("cfg"), &normal));
        out.push('\n');
    }
    out.push_str("### the usage text\n");
    out.push_str(&normal.apply(&usage.expect("a parser refusal prints the usage text")));
    assert_snapshot("cli.txt", &out);
}
