//! Ledger [#4542](http://localhost:1062/l/default/item/4542): the session cookie is HttpOnly
//! (#1591) so that no script on the page can read the token, but `login`, `add-grant` and
//! `reassert` also answered the token itself in the JSON body (`"session": token`), which the
//! script that made the request reads. The answers now carry `sessionId` (the token's digest)
//! and never the token: it travels in the HttpOnly `Set-Cookie` only.
//!
//! - [`no_sign_in_answer_carries_the_session_token`]: every door that opens a session, over
//!   real HTTP, answers a cookie and a `sessionId` that names it, and no token in the body.
//! - [`a_session_token_in_an_http_body_is_refused_and_the_cookie_is_the_way_in`] (ledger
//!   #4543): over HTTP no step takes a session token in its body any more, by either route;
//!   the cookie is the way in. Only the owner's Unix socket may name a token. The refusal is
//!   one sentence with no run of spaces in it ([`the_refusal_reads_as_one_sentence`], ledger
//!   #4594: it was a literal with three runs of about twenty spaces).
//! - [`a_body_token_in_a_k_command_is_refused_the_same_way`] (ledger #4594): `/k source`
//!   reaches the passkey resource under the caller's capability, HTTP marker included, and
//!   is refused with the same sentence; `/k sink` never reaches it.
//! - [`no_script_reaches_the_passkey_resource`] (ledger #4594): the resource is bound in the
//!   HTTP door's pages, in front of the hub, and a script's or a plan's steps run inside the
//!   hub, where its name resolves to nothing. So no script narrowing can carry a body token
//!   to it under a capability without the marker.

mod common;
mod scratch_gonk;

use common::{post_page, post_page_signed_in, Answer, Authenticator};
use ikigai_gonk::grants::{grants_for, script_grants, Authority, ScriptAuthority};
use ikigai_gonk::identity;
use scratch_gonk::Gonk;
use serde_json::{json, Value};

fn challenge(answer: &Answer) -> String {
    assert_eq!(answer.status, 200, "{answer:?}");
    answer.json()["challenge"].as_str().unwrap().to_string()
}

/// `answer` opened a session: a cookie with the token, a body naming it by `sessionId`, and
/// the token nowhere in the body, under any field.
fn opened_without_the_token(door: &str, answer: &Answer) -> String {
    assert_eq!(answer.status, 200, "{door}: {answer:?}");
    let token = answer.session();
    let body = answer.json();
    assert!(
        body.get("session").is_none(),
        "{door}: the answer body carries `session`: {}",
        answer.body
    );
    assert!(
        !answer.body.contains(&token),
        "{door}: the answer body carries the session token: {}",
        answer.body
    );
    assert_eq!(
        body["sessionId"],
        json!(identity::session_id(&token)),
        "{door}: `sessionId` names the cookie's session: {}",
        answer.body
    );
    let cookie = answer
        .head
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
        .unwrap();
    assert!(cookie.contains("HttpOnly"), "{door}: {cookie}");
    token
}

fn enroll_and_sign_in(gonk: &Gonk, laptop: &Authenticator) -> String {
    let origin = format!("http://localhost:{}", gonk.http.port());
    let scopes = grants_for("default", Authority::Read).unwrap();
    let now = identity::now_seconds();
    let code = identity::invite(&gonk.layout, "viewer", &scopes, false, 5, now).unwrap();
    let c = challenge(&post_page(gonk.http, "/auth/register-options", "{}"));
    let registered = post_page(
        gonk.http,
        "/auth/register",
        &laptop.register_body(&c, &code, &origin),
    );
    assert_eq!(registered.status, 200, "{registered:?}");
    let c = challenge(&post_page(gonk.http, "/auth/login-options", "{}"));
    let login = post_page(gonk.http, "/auth/login", &laptop.login_body(&c, &origin, 1));
    opened_without_the_token("login", &login)
}

