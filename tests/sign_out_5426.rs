//! Ledger [#5426](http://localhost:1062/l/default/item/5426): a sign-out over HTTP while
//! `gonk/clients.json` cannot be read. The cookie then resolves to nobody, so the door named
//! no person, and `/auth/logout` answered `{"signedOut":true}` and cleared the cookie while it
//! ended nothing: the session stayed in `gonk/sessions.json`, and the same token signed in
//! again once the file was readable.
//!
//! Now the door hands the passkey resource the KEY of the cookie's session (its SHA-256, never
//! the token) on a sign-out alone, and the resource ends every session of the passkey that
//! session belongs to. The person's other passkeys cannot be listed in that state, so the
//! answer says so (`otherPasskeysUnchecked`), and their sessions stay live.
//!
//! One person with two passkeys, `laptop` (two sessions) and `phone` (one session):
//! - [`logout_with_clients_json_not_json`], [`logout_with_clients_json_denied`]
//! - [`logout_all_with_clients_json_not_json`], [`logout_all_with_clients_json_denied`]
//! - [`logout_after_a_restart_on_the_same_folder`]
//! - [`a_cookie_that_names_no_session_is_still_signed_out`]
//! - [`the_cookie_reads_as_nobody_anywhere_else`]
//!
//! Ledger [#5500](http://localhost:1062/l/default/item/5500): the resource's own address,
//! `POST /iki/gonk/passkey/logout`, was left out: it still answered `signedOut` and ended
//! nothing. It now takes the same path through the same code:
//! - [`logout_at_the_resources_own_address_not_json`],
//!   [`logout_at_the_resources_own_address_denied`],
//!   [`logout_at_the_resources_own_address_after_a_restart`]
//! - [`logout_at_the_resources_own_address_with_the_file_readable`]
//! - [`logout_at_the_resources_own_address_that_ends_nothing_is_refused`]
//! - [`logout_all_at_the_resources_own_address_ends_nothing_either_way`]
//!
//! The first round of #5500 still compared the path's text and wanted `POST`, so `PUT` (the
//! edge writes with it too), doubled slashes and colons reached the same resource and still
//! ended nothing: the door now decides by the resource the request names, as the router does.
//! - [`every_spelling_of_a_sign_out_ends_the_session_or_is_refused`]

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
    /// The kernel the listener serves, and the door's capability function: what a request
    /// reaches the passkey resource with, for a step a test must place between the two.
    http: Arc<ikigai_core::Kernel>,
    cap: ikigai_web::CapFn,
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
        let cap = doors::http_cap(door.clone());
        let served = Arc::clone(&http);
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
            http,
            cap,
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

/// The two ways `clients.json` cannot be read.
#[derive(Clone, Copy, Debug)]
enum Unreadable {
    NotJson,
    Denied,
}

/// Makes `clients.json` unreadable `how`, and gives it back as it was when dropped.
struct Broken {
    path: PathBuf,
    good: String,
}

impl Broken {
    /// `None` when `how` cannot make the file unreadable here: permission denied, as root.
    fn new(layout: &quic::Layout, how: Unreadable) -> Option<Broken> {
        let path = layout.clients_json();
        let good = std::fs::read_to_string(&path).unwrap();
        match how {
            Unreadable::NotJson => std::fs::write(&path, "not json\n").unwrap(),
            Unreadable::Denied => {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
                if std::fs::read(&path).is_ok() {
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                        .unwrap();
                    eprintln!(
                        "skipped: permission denied cannot be tested as root, who reads \
                         clients.json at mode 000"
                    );
                    return None;
                }
            }
        }
        Some(Broken { path, good })
    }
}

impl Drop for Broken {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(&self.path, &self.good).unwrap();
    }
}

/// What a sign-out answers with the file unreadable: both of the laptop's sessions ended,
/// the phone's still live, the answer saying the other passkeys were not checked, and the
/// cookie cleared. `restart` signs out on a second server over the same folder, and checks on
/// a third.
fn sign_out_unreadable(op: &str, how: Unreadable, restart: bool) {
    sign_out_unreadable_at(&format!("/auth/{op}"), how, restart);
}

