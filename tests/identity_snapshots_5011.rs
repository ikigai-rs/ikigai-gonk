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
//! Ledger [#5214](http://localhost:1062/l/default/item/5214) adds the rest of what the HTTP
//! side answers:
//!
//! - [`each_remaining_refusal_of_the_passkey_resource`], [`a_sign_in_past_the_open_sessions_bound`]
//!   and [`an_invite_redeemed_twice_at_once`]: the refusals `refusals.txt` does not hold;
//!   [`each_refusal_the_first_review_found`], the ones its first review found missing.
//! - [`a_person_invite_redeemed_end_to_end`], [`the_passkey_resource_through_its_other_doors`]
//!   (`/iki/gonk/passkey/{op}`, `/k`, `OPTIONS`, `?description`) and
//!   [`a_sequence_at_a_public_origin`].
//! - [`the_servers_own_stderr`]: what the in-process server writes to stderr in each of those.
//!
//! Ledger [#5216](http://localhost:1062/l/default/item/5216) adds the QUIC side:
//!
//! - [`the_quic_certificate_map`]: the grant the map resolves for each kind of entry, the
//!   minter's stderr lines, and what a QUIC caller gets from `urn:iki:gonk:passkey:{op}`.
//! - [`onboarding_through_each_path`]: `Onboard::apply` against an in-process layer host,
//!   through `enroll` (its refusal, a rotated fingerprint, the enrollment) and `unenroll`.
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
    /// The `Host` a page's request carries: `localhost:<port>`, or the public origin's host.
    host: String,
    /// The page's origin: `http://localhost:<port>`, or the public origin.
    origin: String,
    /// The passkey resource as the HTTP door's kernel serves it, without the door: a request
    /// issued here carries the capability the test gives it.
    kernel: ikigai_core::Kernel,
    _home: tempfile::TempDir,
}

impl Server {
    fn start(seed: impl FnOnce(&quic::Layout)) -> Server {
        Server::lasting(identity::SESSION_SECONDS, seed)
    }

    /// A server whose sessions last at most `max_seconds` (`gonk.http.session_max_hours`).
    fn lasting(max_seconds: u64, seed: impl FnOnce(&quic::Layout)) -> Server {
        Server::serving(max_seconds, None, seed)
    }

    /// A server whose listener is the PUBLIC one for `public` (`gonk.http.public_origin`, an
    /// `https://` origin behind a TLS proxy), as `serve` builds it: the door's `public_origin`
    /// and the relying party's public site, both from [`identity::Site::public`].
    fn public(public: &str, seed: impl FnOnce(&quic::Layout)) -> Server {
        Server::serving(identity::SESSION_SECONDS, Some(public), seed)
    }

    fn serving(max_seconds: u64, public: Option<&str>, seed: impl FnOnce(&quic::Layout)) -> Server {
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
        let passkeys = Passkeys::with_random(
            layout.clone(),
            addr.port(),
            identity::now_seconds(),
            fixed_random(),
        )
        .with_max_seconds(max_seconds);
        let passkeys = match public {
            Some(public) => passkeys.with_public_site(identity::Site::public(public)),
            None => passkeys,
        };
        let passkeys = Arc::new(passkeys.auditing(ikigai_gonk::access::Record::to(Arc::new(
            move |line: &str| into.lock().unwrap().push(line.to_string()),
        ))));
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
        });
        let http = Arc::new(doors::http_kernel(
            Arc::clone(&hub),
            web::space(Arc::clone(&face)),
        ));
        // The same pages behind a kernel of their own, for a request a test issues there.
        let kernel = doors::http_kernel(Arc::clone(&hub), web::space(face));
        let door = doors::HttpDoor {
            anonymous: Vec::new(),
            bind: addr,
            passkeys: Some(Arc::clone(&passkeys)),
            public: Vec::new(),
            anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
            public_origin: public.map(identity::Site::public),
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
        let (host, origin) = match public {
            Some(public) => {
                let site = identity::Site::public(public);
                (site.rp_id.clone(), site.origin.clone())
            }
            None => (
                format!("localhost:{}", addr.port()),
                format!("http://localhost:{}", addr.port()),
            ),
        };
        Server {
            addr,
            config,
            layout,
            passkeys,
            max_seconds,
            door: kept,
            audit,
            host,
            origin,
            kernel,
            _home: home,
        }
    }

    fn origin(&self) -> String {
        self.origin.clone()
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
            "POST {path} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\n\
             Content-Type: application/json\r\nOrigin: {}\r\nSec-Fetch-Site: same-origin\r\n",
            self.host,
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
            "GET {path} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\n",
            self.host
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
        if let Some(proof) = self.proof(token, path) {
            extra.push(proof);
        }
        self.post(path, &extra, body)
    }

    /// A request issued on the kernel with the capability the HTTP door stamps a signed-in
    /// request with, its principal `principal` and no session key: the answer's bytes as text,
    /// or the refusal.
    fn issue(
        &self,
        principal: &str,
        verb: ikigai_core::Verb,
        target: &str,
        content: &str,
    ) -> Result<String, ikigai_core::Error> {
        let capability = ikigai_core::Capability::scoped(Vec::<String>::new())
            .with_principal(principal)
            .unwrap();
        let request = ikigai_core::Request::new(verb, ikigai_core::Iri::parse(target).unwrap())
            .with_arg(
                "content",
                ikigai_core::ArgRef::Inline(content.as_bytes().to_vec()),
            );
        futures::executor::block_on(self.kernel.issue(request, &capability))
            .map(|r| String::from_utf8_lossy(&r.bytes).into_owned())
    }

    /// The `Gonk-Proof` header line the page signs for a POST to `path`, from a nonce asked
    /// for as the page asks (a GET of `/auth/session` with the cookie, at this server's own
    /// `Host`); `None` when no live session answers one.
    fn proof(&self, token: &str, path: &str) -> Option<String> {
        let cookie = format!("Cookie: {}={token}", identity::SESSION_COOKIE);
        let (_, _, body) = self.get("/auth/session", &[cookie]);
        let nonce = serde_json::from_str::<serde_json::Value>(&body).ok()?["proofNonce"]
            .as_str()?
            .to_string();
        Some(format!(
            "{}: {}",
            identity::PROOF_HEADER,
            ProofKey::new().sign("POST", path, &nonce)
        ))
    }
}

