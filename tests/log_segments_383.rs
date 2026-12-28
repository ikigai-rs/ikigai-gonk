//! Ledger [#383](http://localhost:1062/l/default/item/383): gonk keeps ONE record of who did
//! what, an `ikigai-log` segment in its data home, and every door writes its request into it
//! attributed to the caller THAT door authenticated. A real gonk (the binary, in a child
//! process, over a scratch config home), driven through each door.
//!
//! - every request is one `log:Access` entry in `gonk/log/`, and none is on stderr any more;
//! - the socket's is the owner, the QUIC door's the client its certificate named, a signed-in
//!   HTTP request's the passkey, and an anonymous one's `anon` — explicitly, never absent;
//! - a principal the caller sends is never the one written;
//! - `urn:log:*` answers the owner's socket and is refused (`403`) on the HTTP door, signed in
//!   or not, and refused on the QUIC door: a segment holds every principal and item IRI;
//! - the segment verifies: its hash chain is whole.

use std::io::{Read, Write};
use std::net::TcpStream;

mod common;
mod scratch_gonk;

use common::Authenticator;
use ikigai_core::{ArgRef, Error, Iri, Representation, Request, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity;
use ikigai_resolve::Resolver;
use scratch_gonk::Gonk;

/// One raw HTTP request: the status and the body.
fn raw(
    gonk: &Gonk,
    method: &str,
    path: &str,
    headers: &[(&str, String)],
    body: &str,
) -> (u16, String) {
    let mut stream = TcpStream::connect(gonk.http).expect("connect");
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost:{}\r\n",
        gonk.http.port()
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(proof) = common::proof_line(gonk.http, method, path, headers) {
        head.push_str(&proof);
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).unwrap();
    let response = String::from_utf8_lossy(&bytes).into_owned();
    let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    (status, body.to_string())
}

fn origin(gonk: &Gonk) -> String {
    format!("http://localhost:{}", gonk.http.port())
}

fn json(gonk: &Gonk, path: &str, body: &str) -> (u16, String) {
    raw(
        gonk,
        "POST",
        path,
        &[
            ("Accept", "application/json".to_string()),
            ("Content-Type", "application/json".to_string()),
            ("Origin", origin(gonk)),
            ("Sec-Fetch-Site", "same-origin".to_string()),
        ],
        body,
    )
}

/// A GET as a browser navigation, with the session cookie when `token` is given.
fn get(gonk: &Gonk, path: &str, token: Option<&str>) -> (u16, String) {
    let mut headers = vec![
        ("Accept", "text/plain, text/html".to_string()),
        ("Sec-Fetch-Site", "none".to_string()),
    ];
    if let Some(token) = token {
        headers.push(("Cookie", format!("{}={token}", identity::SESSION_COOKIE)));
    }
    raw(gonk, "GET", path, &headers, "")
}

/// Enroll a passkey under a grant that writes the default ledger, sign in, return the token.
fn sign_in(gonk: &Gonk) -> String {
    let authenticator = Authenticator::new();
    let invite = identity::invite(
        &gonk.layout,
        "person",
        &grants_for("default", Authority::Write).unwrap(),
        false,
        30,
        identity::now_seconds(),
    )
    .unwrap();
    let challenge = |op: &str| {
        let (status, body) = json(gonk, &format!("/auth/{op}"), "{}");
        assert_eq!(status, 200, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        v["challenge"].as_str().unwrap().to_string()
    };
    let c = challenge("register-options");
    let (status, body) = json(
        gonk,
        "/auth/register",
        &authenticator.register_body(&c, &invite, &origin(gonk)),
    );
    assert_eq!(status, 200, "{body}");
    let c = challenge("login-options");
    let answer = common::post_page(
        gonk.http,
        "/auth/login",
        &authenticator.login_body(&c, &origin(gonk), 1),
    );
    assert_eq!(answer.status, 200, "{answer:?}");
    answer.session()
}

fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    let mut request = Request::new(verb, Iri::parse(iri).unwrap());
    for (k, v) in args {
        request = request.with_arg(*k, ArgRef::Inline(v.as_bytes().to_vec()));
    }
    request
}

fn over_socket(gonk: &Gonk, request: Request) -> Result<Representation, Error> {
    let client =
        ikigai_ipc::connect(&gonk.socket).map_err(|e| Error::Endpoint(format!("connect: {e}")))?;
    client.issue(request).map(|(repr, _)| repr)
}

/// The `log:Access` entries about `subject`, in the order they were written.
fn door_lines(gonk: &Gonk, subject: &str) -> Vec<String> {
    gonk.segments()
        .lines()
        .filter(|l| l.contains(&format!(" log:Access {subject} ")))
        .map(str::to_string)
        .collect()
}

/// The value of `key` in `line`.
fn column<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split(' ')
        .find_map(|c| c.strip_prefix(&format!("{key}=")))
}