/// [`sign_out_unreadable`] at `path`: `/auth/{op}`, or the resource's own address
/// `/iki/gonk/passkey/logout` (ledger #5500).
fn sign_out_unreadable_at(path: &str, how: Unreadable, restart: bool) {
    let op = path.trim_end_matches('/').rsplit('/').next().unwrap();
    let home = tempfile::tempdir().unwrap();
    let config = home.path().canonicalize().unwrap();
    let mut server = Server::start(&config);
    let person = one_person(&server);
    assert_eq!(server.sessions_on_disk(), 3);
    if restart {
        server = Server::start(&config);
    }
    {
        let Some(_broken) = Broken::new(&server.layout, how) else {
            return;
        };
        let (status, headers, body) = server.post(path, Some(&person.laptop[0]), "");
        assert_eq!(status, 200, "{path} with clients.json {how:?}: {body}");
        let answer: Value = serde_json::from_str(&body).unwrap();
        let mut expected = json!({ "signedOut": true, "otherPasskeysUnchecked": true });
        if op == "logout-all" {
            expected["sessions"] = json!(2);
        }
        assert_eq!(answer, expected, "{path} with clients.json {how:?}");
        assert!(
            clears_cookie(&headers),
            "the cookie is cleared: {headers:?}"
        );
        assert_eq!(
            server.sessions_on_disk(),
            1,
            "both of the laptop's sessions are ended on disk, the phone's is not"
        );
    }
    if restart {
        server = Server::start(&config);
    }
    for token in &person.laptop {
        assert_eq!(
            server.session(token),
            json!({}),
            "a session of the laptop's passkey is refused once the file is readable"
        );
    }
    assert_eq!(
        server.session(&person.phone)["label"],
        Authenticator::named("phone").label(),
        "the phone's session was not ended, as the answer said"
    );
}

#[test]
fn logout_with_clients_json_not_json() {
    sign_out_unreadable("logout", Unreadable::NotJson, false);
}

#[test]
fn logout_with_clients_json_denied() {
    sign_out_unreadable("logout", Unreadable::Denied, false);
}

#[test]
fn logout_all_with_clients_json_not_json() {
    sign_out_unreadable("logout-all", Unreadable::NotJson, false);
}

#[test]
fn logout_all_with_clients_json_denied() {
    sign_out_unreadable("logout-all", Unreadable::Denied, false);
}

#[test]
fn logout_after_a_restart_on_the_same_folder() {
    for op in ["logout", "logout-all"] {
        for how in [Unreadable::NotJson, Unreadable::Denied] {
            sign_out_unreadable(op, how, true);
        }
    }
}

/// Signing out twice is still signed out, and a cookie that names no session at all is too:
/// `{"signedOut":true}` as before, with no word about other passkeys, and the cookie cleared.
#[test]
fn a_cookie_that_names_no_session_is_still_signed_out() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().canonicalize().unwrap();
    let server = Server::start(&config);
    let person = one_person(&server);
    let _broken = Broken::new(&server.layout, Unreadable::NotJson).unwrap();
    let (status, _, body) = server.post("/auth/logout", Some(&person.laptop[0]), "");
    assert_eq!(status, 200, "{body}");
    for token in [
        person.laptop[0].as_str(),
        person.laptop[1].as_str(),
        "nobody",
    ] {
        let (status, headers, body) = server.post("/auth/logout", Some(token), "");
        assert_eq!(
            (status, body.as_str()),
            (200, r#"{"signedOut":true}"#),
            "{token}"
        );
        assert!(clears_cookie(&headers), "{headers:?}");
    }
    let (status, _, body) = server.post("/auth/logout-all", Some("nobody"), "");
    assert_eq!(
        status, 404,
        "logout-all with no session is as before: {body}"
    );
    assert_eq!(
        server.sessions_on_disk(),
        1,
        "the phone's session is untouched"
    );
}

