//! Ledger [#4594](http://localhost:1062/l/default/item/4594), a follow-up to #4543: over HTTP
//! the passkey resource refuses a session token named in a request's body, "by whatever route
//! the request reached it" (`doors::HTTP_DOOR_MARKER`). `tests/session_body_4542.rs` holds
//! `/auth/{op}` and `/iki/gonk/passkey/{op}`; this file holds the other two routes the marker's
//! comment named, a `/k` command and a script.
//!
//! - [`a_k_command_with_a_body_token_is_refused_like_a_post`]: `/k`'s `source` command reaches
//!   the passkey resource as a GET carrying `content=<token>`, under the HTTP door's capability
//!   WITH the marker, and is refused with the same sentence; its `sink` command never reaches
//!   the resource, which is not one of the two families it writes.
//! - [`a_script_cannot_reach_the_passkey_resource`]: a script runs in the hub, and the passkey
//!   resource is bound in the HTTP door's own kernel only, so a plan naming it is refused at
//!   publish (its contract cannot be read, or it writes) and an ad hoc plan's step resolves
//!   nothing. No route reaches the resource under a capability that lacks the marker.

mod common;
mod scratch_gonk;

use std::io::{Read, Write};
use std::net::TcpStream;

use common::{post_page, post_page_signed_in, Answer, Authenticator};
use ikigai_core::{ArgRef, Error, Iri, Request, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity;
use ikigai_resolve::Resolver;
use scratch_gonk::Gonk;

fn challenge(answer: &Answer) -> String {
    assert_eq!(answer.status, 200, "{answer:?}");
    answer.json()["challenge"].as_str().unwrap().to_string()
}

/// Enroll a passkey that reads the default ledger, sign in, and return the session token.
fn sign_in(gonk: &Gonk, laptop: &Authenticator) -> String {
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
    assert_eq!(login.status, 200, "{login:?}");
    login.session()
}

/// A GET of `path`, with the session cookie when `token` is given: `(status, body)`.
fn get(gonk: &Gonk, path: &str, token: Option<&str>) -> (u16, String) {
    let mut stream = TcpStream::connect(gonk.http).expect("connect");
    let cookie = token
        .map(|t| format!("Cookie: {}={t}\r\n", identity::SESSION_COOKIE))
        .unwrap_or_default();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: localhost:{}\r\n{cookie}Connection: close\r\n\r\n",
        gonk.http.port()
    )
    .unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    (status, body.to_string())
}

/// `text` as one query value.
fn encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn over_socket(gonk: &Gonk, verb: Verb, iri: &str, args: &[(&str, &str)]) -> Result<String, Error> {
    let request = args
        .iter()
        .fold(Request::new(verb, Iri::parse(iri).unwrap()), |r, (k, v)| {
            r.with_arg(*k, ArgRef::Inline(v.as_bytes().to_vec()))
        });
    let client =
        ikigai_ipc::connect(&gonk.socket).map_err(|e| Error::Endpoint(format!("connect: {e}")))?;
    client
        .issue(request)
        .map(|(repr, _)| String::from_utf8_lossy(&repr.bytes).into_owned())
}

/// A one-step plan that sends `token` as the `content` of a `verb` to the passkey resource's
/// `session` step.
fn plan(name: &str, verb: &str, token: &str) -> String {
    format!(
        "@prefix ik: <https://ikigai-rs.dev/ns#> .
<urn:plan:{name}> a ik:Process ; ik:step <urn:plan:{name}:step:1> ;
    ik:result <urn:plan:{name}:step:1> .
<urn:plan:{name}:step:1> a ik:Step ; ik:verb \"{verb}\" ;
    ik:resolves <urn:iki:gonk:passkey:session> ;
    ik:argument <urn:plan:{name}:step:1:arg:content> .
<urn:plan:{name}:step:1:arg:content> a ik:Argument ; ik:inputName \"content\" ;
    ik:value \"{token}\" .
"
    )
}