#[test]
fn every_door_writes_its_caller_into_the_segment_and_nothing_onto_stderr() {
    let gonk = Gonk::with_quic("");
    const FORGED: &str = "urn:iki:gonk:passkey:Rk9SR0VE";
    let page = "urn:iki:gonk:page:ledger:default";

    // HTTP, anonymous, typing a principal it is not.
    let (status, _) = get(&gonk, &format!("/l/default?principal={FORGED}"), None);
    assert_eq!(status, 200);
    // HTTP, signed in.
    let token = sign_in(&gonk);
    let (status, _) = get(&gonk, "/l/default?status=all", Some(&token));
    assert_eq!(status, 200);
    // The socket, naming a principal of its own.
    over_socket(
        &gonk,
        request(
            Verb::Source,
            "urn:iki:ledger:items",
            &[("principal", FORGED)],
        ),
    )
    .expect("the owner reads the items");
    // QUIC, as the enrolled client.
    let quic = gonk.dial_quic().expect("a QUIC connection");
    quic.issue(request(
        Verb::Source,
        "urn:iki:ledger:items",
        &[("principal", FORGED)],
    ))
    .expect("the client reads the items");

    let http = door_lines(&gonk, page);
    assert_eq!(http.len(), 2, "{http:#?}");
    assert_eq!(column(&http[0], "door"), Some("http"));
    assert_eq!(column(&http[0], "principal"), Some("anon"), "{}", http[0]);
    assert_eq!(
        column(&http[0], "credential"),
        Some("https://ikigai-rs.dev/ns/log#anonymous"),
        "{}",
        http[0]
    );
    let passkey = column(&http[1], "principal").unwrap();
    assert!(
        // Its passkey's PERSON since ledger #4305.
        passkey.starts_with(identity::PERSON_IRI_PREFIX),
        "{}",
        http[1]
    );
    assert_eq!(
        column(&http[1], "credential"),
        Some("https://ikigai-rs.dev/ns/log#passkey"),
        "{}",
        http[1]
    );

    let items = door_lines(&gonk, "urn:iki:ledger:items");
    let socket = items
        .iter()
        .find(|l| column(l, "door") == Some("socket"))
        .unwrap_or_else(|| panic!("no socket line: {items:#?}"));
    assert_eq!(
        column(socket, "principal"),
        Some(ikigai_gonk::access::OWNER_PRINCIPAL)
    );
    assert_eq!(
        column(socket, "credential"),
        Some("https://ikigai-rs.dev/ns/log#socketOwner")
    );
    let client = items
        .iter()
        .find(|l| column(l, "door") == Some("quic"))
        .unwrap_or_else(|| panic!("no QUIC line: {items:#?}"));
    assert!(
        column(client, "principal")
            .unwrap()
            .starts_with("urn:iki:host:gonk:client:"),
        "{client}"
    );
    assert_eq!(
        column(client, "credential"),
        Some("https://ikigai-rs.dev/ns/log#clientCertificate")
    );

    let segments = gonk.segments();
    assert!(
        !segments.contains(FORGED) && !segments.contains("Rk9SR0VE"),
        "a forged principal was written"
    );
    assert!(!segments.contains(&token), "a session token was written");
    // The sign-in is in the same segment, under the passkey it authenticated.
    assert!(
        segments
            .lines()
            .any(|l| l.contains("urn:iki:gonk:passkey:login") && l.contains(passkey)),
        "{segments}"
    );
    // ONE record: stderr carries the startup banner, and no request at all.
    let stderr = gonk.log();
    assert!(
        !stderr.contains("Access ") && !stderr.contains(page),
        "a request reached stderr: {stderr}"
    );
}