#[test]
fn no_sign_in_answer_carries_the_session_token() {
    let gonk = Gonk::start("");
    let origin = format!("http://localhost:{}", gonk.http.port());
    let laptop = Authenticator::named("laptop");
    let token = enroll_and_sign_in(&gonk, &laptop);

    // The page asks about its session with the cookie alone.
    let who = post_page_signed_in(gonk.http, &token, "/auth/session", "");
    assert_eq!(who.status, 200, "{who:?}");
    assert_eq!(who.json()["label"], laptop.label(), "{who:?}");

    // add-grant, as the page posts it: the invite and the assertion, no token.
    let write = grants_for("default", Authority::Write).unwrap();
    let now = identity::now_seconds();
    let code = identity::invite(&gonk.layout, "writer", &write, false, 5, now).unwrap();
    let options = post_page_signed_in(
        gonk.http,
        &token,
        "/auth/add-grant-options",
        &json!({ "invite": code }).to_string(),
    );
    let c = challenge(&options);
    let mut widen: Value = serde_json::from_str(&laptop.login_body(&c, &origin, 2)).unwrap();
    widen["invite"] = code.into();
    let added = post_page_signed_in(gonk.http, &token, "/auth/add-grant", &widen.to_string());
    let token = opened_without_the_token("add-grant", &added);
    assert_eq!(added.json()["added"], "writer", "{added:?}");

    // reassert, as a page reopening write: the cookie names the session.
    let options = post_page_signed_in(gonk.http, &token, "/auth/reassert-options", "");
    let c = challenge(&options);
    let again = post_page_signed_in(
        gonk.http,
        &token,
        "/auth/reassert",
        &laptop.login_body(&c, &origin, 3),
    );
    let fresh = opened_without_the_token("reassert", &again);
    let who = post_page_signed_in(gonk.http, &fresh, "/auth/session", "");
    assert_eq!(who.status, 200, "{who:?}");
}

/// Ledger #4543: over HTTP the session is the cookie alone. A token named in the body of any
/// of the six steps that took one is refused, through `/auth/{op}` and through
/// `/iki/gonk/passkey/{op}` alike, and the refusal names the `gonk_session` cookie; the same
/// step with the cookie and no body token answers.
#[test]
fn a_session_token_in_an_http_body_is_refused_and_the_cookie_is_the_way_in() {
    let gonk = Gonk::start("");
    let laptop = Authenticator::named("laptop");
    let token = enroll_and_sign_in(&gonk, &laptop);
    let write = grants_for("default", Authority::Write).unwrap();
    let now = identity::now_seconds();
    let code = identity::invite(&gonk.layout, "writer", &write, false, 5, now).unwrap();
    let in_json = |extra: Value| {
        let mut body = json!({ "session": token });
        if let (Some(body), Some(extra)) = (body.as_object_mut(), extra.as_object()) {
            body.extend(extra.clone());
        }
        body.to_string()
    };
    let bodies = [
        ("session", token.clone()),
        ("logout", token.clone()),
        ("logout-all", token.clone()),
        ("add-grant-options", in_json(json!({ "invite": code }))),
        ("add-grant", in_json(json!({ "invite": code }))),
        ("reassert-options", in_json(json!({}))),
        ("reassert", in_json(json!({}))),
    ];
    for (op, body) in &bodies {
        for route in [format!("/auth/{op}"), format!("/iki/gonk/passkey/{op}")] {
            // With no cookie, the token in the body is all the request carries.
            let answer = post_page(gonk.http, &route, body);
            the_refusal_reads_as_one_sentence(&route, op, &answer);
            // A cookie does not make a body token acceptable either.
            let answer = post_page_signed_in(gonk.http, &token, &route, body);
            the_refusal_reads_as_one_sentence(&format!("{route} with the cookie"), op, &answer);
        }
    }
    // Nothing above ended the session: the cookie still names it.
    let who = post_page_signed_in(gonk.http, &token, "/auth/session", "");
    assert_eq!(who.status, 200, "{who:?}");
    assert_eq!(who.json()["label"], laptop.label(), "{who:?}");
    // And the cookie is the way in: add-grant-options with the cookie and no body token.
    let options = post_page_signed_in(
        gonk.http,
        &token,
        "/auth/add-grant-options",
        &json!({ "invite": code }).to_string(),
    );
    assert_eq!(options.status, 200, "{options:?}");
    assert_eq!(options.json()["grant"], "writer", "{options:?}");
}

// ------------------------------------------------------------ the other routes (ledger #4594)