/// The cookie's session reaches the sign-out and nothing else: with `clients.json`
/// unreadable, every other route answers the cookie exactly as it answers no cookie at all.
#[test]
fn the_cookie_reads_as_nobody_anywhere_else() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().canonicalize().unwrap();
    let server = Server::start(&config);
    let person = one_person(&server);
    for how in [Unreadable::NotJson, Unreadable::Denied] {
        let Some(_broken) = Broken::new(&server.layout, how) else {
            continue;
        };
        let token = Some(person.laptop[0].as_str());
        let item = json!({ "ledger": "default", "title": "written while unreadable" }).to_string();
        for (what, with, without) in [
            (
                "GET /auth/session",
                server.get("/auth/session", token),
                server.get("/auth/session", None),
            ),
            (
                "POST /auth/session",
                server.post("/auth/session", token, ""),
                server.post("/auth/session", None, ""),
            ),
            // ★ Ledger #5500: the resource's own address, but for its `logout`.
            (
                "GET /iki/gonk/passkey/session",
                server.get("/iki/gonk/passkey/session", token),
                server.get("/iki/gonk/passkey/session", None),
            ),
            (
                "POST /iki/gonk/passkey/session",
                server.post("/iki/gonk/passkey/session", token, ""),
                server.post("/iki/gonk/passkey/session", None, ""),
            ),
            (
                "POST /iki/gonk/passkey/logout-all",
                server.post("/iki/gonk/passkey/logout-all", token, ""),
                server.post("/iki/gonk/passkey/logout-all", None, ""),
            ),
            (
                "POST /auth/reassert-options",
                server.post("/auth/reassert-options", token, "{}"),
                server.post("/auth/reassert-options", None, "{}"),
            ),
            (
                "a ledger read",
                server.get("/l/default", token),
                server.get("/l/default", None),
            ),
            (
                "a ledger write",
                server.post("/iki/ledger/append", token, &item),
                server.post("/iki/ledger/append", None, &item),
            ),
        ] {
            assert_eq!(
                (with.0, &with.2),
                (without.0, &without.2),
                "{what} with clients.json {how:?}: the cookie reads as no cookie"
            );
            if what.starts_with("GET ") && what.ends_with("/session") {
                assert_eq!(with.2, "{}", "no session is answered");
            } else {
                assert!(
                    !(200..300).contains(&with.0),
                    "{what} is refused to nobody: {} {}",
                    with.0,
                    with.2
                );
            }
            assert!(
                !with.2.contains(person.laptop[0].as_str()),
                "{what} never names the token"
            );
        }
        assert_eq!(
            server.sessions_on_disk(),
            3,
            "nothing ended but by a sign-out"
        );
    }
    assert_eq!(
        server.session(&person.laptop[0])["label"],
        Authenticator::named("laptop").label(),
        "the session is live again once the file is readable"
    );
}

/// A gonk that STARTS while `clients.json` cannot be read ends the same sessions, and they stay
/// ended for the next one.
#[test]
fn a_server_started_while_the_file_is_unreadable_signs_out_too() {
    for how in [Unreadable::NotJson, Unreadable::Denied] {
        let home = tempfile::tempdir().unwrap();
        let config = home.path().canonicalize().unwrap();
        let person = one_person(&Server::start(&config));
        {
            let server = Server::start(&config);
            let Some(_broken) = Broken::new(&server.layout, how) else {
                continue;
            };
            let server = Server::start(&config);
            let (status, _, body) = server.post("/auth/logout", Some(&person.laptop[0]), "");
            assert_eq!(status, 200, "{how:?}: {body}");
            assert_eq!(server.sessions_on_disk(), 1, "{how:?}: only the phone's");
        }
        let server = Server::start(&config);
        assert_eq!(server.session(&person.laptop[1]), json!({}), "{how:?}");
    }
}

/// `gonk/grants.json` unreadable resolves the cookie to nobody too. The person's passkeys can
/// be listed then, so every session of the person ends, as on any other day.
#[test]
fn an_unreadable_grants_file_ends_every_session_of_the_person() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().canonicalize().unwrap();
    let server = Server::start(&config);
    let person = one_person(&server);
    std::fs::write(server.layout.grants_json(), "not json\n").unwrap();
    let (status, _, body) = server.post("/auth/logout", Some(&person.laptop[0]), "");
    assert_eq!((status, body.as_str()), (200, r#"{"signedOut":true}"#));
    assert_eq!(server.sessions_on_disk(), 0, "the phone's session as well");
}

/// `/auth/logout/` is served as `/auth/logout` is, so it ends the same sessions.
#[test]
fn a_trailing_slash_signs_out_too() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().canonicalize().unwrap();
    let server = Server::start(&config);
    let person = one_person(&server);
    let _broken = Broken::new(&server.layout, Unreadable::NotJson).unwrap();
    let (status, _, body) = server.post("/auth/logout/", Some(&person.laptop[0]), "");
    assert_eq!(status, 200, "{body}");
    assert_eq!(server.sessions_on_disk(), 1, "both of the laptop's ended");
}