#[test]
fn the_log_is_the_owners_and_refused_at_every_network_door() {
    let gonk = Gonk::with_quic("");
    // Something to have logged first.
    let (status, _) = get(&gonk, "/l/default", None);
    assert_eq!(status, 200);

    // The owner reads the segment list and verifies the chain over the socket.
    let segments = over_socket(&gonk, request(Verb::Source, "urn:log:segments", &[]))
        .expect("the owner lists the segments");
    assert!(!segments.bytes.is_empty());
    let verify = over_socket(&gonk, request(Verb::Source, "urn:log:verify", &[]))
        .expect("the owner verifies the chain");
    let report = String::from_utf8_lossy(&verify.bytes).into_owned();
    assert!(
        report.contains(" OK entries=") && report.contains(", 0 broken"),
        "the chain verifies: {report}"
    );

    // HTTP, anonymous and signed in: 403, never the segment.
    let token = sign_in(&gonk);
    for path in ["/log/segments", "/log/verify", "/log/config"] {
        for who in [None, Some(token.as_str())] {
            let (status, body) = get(&gonk, path, who);
            assert_eq!(status, 403, "{path} as {who:?}: {body}");
            assert!(!body.contains("log:Access"), "{body}");
        }
    }
    // A write to the record over HTTP is refused as well.
    let (status, _) = raw(
        &gonk,
        "POST",
        "/log/write",
        &[
            ("Origin", origin(&gonk)),
            ("Sec-Fetch-Site", "same-origin".to_string()),
            ("Cookie", format!("{}={token}", identity::SESSION_COOKIE)),
        ],
        "",
    );
    assert!(status == 403 || status == 400, "{status}");

    // QUIC, as an enrolled client: refused.
    let quic = gonk.dial_quic().expect("a QUIC connection");
    let refused = quic
        .issue(request(Verb::Source, "urn:log:segments", &[]))
        .map(|(repr, _)| repr);
    assert!(
        matches!(refused, Err(Error::Denied(_))),
        "the QUIC door reads no segment: {refused:?}"
    );
}

/// Age starts when the segment closes. Set each rotation time ourselves so no
/// amount of time spent running the test can push a segment over the limit.
#[test]
fn retention_moves_only_expired_segments() {
    use ikigai_core::{Capability, Kernel};
    use ikigai_gonk::access::{self, Door, Record};
    use ikigai_log::Timestamp;
    use std::fs;

    let home = tempfile::tempdir().unwrap();
    let config = home.path();
    let dir = config.join("log");
    let archive = config.join("archive");
    fs::write(
        config.join("gonk.log.toml"),
        format!("[retention]\nmax_age_millis = 10000\narchive = {archive:?}\n"),
    )
    .unwrap();
    let record = Record::open(config, &dir).unwrap().unwrap();
    let handle = record.handle();
    let path = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|ext| ext == "log"))
        .unwrap();
    let at = access::now().as_millis();
    let owner = Capability::root();
    record.access(&access::access(
        at,
        Door::Socket,
        &request(Verb::Source, "urn:log:segments", &[]),
        &owner,
        Ok(0),
        1,
    ));
    let rotate = |ms| {
        handle
            .rotate(Timestamp::from_millis(at + ms))
            .unwrap()
            .unwrap()
    };
    let second = rotate(2_000);
    let closed = fs::read(&path).unwrap();
    let third = rotate(12_000);
    assert!(path.exists(), "exactly ten seconds old");
    let live = rotate(13_000);
    assert!(!path.exists());
    assert_eq!(
        fs::read(archive.join(path.file_name().unwrap())).unwrap(),
        closed
    );

    let kernel = Kernel::new(record.space());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let source = |iri| {
        let response = runtime
            .block_on(kernel.issue(request(Verb::Source, iri, &[]), &owner))
            .unwrap();
        String::from_utf8(response.bytes).unwrap()
    };
    let listed = source("urn:log:segments");
    assert_eq!(listed.lines().collect::<Vec<_>>(), [second, third, live]);
    let report = source("urn:log:verify");
    assert!(
        report.contains(", 0 broken") && report.contains("@prev equals the last recorded seal"),
        "{report}"
    );
}