/// `value` percent-encoded for a query string: everything but the unreserved characters.
fn query_encoded(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// One HTTP exchange from the page at the listener's own origin, with the session cookie when
/// `token` is given (and the proof a write carries).
fn exchange(gonk: &Gonk, method: &str, path: &str, token: Option<&str>, body: &str) -> Answer {
    use std::io::{Read, Write};
    let host = format!("localhost:{}", gonk.http.port());
    let mut headers = format!(
        "Host: {host}\r\nOrigin: http://{host}\r\nSec-Fetch-Site: same-origin\r\n\
         Accept: */*\r\nContent-Type: text/plain\r\n"
    );
    if let Some(token) = token {
        headers.push_str(&format!("Cookie: {}={token}\r\n", identity::SESSION_COOKIE));
        let cookie = [("Cookie", format!("{}={token}", identity::SESSION_COOKIE))];
        if let Some(proof) = common::proof_line(gonk.http, method, path, &cookie) {
            headers.push_str(&proof);
        }
    }
    let mut stream = std::net::TcpStream::connect(gonk.http).expect("connect");
    let head = format!(
        "{method} {path} HTTP/1.1\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let response = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
    Answer {
        status: head
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse().ok())
            .unwrap_or(0),
        token: common::session_cookie(head),
        head: head.to_string(),
        body: body.to_string(),
    }
}

/// `answer` is the HTTP door's refusal of a session token in the body of `op`: a `403`, the
/// sentence that names the `gonk_session` cookie, and no run of two or more spaces in it
/// (ledger #4594: the literal was once one source line carrying three runs of about twenty).
fn the_refusal_reads_as_one_sentence(route: &str, op: &str, answer: &Answer) {
    assert_eq!(answer.status, 403, "{route}: {answer:?}");
    assert!(
        answer.body.contains(&format!(
            "`{op}` over HTTP takes no session token in its body: the session is the `{}` \
             cookie your browser holds",
            identity::SESSION_COOKIE
        )),
        "{route}: the refusal names the cookie: {answer:?}"
    );
    assert!(
        !answer.body.contains("  "),
        "{route}: the refusal has a run of spaces in it: {:?}",
        answer.body
    );
}

/// Ledger #4594: a `/k` command reaches the passkey resource under the caller's own
/// capability, which carries the HTTP door's marker, so a token it names is refused with the
/// same sentence, signed in or not (before, a `source` was told to POST the token instead).
/// A `sink` command never reaches the resource: the adapter sinks only the annotation and
/// finding families. And nothing here ended the session.
#[test]
fn a_body_token_in_a_k_command_is_refused_the_same_way() {
    let gonk = Gonk::start("");
    let laptop = Authenticator::named("laptop");
    let token = enroll_and_sign_in(&gonk, &laptop);
    let command = format!("source urn:iki:gonk:passkey:session content={token}");
    let path = format!("/k?c={}", query_encoded(&command));
    for (who, cookie) in [("anonymous", None), ("signed in", Some(token.as_str()))] {
        let answer = exchange(&gonk, "GET", &path, cookie, "");
        the_refusal_reads_as_one_sentence(&format!("/k source, {who}"), "session", &answer);
    }
    let path = format!(
        "/k?c={}",
        query_encoded("sink urn:iki:gonk:passkey:session")
    );
    let answer = exchange(&gonk, "POST", &path, Some(&token), &token);
    assert_eq!(answer.status, 403, "{answer:?}");
    assert!(
        answer
            .body
            .contains("this adapter sinks the annotation family"),
        "/k sink is refused by the adapter: {answer:?}"
    );
    // A `/k source` with no body is answered, as a request that names no session of its own
    // (only `/auth/{op}` carries the session key): an empty object, never another session.
    let path = format!(
        "/k?c={}",
        query_encoded("source urn:iki:gonk:passkey:session")
    );
    let read = exchange(&gonk, "GET", &path, Some(&token), "");
    assert_eq!(read.status, 200, "{read:?}");
    assert_eq!(read.json(), json!({}), "{read:?}");
    // And nothing above ended the session: the cookie still names it.
    let who = post_page_signed_in(gonk.http, &token, "/auth/session", "");
    assert_eq!(who.status, 200, "{who:?}");
    assert_eq!(who.json()["label"], laptop.label(), "{who:?}");
}

/// Ledger #4594: a caller who may publish and run scripts cannot reach the passkey resource
/// through one, so no script's attenuated capability (which drops the HTTP door's marker) ever
/// meets it. The resource is bound in the HTTP door's pages, in front of the hub; a plan's steps
/// run inside the hub, where `urn:iki:gonk:passkey:*` resolves to nothing. A plan that READS it
/// is refused at publish (its authority cannot be derived) and answers `404` ad hoc; one that
/// WRITES it is refused at publish and at `urn:plan:eval` (scripts below root are read-only). A
/// SPARQL script reaches only the store.
#[test]
fn no_script_reaches_the_passkey_resource() {
    let gonk = Gonk::start("");
    let laptop = Authenticator::named("laptop");
    let token = enroll_and_sign_in(&gonk, &laptop);
    let mut scopes = grants_for("default", Authority::Read).unwrap();
    scopes.extend(script_grants("probe", ScriptAuthority::Publish).unwrap());
    let now = identity::now_seconds();
    let code = identity::invite(&gonk.layout, "scripter", &scopes, false, 5, now).unwrap();
    let origin = format!("http://localhost:{}", gonk.http.port());
    let phone = Authenticator::named("phone");
    let c = challenge(&post_page(gonk.http, "/auth/register-options", "{}"));
    let registered = post_page(
        gonk.http,
        "/auth/register",
        &phone.register_body(&c, &code, &origin),
    );
    assert_eq!(registered.status, 200, "{registered:?}");
    let c = challenge(&post_page(gonk.http, "/auth/login-options", "{}"));
    let scripter = post_page(gonk.http, "/auth/login", &phone.login_body(&c, &origin, 1)).session();

    // One step, `verb` of the passkey `session` step, with the laptop's token as its body.
    let plan = |verb: &str| {
        format!(
            "@prefix ik: <https://ikigai-rs.dev/ns#> .\n\
             <urn:plan:p> a ik:Process ; ik:step <urn:plan:p:step:1> ;\n\
             \x20   ik:result <urn:plan:p:step:1> .\n\
             <urn:plan:p:step:1> a ik:Step ; ik:verb \"{verb}\" ;\n\
             \x20   ik:resolves <urn:iki:gonk:passkey:session> ;\n\
             \x20   ik:argument <urn:plan:p:step:1:content> .\n\
             <urn:plan:p:step:1:content> a ik:Argument ; ik:inputName \"content\" ;\n\
             \x20   ik:value \"{token}\" .\n"
        )
    };
    let unresolved = "no endpoint resolved for urn:iki:gonk:passkey:session";

    let read = plan("Source");
    let published = exchange(
        &gonk,
        "POST",
        "/script/probe?language=plan",
        Some(&scripter),
        &read,
    );
    assert_eq!(published.status, 400, "{published:?}");
    assert!(published.body.contains(unresolved), "{published:?}");
    let ran = exchange(&gonk, "GET", "/script/probe/result", Some(&scripter), "");
    assert_eq!(ran.status, 404, "nothing was published: {ran:?}");
    let eval = format!("/plan/eval?in={}", query_encoded(&read));
    let ran = exchange(&gonk, "GET", &eval, Some(&scripter), "");
    assert_eq!(ran.status, 404, "{ran:?}");
    assert!(ran.body.contains(unresolved), "{ran:?}");

    let write = plan("Sink");
    let published = exchange(
        &gonk,
        "POST",
        "/script/probe?language=plan",
        Some(&scripter),
        &write,
    );
    assert_eq!(published.status, 403, "{published:?}");
    assert!(
        published
            .body
            .contains("a plan with a `Sink` or `Delete` step"),
        "{published:?}"
    );
    let eval = format!("/plan/eval?in={}", query_encoded(&write));
    let ran = exchange(&gonk, "GET", &eval, Some(&scripter), "");
    assert_eq!(ran.status, 403, "{ran:?}");
    assert!(
        ran.body.contains("this plan has a `Sink` or `Delete` step"),
        "{ran:?}"
    );

    // The laptop's session is untouched by any of it.
    let who = post_page_signed_in(gonk.http, &token, "/auth/session", "");
    assert_eq!(who.status, 200, "{who:?}");
    assert_eq!(who.json()["label"], laptop.label(), "{who:?}");
}