/// A snapshot under construction: each step's answer, files and new log lines.
struct Record<'a> {
    server: &'a Server,
    normal: Normal,
    out: String,
    logged: usize,
    challenges: usize,
    /// The files [`Record::step`] last printed, so an unchanged tree is said in one line.
    last_tree: Option<String>,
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
            last_tree: None,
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
        let shown = durations(&self.normal.apply(&body));
        for h in &headers {
            // A body that names the temp directory is as long as that directory's path, which
            // differs per machine: the length printed is the printed body's.
            if shown.contains("<config>") && h.to_ascii_lowercase().starts_with("content-length:") {
                self.out
                    .push_str(&format!("Content-Length: {}\n", shown.len()));
                continue;
            }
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
        self.out.push_str(&shown);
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

impl Record<'_> {
    /// One request of the remaining refusals and routes (ledger #5214): its answer, then the
    /// identity files and their modes (or, when they are byte for byte the files the previous
    /// step printed, `files: unchanged`), then the access-log lines it wrote. Returns the
    /// challenge the answer carries, if any.
    fn step(&mut self, step: &str, answer: (u16, Vec<String>, String)) -> String {
        let challenge = self.answer(step, answer);
        self.files_or_unchanged();
        challenge
    }

    /// [`Record::files`], with a tree equal to the last one printed said as `unchanged`.
    fn files_or_unchanged(&mut self) {
        let window = (self.normal.start, identity::now_seconds());
        self.normal
            .relations(&self.server.config, self.server.max_seconds, 30, window);
        let now = tree(&self.server.config, &self.normal);
        if self.last_tree.as_deref() == Some(now.as_str()) {
            self.out.push_str("files: unchanged\n");
        } else {
            self.out.push_str("files:\n");
            self.out.push_str(&now);
            self.last_tree = Some(now);
        }
        let lines = self.server.audit.lock().unwrap().clone();
        self.out.push_str("access log:\n");
        for line in &lines[self.logged..] {
            self.out.push_str(&self.normal.apply(line));
            self.out.push('\n');
        }
        self.logged = lines.len();
        self.out.push('\n');
    }

    /// A request issued on the kernel ([`Server::issue`]): its answer or its refusal (the
    /// error's kind and its text), then the files and log lines as [`Record::step`] gives them.
    fn kernel_step(&mut self, step: &str, answer: Result<String, ikigai_core::Error>) {
        let text = match answer {
            Ok(bytes) => format!("answer:\n{bytes}"),
            Err(e) => format!("refused:\n{e:?}\nsays:\n{e}"),
        };
        let text = self.normal.apply(&text);
        self.out.push_str(&format!("### {step}\n{text}\n"));
        self.files_or_unchanged();
    }

    /// A note in the record, between steps: what the test did outside HTTP.
    fn note(&mut self, text: &str) {
        let text = self.normal.apply(text);
        self.out.push_str(&format!("### {text}\n\n"));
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

/// `bytes` in base64url without padding, as the page sends binary fields.
fn b64url(bytes: impl AsRef<[u8]>) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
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

// ---------------------------------------------------------------------------------------------
// Ledger #5214: the remaining refusals and routes of the passkey resource, and the server's
// own stderr
// ---------------------------------------------------------------------------------------------

/// The `challenge` an options answer carries.
fn challenge_of(answer: &(u16, Vec<String>, String)) -> String {
    json_body(&answer.2)["challenge"]
        .as_str()
        .unwrap_or_else(|| panic!("no challenge: {answer:?}"))
        .to_string()
}

/// Enroll `auth` with the invite `code` over HTTP, unrecorded.
fn register_over_http(server: &Server, auth: &Authenticator, code: &str) {
    let c = challenge_of(&server.post("/auth/register-options", &[], "{}"));
    let (status, _, body) = server.post(
        "/auth/register",
        &[],
        &auth.register_body(&c, code, &server.origin()),
    );
    assert_eq!(status, 200, "{body}");
}

/// Sign `auth` in over HTTP (its signature counter at `count`), binding [`ProofKey::new`],
/// unrecorded: the session token.
fn login_over_http(server: &Server, auth: &Authenticator, count: u32) -> String {
    let c = challenge_of(&server.post("/auth/login-options", &[], "{}"));
    let rp_id = server.host.split(':').next().unwrap();
    let answer = server.post(
        "/auth/login",
        &[],
        &auth.login_body_at(&c, &server.origin(), rp_id, count),
    );
    assert_eq!(answer.0, 200, "{answer:?}");
    token_of(&answer.1)
}

fn cookie(token: &str) -> String {
    format!("Cookie: {}={token}", identity::SESSION_COOKIE)
}

/// A `/k` command, its spaces percent-encoded as the page's links encode them.
fn k_command(command: &str) -> String {
    format!("/k?c={}", command.replace(' ', "%20"))
}

/// Part 1: one request per refusal of the passkey resource that `refusals.txt` does not hold.
#[test]
fn each_remaining_refusal_of_the_passkey_resource() {
    let server = Server::start(|_| {});
    let mut r = Record::new(&server);
    let origin = server.origin();
    let codes = fixed_random();
    let write = grants_for("default", Authority::Write).unwrap();
    let read = grants_for("default", Authority::Read).unwrap();
    let invite = |grant: &str, scopes: &[String]| {
        identity::invite_with_random(
            &server.layout,
            grant,
            scopes,
            false,
            30,
            identity::now_seconds(),
            &codes,
        )
        .unwrap()
    };
    let auth = Authenticator::new();
    let first = invite("writer", &write);
    register_over_http(&server, &auth, &first);
    let token = login_over_http(&server, &auth, 1);
    r.normal.name(token.clone(), "<token-a>");
    r.note("`software` enrolled under `writer` and signed in (<token-a>), unrecorded");
    r.files_or_unchanged();

    // Ops and verbs the resource does not answer.
    r.step("an unknown op", server.post("/auth/frobnicate", &[], "{}"));
    r.step(
        "a GET of an op that is Sink only",
        server.get("/auth/login", &[]),
    );
    r.step("a POST to site", server.post("/auth/site", &[], ""));

    // No session; a session the route does not say.
    r.step(
        "logout-all with no session",
        server.post("/auth/logout-all", &[], ""),
    );
    r.step(
        "session (POST) with no session",
        server.post("/auth/session", &[], ""),
    );
    r.step(
        "logout-all by /iki/gonk/passkey, signed in",
        server.post_signed(&token, "/iki/gonk/passkey/logout-all", ""),
    );
    r.step(
        "session (POST) by /iki/gonk/passkey, signed in",
        server.post_signed(&token, "/iki/gonk/passkey/session", ""),
    );

    // Enrollment.
    let second_code = invite("writer", &write);
    r.out
        .push_str(&format!("### invite\ncode {second_code}\n\n"));
    r.step(
        "register-options with an invite and a taken label",
        server.post(
            "/auth/register-options",
            &[],
            &serde_json::json!({ "invite": second_code, "label": "software" }).to_string(),
        ),
    );
    r.step(
        "register-options whose body is not JSON",
        server.post("/auth/register-options", &[], "not json"),
    );
    let second = Authenticator::named("second");
    let c = r.step(
        "register-options",
        server.post("/auth/register-options", &[], "{}"),
    );
    r.step(
        "register under a taken label",
        server.post(
            "/auth/register",
            &[],
            &second.register_body_labeled(&c, &second_code, &origin, "software"),
        ),
    );
    r.step(
        "register a credential already enrolled",
        server.post(
            "/auth/register",
            &[],
            &auth.register_body(&c, &second_code, &origin),
        ),
    );
    r.step(
        "register whose body is not JSON",
        server.post("/auth/register", &[], "not json"),
    );
    let mut body = json_body(&second.register_body(&c, &second_code, &origin));
    body.as_object_mut().unwrap().remove("invite");
    r.step(
        "register with `invite` missing",
        server.post("/auth/register", &[], &body.to_string()),
    );
    // gonk's own checks of `clientDataJSON` (`check_client_data`), which a registration
    // reaches; a sign-in's are the WebAuthn library's (below).
    let b64 = |text: &str| {
        use base64::Engine;
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text)
    };
    let other_challenge = challenge_of(&server.post("/auth/register-options", &[], "{}"));
    r.normal
        .name(other_challenge.clone(), "<challenge-register-other>");
    for (what, client_data) in [
        ("not JSON", b64("not json")),
        (
            "of another ceremony",
            b64(&format!(
                r#"{{"type":"webauthn.get","challenge":"{c}","origin":"{origin}","crossOrigin":false}}"#
            )),
        ),
        (
            "an answer to another challenge",
            b64(&format!(
                r#"{{"type":"webauthn.create","challenge":"{other_challenge}","origin":"{origin}","crossOrigin":false}}"#
            )),
        ),
    ] {
        let mut body = json_body(&second.register_body(&c, &second_code, &origin));
        body["clientDataJSON"] = client_data.into();
        r.step(
            &format!("register whose `clientDataJSON` is {what}"),
            server.post("/auth/register", &[], &body.to_string()),
        );
    }
    r.step(
        "register (another person, `software-second`)",
        server.post(
            "/auth/register",
            &[],
            &second.register_body(&c, &second_code, &origin),
        ),
    );

    // Adding a grant while signed in.
    let reader = invite("reader", &read);
    let held = invite("writer", &write);
    let (person_code, _, _) = identity::invite_person_with_random(
        &server.layout,
        "software",
        30,
        identity::now_seconds(),
        &codes,
    )
    .unwrap();
    r.out.push_str(&format!(
        "### invites\nreader {reader}\nwriter {held}\nperson of `software` {person_code}\n\n"
    ));
    let add = |invite: &str| serde_json::json!({ "invite": invite }).to_string();
    r.step(
        "add-grant-options whose body is not JSON",
        server.post_signed(&token, "/auth/add-grant-options", "not json"),
    );
    r.step(
        "add-grant-options with `invite` missing",
        server.post_signed(&token, "/auth/add-grant-options", "{}"),
    );
    r.step(
        "add-grant-options with no session",
        server.post("/auth/add-grant-options", &[], &add(&reader)),
    );
    r.step(
        "add-grant-options for a grant already held",
        server.post_signed(&token, "/auth/add-grant-options", &add(&held)),
    );
    r.step(
        "add-grant-options with a person's invite",
        server.post_signed(&token, "/auth/add-grant-options", &add(&person_code)),
    );
    let c = r.step(
        "add-grant-options",
        server.post_signed(&token, "/auth/add-grant-options", &add(&reader)),
    );
    let assertion = |who: &Authenticator, count: u32, invite: Option<&str>| {
        let mut body = json_body(&who.login_body(&c, &origin, count));
        if let Some(invite) = invite {
            body["invite"] = invite.into();
        }
        body.to_string()
    };
    r.step(
        "add-grant whose body is not JSON",
        server.post_signed(&token, "/auth/add-grant", "not json"),
    );
    r.step(
        "add-grant with `invite` missing",
        server.post_signed(&token, "/auth/add-grant", &assertion(&auth, 2, None)),
    );
    r.step(
        "add-grant answered by a passkey of another person",
        server.post_signed(
            &token,
            "/auth/add-grant",
            &assertion(&second, 1, Some(&reader)),
        ),
    );
    r.step(
        "add-grant for a grant already held",
        server.post_signed(&token, "/auth/add-grant", &assertion(&auth, 2, Some(&held))),
    );
    r.step(
        "add-grant with a person's invite",
        server.post_signed(
            &token,
            "/auth/add-grant",
            &assertion(&auth, 2, Some(&person_code)),
        ),
    );

    // Re-asserting.
    r.step(
        "reassert-options whose body is not JSON",
        server.post_signed(&token, "/auth/reassert-options", "not json"),
    );
    r.step(
        "reassert-options with no session",
        server.post("/auth/reassert-options", &[], "{}"),
    );
    r.step(
        "reassert-options naming a session not yours",
        server.post_signed(
            &token,
            "/auth/reassert-options",
            &serde_json::json!({ "sessionId": "0".repeat(64) }).to_string(),
        ),
    );
    let c = r.step(
        "reassert-options",
        server.post_signed(&token, "/auth/reassert-options", "{}"),
    );
    r.step(
        "reassert answered by another passkey",
        server.post_signed(&token, "/auth/reassert", &second.login_body(&c, &origin, 2)),
    );
    let token_b = login_over_http(&server, &auth, 3);
    r.normal.name(token_b.clone(), "<token-b>");
    r.note("`software` signed in again (<token-b>), unrecorded: two sessions of one passkey");
    r.files_or_unchanged();
    r.step(
        "reassert-options by /iki/gonk/passkey, with two sessions",
        server.post_signed(&token, "/iki/gonk/passkey/reassert-options", "{}"),
    );
    r.step(
        "reassert by /iki/gonk/passkey, with two sessions",
        server.post_signed(
            &token,
            "/iki/gonk/passkey/reassert",
            &auth.login_body(&c, &origin, 4),
        ),
    );

    // The shapes of `proofKey` and `clientDataJSON` in a sign-in.
    let c = r.step(
        "login-options",
        server.post("/auth/login-options", &[], "{}"),
    );
    for (what, key) in [
        ("not base64url", serde_json::json!("!!")),
        ("not a P-256 public key", serde_json::json!("AAAA")),
        ("not a string", serde_json::json!(7)),
    ] {
        let mut body = json_body(&auth.login_body(&c, &origin, 5));
        body["proofKey"] = key;
        r.step(
            &format!("login whose `proofKey` is {what}"),
            server.post("/auth/login", &[], &body.to_string()),
        );
    }
    for (what, client_data) in [
        ("not base64url", "!!".to_string()),
        ("not JSON", b64("not json")),
        (
            "of another ceremony",
            b64(&format!(
                r#"{{"type":"webauthn.create","challenge":"{c}","origin":"{origin}","crossOrigin":false}}"#
            )),
        ),
    ] {
        let mut body = json_body(&auth.login_body(&c, &origin, 5));
        body["clientDataJSON"] = client_data.into();
        r.step(
            &format!("login whose `clientDataJSON` is {what}"),
            server.post("/auth/login", &[], &body.to_string()),
        );
    }
    let other = challenge_of(&server.post("/auth/login-options", &[], "{}"));
    r.normal.name(other.clone(), "<challenge-other>");
    let mut body = json_body(&auth.login_body(&other, &origin, 5));
    body["challenge"] = c.clone().into();
    r.step(
        "login whose `clientDataJSON` answers another challenge",
        server.post("/auth/login", &[], &body.to_string()),
    );

    // The grant check (`quic::grant_refusal`): a grant edited by hand to name a door's marker.
    let late = invite("late", &read);
    let path = server.layout.grants_json();
    let mut grants = json_body(&std::fs::read_to_string(&path).unwrap());
    grants["late"]
        .as_array_mut()
        .unwrap()
        .push("urn:iki:gonk:door:forged".into());
    std::fs::write(&path, serde_json::to_string_pretty(&grants).unwrap() + "\n").unwrap();
    r.note(&format!(
        "invite {late} under `late`; then grants.json edited by hand: `late` names a door's marker"
    ));
    r.files_or_unchanged();
    let third = Authenticator::named("third");
    let c = r.step(
        "register-options 2",
        server.post("/auth/register-options", &[], "{}"),
    );
    r.step(
        "register under a grant the grant check refuses",
        server.post(
            "/auth/register",
            &[],
            &third.register_body(&c, &late, &origin),
        ),
    );

    // A sign-out that cannot read whose passkeys to end ("the sign-out did not happen"). Over
    // HTTP the door reads `clients.json` too: with it unreadable, the door names no person, but
    // hands the sign-out the key of the cookie's session (ledger #5426), so `/auth/logout` ends
    // every session of that session's passkey and answers `otherPasskeysUnchecked` beside
    // `signedOut`. That answer is pinned first (the proof is signed before the file goes, as
    // the page signs before it sends). The refusal itself is reached as
    // `tests/person_sessions_4363.rs` reaches it: `logout` issued on the kernel with the
    // capability the door stamps a signed-in request with, its principal the person.
    let person = json_body(&std::fs::read_to_string(server.layout.clients_json()).unwrap())
        ["passkeys"][b64url(&auth.id)]["person"]
        .as_str()
        .expect("the person of `software`")
        .to_string();
    let good = std::fs::read_to_string(server.layout.clients_json()).unwrap();
    let proof = server.proof(&token, "/auth/logout").expect("a proof");
    std::fs::write(server.layout.clients_json(), "not json\n").unwrap();
    r.note("clients.json overwritten with text that is not JSON");
    r.files_or_unchanged();
    r.step(
        "logout when clients.json cannot be read: the cookie's passkey's sessions end",
        server.post("/auth/logout", &[cookie(&token), proof], ""),
    );
    r.kernel_step(
        &format!("logout on the kernel as {person}, when clients.json cannot be read"),
        server.issue(
            &person,
            ikigai_core::Verb::Sink,
            "urn:iki:gonk:passkey:logout",
            "",
        ),
    );
    std::fs::write(server.layout.clients_json(), good).unwrap();
    r.note("clients.json written back");
    r.files_or_unchanged();
    r.step(
        "session (GET) after: the session it ended is not live",
        server.get("/auth/session", &[cookie(&token)]),
    );

    // ★ Ledger #5500: the resource's own address signs out the same way, through the same
    // code, where it used to answer `signedOut` and end nothing.
    let token_c = login_over_http(&server, &auth, 6);
    r.normal.name(token_c.clone(), "<token-c>");
    r.note("`software` signed in again (<token-c>), unrecorded");
    r.files_or_unchanged();
    let proof = server
        .proof(&token_c, "/iki/gonk/passkey/logout")
        .expect("a proof");
    let good = std::fs::read_to_string(server.layout.clients_json()).unwrap();
    std::fs::write(server.layout.clients_json(), "not json\n").unwrap();
    r.note("clients.json overwritten with text that is not JSON");
    r.files_or_unchanged();
    r.step(
        "logout by /iki/gonk/passkey when clients.json cannot be read: the cookie's passkey's \
         sessions end",
        server.post("/iki/gonk/passkey/logout", &[cookie(&token_c), proof], ""),
    );
    std::fs::write(server.layout.clients_json(), good).unwrap();
    r.note("clients.json written back");
    r.files_or_unchanged();
    r.step(
        "session (GET) after: the session it ended is not live",
        server.get("/auth/session", &[cookie(&token_c)]),
    );

    assert_snapshot("refusals-2.txt", &r.out);
}

/// [`common::Authenticator::login_body_at`] with the authenticator data's flags byte `flags`
/// (`0x05` is user present and verified), signed as an authenticator signs it.
fn login_body_flagged(auth: &Authenticator, challenge: &str, origin: &str, flags: u8) -> String {
    use p256::ecdsa::{signature::Signer, Signature};
    use sha2::{Digest, Sha256};
    let client = format!(
        r#"{{"type":"webauthn.get","challenge":"{challenge}","origin":"{origin}","crossOrigin":false}}"#
    );
    let mut data = Sha256::digest(b"localhost").to_vec();
    data.push(flags);
    data.extend_from_slice(&9u32.to_be_bytes());
    let mut signed = data.clone();
    signed.extend_from_slice(&Sha256::digest(client.as_bytes()));
    let signature: Signature = auth.key.sign(&signed);
    serde_json::json!({
        "challenge": challenge,
        "id": b64url(&auth.id),
        "authenticatorData": b64url(&data),
        "clientDataJSON": b64url(&client),
        "signature": b64url(signature.to_der().as_bytes()),
        "proofKey": ProofKey::new().public(),
    })
    .to_string()
}

/// The first review of ledger #5214's pull request: the refusals and the answers it found with
/// no snapshot. Each step is one request, then the files and log lines after it.
#[test]
fn each_refusal_the_first_review_found() {
    let server = Server::start(|_| {});
    let mut r = Record::new(&server);
    let origin = server.origin();
    let codes = fixed_random();
    let write = grants_for("default", Authority::Write).unwrap();
    let read = grants_for("default", Authority::Read).unwrap();
    let invite = |grant: &str, scopes: &[String]| {
        identity::invite_with_random(
            &server.layout,
            grant,
            scopes,
            false,
            30,
            identity::now_seconds(),
            &codes,
        )
        .unwrap()
    };
    let auth = Authenticator::new();
    let first = invite("writer", &write);
    register_over_http(&server, &auth, &first);
    let token = login_over_http(&server, &auth, 1);
    r.normal.name(token.clone(), "<token-a>");
    r.note("`software` enrolled under `writer` and signed in (<token-a>), unrecorded");
    r.files_or_unchanged();
    let json = |value: serde_json::Value| value.to_string();
    const UNKNOWN: &str = "an-invite-never-issued";

    // An invite that is not valid is answered about the invite, whatever the label: a stranger
    // must not learn which labels have a passkey.
    r.step(
        "register-options with an unknown invite",
        server.post(
            "/auth/register-options",
            &[],
            &json(serde_json::json!({ "invite": UNKNOWN })),
        ),
    );
    r.step(
        "register-options with an unknown invite and a taken label",
        server.post(
            "/auth/register-options",
            &[],
            &json(serde_json::json!({ "invite": UNKNOWN, "label": "software" })),
        ),
    );
    r.step(
        "register-options with an unknown invite and a free label",
        server.post(
            "/auth/register-options",
            &[],
            &json(serde_json::json!({ "invite": UNKNOWN, "label": "nobody" })),
        ),
    );

    // Registrations refused before the invite is read: it is still good after each.
    let second_code = invite("writer", &write);
    r.out
        .push_str(&format!("### invite\ncode {second_code}\n\n"));
    let second = Authenticator::named("second");
    let c = r.step(
        "register-options",
        server.post("/auth/register-options", &[], "{}"),
    );
    r.step(
        "register whose ceremony ran at another origin",
        server.post(
            "/auth/register",
            &[],
            &second.register_body(&c, &second_code, "https://elsewhere.example.test"),
        ),
    );
    let registration = |field: &str, value: serde_json::Value| {
        let mut body = json_body(&second.register_body(&c, &second_code, &origin));
        body[field] = value;
        body.to_string()
    };
    // An Ed25519 public key (RFC 8410 SubjectPublicKeyInfo) of synthetic bytes.
    let mut ed25519 = vec![
        0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
    ];
    ed25519.extend_from_slice(&[0x11; 32]);
    r.step(
        "register with an Ed25519 key",
        server.post(
            "/auth/register",
            &[],
            &registration("publicKey", b64url(&ed25519).into()),
        ),
    );
    r.step(
        "register with a credential id of 1,000 characters",
        server.post(
            "/auth/register",
            &[],
            &registration("id", "A".repeat(1000).into()),
        ),
    );
    r.step(
        "register whose `publicKey` is not base64url",
        server.post(
            "/auth/register",
            &[],
            &registration("publicKey", "!!".into()),
        ),
    );

    // A sign-in's own refusals.
    let c = r.step(
        "login-options",
        server.post("/auth/login-options", &[], "{}"),
    );
    r.step(
        "login whose body is not JSON",
        server.post("/auth/login", &[], "not json"),
    );
    for field in ["challenge", "id", "signature"] {
        let mut body = json_body(&auth.login_body(&c, &origin, 2));
        body.as_object_mut().unwrap().remove(field);
        r.step(
            &format!("login with `{field}` missing"),
            server.post("/auth/login", &[], &body.to_string()),
        );
    }
    r.step(
        "login without user verification (flags: user present only)",
        server.post(
            "/auth/login",
            &[],
            &login_body_flagged(&auth, &c, &origin, 0x01),
        ),
    );

    // Re-asserting with no session, and with a body that is not JSON.
    r.step(
        "reassert with no session",
        server.post("/auth/reassert", &[], "{}"),
    );
    r.step(
        "reassert whose body is not JSON",
        server.post_signed(&token, "/auth/reassert", "not json"),
    );

    // A session token in the body, refused on every route that takes one over HTTP.
    const BODY_TOKEN: &str = "a-session-token-in-the-body";
    let named = json(serde_json::json!({ "session": BODY_TOKEN }));
    for (op, body) in [
        ("logout", BODY_TOKEN.to_string()),
        ("logout-all", BODY_TOKEN.to_string()),
        (
            "add-grant",
            json(serde_json::json!({ "session": BODY_TOKEN, "invite": UNKNOWN })),
        ),
        ("reassert-options", named.clone()),
        ("reassert", named.clone()),
    ] {
        r.step(
            &format!("{op} with a session token in its body"),
            server.post_signed(&token, &format!("/auth/{op}"), &body),
        );
    }
    r.step(
        "session by /k source with `content=` naming a token",
        server.get(
            &k_command(&format!(
                "source urn:iki:gonk:passkey:session content={BODY_TOKEN}"
            )),
            &[cookie(&token)],
        ),
    );

    // Adding a grant: no session, an unknown invite.
    let reader = invite("reader", &read);
    r.out.push_str(&format!("### invite\nreader {reader}\n\n"));
    r.step(
        "add-grant with no session",
        server.post(
            "/auth/add-grant",
            &[],
            &json(serde_json::json!({ "invite": reader })),
        ),
    );
    r.step(
        "add-grant-options with an unknown invite",
        server.post_signed(
            &token,
            "/auth/add-grant-options",
            &json(serde_json::json!({ "invite": UNKNOWN })),
        ),
    );

    // A sign-in whose grant has left grants.json.
    let gone = invite("gone", &read);
    let third = Authenticator::named("third");
    register_over_http(&server, &third, &gone);
    let path = server.layout.grants_json();
    let mut grants = json_body(&std::fs::read_to_string(&path).unwrap());
    grants.as_object_mut().unwrap().remove("gone");
    std::fs::write(&path, serde_json::to_string_pretty(&grants).unwrap() + "\n").unwrap();
    r.note(&format!(
        "invite {gone} under `gone`, redeemed by `software-third`, unrecorded; then `gone` \
         removed from grants.json by hand"
    ));
    r.files_or_unchanged();
    let c = r.step(
        "login-options 2",
        server.post("/auth/login-options", &[], "{}"),
    );
    r.step(
        "login whose grant has left grants.json",
        server.post("/auth/login", &[], &third.login_body(&c, &origin, 1)),
    );

    // A grant added whose line cannot be written: undone, and the invite spent.
    let c = r.step(
        "add-grant-options",
        server.post_signed(
            &token,
            "/auth/add-grant-options",
            &json(serde_json::json!({ "invite": reader })),
        ),
    );
    let log = identity::audit_log(&server.layout);
    if log.exists() {
        std::fs::remove_file(&log).unwrap();
    }
    std::fs::create_dir(&log).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    r.note("passkeys.log removed and made a directory");
    r.files_or_unchanged();
    let mut body = json_body(&auth.login_body(&c, &origin, 2));
    body["invite"] = reader.clone().into();
    r.step(
        "add-grant whose line cannot be written to passkeys.log",
        server.post_signed(&token, "/auth/add-grant", &body.to_string()),
    );
    r.step(
        "session (GET) after: the add-grant ended the session",
        server.get("/auth/session", &[cookie(&token)]),
    );
    assert_snapshot("refusals-3.txt", &r.out);
}

/// Part 1: a sign-in refused because [`identity::MAX_PENDING`] sessions are open, reached by
/// SEEDING that many live sessions of another passkey (a sign-in trims only its own passkey's).
#[test]
fn a_sign_in_past_the_open_sessions_bound() {
    use sha2::{Digest, Sha256};
    let seeded_at = identity::now_seconds();
    let server = Server::start(|layout| {
        let path = layout.sessions_json();
        let dir = path.parent().unwrap();
        std::fs::create_dir_all(dir).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let sessions: serde_json::Map<String, serde_json::Value> = (0..identity::MAX_PENDING)
            .map(|i| {
                let hash: String = Sha256::digest(format!("seeded-{i}").as_bytes())
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                let session = serde_json::json!({
                    "principal": "urn:iki:gonk:passkey:c2VlZGVk",
                    "grants": ["writer"],
                    "issued": seeded_at - 60,
                    "last_seen": seeded_at - 60,
                    "expires": seeded_at + 3600,
                });
                (hash, session)
            })
            .collect();
        let doc = serde_json::json!({ "format": 2, "log_seen": 0, "sessions": sessions });
        std::fs::write(&path, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    });
    let mut r = Record::since(&server, seeded_at);
    let auth = Authenticator::new();
    let code = identity::invite_with_random(
        &server.layout,
        "writer",
        &grants_for("default", Authority::Write).unwrap(),
        false,
        30,
        identity::now_seconds(),
        &fixed_random(),
    )
    .unwrap();
    register_over_http(&server, &auth, &code);
    r.note(&format!(
        "{} live sessions of another passkey seeded; `software` enrolled, unrecorded",
        identity::MAX_PENDING
    ));
    r.files_or_unchanged();
    let c = r.step(
        "login-options",
        server.post("/auth/login-options", &[], "{}"),
    );
    r.step(
        "login with the session table full",
        server.post(
            "/auth/login",
            &[],
            &auth.login_body(&c, &server.origin(), 1),
        ),
    );
    assert_snapshot("open-sessions-bound.txt", &r.out);
}

/// Part 1: one invite redeemed by two enrollments at once. Which one wins is the scheduler's
/// choice, so the winner's and the loser's values are named by their role.
#[test]
fn an_invite_redeemed_twice_at_once() {
    let server = Server::start(|_| {});
    let mut r = Record::new(&server);
    let origin = server.origin();
    let code = identity::invite_with_random(
        &server.layout,
        "writer",
        &grants_for("default", Authority::Write).unwrap(),
        false,
        30,
        identity::now_seconds(),
        &fixed_random(),
    )
    .unwrap();
    r.out.push_str(&format!("### invite\ncode {code}\n"));
    r.files_or_unchanged();
    // Names of one length, so the winner's answer is the same length whichever wins.
    let both = [Authenticator::named("one"), Authenticator::named("two")];
    // The challenges are taken in order, so each has its name whoever wins.
    let challenges: Vec<String> = both
        .iter()
        .map(|_| {
            r.step(
                "register-options",
                server.post("/auth/register-options", &[], "{}"),
            )
        })
        .collect();
    let start = std::sync::Barrier::new(2);
    let answers: Vec<(u16, Vec<String>, String)> = std::thread::scope(|s| {
        let handles: Vec<_> = both
            .iter()
            .zip(&challenges)
            .map(|(auth, c)| {
                let body = auth.register_body(c, &code, &origin);
                let start = &start;
                let server = &server;
                s.spawn(move || {
                    start.wait();
                    server.post("/auth/register", &[], &body)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let won: Vec<usize> = (0..2).filter(|&i| answers[i].0 == 200).collect();
    assert_eq!(won.len(), 1, "exactly one enrollment wins: {answers:?}");
    let (winner, loser) = (won[0], 1 - won[0]);
    for (i, role) in [(winner, "winner"), (loser, "loser")] {
        use base64::Engine;
        use p256::pkcs8::EncodePublicKey;
        let auth = &both[i];
        let b64 = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        let spki = p256::ecdsa::VerifyingKey::from(&auth.key)
            .to_public_key_der()
            .unwrap();
        r.normal
            .name(b64(spki.as_bytes()), format!("<{role}-public-key>"));
        r.normal.name(b64(&auth.id), format!("<{role}-credential>"));
        r.normal.name(auth.label(), format!("<{role}-label>"));
    }
    r.answer("register: the winner's answer", answers[winner].clone());
    r.step("register: the loser's answer", answers[loser].clone());
    assert_snapshot("invite-race.txt", &r.out);
}

/// Part 2: a person invite (`passkey invite --person`) redeemed end to end: a second passkey of
/// the person, signed in.
#[test]
fn a_person_invite_redeemed_end_to_end() {
    let server = Server::start(|_| {});
    let mut r = Record::new(&server);
    let origin = server.origin();
    let codes = fixed_random();
    let code = identity::invite_with_random(
        &server.layout,
        "writer",
        &grants_for("default", Authority::Write).unwrap(),
        false,
        30,
        identity::now_seconds(),
        &codes,
    )
    .unwrap();
    register_over_http(&server, &Authenticator::new(), &code);
    r.note("`software` enrolled under `writer`, unrecorded");
    r.files_or_unchanged();
    let (code, iri, person) = identity::invite_person_with_random(
        &server.layout,
        "software",
        30,
        identity::now_seconds(),
        &codes,
    )
    .unwrap();
    let text = format!("### invite --person software\ncode {code}\nperson {iri}\n{person:?}\n");
    r.out.push_str(&r.normal.apply(&text));
    r.files_or_unchanged();
    let phone = Authenticator::named("phone");
    let c = r.step(
        "register-options with the person's invite",
        server.post(
            "/auth/register-options",
            &[],
            &serde_json::json!({ "invite": code }).to_string(),
        ),
    );
    r.step(
        "register",
        server.post(
            "/auth/register",
            &[],
            &phone.register_body(&c, &code, &origin),
        ),
    );
    let c = r.step(
        "login-options",
        server.post("/auth/login-options", &[], "{}"),
    );
    let answer = server.post("/auth/login", &[], &phone.login_body(&c, &origin, 1));
    let token = token_of(&answer.1);
    r.step("login", answer);
    r.step(
        "session (GET)",
        server.get("/auth/session", &[cookie(&token)]),
    );
    // A sign-out from one device ends the sessions of every passkey of the person.
    let laptop = login_over_http(&server, &Authenticator::new(), 1);
    r.normal.name(token.clone(), "<token-phone>");
    r.normal.name(laptop.clone(), "<token-software>");
    r.note("`software` signed in too (<token-software>), unrecorded: two passkeys of one person");
    r.files_or_unchanged();
    r.step(
        "logout by the phone, signed in",
        server.post_signed(&token, "/auth/logout", ""),
    );
    r.step(
        "session (GET) of `software` after",
        server.get("/auth/session", &[cookie(&laptop)]),
    );
    assert_snapshot("person-invite.txt", &r.out);
}

/// Part 2: the passkey resource through its other doors (`/iki/gonk/passkey/{op}` and the
/// kernel's `/k` command) and its Meta answers (`OPTIONS`, the `?description` face).
#[test]
fn the_passkey_resource_through_its_other_doors() {
    let server = Server::start(|_| {});
    let mut r = Record::new(&server);
    let origin = server.origin();
    let auth = Authenticator::new();
    let code = identity::invite_with_random(
        &server.layout,
        "writer",
        &grants_for("default", Authority::Write).unwrap(),
        false,
        30,
        identity::now_seconds(),
        &fixed_random(),
    )
    .unwrap();
    register_over_http(&server, &auth, &code);
    let token = login_over_http(&server, &auth, 1);
    r.normal.name(token.clone(), "<token-a>");
    r.note("`software` enrolled under `writer` and signed in (<token-a>), unrecorded");
    r.files_or_unchanged();

    r.step(
        "site (GET) by /iki/gonk/passkey",
        server.get("/iki/gonk/passkey/site", &[]),
    );
    r.step(
        "session (GET) by /iki/gonk/passkey, signed in",
        server.get("/iki/gonk/passkey/session", &[cookie(&token)]),
    );
    let c = r.step(
        "login-options by /iki/gonk/passkey",
        server.post("/iki/gonk/passkey/login-options", &[], "{}"),
    );
    let answer = server.post(
        "/iki/gonk/passkey/login",
        &[],
        &auth.login_body(&c, &origin, 2),
    );
    r.normal.name(token_of(&answer.1), "<token-b>");
    r.step("login by /iki/gonk/passkey", answer);
    r.step(
        "site by /k source",
        server.get(&k_command("source urn:iki:gonk:passkey:site"), &[]),
    );
    r.step(
        "session by /k source, signed in",
        server.get(
            &k_command("source urn:iki:gonk:passkey:session"),
            &[cookie(&token)],
        ),
    );
    r.step(
        "login-options by /k sink",
        server.post(
            &k_command("sink urn:iki:gonk:passkey:login-options"),
            &[],
            "{}",
        ),
    );
    for path in ["/auth/login", "/iki/gonk/passkey/login"] {
        r.step(
            &format!("OPTIONS {path}"),
            server.raw(&format!(
                "OPTIONS {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
                server.host
            )),
        );
    }
    r.step(
        "the description of /auth/login",
        server.get("/auth/login?description", &[]),
    );
    r.step(
        "logout by /iki/gonk/passkey, signed in",
        server.post_signed(&token, "/iki/gonk/passkey/logout", ""),
    );
    assert_snapshot("other-doors.txt", &r.out);
}

/// Part 2: one sequence at a public origin (`gonk.http.public_origin`): the public relying
/// party in the options answers and a `Secure` session cookie.
#[test]
fn a_sequence_at_a_public_origin() {
    const PUBLIC: &str = "https://gonk.example.test";
    let server = Server::public(PUBLIC, |_| {});
    let mut r = Record::new(&server);
    let auth = Authenticator::new();
    let code = identity::invite_with_random(
        &server.layout,
        "writer",
        &grants_for("default", Authority::Write).unwrap(),
        false,
        30,
        identity::now_seconds(),
        &fixed_random(),
    )
    .unwrap();
    r.out.push_str(&format!("### invite\ncode {code}\n"));
    r.files_or_unchanged();
    r.step("site (GET)", server.get("/auth/site", &[]));
    let c = r.step(
        "register-options",
        server.post("/auth/register-options", &[], "{}"),
    );
    r.step(
        "register",
        server.post(
            "/auth/register",
            &[],
            &auth.register_body(&c, &code, PUBLIC),
        ),
    );
    let c = r.step(
        "login-options",
        server.post("/auth/login-options", &[], "{}"),
    );
    let answer = server.post(
        "/auth/login",
        &[],
        &auth.login_body_at(&c, PUBLIC, "gonk.example.test", 1),
    );
    let token = token_of(&answer.1);
    r.step("login", answer);
    r.step(
        "session (GET)",
        server.get("/auth/session", &[cookie(&token)]),
    );
    let c = r.step(
        "login-options 2",
        server.post("/auth/login-options", &[], "{}"),
    );
    r.step(
        "a ceremony that ran at the local origin, at the public listener",
        server.post(
            "/auth/login",
            &[],
            &auth.login_body_at(&c, "http://localhost:1062", "gonk.example.test", 2),
        ),
    );
    r.step("logout", server.post_signed(&token, "/auth/logout", ""));
    assert_snapshot("public-origin.txt", &r.out);
}

/// Part 3: the tests above whose in-process server's stderr is snapshot.
const STDERR_OF: [&str; 7] = [
    "each_remaining_refusal_of_the_passkey_resource",
    "each_refusal_the_first_review_found",
    "a_sign_in_past_the_open_sessions_bound",
    "an_invite_redeemed_twice_at_once",
    "a_person_invite_redeemed_end_to_end",
    "the_passkey_resource_through_its_other_doors",
    "a_sequence_at_a_public_origin",
];

/// `text` with what varies between runs of a child test named: its temp directories
/// (`<tmp>`), a port after `localhost` or `127.0.0.1`, stamps and times.
fn stderr_normal(text: &str, start: u64) -> String {
    let tmp = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .display()
        .to_string();
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(&tmp) {
        out.push_str(&rest[..at]);
        // `/.tmpXXXXXX`, tempfile's own name for a directory.
        let after = &rest[at + tmp.len()..];
        let len = after
            .strip_prefix("/.tmp")
            .map(|name| 5 + name.bytes().take_while(u8::is_ascii_alphanumeric).count())
            .unwrap_or(0);
        out.push_str("<tmp>");
        rest = &after[len..];
    }
    out.push_str(rest);
    for host in ["localhost:", "127.0.0.1:"] {
        let mut done = String::new();
        let mut rest = out.as_str();
        while let Some(at) = rest.find(host) {
            let after = at + host.len();
            let digits = rest[after..].bytes().take_while(u8::is_ascii_digit).count();
            done.push_str(&rest[..after]);
            done.push_str(if digits > 0 { "<port>" } else { "" });
            rest = &rest[after + digits..];
        }
        done.push_str(rest);
        out = done;
    }
    Normal::since(start).apply(&out)
}

/// Part 3: what the in-process server writes to stderr during each sequence above, each run
/// alone in a child process of this test binary (`--exact --nocapture`), so no other test's
/// lines mix in and the harness captures none of it.
#[test]
fn the_servers_own_stderr() {
    let mut out = String::new();
    for name in STDERR_OF {
        let start = identity::now_seconds();
        let child = Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--nocapture", "--test-threads=1"])
            .output()
            .expect("run this test binary");
        let stderr = String::from_utf8_lossy(&child.stderr);
        assert!(
            child.status.success(),
            "{name} failed in its child run:\n{}\n{stderr}",
            String::from_utf8_lossy(&child.stdout)
        );
        out.push_str(&format!("### {name}\n"));
        out.push_str(&stderr_normal(&stderr, start));
        out.push_str("### end\n\n");
    }
    assert_snapshot("stderr.txt", &out);
}

// ---------------------------------------------------------------------------------------------
// Ledger #5215: the command-line success cases
// ---------------------------------------------------------------------------------------------

/// One command-line run of the success cases (ledger #5215): its exit status, stdout, stderr
/// and the identity files after it, as [`the_identity_commands_as_a_subprocess`] records them.
/// `minutes` is what an invite the step makes asks for, checked by [`Normal::relations`].
///
/// ★ Each step must reach its COMMAND: a parser refusal (whose stderr carries the usage text,
/// recorded once in `cli.txt`) fails the test instead of being recorded.
fn cli_success_step(homes: &Homes, normal: &mut Normal, args: &[&str], minutes: u64) -> String {
    let started = identity::now_seconds();
    let (code, stdout, stderr) = homes.run(args);
    normal.relations(
        &homes.root.join("cfg"),
        identity::SESSION_SECONDS,
        minutes,
        (started, identity::now_seconds()),
    );
    assert!(
        !stderr.contains(USAGE_STARTS),
        "`{}` was refused by the parser, not run:\n{stderr}",
        args.join(" ")
    );
    name_cli_values(&stdout, normal);
    name_cli_values(&stderr, normal);
    let files = tree(&homes.root.join("cfg"), normal);
    name_cli_values(&files, normal);
    format!(
        "$ ikigai-gonk {}\nexit {code}\nstdout:\n{}stderr:\n{}files:\n{}\n",
        normal.apply(&args.join(" ")),
        normal.apply(&stdout),
        normal.apply(&stderr),
        tree(&homes.root.join("cfg"), normal)
    )
}

/// Two passkeys enrolled in `homes`' config home in-process, through the relying party with
/// fixed random bytes, before any subprocess runs: `software` under grant `writer`, signed in
/// once (an open session for `logout --all` to end), and `software-tablet` under `viewer`.
/// Grant `extra` is defined for `passkey grant add` to add. Returns the relying party, for
/// a later sign-in, and the two authenticators.
fn seed_two_passkeys(homes: &Homes) -> (Passkeys, Authenticator, Authenticator) {
    let layout = quic::Layout::in_config_home(&homes.root.join("cfg"));
    let random = fixed_random();
    let now = identity::now_seconds();
    let passkeys = Passkeys::with_random(layout.clone(), 1062, now, Arc::clone(&random));
    let (first, second) = (Authenticator::new(), Authenticator::named("tablet"));
    for (auth, grant, authority) in [
        (&first, "writer", Authority::Write),
        (&second, "viewer", Authority::Read),
    ] {
        let scopes = grants_for("default", authority).unwrap();
        let code =
            identity::invite_with_random(&layout, grant, &scopes, true, 30, now, &random).unwrap();
        let c = passkeys.challenge(Purpose::Register, now).unwrap();
        passkeys
            .register(
                auth.register_body(&c, &code, passkeys.origin()).as_bytes(),
                now,
            )
            .expect("enrolls");
    }
    let scopes = grants_for("default", Authority::Audit).unwrap();
    quic::put_grant(&layout, "extra", &scopes, false).unwrap();
    sign_in(&passkeys, &first, 1);
    (passkeys, first, second)
}

/// Sign `auth` in at `passkeys`, with its `count`-th signature: one more open session.
fn sign_in(passkeys: &Passkeys, auth: &Authenticator, count: u32) {
    let now = identity::now_seconds();
    let c = passkeys.challenge(Purpose::Login, now).unwrap();
    let mut body = json_body(&auth.login_body(&c, passkeys.origin(), count));
    body["proofKey"] = ProofKey::new().public().into();
    passkeys
        .login(body.to_string().as_bytes(), now)
        .expect("signs in");
}

/// The person IRI `clients.json` names for the passkey `label`.
fn person_of(homes: &Homes, label: &str) -> String {
    let layout = quic::Layout::in_config_home(&homes.root.join("cfg"));
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(layout.clients_json()).unwrap()).unwrap();
    doc["passkeys"]
        .as_object()
        .unwrap()
        .values()
        .find(|p| p["label"] == label)
        .and_then(|p| p["person"].as_str())
        .unwrap_or_else(|| panic!("passkey {label} names no person: {doc}"))
        .to_string()
}

/// Ledger #5215, part 1: every `passkey` command as it SUCCEEDS on enrolled passkeys, each
/// spelling the parser accepts for naming one (`<label>` and `--credential <id>`, the grant as
/// a word and as `--grant`), and `passkey invite` with `--person` and `--minutes`.
#[test]
fn the_passkey_commands_as_they_succeed() {
    let homes = Homes::new();
    let mut normal = Normal::new();
    normal.name(homes.root.display().to_string(), "<root>");
    let (passkeys, first, second) = seed_two_passkeys(&homes);
    let (one, two) = (b64url(&first.id), b64url(&second.id));
    let tablet_person = person_of(&homes, "software-tablet");
    let mut out = String::from(
        "### seeded in-process: passkey `software` (grant `writer`, one open session), passkey \
         `software-tablet` (grant `viewer`), grant `extra`\n\n",
    );
    let steps: Vec<Vec<String>> = [
        vec!["passkey", "list"],
        // `grant add` / `grant remove` and `remove-grant`, by label and by credential, the
        // grant as a word and as `--grant`.
        vec!["passkey", "grant", "add", "software", "extra"],
        vec!["passkey", "grant", "remove", "software", "extra"],
        vec!["passkey", "grant", "add", "--credential", &one, "extra"],
        vec!["passkey", "remove-grant", "software", "--grant", "extra"],
        vec!["passkey", "grant", "add", "software", "--grant", "extra"],
        vec![
            "passkey",
            "remove-grant",
            "--credential",
            &one,
            "--grant",
            "extra",
        ],
        vec![
            "passkey",
            "grant",
            "add",
            "--credential",
            &one,
            "--grant",
            "extra",
        ],
        vec!["passkey", "grant", "remove", "--credential", &one, "extra"],
        vec!["passkey", "list"],
        vec!["passkey", "logout", "--all", "software"],
    ]
    .iter()
    .map(|s| s.iter().map(|a| a.to_string()).collect())
    .collect();
    for args in &steps {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        out.push_str(&cli_success_step(&homes, &mut normal, &args, 30));
    }
    sign_in(&passkeys, &first, 2);
    out.push_str("### signed `software` in again in-process: one open session\n\n");
    let later: Vec<(Vec<String>, u64)> = [
        (vec!["passkey", "logout", "--all", "--credential", &one], 30),
        // `attach` by label, naming the person by label; then back by credential, naming the
        // person by IRI.
        (
            vec![
                "passkey",
                "attach",
                "software-tablet",
                "--person",
                "software",
            ],
            30,
        ),
        (vec!["passkey", "list"], 30),
        (
            vec![
                "passkey",
                "attach",
                "--credential",
                &two,
                "--person",
                &tablet_person,
            ],
            30,
        ),
        (vec!["passkey", "invite", "--person", "software"], 30),
        (
            vec![
                "passkey",
                "invite",
                "--person",
                "software",
                "--minutes",
                "5",
            ],
            5,
        ),
        (
            vec![
                "passkey",
                "invite",
                "newcomer",
                "--ledger",
                "default=write",
                "--minutes",
                "90",
            ],
            90,
        ),
        (vec!["passkey", "revoke", "software-tablet"], 30),
        (vec!["passkey", "revoke", "--credential", &one], 30),
    ]
    .iter()
    .map(|(s, m)| (s.iter().map(|a| a.to_string()).collect(), *m))
    .collect();
    for (args, minutes) in &later {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        out.push_str(&cli_success_step(&homes, &mut normal, &args, *minutes));
    }
    assert_snapshot("cli-passkey-success.txt", &out);
}

/// The SHA-256 of `tests/fixtures/identity_snapshots/test-fixture-client.crt`'s DER
/// (`openssl x509 -outform der | sha256sum`).
const TEST_FIXTURE_FINGERPRINT: &str =
    "f66248e7c68c10c7fc9b925fbc8d0aaa5f47fe5eda6cbc17b03072c7f89f9c24";

/// Ledger #5215, part 1: `client add` importing a certificate committed as a test fixture
/// (`tests/fixtures/identity_snapshots/`), `--print`, a widening refused without `--force`,
/// `--force`, a minted client and its `--rotate`, and `client remove --fingerprint`.
#[test]
fn the_client_commands_as_they_succeed() {
    let homes = Homes::new();
    let mut normal = Normal::new();
    normal.name(homes.root.display().to_string(), "<root>");
    // `client add --cert` in an empty config home makes `gonk/` with the umask's mode, not
    // 0700, so the directory is made first: a snapshot of the umask differs from one machine
    // to the next.
    {
        use std::os::unix::fs::PermissionsExt;
        let gonk = homes.root.join("cfg/gonk");
        std::fs::create_dir_all(&gonk).unwrap();
        std::fs::set_permissions(&gonk, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    // Copied into the temp directory, so no output names the checkout's path.
    let fixture = homes.root.join("home/test-fixture-client.crt");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/identity_snapshots/test-fixture-client.crt"),
        &fixture,
    )
    .unwrap();
    let fixture = fixture.display().to_string();
    // The fixture's fingerprint is the same every run, so it is shown as it is rather than
    // named: a `client add --cert` that enrolled any other certificate changes the snapshot.
    normal.name(TEST_FIXTURE_FINGERPRINT, TEST_FIXTURE_FINGERPRINT);
    let mut out = String::new();
    let steps: &[&[&str]] = &[
        &[
            "client",
            "add",
            "imported",
            "--cert",
            &fixture,
            "--ledger",
            "default=read",
        ],
        &[
            "client",
            "add",
            "imported",
            "--ledger",
            "default=write",
            "--print",
        ],
        // A widening, refused without --force: nothing is written.
        &["client", "add", "imported", "--ledger", "default=write"],
        &[
            "client",
            "add",
            "imported",
            "--ledger",
            "default=write",
            "--force",
        ],
        &["client", "add", "minted", "--ledger", "default=read"],
        &["client", "add", "minted", "--rotate"],
        &["client", "list"],
    ];
    for args in steps {
        out.push_str(&cli_success_step(&homes, &mut normal, args, 30));
    }
    // The fixture's fingerprint, as `client list` prints it.
    let layout = quic::Layout::in_config_home(&homes.root.join("cfg"));
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(layout.clients_json()).unwrap()).unwrap();
    let fingerprint = doc["clients"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(_, c)| c["grant"] == "imported")
        .map(|(fp, _)| fp.clone())
        .expect("the imported certificate is enrolled");
    assert_eq!(fingerprint, TEST_FIXTURE_FINGERPRINT);
    for args in [
        &["client", "remove", "--fingerprint", &fingerprint][..],
        &["client", "list"],
    ] {
        out.push_str(&cli_success_step(&homes, &mut normal, args, 30));
    }
    assert_snapshot("cli-client-success.txt", &out);
}

// ---------------------------------------------------------------------------------------------
// Ledger #5215, part 2: the backups that migrations and writers leave beside older shapes
// ---------------------------------------------------------------------------------------------

/// The fixed clock part 2 starts the code at: the fixtures' sessions and invites are written
/// around it (`tests/upgrade_from_tags.rs` uses the same), so no time in them is the run's.
const FIXTURE_NOW: u64 = 1_790_000_000;

/// The backups a write at [`FIXTURE_NOW`] names (`2026-09-21T14:13:20Z`, UTC).
const FIXTURE_EXEC_SPLIT: &str = "grants.json.bak-2026-09-21T141320Z-exec-split";
const FIXTURE_REFRESH: &str = "grants.json.bak-2026-09-21T141320Z-refresh";

/// A config home holding `tests/fixtures/identity_snapshots/{fixture}/*` as its `gonk/`, each
/// file mode 0600 and the directory 0700 as gonk writes them (so the umask does not show).
fn fixture_home(fixture: &str) -> (tempfile::TempDir, PathBuf, quic::Layout) {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().canonicalize().unwrap();
    let layout = quic::Layout::in_config_home(&config);
    let gonk = layout.clients_json().parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&gonk).unwrap();
    std::fs::set_permissions(&gonk, std::fs::Permissions::from_mode(0o700)).unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/identity_snapshots")
        .join(fixture);
    for entry in std::fs::read_dir(&from).unwrap() {
        let path = entry.unwrap().path();
        let to = gonk.join(path.file_name().unwrap());
        std::fs::copy(&path, &to).unwrap();
        std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    (tmp, config, layout)
}

/// What gonk's start runs on the identity files, in `main`'s order: the exec respelling, then
/// the relying party (the people migration and the sessions restore), at [`FIXTURE_NOW`].
fn start_at_fixture_now(layout: &quic::Layout) -> String {
    let respelled = ikigai_gonk::refresh::respell_exec(layout, FIXTURE_NOW * 1000).unwrap();
    let _ = Passkeys::with_random(layout.clone(), 1062, FIXTURE_NOW, fixed_random());
    match respelled {
        Some((_, backup)) => format!(
            "exec respelling backed grants.json up to {}\n",
            backup.file_name().unwrap().to_string_lossy()
        ),
        None => "exec respelling: nothing to respell\n".to_string(),
    }
}

/// A part 2 record: the files as the fixture holds them, then after each step, a tree equal to
/// the one printed before said as `unchanged`.
struct Backups {
    config: PathBuf,
    normal: Normal,
    out: String,
    last: Option<String>,
}

impl Backups {
    fn new(config: &Path) -> Backups {
        // A start of 0 names no time (each is a fixed fixture's, or [`FIXTURE_NOW`]'s): only
        // the config home and a stamp the wall clock makes are replaced.
        let mut normal = Normal {
            start: 0,
            slack: u64::MAX,
            names: Vec::new(),
            invites: Default::default(),
        };
        normal.name(config.display().to_string(), "<config>");
        Backups {
            config: config.to_path_buf(),
            normal,
            out: String::new(),
            last: None,
        }
    }

    fn step(&mut self, step: &str, said: &str) {
        self.out.push_str(&format!("### {step}\n"));
        self.out.push_str(&self.normal.apply(said));
        let now = tree(&self.config, &self.normal);
        if self.last.as_deref() == Some(now.as_str()) {
            self.out.push_str("files: unchanged\n\n");
        } else {
            self.out.push_str("files:\n");
            self.out.push_str(&now);
            self.out.push('\n');
            self.last = Some(now);
        }
    }
}

/// Ledger #5215, part 2: gonk started on each older shape it has shipped, and every file and
/// backup it leaves, with its mode.
///
/// - `v0.24.2/`: passkeys with one `grant` and no person (`clients.json.before-people`),
///   format-1 sessions with `grant` (`sessions.json.format-1.bak`) and `urn:cap:exec:git`
///   (`grants.json.bak-<stamp>-exec-split`). Then the old server's own write over the migrated
///   file (a rollback: the fixture's `clients.json` with one more signature), and the next
///   start keeps the first backup and writes a stamped `clients.json.before-people-<stamp>`.
/// - `v0.25.0/`: passkeys and format-1 sessions with `grants` lists, before people.
/// - `before-refresh/`: a grant minted before `ikigai-ledger` 0.23.0 (no session graph), and
///   `client refresh --write` over it (`grants.json.bak-<stamp>-refresh`).
///
/// The fixtures are written by hand from the shapes `tests/upgrade_from_tags.rs` records for
/// those tags: no old tag's binary was built to write them (the design note's decision 10).
#[test]
fn the_backups_older_shapes_leave() {
    let mut out = String::new();
    for tag in ["v0.24.2", "v0.25.0"] {
        let (_tmp, config, layout) = fixture_home(tag);
        let mut record = Backups::new(&config);
        record.step(&format!("the fixture {tag}, as committed"), "");
        let said = start_at_fixture_now(&layout);
        // The tree names every stamp `<stamp>`; these two come from the clock the start was
        // given, so their names are asserted whole.
        assert_eq!(
            said,
            format!("exec respelling backed grants.json up to {FIXTURE_EXEC_SPLIT}\n")
        );
        record.step("gonk starts", &said);
        let said = start_at_fixture_now(&layout);
        record.step("gonk starts again: nothing is written", &said);
        if tag == "v0.24.2" {
            // The rolled-back server signed in once more and wrote its own shape back.
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/identity_snapshots/v0.24.2/clients.json");
            let old = std::fs::read_to_string(fixture)
                .unwrap()
                .replace("\"sign_count\": 7", "\"sign_count\": 8");
            std::fs::write(layout.clients_json(), old).unwrap();
            record.step(
                "a rolled-back v0.24.2 writes clients.json in its own shape (sign_count 8)",
                "",
            );
            let said = start_at_fixture_now(&layout);
            record.step("gonk starts after the rollback", &said);
        }
        out.push_str(&record.out);
    }
    let (_tmp, config, layout) = fixture_home("before-refresh");
    let mut record = Backups::new(&config);
    record.step("the fixture before-refresh, as committed", "");
    let refreshed = ikigai_gonk::refresh::refresh(&layout, true, FIXTURE_NOW * 1000).unwrap();
    assert!(
        config.join("gonk").join(FIXTURE_REFRESH).is_file(),
        "{FIXTURE_REFRESH} is written"
    );
    record.step(
        "client refresh --write",
        &ikigai_gonk::refresh::render(&refreshed),
    );
    out.push_str(&record.out);
    assert_snapshot("backups.txt", &out);
}

// ---------------------------------------------------------------------------------------------
// Ledger #5216, part 1: the QUIC certificate map
// ---------------------------------------------------------------------------------------------

/// The certificates of the map's sequence, by fingerprint. No certificate is behind them: the
/// minter and [`quic::current_authority`] read the fingerprint alone, so made-up ones that are
/// the same every run are shown as they are.
const PERSONS_CLIENT: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const MACHINE_CLIENT: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const LABEL_ONLY_CLIENT: &str = "3333333333333333333333333333333333333333333333333333333333333333";
const UNKNOWN_CLIENT: &str = "4444444444444444444444444444444444444444444444444444444444444444";

/// The child run's environment: the config home the parent made, and the file the child
/// writes its record to.
const QUIC_MAP_HOME: &str = "GONK_5216_HOME";
const QUIC_MAP_OUT: &str = "GONK_5216_OUT";

/// What [`quic::current_authority`] resolves for `fingerprint`: the grant, the capability's
/// scopes and principal, and the principal the QUIC door gives the hub; or the refusal.
fn quic_authority(layout: &quic::Layout, fingerprint: &str) -> String {
    match quic::current_authority(layout, fingerprint) {
        Ok((grant, capability)) => {
            let scopes = capability
                .scopes()
                .map(|s| s.iter().cloned().collect::<Vec<_>>().join(" "))
                .unwrap_or_else(|| "<root>".to_string());
            format!(
                "grant {grant:?}\n  scopes: {scopes}\n  capability principal: {:?}\n  \
                 principal at the QUIC door: {:?}\n",
                capability.principal(),
                ikigai_gonk::admit::principal(ikigai_gonk::access::Door::Quic, &capability),
            )
        }
        Err(why) => format!("refused: {why}\n"),
    }
}

/// One step of the map's sequence: what the minter admits for each certificate (its stderr
/// line, if any, follows in the child's stderr after the same step's `### step` marker), what
/// [`quic::current_authority`] resolves, and the two files.
struct MapRecord {
    out: String,
    steps: usize,
}

impl MapRecord {
    fn step(
        &mut self,
        title: &str,
        layout: &quic::Layout,
        mint: &ikigai_quic::Minter,
        connect: &[&str],
    ) {
        self.steps += 1;
        eprintln!("### step {}: {title}", self.steps);
        self.out
            .push_str(&format!("### step {}: {title}\n", self.steps));
        for fingerprint in connect {
            let peer = ikigai_quic::PeerIdentity {
                fingerprint: fingerprint.to_string(),
                segment_id: "test".into(),
                source_address: None,
            };
            let session = mint(&peer);
            self.out.push_str(&format!(
                "connect {fingerprint}: {}\n",
                match &session {
                    Some(session) => format!("admitted, session principal {:?}", session.principal),
                    None => "refused".to_string(),
                }
            ));
        }
        for (name, fingerprint) in [
            ("a person's client", PERSONS_CLIENT),
            ("a machine client", MACHINE_CLIENT),
            ("a label-only entry under `default`", LABEL_ONLY_CLIENT),
            ("an unknown fingerprint", UNKNOWN_CLIENT),
        ] {
            self.out.push_str(&format!(
                "{name} ({fingerprint}): {}",
                quic_authority(layout, fingerprint)
            ));
        }
        for file in [layout.clients_json(), layout.grants_json()] {
            self.out.push_str(&format!(
                "== {}\n{}\n",
                file.file_name().unwrap().to_string_lossy(),
                std::fs::read_to_string(&file)
                    .unwrap_or_else(|_| "<absent>".to_string())
                    .trim_end()
            ));
        }
        self.out.push('\n');
    }
}

/// The child of [`the_quic_certificate_map`], run alone so its stderr holds the minter's
/// lines and nothing else's. In the ordinary run (no [`QUIC_MAP_HOME`]) it does nothing.
#[test]
fn the_quic_certificate_map_child() {
    let (Ok(home), Ok(out)) = (std::env::var(QUIC_MAP_HOME), std::env::var(QUIC_MAP_OUT)) else {
        return;
    };
    let layout = quic::Layout::in_config_home(Path::new(&home));
    let read = grants_for("default", Authority::Read).unwrap();
    let write = grants_for("default", Authority::Write).unwrap();
    std::fs::create_dir_all(layout.dir()).unwrap();
    std::fs::write(
        layout.grants_json(),
        serde_json::to_string_pretty(&serde_json::json!({
            "writer": write,
            "machine": read,
            "shared": read,
        }))
        .unwrap(),
    )
    .unwrap();
    // A person (one passkey under `writer`) whose own certificate is enrolled under the same
    // grant in the string form; a machine in the object form; a label-only entry served under
    // `default`. The passkey's key is the test authenticator's, a test fixture.
    std::fs::write(
        layout.clients_json(),
        serde_json::to_string_pretty(&serde_json::json!({
            "people": {
                "XV5fYGFiY2Rl": {"label": "test person", "grants": ["writer"]}
            },
            "passkeys": {
                "dGVzdC1maXh0dXJlLWNyZWRlbnRpYWw": {
                    "person": "urn:iki:gonk:person:id:XV5fYGFiY2Rl",
                    "rp_id": "localhost",
                    "label": "test person",
                    "public_key": "MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEOtOGGpViE5JRa7WT7wVYPtLlhm9ctiYKMBcjf9ibkK_Qlhx-NwdaZ5GjnGH1YpWwK20mVnthXmCqQe4cjoM4jQ",
                    "sign_count": 1,
                    "grants": ["writer"],
                    "grant": "writer"
                }
            },
            "clients": {
                PERSONS_CLIENT: "writer",
                MACHINE_CLIENT: {"grant": "machine", "label": "test machine"},
                LABEL_ONLY_CLIENT: {"label": "test spare"},
            },
            "default": "shared",
        }))
        .unwrap(),
    )
    .unwrap();
    let mint = quic::minter(layout.clone());
    let mut record = MapRecord {
        out: String::new(),
        steps: 0,
    };
    let everyone = [
        PERSONS_CLIENT,
        MACHINE_CLIENT,
        LABEL_ONLY_CLIENT,
        UNKNOWN_CLIENT,
    ];
    record.step(
        "each kind of entry connects for the first time",
        &layout,
        &mint,
        &everyone,
    );
    record.step(
        "and again: no grant changed, so the minter prints nothing",
        &layout,
        &mint,
        &everyone,
    );

    quic::enrol(&layout, "writer", MACHINE_CLIENT, &write, true).unwrap();
    record.step(
        "the machine client is enrolled under `writer` (client add --force)",
        &layout,
        &mint,
        &[MACHINE_CLIENT, MACHINE_CLIENT],
    );

    let mut grants: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(layout.grants_json()).unwrap()).unwrap();
    grants["shared"] = serde_json::json!(write);
    std::fs::write(
        layout.grants_json(),
        serde_json::to_string_pretty(&grants).unwrap(),
    )
    .unwrap();
    record.step(
        "`shared` widens under the same name: the minter prints nothing",
        &layout,
        &mint,
        &[LABEL_ONLY_CLIENT],
    );

    let removed = quic::remove_client(&layout, MACHINE_CLIENT, false).unwrap();
    record.out.push_str(&format!(
        "client remove --fingerprint: bundle {:?}, unenrolled {:?}\n",
        removed.bundle, removed.unenrolled
    ));
    record.step(
        "the machine client is revoked (client remove --fingerprint)",
        &layout,
        &mint,
        &[MACHINE_CLIENT, MACHINE_CLIENT],
    );
    let again = quic::remove_client(&layout, MACHINE_CLIENT, false).unwrap_err();
    record.out.push_str(&format!(
        "client remove --fingerprint again: {}\n\n",
        again.replace(&home, "<home>")
    ));

    quic::enrol(&layout, "machine", MACHINE_CLIENT, &read, false).unwrap();
    record.step(
        "the revoked client is enrolled again: the minter announces it",
        &layout,
        &mint,
        &[MACHINE_CLIENT],
    );
    std::fs::write(out, record.out).unwrap();
}

/// Whether a QUIC caller reaches `urn:iki:gonk:passkey:{op}`: a real connection from an
/// enrolled, minted certificate to the QUIC door gonk serves (`doors::quic_kernel_with` over
/// the hub), asking each way the HTTP door reaches the resource.
fn quic_passkey_calls() -> String {
    use ikigai_core::{ArgRef, Iri, Request, Verb};
    use ikigai_resolve::Resolver;
    let home = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(home.path());
    let (server, _) = quic::server_identity(&layout).unwrap();
    let client = quic::add_client(&layout, "test-machine", None, false).unwrap();
    // Every scope a grant may hold for the ledger, so a refusal is not the grant's.
    quic::enrol(
        &layout,
        "test-machine",
        &client.fingerprint,
        &grants_for("default", Authority::Write).unwrap(),
        false,
    )
    .unwrap();
    let trusted: Vec<String> = quic::trusted_client_certs(&layout)
        .unwrap()
        .into_iter()
        .map(|(_, pem)| pem)
        .collect();
    let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
    let kernel = doors::quic_kernel_with(hub, None, layout.clone());
    let udp = ikigai_quic::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = udp.local_addr().unwrap();
    let identity = ikigai_quic::Identity {
        cert_pem: server.cert_pem.clone(),
        key_pem: server.key_pem,
    };
    let minter = quic::minter(layout.clone());
    std::thread::spawn(move || {
        ikigai_quic::serve_bounded_on(
            kernel,
            udp,
            &identity,
            &trusted,
            minter,
            ikigai_quic::DEFAULT_IDLE_TIMEOUT,
            None,
        )
    });
    let mine = ikigai_quic::Identity {
        cert_pem: std::fs::read_to_string(client.dir.join("client.crt")).unwrap(),
        key_pem: std::fs::read_to_string(client.dir.join("client.key")).unwrap(),
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let resolver = loop {
        if let Ok(c) = ikigai_quic::connect(addr, &mine, &server.cert_pem) {
            break c;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the QUIC door never became ready"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let mut out = String::new();
    for (verb, op, content) in [
        (Verb::Source, "login-options", None),
        (Verb::Sink, "login-options", Some("")),
        (Verb::Sink, "session", Some("not-a-token")),
        (Verb::Sink, "register-options", Some("{}")),
        (Verb::Sink, "logout", Some("not-a-token")),
    ] {
        let iri = format!("urn:iki:gonk:passkey:{op}");
        let mut request = Request::new(verb, Iri::parse(&iri).unwrap());
        if let Some(content) = content {
            request = request.with_arg("content", ArgRef::Inline(content.as_bytes().to_vec()));
        }
        let answer = match resolver.issue(request) {
            Ok((answer, _)) => format!("answered: {:?}", String::from_utf8_lossy(&answer.bytes)),
            Err(e) => format!("{e:?}"),
        };
        out.push_str(&format!("{verb:?} {iri}: {answer}\n"));
    }
    out.replace(&client.fingerprint, "<test-machine fingerprint>")
}

/// Part 1 (ledger #5216): the grants the QUIC certificate map resolves for each kind of client
/// entry, the minter's stderr lines, and whether a QUIC caller reaches the passkey resource.
#[test]
fn the_quic_certificate_map() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().canonicalize().unwrap();
    let out_file = config.join("record.txt");
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "the_quic_certificate_map_child",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(QUIC_MAP_HOME, &config)
        .env(QUIC_MAP_OUT, &out_file)
        .output()
        .expect("run this test binary");
    let stderr = String::from_utf8_lossy(&child.stderr);
    assert!(
        child.status.success(),
        "the child failed:\n{}\n{stderr}",
        String::from_utf8_lossy(&child.stdout)
    );
    let mut out = std::fs::read_to_string(&out_file).unwrap();
    out.push_str("### the minter's stderr\n");
    out.push_str(&stderr.replace(&config.display().to_string(), "<home>"));
    out.push_str("### end\n\n### a QUIC caller and urn:iki:gonk:passkey:{op}\n");
    out.push_str(&quic_passkey_calls());
    assert_snapshot("quic-map.txt", &out);
}

// ---------------------------------------------------------------------------------------------
// Ledger #5216, part 2: onboarding, in process
// ---------------------------------------------------------------------------------------------

#[path = "layers_key/mod.rs"]
mod layers_key;

/// `Onboard::apply` against a real in-process layer host (the published onboarding pair,
/// `tests/fixtures/onboard/`, as `tests/onboard_2009.rs` sets it up), a controller key minted
/// into an in-memory keystore, and nodes whose certificates are made here.
mod onboarding {
    use super::*;
    use futures::executor::block_on;
    use ikigai_core::{
        ArgRef, Capability, Error, Fallback, Iri, Kernel, Representation, Request, Space,
        SystemClock, Verb,
    };
    use ikigai_gonk::layer::Door;
    use ikigai_gonk::onboard::{self, Onboard, Parts};
    use std::collections::HashMap;

    pub const ONB: &str = "https://ikigai-rs.dev/ns/onboard#";
    const KINDS: &str = include_str!("../docs/onboard/kinds.ttl");
    const ONBOARD_PAIR: &[(&str, &str)] = &[
        (
            "layers/enroll.toml",
            include_str!("fixtures/onboard/layers/enroll.toml"),
        ),
        (
            "layers/enroll.shapes.ttl",
            include_str!("fixtures/onboard/layers/enroll.shapes.ttl"),
        ),
        (
            "layers/enroll.context.jsonld",
            include_str!("fixtures/onboard/layers/enroll.context.jsonld"),
        ),
        (
            "layers/grants.toml",
            include_str!("fixtures/onboard/layers/grants.toml"),
        ),
        (
            "layers/grants.shapes.ttl",
            include_str!("fixtures/onboard/layers/grants.shapes.ttl"),
        ),
        (
            "layers/grants.context.jsonld",
            include_str!("fixtures/onboard/layers/grants.context.jsonld"),
        ),
    ];
    /// The controller's clock, fixed: no entitlement here expires.
    const NOW: u64 = 1_800_000_000_000;

    #[derive(Default)]
    pub struct Memory(Mutex<HashMap<String, Vec<u8>>>);

    impl ikigai_secret::Backend for Memory {
        fn get(&self, name: &str) -> ikigai_core::Result<Option<Vec<u8>>> {
            Ok(self.0.lock().unwrap().get(name).cloned())
        }
        fn set(&self, name: &str, value: &[u8]) -> ikigai_core::Result<()> {
            self.0
                .lock()
                .unwrap()
                .insert(name.to_string(), value.to_vec());
            Ok(())
        }
        fn delete(&self, name: &str) -> ikigai_core::Result<()> {
            self.0.lock().unwrap().remove(name);
            Ok(())
        }
    }

    struct AsDoor {
        kernel: Arc<Kernel>,
        capability: Capability,
    }

    impl Door for AsDoor {
        fn call(&self, request: Request) -> Result<Representation, Error> {
            block_on(Kernel::issue(&self.kernel, request, &self.capability))
        }
    }

    pub struct World {
        _edge_config: tempfile::TempDir,
        _edge_state: tempfile::TempDir,
        edge: Arc<Kernel>,
        pub home: tempfile::TempDir,
        pub layout: quic::Layout,
        pub onboard: Arc<Onboard>,
        pub keys: Arc<Memory>,
        pub public: String,
        _hub: Arc<Kernel>,
    }

    pub fn literal(value: &str) -> String {
        oxigraph::model::Literal::new_simple_literal(value).to_string()
    }

    impl World {
        pub fn new() -> World {
            let keys = Arc::new(Memory::default());
            let present: Arc<dyn ikigai_secret::PresenceGate> = Arc::new(|_: &str| Ok(()));
            let public = onboard::generate_key(
                Arc::clone(&keys) as Arc<dyn ikigai_secret::Backend>,
                Some(present),
                onboard::DEFAULT_KEY,
            )
            .unwrap();
            let config = tempfile::tempdir().unwrap();
            let write = |rel: &str, text: &str| {
                let path = config.path().join(rel);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            };
            for (rel, text) in ONBOARD_PAIR {
                write(rel, text);
            }
            write(
                "collabs/onboard.toml",
                "label = \"Onboarding\"\n\n[[mount]]\nlayer = \"enroll\"\nbrian = [\"read\", \"feed\"]\n\n\
                 [[mount]]\nlayer = \"grants\"\nbrian = [\"read\", \"feed\", \"say\"]\n",
            );
            write(
                "participants.ttl",
                "<urn:collab:participant:brian> a <http://xmlns.com/foaf/0.1/Person> .\n",
            );
            write("controller.pub.pem", &public);
            write(
                "layers.toml",
                "[onboard]\ngrants = \"grants\"\ncontroller = \"brian\"\n\
                 controller_key = \"controller.pub.pem\"\ntrust_dir = \"trust\"\ntrust_reload = \"live\"\n",
            );
            let state = tempfile::tempdir().unwrap();
            let key = super::layers_key::state_key(config.path());
            let host =
                ikigai_layers::Host::open(config.path(), state.path(), &key).expect("the host");
            let spaces: Vec<Arc<dyn Space>> = vec![
                Arc::new(ikigai_layers::space(&host)),
                Arc::new(ikigai_shacl::space()),
            ];
            let edge = Arc::new(
                Kernel::with_meta_renderer(
                    Arc::new(Fallback::new(spaces)),
                    Arc::new(ikigai_vocab::TurtleRenderer),
                )
                .with_clock(Arc::new(SystemClock)),
            );
            let home = tempfile::tempdir().unwrap();
            let layout = quic::Layout::in_config_home(home.path());
            let kinds = home.path().join("kinds.ttl");
            std::fs::write(&kinds, KINDS).unwrap();
            let world_edge = Arc::clone(&edge);
            let onboard = Onboard::new(Parts {
                door: Arc::new(AsDoor {
                    kernel: world_edge,
                    capability: controller(),
                }),
                door_authority: "edge.example:4434".to_string(),
                door_server_cert: ikigai_quic::generate().cert_pem,
                lobby: "enroll".to_string(),
                grants: "grants".to_string(),
                keystore: Arc::clone(&keys) as Arc<dyn ikigai_secret::Backend>,
                key: onboard::DEFAULT_KEY.to_string(),
                controller_key: public.clone(),
                kinds,
                gonk_door: onboard::GonkDoor::Default { port: None },
                layout: layout.clone(),
                clock: Arc::new(|| NOW),
            });
            let hub = Arc::new(ikigai_gonk::compose_with(
                DurableStore::in_memory().unwrap(),
                None,
                Vec::new(),
                vec![Arc::new(onboard.space())],
                None,
                None,
                None,
            ));
            onboard.attach(&hub);
            World {
                _edge_config: config,
                _edge_state: state,
                edge,
                home,
                layout,
                onboard,
                keys,
                public,
                _hub: hub,
            }
        }

        fn door(&self, capability: Capability) -> AsDoor {
            AsDoor {
                kernel: Arc::clone(&self.edge),
                capability,
            }
        }

        /// A node's lobby request under `invite` with the proof under `code`: the entry's id.
        pub fn request(&self, cert: &str, fingerprint: &str, invite: &str, code: &str) -> String {
            let turtle = format!(
                "@prefix onb: <{ONB}> .\n<urn:iki:onboard:request:{fingerprint}> a onb:EnrollmentRequest ;\n  \
                 onb:invite <urn:iki:onboard:invite:{invite}> ;\n  onb:certificate {} ;\n  \
                 onb:fingerprint {} ;\n  onb:proof {} .\n",
                literal(cert),
                literal(fingerprint),
                literal(&onboard::proof(code, fingerprint)),
            );
            let answer = self
                .door(
                    ikigai_layers::onboard::lobby_capability("enroll", "edge", fingerprint)
                        .unwrap(),
                )
                .call(
                    Request::new(Verb::Sink, Iri::parse("urn:layer:enroll:say").unwrap())
                        .with_arg("content", ArgRef::Inline(turtle.into_bytes())),
                )
                .expect("the lobby takes a request");
            let text = String::from_utf8(answer.bytes).unwrap();
            let at = text.find("urn:layer:enroll:entry:").expect("an entry");
            text[at + "urn:layer:enroll:entry:".len()..]
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect()
        }

        /// Say `body` on the grants layer as the controller, signed with the controller's key.
        pub fn say_signed(&self, body: &str) -> String {
            let bytes = ikigai_layers::onboard::signing_bytes_of(body, "urn:layer:new").unwrap();
            let pem = ikigai_secret::Backend::get(&*self.keys, onboard::DEFAULT_KEY)
                .unwrap()
                .unwrap();
            let key = ikigai_core::FnEndpoint::new("k", move |_inv| {
                Ok(Representation::new(
                    ikigai_core::ReprType::new("application/x-pem-file"),
                    pem.clone(),
                ))
            })
            .with_description(ikigai_core::Description::new("k").verb(Verb::Source));
            let spaces: Vec<Arc<dyn Space>> = vec![
                Arc::new(ikigai_sign::space()),
                Arc::new(
                    ikigai_core::EndpointSpace::new()
                        .bind(ikigai_core::Exact::new("urn:test:key"), key),
                ),
            ];
            let signer = Kernel::new(Arc::new(Fallback::new(spaces)));
            let request = Request::new(Verb::Source, Iri::parse("urn:sign:sign").unwrap())
                .with_arg("in", ArgRef::Inline(bytes))
                .with_arg("key", ArgRef::Inline(b"urn:test:key".to_vec()));
            let sig = block_on(Kernel::issue(
                &signer,
                request,
                &Capability::scoped(["urn:cap:sign"]),
            ))
            .unwrap();
            let signed = format!(
                "{body}<urn:layer:new> <{ONB}signature> {} .\n",
                literal(&String::from_utf8(sig.bytes).unwrap())
            );
            let answer = self
                .door(controller())
                .call(
                    Request::new(Verb::Sink, Iri::parse("urn:layer:grants:say").unwrap())
                        .with_arg("content", ArgRef::Inline(signed.into_bytes())),
                )
                .expect("the host stores what the controller says");
            String::from_utf8_lossy(&answer.bytes).into_owned()
        }
    }

    fn controller() -> Capability {
        Capability::scoped([
            "urn:cap:layer:read:enroll",
            "urn:cap:layer:feed:enroll",
            "urn:cap:layer:read:grants",
            "urn:cap:layer:feed:grants",
            "urn:cap:layer:say:grants",
            "urn:cap:collab:read:onboard",
        ])
        .with_principal("urn:collab:participant:brian")
        .unwrap()
    }
}

/// A node: a certificate made here.
fn onboard_node() -> (String, String) {
    let cert = ikigai_quic::generate().cert_pem;
    let fingerprint = ikigai_quic::fingerprint_of_pem(&cert).unwrap();
    (cert, fingerprint)
}

/// An entitlement's body as the controller says it, unsigned.
fn entitlement(
    fingerprint: &str,
    name: &str,
    request: &str,
    gonk_grant: &str,
    supersedes: Option<&str>,
) -> String {
    let onb = onboarding::ONB;
    let mut body = format!(
        "<urn:layer:new> <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> <{onb}Entitlement> .\n\
         <urn:layer:new> <{onb}fingerprint> {} .\n\
         <urn:layer:new> <{onb}principal> <urn:collab:participant:{name}> .\n\
         <urn:layer:new> <{onb}request> <urn:layer:enroll:entry:{request}> .\n\
         <urn:layer:new> <{onb}gonkGrant> {} .\n\
         <urn:layer:new> <{onb}layerGrant> <urn:cap:layer:read:grants> .\n",
        onboarding::literal(fingerprint),
        onboarding::literal(gonk_grant),
    );
    if let Some(sup) = supersedes {
        body.push_str(&format!(
            "<urn:layer:new> <https://ikigai-rs.dev/ns#supersedes> <{sup}> .\n"
        ));
    }
    body
}

/// Name each `urn:layer:{layer}:entry:{id}` in `text` by its order of first appearance.
fn name_entries(text: &str, normal: &mut Normal) {
    for layer in ["grants", "enroll"] {
        let prefix = format!("urn:layer:{layer}:entry:");
        let mut rest = text;
        while let Some(at) = rest.find(&prefix) {
            let after = &rest[at + prefix.len()..];
            let id: String = after
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect();
            let k = normal
                .names
                .iter()
                .filter(|(_, n)| n.starts_with(&format!("<{layer} entry")))
                .count()
                + 1;
            normal.name(format!("{prefix}{id}"), format!("<{layer} entry {k}>"));
            rest = &after[id.len()..];
        }
    }
}

/// The child of [`onboarding_through_each_path`]: run alone so its stderr is its own.
#[test]
fn onboarding_through_each_path_child() {
    let Ok(out) = std::env::var(QUIC_MAP_OUT) else {
        return;
    };
    if std::env::var(QUIC_MAP_HOME).as_deref() != Ok("onboarding") {
        return;
    }
    let world = onboarding::World::new();
    let mut normal = Normal::new();
    let home = world.home.path().display().to_string();
    normal.name(home.clone(), "<gonk home>");
    normal.name(world.public.trim().to_string(), "<controller public key>");
    let mut record = String::new();
    let mut steps = 0;
    let mut step =
        |title: &str, said: &str, status: &onboard_status::Status, normal: &mut Normal| {
            steps += 1;
            eprintln!("### step {steps}: {title}");
            // `enrolled` follows the fingerprints' order (a map keyed by them), and the
            // fingerprints are made fresh each run: sorted here by bundle, the only reordering.
            let mut json = status.json();
            if let Some(enrolled) = json["enrolled"].as_array_mut() {
                enrolled.sort_by(|a, b| a["bundle"].as_str().cmp(&b["bundle"].as_str()));
            }
            let json = serde_json::to_string_pretty(&json).unwrap();
            name_entries(&json, normal);
            name_entries(said, normal);
            record.push_str(&format!("### step {steps}: {title}\n"));
            if !said.is_empty() {
                record.push_str(&normal.apply(said));
                record.push('\n');
            }
            record.push_str("status:\n");
            record.push_str(&normal.apply(&json));
            record.push('\n');
            record.push_str(&tree(world.layout.dir(), normal));
            record.push('\n');
        };

    // The enrollment itself: invite, the node's request, approve (which applies).
    let minted = world
        .onboard
        .invite("mini", &["worker".to_string()])
        .unwrap();
    normal.name(minted.invite.id.clone(), "<invite mini>");
    normal.name(minted.code.clone(), "<code mini>");
    let (cert, mini) = onboard_node();
    normal.name(mini.clone(), "<fingerprint mini>");
    normal.name(mini[..quic::FINGERPRINT_SHOWN].to_string(), "<short mini>");
    let id = world.request(&cert, &mini, &minted.invite.id, &minted.code);
    let (said, status) = world.onboard.approve(&id).unwrap();
    step(
        "enroll: mini is approved and applied",
        &said,
        &status,
        &mut normal,
    );

    let status = world.onboard.apply();
    step("apply again: in force, unchanged", "", &status, &mut normal);

    // The enrollment refusal: a signed entitlement for a requested certificate whose gonk
    // grant gonk cannot map, so `enroll` refuses it.
    let (bad_cert, bad) = onboard_node();
    normal.name(bad.clone(), "<fingerprint bad>");
    normal.name(bad[..quic::FINGERPRINT_SHOWN].to_string(), "<short bad>");
    let bad_invite = world
        .onboard
        .invite("bad", &["worker".to_string()])
        .unwrap();
    normal.name(bad_invite.invite.id.clone(), "<invite bad>");
    let bad_id = world.request(&bad_cert, &bad, &bad_invite.invite.id, &bad_invite.code);
    let said = world.say_signed(&entitlement(
        &bad,
        "bad",
        &bad_id,
        "default=everything",
        None,
    ));
    let status = world.onboard.apply();
    step(
        "enroll refused: a gonk grant gonk cannot map",
        &said,
        &status,
        &mut normal,
    );

    // A rotated fingerprint: the bundle `onb-rot` already holds an enrolled certificate (a
    // node onboarded before under that name, or made by hand), and `rot` is approved under a
    // new one, so `enroll` replaces the bundle's certificate and unenrolls the one it held.
    let old = quic::add_client(&world.layout, "onb-rot", None, false).unwrap();
    normal.name(old.fingerprint.clone(), "<fingerprint rot before>");
    normal.name(
        old.fingerprint[..quic::FINGERPRINT_SHOWN].to_string(),
        "<short rot before>",
    );
    quic::enrol(
        &world.layout,
        "onb-rot",
        &old.fingerprint,
        &grants_for("default", Authority::Read).unwrap(),
        false,
    )
    .unwrap();
    let (new_cert, rotated) = onboard_node();
    normal.name(rotated.clone(), "<fingerprint rot>");
    normal.name(
        rotated[..quic::FINGERPRINT_SHOWN].to_string(),
        "<short rot>",
    );
    let new_invite = world
        .onboard
        .invite("rot", &["worker".to_string()])
        .unwrap();
    normal.name(new_invite.invite.id.clone(), "<invite rot>");
    normal.name(new_invite.code.clone(), "<code rot>");
    let new_id = world.request(&new_cert, &rotated, &new_invite.invite.id, &new_invite.code);
    let (said, status) = world.onboard.approve(&new_id).unwrap();
    step(
        "enroll: rot's bundle held another certificate, which is unenrolled",
        &said,
        &status,
        &mut normal,
    );

    // Unenroll: revoke mini.
    let (said, status) = world.onboard.revoke("mini").unwrap();
    step("unenroll: mini is revoked", &said, &status, &mut normal);

    // The unenroll refusal: revoke again.
    let again = world.onboard.revoke("mini").unwrap_err();
    record.push_str(&format!(
        "revoke mini again: {}\n",
        normal.apply(&format!("{again:?}"))
    ));
    let names = serde_json::to_string(&normal.names).unwrap();
    std::fs::write(format!("{out}.names"), names).unwrap();
    std::fs::write(out, record).unwrap();
}

mod onboard_status {
    pub use ikigai_gonk::onboard::Status;
}

/// Part 2 (ledger #5216): `Onboard::apply` through each path, with the files and stderr.
#[test]
fn onboarding_through_each_path() {
    let home = tempfile::tempdir().unwrap();
    let out_file = home.path().join("record.txt");
    let start = identity::now_seconds();
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "onboarding_through_each_path_child",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(QUIC_MAP_HOME, "onboarding")
        .env(QUIC_MAP_OUT, &out_file)
        .output()
        .expect("run this test binary");
    let stderr = String::from_utf8_lossy(&child.stderr);
    assert!(
        child.status.success(),
        "the child failed:\n{}\n{stderr}",
        String::from_utf8_lossy(&child.stdout)
    );
    let mut out = std::fs::read_to_string(&out_file).unwrap();
    out.push_str("### the child's stderr\n");
    let mut entries = Normal::since(start);
    name_entries(&stderr, &mut entries);
    // The child's own names: fingerprints, invites and codes.
    let names = std::fs::read_to_string(format!("{}.names", out_file.display())).unwrap();
    let names: Vec<(String, String)> = serde_json::from_str(&names).unwrap();
    for (value, name) in names {
        if !name.contains(" entry ") {
            entries.name(value, name);
        }
    }
    entries
        .names
        .sort_by_key(|(v, _)| std::cmp::Reverse(v.len()));
    let stderr = entries
        .names
        .iter()
        .fold(stderr.into_owned(), |text, (value, name)| {
            text.replace(value.as_str(), name)
        });
    out.push_str(&stderr_normal(&stderr, start));
    out.push_str("### end\n");
    assert_snapshot("onboarding.txt", &out);
}