#[test]
fn logout_at_the_resources_own_address_not_json() {
    sign_out_unreadable_at("/iki/gonk/passkey/logout", Unreadable::NotJson, false);
    sign_out_unreadable_at("/iki/gonk/passkey/logout/", Unreadable::NotJson, false);
}

#[test]
fn logout_at_the_resources_own_address_denied() {
    sign_out_unreadable_at("/iki/gonk/passkey/logout", Unreadable::Denied, false);
}

#[test]
fn logout_at_the_resources_own_address_after_a_restart() {
    for how in [Unreadable::NotJson, Unreadable::Denied] {
        sign_out_unreadable_at("/iki/gonk/passkey/logout", how, true);
    }
}

/// With the file readable the resource's own address signs the PERSON out, on every device,
/// as it did before, and says nothing about other passkeys.
#[test]
fn logout_at_the_resources_own_address_with_the_file_readable() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().canonicalize().unwrap();
    let server = Server::start(&config);
    let person = one_person(&server);
    let (status, headers, body) =
        server.post("/iki/gonk/passkey/logout", Some(&person.laptop[0]), "");
    assert_eq!((status, body.as_str()), (200, r#"{"signedOut":true}"#));
    assert!(clears_cookie(&headers), "{headers:?}");
    assert_eq!(server.sessions_on_disk(), 0, "the phone's session as well");
    for token in [&person.laptop[0], &person.laptop[1], &person.phone] {
        assert_eq!(server.session(token), json!({}));
    }
}

/// A sign-out at the resource's own address that can end no session is refused, and the
/// cookie is kept for the retry. The door read `clients.json` (the cookie resolved to the
/// person, and this address names no session), and the resource then could not: the file
/// went between the two. The capability is the door's own, for this request, issued on the
/// kernel the listener serves, so the test can stand between them.
#[test]
fn logout_at_the_resources_own_address_that_ends_nothing_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().canonicalize().unwrap();
    let server = Server::start(&config);
    let person = one_person(&server);
    let request = ikigai_web::HttpRequest {
        method: "POST".to_string(),
        path: "/iki/gonk/passkey/logout".to_string(),
        raw_target: "/iki/gonk/passkey/logout".to_string(),
        query: Vec::new(),
        headers: vec![
            (
                "host".to_string(),
                format!("localhost:{}", server.addr.port()),
            ),
            (
                "origin".to_string(),
                format!("http://localhost:{}", server.addr.port()),
            ),
            ("sec-fetch-site".to_string(), "same-origin".to_string()),
            (
                "cookie".to_string(),
                format!("{}={}", identity::SESSION_COOKIE, person.laptop[0]),
            ),
        ],
        body: Vec::new(),
        peer: Some(std::net::Ipv4Addr::LOCALHOST.into()),
    };
    let capability = (server.cap)(&request);
    assert!(
        capability.principal().is_some(),
        "the door resolved the cookie while the file was readable"
    );
    assert_eq!(
        doors::sign_out_key(&capability),
        None,
        "and named no session"
    );
    for how in [Unreadable::NotJson, Unreadable::Denied] {
        let Some(_broken) = Broken::new(&server.layout, how) else {
            continue;
        };
        let issued = futures::executor::block_on(
            server.http.issue(
                ikigai_core::Request::new(
                    ikigai_core::Verb::Sink,
                    ikigai_core::Iri::parse("urn:iki:gonk:passkey:logout").unwrap(),
                )
                .with_arg("content", ikigai_core::ArgRef::Inline(Vec::new())),
                &capability,
            ),
        );
        // An error carries no `Set-Cookie`: the cookie is kept.
        let refused = issued.expect_err("nothing was ended, so it is not a sign-out");
        assert!(
            refused.to_string().contains("the sign-out did not happen"),
            "{how:?}: {refused}"
        );
        assert_eq!(server.sessions_on_disk(), 3, "{how:?}: nothing ended");
    }
    assert_eq!(
        server.session(&person.laptop[0])["label"],
        Authenticator::named("laptop").label(),
        "the cookie still signs in for the retry"
    );
}