/// These are the original bytes written by 0.15.1's LogHandle with instance
/// "gonk": open, write a socket access, rotate at +2 s, close at +3 s.
fn on_old_log(enable_retention: bool) -> Gonk {
    Gonk::with_quic_prepared("", &|config, _| {
        let dir = ikigai_gonk::quic::Layout::in_config_home(config).log_dir();
        std::fs::create_dir_all(&dir).unwrap();
        for file in std::fs::read_dir("tests/fixtures/ikigai-log-0.15.1").unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), dir.join(file.file_name())).unwrap();
        }
        if enable_retention {
            let archive = dir.join("archive");
            std::fs::write(
                config.join("gonk.log.toml"),
                format!(
                    r#"[rotation]
max_age_millis = 3600000
[retention]
max_age_millis = 1209600000
max_segments = "never"
max_bytes = "never"
archive = {archive:?}
"#
                ),
            )
            .unwrap();
        }
    })
}

fn socket_text(gonk: &Gonk, iri: &str) -> String {
    String::from_utf8(
        over_socket(gonk, request(Verb::Source, iri, &[]))
            .unwrap()
            .bytes,
    )
    .unwrap()
}

#[test]
fn the_binary_reads_verifies_and_extends_a_0_15_1_log_by_default() {
    let gonk = on_old_log(false);
    let list = socket_text(&gonk, "urn:log:segments");
    let names: Vec<_> = list.lines().collect();
    assert_eq!(names.len(), 3, "{list}");
    assert_eq!(names[0], "urn:log:gonk:2024-01-01T00-00-00Z");
    assert_eq!(names[1], "urn:log:gonk:2024-01-01T00-00-02Z");
    let raw = |iri| {
        over_socket(
            &gonk,
            request(Verb::Source, iri, &[("as", ikigai_log::LOG_MEDIA_TYPE)]),
        )
        .unwrap()
        .bytes
    };
    assert_eq!(
        raw(names[0]),
        include_bytes!("fixtures/ikigai-log-0.15.1/gonk-2024-01-01T00-00-00Z.log")
    );
    let previous = String::from_utf8(raw(names[1])).unwrap();
    let seal = previous.split_whitespace().last().unwrap();
    let live = String::from_utf8(raw(names[2])).unwrap();
    let prev = live
        .lines()
        .find_map(|line| line.strip_prefix("@prev"))
        .unwrap();
    assert_eq!(prev.trim(), seal);
    assert!(live.contains(" log:Access urn:log:segments "), "{live}");
    let report = socket_text(&gonk, "urn:log:verify");
    assert_eq!(report.matches(" OK entries=").count(), 3, "{report}");
    assert!(report.contains(", 0 broken"), "{report}");
}

#[test]
fn the_binary_archives_old_segments_on_startup_when_configured() {
    let gonk = on_old_log(true);
    let dir = gonk.layout.log_dir();
    let file = "gonk-2024-01-01T00-00-00Z.log";
    assert!(!dir.join(file).exists());
    assert_eq!(
        std::fs::read(dir.join("archive").join(file)).unwrap(),
        include_bytes!("fixtures/ikigai-log-0.15.1/gonk-2024-01-01T00-00-00Z.log")
    );
    let list = socket_text(&gonk, "urn:log:segments");
    assert_eq!(list.lines().count(), 2, "{list}");
    assert!(
        list.starts_with("urn:log:gonk:2024-01-01T00-00-02Z\n"),
        "{list}"
    );
    let report = socket_text(&gonk, "urn:log:verify");
    assert!(
        report.contains(", 0 broken") && report.contains("@prev equals the last recorded seal"),
        "{report}"
    );
}
