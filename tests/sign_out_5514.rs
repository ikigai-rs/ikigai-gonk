//! Ledger [#5514](http://localhost:1062/l/default/item/5514): two sign-outs that answered
//! `{"signedOut":true}` while a session was still alive.
//!
//! 1. `gonk/sessions.json` cannot be written (a read-only folder, a full disk, or a file that
//!    could not be read at start): the sessions end in memory only, and a restart brings them
//!    back. The answer now says so (`notSaved`, `signedOut: false`, and a `message`), with
//!    the same status and cleared cookie as `otherPasskeysUnchecked` (ledger #5500):
//!    [`logout_that_cannot_be_saved_says_so`], [`logout_all_that_cannot_be_saved_says_so`],
//!    [`a_sessions_file_unreadable_at_start_says_so_too`].
//! 2. The browser sends two `gonk_session` cookies: the door uses neither, so nothing ends.
//!    The answer now says so (`severalCookies`, `signedOut: false`, and a `message`), clears
//!    gonk's cookie, and ends neither session: [`two_session_cookies_sign_nothing_out`].
//!
//! `ikigai-gonk passkey logout` already told the truth in case 1:
//! [`the_command_lines_sign_out_survives_a_restart`]. The page says the sentence:
//! [`the_page_says_the_sentence`].

mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{Authenticator, ProofKey};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::{self, Passkeys, Purpose};
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_store::DurableStore;
use serde_json::{json, Value};

/// A gonk's HTTP door on a fresh port, over the config home `config`: a "restart" is a second
/// one on the same folder, which reads `gonk/sessions.json` as a new process does.
struct Server {
    addr: SocketAddr,
    layout: quic::Layout,
    passkeys: Arc<Passkeys>,
}

impl Server {
    fn start(config: &Path) -> Server {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let layout = quic::Layout::in_config_home(config);
        let passkeys = Arc::new(Passkeys::new(layout.clone(), addr.port()));
        let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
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
        let served = http;
        std::thread::spawn(move || {
            runtime.block_on(ikigai_web::serve_with_listener(
                served,
                doors::http_cap(door.clone()),
                listener,
                doors::edge_config(door),
            ))
        });
        Server {
            addr,
            layout,
            passkeys,
        }
    }

    /// One request: `(status, head lines after the status line, body)`.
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

    /// A same-origin POST as the page makes one, with the cookie of `token` if any.
    fn post(&self, path: &str, token: Option<&str>, body: &str) -> (u16, Vec<String>, String) {
        self.send("POST", path, token, body)
    }

    /// [`Server::post`] with any `method`.
    fn send(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: &str,
    ) -> (u16, Vec<String>, String) {
        let port = self.addr.port();
        self.raw(&format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n\
             Content-Type: application/json\r\nOrigin: http://localhost:{port}\r\n\
             Sec-Fetch-Site: same-origin\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            cookie(token),
            body.len()
        ))
    }

    /// A same-origin GET, with the cookie of `token` if any.
    fn get(&self, path: &str, token: Option<&str>) -> (u16, Vec<String>, String) {
        let port = self.addr.port();
        self.raw(&format!(
            "GET {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n\
             {}Connection: close\r\n\r\n",
            cookie(token)
        ))
    }

    /// What `GET /auth/session` answers the cookie of `token`: `{}` for no live session.
    fn session(&self, token: &str) -> Value {
        let (status, _, body) = self.get("/auth/session", Some(token));
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap()
    }

    fn sessions_on_disk(&self) -> usize {
        let text = std::fs::read_to_string(self.layout.sessions_json()).unwrap();
        serde_json::from_str::<Value>(&text).unwrap()["sessions"]
            .as_object()
            .map_or(0, |s| s.len())
    }
}

fn cookie(token: Option<&str>) -> String {
    token.map_or(String::new(), |t| {
        format!("Cookie: {}={t}\r\n", identity::SESSION_COOKIE)
    })
}

fn clears_cookie(headers: &[String]) -> bool {
    headers.iter().any(|h| {
        h.to_ascii_lowercase().starts_with("set-cookie:")
            && h.contains(&format!("{}=;", identity::SESSION_COOKIE))
            && h.contains("Max-Age=0")
    })
}

/// One person: `laptop` (signed in twice) and `phone` (once), both under the writer grant.
struct Person {
    laptop: [String; 2],
    phone: String,
}

fn sign_in(server: &Server, auth: &Authenticator, count: u32) -> String {
    let now = identity::now_seconds();
    let c = server.passkeys.challenge(Purpose::Login, now).unwrap();
    let mut body: Value =
        serde_json::from_str(&auth.login_body(&c, server.passkeys.origin(), count)).unwrap();
    body["proofKey"] = ProofKey::new().public().into();
    server
        .passkeys
        .login(body.to_string().as_bytes(), now)
        .expect("signs in")
        .0
}