/// The refusal a body token over HTTP is answered with: the step, the cookie, one sentence.
fn refused_as_a_body_token(what: &str, status: u16, body: &str) {
    assert_eq!(status, 403, "{what}: {body}");
    assert!(
        body.contains("`session` over HTTP takes no session token in its body"),
        "{what}: {body}"
    );
    assert!(body.contains(identity::SESSION_COOKIE), "{what}: {body}");
    assert!(!body.contains("  "), "{what}: a run of spaces: {body:?}");
}

#[test]
fn a_k_command_with_a_body_token_is_refused_like_a_post() {
    let gonk = Gonk::start("");
    let laptop = Authenticator::named("laptop");
    let token = sign_in(&gonk, &laptop);

    // `source urn:iki:gonk:passkey:session content=<token>`: the adapter issues a Source of the
    // passkey resource under the caller's capability, which carries the HTTP door's marker, so
    // the token is refused, without the cookie and with it.
    let command = format!(
        "/k?c={}",
        encoded(&format!(
            "source urn:iki:gonk:passkey:session content={token}"
        ))
    );
    let (status, body) = get(&gonk, &command, None);
    refused_as_a_body_token("/k source, no cookie", status, &body);
    let (status, body) = get(&gonk, &command, Some(&token));
    refused_as_a_body_token("/k source, with the cookie", status, &body);

    // `sink urn:iki:gonk:passkey:session` with the token as the body never reaches the passkey
    // resource: the adapter sinks the annotation family and one finding, nothing else.
    let command = format!("/k?c={}", encoded("sink urn:iki:gonk:passkey:session"));
    for answer in [
        post_page(gonk.http, &command, &token),
        post_page_signed_in(gonk.http, &token, &command, &token),
    ] {
        assert_eq!(answer.status, 403, "{answer:?}");
        assert!(
            answer
                .body
                .contains("this adapter sinks the annotation family"),
            "{answer:?}"
        );
    }

    // The token was never spent or ended: the cookie still names a live session.
    let who = post_page_signed_in(gonk.http, &token, "/auth/session", "");
    assert_eq!(who.status, 200, "{who:?}");
    assert_eq!(who.json()["label"], laptop.label(), "{who:?}");
}

#[test]
fn a_script_cannot_reach_the_passkey_resource() {
    let gonk = Gonk::start("");
    let token = sign_in(&gonk, &Authenticator::named("laptop"));

    // Even root, at the socket, cannot publish a plan that names the passkey resource: a READ
    // is refused because the hub cannot read the step's contract (the resource is not in the
    // hub), and a WRITE because a script here is read-only.
    match over_socket(
        &gonk,
        Verb::Sink,
        "urn:script:peek",
        &[
            ("language", "plan"),
            ("content", &plan("peek", "Source", &token)),
        ],
    ) {
        Err(Error::InvalidArgument { detail, .. }) => assert!(
            detail.contains("no endpoint resolved for urn:iki:gonk:passkey:session"),
            "{detail}"
        ),
        other => panic!("a plan reading the passkey resource is published: {other:?}"),
    }
    match over_socket(
        &gonk,
        Verb::Sink,
        "urn:script:poke",
        &[
            ("language", "plan"),
            ("content", &plan("poke", "Sink", &token)),
        ],
    ) {
        Err(Error::Denied(why)) => {
            assert!(why.to_string().contains("`Sink` or `Delete` step"), "{why}")
        }
        other => panic!("a plan writing the passkey resource is published: {other:?}"),
    }

    // An ad hoc plan over HTTP runs in the hub, whose step resolves nothing.
    let eval = format!(
        "/plan/eval?in={}",
        encoded(&plan("adhoc", "Source", &token))
    );
    for cookie in [None, Some(token.as_str())] {
        let (status, body) = get(&gonk, &eval, cookie);
        assert_eq!(status, 404, "{body}");
        assert!(
            body.contains("no endpoint resolved for urn:iki:gonk:passkey:session"),
            "{body}"
        );
    }
}