/// `/iki/gonk/passkey/logout-all` names no session, so with the file readable it is refused
/// (ledger #4363); with it unreadable the cookie does no more there than that. Nothing ends,
/// and the cookie is not cleared.
#[test]
fn logout_all_at_the_resources_own_address_ends_nothing_either_way() {
    let home = tempfile::tempdir().unwrap();
    let config = home.path().canonicalize().unwrap();
    let server = Server::start(&config);
    let person = one_person(&server);
    let (status, headers, body) =
        server.post("/iki/gonk/passkey/logout-all", Some(&person.laptop[0]), "");
    assert_eq!(status, 404, "readable: {body}");
    assert!(!clears_cookie(&headers), "{headers:?}");
    for how in [Unreadable::NotJson, Unreadable::Denied] {
        let Some(_broken) = Broken::new(&server.layout, how) else {
            continue;
        };
        let (status, headers, body) =
            server.post("/iki/gonk/passkey/logout-all", Some(&person.laptop[0]), "");
        assert_eq!(status, 404, "{how:?}: {body}");
        assert!(!clears_cookie(&headers), "{how:?}: {headers:?}");
    }
    assert_eq!(server.sessions_on_disk(), 3, "nothing ended");
}

/// ★ Ledger #5500, second round. Every spelling of a sign-out the edge routes to the passkey
/// resource, with `clients.json` unreadable: each either ends the laptop's sessions and
/// clears the cookie, or is refused, keeping the cookie, while the session still works. None
/// answers `signedOut` with the session still live.
#[test]
fn every_spelling_of_a_sign_out_ends_the_session_or_is_refused() {
    // (method, path, whether it must END the session; otherwise it must be refused)
    let spellings = [
        ("PUT", "/iki/gonk/passkey/logout", true),
        ("PUT", "/auth/logout", true),
        ("PUT", "/auth/logout-all", true),
        ("POST", "//iki/gonk/passkey/logout", true),
        ("POST", "/iki//gonk/passkey/logout", true),
        ("POST", "/iki/gonk/passkey//logout/", true),
        ("POST", "/auth//logout", true),
        ("POST", "//auth/logout", true),
        ("POST", "/iki/gonk/passkey:logout", true),
        ("POST", "/iki:gonk:passkey:logout", true),
        ("PUT", "/iki:gonk:passkey:logout", true),
        ("POST", "/auth//logout-all", true),
        // `logout-all` ends sessions at `/auth/` alone (ledger #4363), so elsewhere it is
        // refused, whatever the spelling.
        ("POST", "//auth/logout-all", false),
        ("POST", "/iki:gonk:passkey:logout-all", false),
        ("PUT", "/iki/gonk/passkey/logout-all", false),
    ];
    // Every spelling is tried, and each one that fails is named, before the test fails.
    let mut failures: Vec<String> = Vec::new();
    let mut check = |ok: bool, why: String| {
        if !ok {
            failures.push(why);
        }
    };
    for (method, path, ends) in spellings {
        for how in [Unreadable::NotJson, Unreadable::Denied] {
            let home = tempfile::tempdir().unwrap();
            let config = home.path().canonicalize().unwrap();
            let server = Server::start(&config);
            let person = one_person(&server);
            let what = format!("{method} {path} with clients.json {how:?}");
            let (status, headers, body) = {
                let Some(_broken) = Broken::new(&server.layout, how) else {
                    continue;
                };
                server.send(method, path, Some(&person.laptop[0]), "")
            };
            let live = server.session(&person.laptop[0]) != json!({});
            let signed_out = status == 200
                && serde_json::from_str::<Value>(&body)
                    .is_ok_and(|answer| answer["signedOut"] == json!(true));
            check(
                !(signed_out && live),
                format!("{what}: answered signedOut ({body}) and the session still works"),
            );
            if ends {
                check(
                    signed_out,
                    format!("{what}: not signed out: {status} {body}"),
                );
                check(
                    clears_cookie(&headers),
                    format!("{what}: the cookie is not cleared"),
                );
                check(
                    server.sessions_on_disk() == 1,
                    format!("{what}: the laptop's sessions did not end"),
                );
                check(!live, format!("{what}: the session still works"));
                check(
                    body.contains("otherPasskeysUnchecked"),
                    format!("{what}: the answer does not say the other passkeys were unchecked"),
                );
            } else {
                check(status != 200, format!("{what}: not refused: {body}"));
                check(
                    !clears_cookie(&headers),
                    format!("{what}: the cookie is cleared"),
                );
                check(
                    server.sessions_on_disk() == 3,
                    format!("{what}: a session ended"),
                );
                check(live, format!("{what}: the cookie no longer signs in"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