fn one_person(server: &Server) -> Person {
    let now = identity::now_seconds();
    let (laptop, phone) = (
        Authenticator::named("laptop"),
        Authenticator::named("phone"),
    );
    let enroll = |auth: &Authenticator, code: &str| {
        let c = server.passkeys.challenge(Purpose::Register, now).unwrap();
        server
            .passkeys
            .register(
                auth.register_body_labeled(&c, code, server.passkeys.origin(), &auth.label())
                    .as_bytes(),
                now,
            )
            .expect("enrolls")
    };
    let scopes = grants_for("default", Authority::Write).unwrap();
    let code = identity::invite(&server.layout, "writer", &scopes, false, 30, now).unwrap();
    let first = enroll(&laptop, &code);
    let (code, _, _) = identity::invite_person(&server.layout, &first.person, 30, now).unwrap();
    assert_eq!(enroll(&phone, &code).person, first.person, "one person");
    Person {
        laptop: [sign_in(server, &laptop, 1), sign_in(server, &laptop, 2)],
        phone: sign_in(server, &phone, 1),
    }
}

/// Makes `gonk/` read-only, and writable again when dropped. `None` as root, who writes
/// into a read-only folder anyway.
struct ReadOnly(PathBuf);

impl ReadOnly {
    fn new(layout: &quic::Layout) -> Option<ReadOnly> {
        use std::os::unix::fs::PermissionsExt;
        let dir = layout.sessions_json().parent().unwrap().to_path_buf();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        let probe = dir.join(".probe");
        if std::fs::write(&probe, "").is_ok() {
            let _ = std::fs::remove_file(&probe);
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
            eprintln!("skipped: a read-only folder cannot be tested as root");
            return None;
        }
        Some(ReadOnly(dir))
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}

/// The answer of a sign-out whose sessions ended in memory only.
fn assert_not_saved(status: u16, headers: &[String], body: &str) -> Value {
    assert_eq!(status, 200, "{body}");
    assert!(clears_cookie(headers), "{headers:?}");
    let answer: Value = serde_json::from_str(body).unwrap();
    assert_eq!(answer["signedOut"], json!(false), "{answer}");
    assert_eq!(answer["notSaved"], json!(true), "{answer}");
    let message = answer["message"].as_str().unwrap();
    assert!(message.contains("could not be saved"), "{message}");
    assert!(message.contains("restarts"), "{message}");
    answer
}

fn sign_out_unsaved(path: &str) -> Option<Value> {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(dir.path());
    let person = one_person(&server);
    let answer = {
        let _read_only = ReadOnly::new(&server.layout)?;
        let (status, headers, body) = server.post(path, Some(&person.laptop[0]), "");
        let answer = assert_not_saved(status, &headers, &body);
        // Ended now, in memory: the person's sessions on this server read as nobody.
        assert_eq!(server.session(&person.laptop[0]), json!({}));
        assert_eq!(server.session(&person.phone), json!({}));
        answer
    };
    // What the sentence warns of: a restart before the file is written brings them back.
    let again = Server::start(dir.path());
    assert_ne!(again.session(&person.laptop[0]), json!({}), "restored");
    Some(answer)
}

#[test]
fn logout_that_cannot_be_saved_says_so() {
    sign_out_unsaved("/auth/logout");
}

#[test]
fn logout_all_that_cannot_be_saved_says_so() {
    if let Some(answer) = sign_out_unsaved("/auth/logout-all") {
        assert_eq!(answer["sessions"], json!(3), "{answer}");
    }
}

/// `gonk/sessions.json` is a folder: it cannot be read at start, nor written over.
#[test]
fn a_sessions_file_unreadable_at_start_says_so_too() {
    let dir = tempfile::tempdir().unwrap();
    let first = Server::start(dir.path());
    one_person(&first);
    let sessions = first.layout.sessions_json();
    std::fs::remove_file(&sessions).unwrap();
    std::fs::create_dir(&sessions).unwrap();
    std::fs::write(sessions.join("keep"), "").unwrap();
    let server = Server::start(dir.path());
    let token = sign_in(&server, &Authenticator::named("laptop"), 3);
    assert_ne!(server.session(&token), json!({}), "signed in");
    let (status, headers, body) = server.post("/auth/logout", Some(&token), "");
    assert_not_saved(status, &headers, &body);
    assert_eq!(server.session(&token), json!({}));
}

/// `gonk/sessions.json` could not be read at start and can be repaired: a sign-out with a
/// cookie from before names no session here, and that session is back once the file is
/// repaired and gonk restarts. Once the file is written, the old cookie is truly ended.
#[test]
fn an_old_cookie_after_an_unreadable_start_says_so_too() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let first = Server::start(dir.path());
    let person = one_person(&first);
    let sessions = first.layout.sessions_json();
    let mode = |bits| std::fs::set_permissions(&sessions, std::fs::Permissions::from_mode(bits));
    mode(0o000).unwrap();
    if std::fs::read(&sessions).is_ok() {
        eprintln!("skipped: an unreadable file cannot be tested as root");
        return;
    }
    let server = Server::start(dir.path());
    let (status, headers, body) = server.post("/auth/logout", Some(&person.laptop[0]), "");
    assert_not_saved(status, &headers, &body);
    mode(0o600).unwrap();
    let repaired = Server::start(dir.path());
    assert_ne!(repaired.session(&person.laptop[0]), json!({}), "restored");

    mode(0o000).unwrap();
    let server = Server::start(dir.path());
    let token = sign_in(&server, &Authenticator::named("laptop"), 3);
    let (status, _, body) = server.post("/auth/logout", Some(&token), "");
    assert_eq!(status, 200, "{body}");
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(answer["signedOut"], json!(true), "{answer}");
    let again = Server::start(dir.path());
    assert_eq!(again.session(&person.laptop[0]), json!({}), "ended");
}

/// Two `gonk_session` cookies, `a` and `b`, in one `Cookie` header.
fn post_two_cookies(server: &Server, path: &str, a: &str, b: &str) -> (u16, Vec<String>, String) {
    let port = server.addr.port();
    server.raw(&format!(
        "POST {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n\
         Content-Type: application/json\r\nOrigin: http://localhost:{port}\r\n\
         Sec-Fetch-Site: same-origin\r\nCookie: {c}={a}; {c}={b}\r\nContent-Length: 0\r\n\
         Connection: close\r\n\r\n",
        c = identity::SESSION_COOKIE
    ))
}

#[test]
fn two_session_cookies_sign_nothing_out() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(dir.path());
    let person = one_person(&server);
    for path in [
        "/auth/logout",
        "/auth/logout-all",
        "/iki/gonk/passkey/logout",
        "/iki/gonk/passkey:logout",
    ] {
        let (status, headers, body) =
            post_two_cookies(&server, path, &person.laptop[0], &person.phone);
        assert_eq!(status, 200, "{path}: {body}");
        assert!(clears_cookie(&headers), "{path}: {headers:?}");
        let answer: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(answer["signedOut"], json!(false), "{path}: {answer}");
        assert_eq!(answer["severalCookies"], json!(true), "{path}: {answer}");
        let message = answer["message"].as_str().unwrap();
        assert!(message.contains("more than one"), "{message}");
        assert!(message.contains("Sign in again"), "{message}");
        // Neither session ended, nor any other.
        for token in [&person.laptop[0], &person.laptop[1], &person.phone] {
            assert_ne!(server.session(token), json!({}), "{path}");
        }
        assert_eq!(server.sessions_on_disk(), 3, "{path}");
    }
}

/// `ikigai-gonk passkey logout` (what [`identity::end_sessions`] does) already tells the truth
/// with the folder read-only: its line in `passkeys.log` ends the sessions on the running
/// server, and again after a restart, which reads the log from where the saved file left off.
#[test]
fn the_command_lines_sign_out_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(dir.path());
    let person = one_person(&server);
    // The log is there already, as it is once anything was revoked or signed out: appending
    // to it needs no write to the folder.
    let log = identity::audit_log(&server.layout);
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .unwrap();
    {
        let Some(_read_only) = ReadOnly::new(&server.layout) else {
            return;
        };
        let label = Authenticator::named("laptop").label();
        identity::end_sessions(&server.layout, identity::Which::Label(&label), 0)
            .expect("the line is written");
        assert_eq!(server.session(&person.laptop[0]), json!({}));
        assert!(server.passkeys.sessions_unsaved(), "not saved");
    }
    let again = Server::start(dir.path());
    assert_eq!(again.session(&person.laptop[0]), json!({}), "still ended");
    assert_eq!(again.session(&person.laptop[1]), json!({}), "still ended");
    assert_ne!(again.session(&person.phone), json!({}), "another passkey's");
}

/// The page never says a `signedOut: false` answer as signed out: it says the server's
/// sentence, as an alert, after it reloads.
#[test]
fn the_page_says_the_sentence() {
    let js = include_str!("../web/gonk.js");
    assert!(js.contains("done.signedOut === false"), "branch");
    assert!(js.contains("later(done.message"), "sentence");
}
