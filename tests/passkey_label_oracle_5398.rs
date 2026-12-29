//! Ledger [#5398](http://localhost:1062/l/default/item/5398), from the review of the tenant
//! isolation checks (#1552): anyone at the web door could test whether a named person has a
//! passkey here, with no session and no invite. `register-options` checked the label before the
//! invite, and so did `register`, so a taken label ("another passkey is already labeled") and a
//! free one (a challenge, or "this invite is not valid") answered differently.
//!
//! Now both check the invite first. Without a valid one, a taken and a free label get the same
//! status and the same words. With a valid one, a taken label is still refused before the
//! authenticator is asked (#3384), and the invite is still good afterwards.
//!
//! - [`without_a_valid_invite_a_taken_label_answers_as_a_free_one`]
//! - [`with_a_valid_invite_a_taken_label_is_refused_early_and_the_invite_stays_good`]
//!
//! The real binary, over the real HTTP door.

use std::io::{Read, Write};
use std::net::TcpStream;

mod common;
mod scratch_gonk;

use common::Authenticator;
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity;
use scratch_gonk::Gonk;

/// A browser's POST to `path` on `gonk`: the status and the body.
fn post(gonk: &Gonk, path: &str, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(gonk.http).expect("connect");
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n\
         Content-Type: application/json\r\nOrigin: http://localhost:{port}\r\n\
         Sec-Fetch-Site: same-origin\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len(),
        port = gonk.http.port()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, body.to_string())
}

fn invite(gonk: &Gonk) -> String {
    let scopes = grants_for("default", Authority::Read).unwrap();
    identity::invite(
        &gonk.layout,
        "ada",
        &scopes,
        false,
        5,
        identity::now_seconds(),
    )
    .unwrap()
}

fn origin(gonk: &Gonk) -> String {
    format!("http://localhost:{}", gonk.http.port())
}

/// A gonk with one passkey, labeled `laptop`, enrolled the way the page enrolls it.
fn with_laptop() -> Gonk {
    let gonk = Gonk::start("");
    let code = invite(&gonk);
    let asked = format!(r#"{{"label":"laptop","invite":"{code}"}}"#);
    let (status, body) = post(&gonk, "/auth/register-options", &asked);
    assert_eq!(status, 200, "{body}");
    let options: serde_json::Value = serde_json::from_str(&body).unwrap();
    let registration = Authenticator::new().register_body_labeled(
        options["challenge"].as_str().unwrap(),
        &code,
        &origin(&gonk),
        "laptop",
    );
    let (status, body) = post(&gonk, "/auth/register", &registration);
    assert_eq!(status, 200, "{body}");
    gonk
}

/// The answer with its challenge masked: two challenges always differ, and that is no oracle.
fn masked(answer: (u16, String)) -> (u16, String) {
    let (status, body) = answer;
    match serde_json::from_str::<serde_json::Value>(&body) {
        Ok(mut v) if v.get("challenge").is_some() => {
            v["challenge"] = "<challenge>".into();
            (status, v.to_string())
        }
        _ => (status, body),
    }
}

#[test]
fn without_a_valid_invite_a_taken_label_answers_as_a_free_one() {
    let gonk = with_laptop();
    let made_up = "not-an-invite-anyone-issued";

    // register-options, with no invite and with a made-up one.
    for invite in [None, Some(made_up)] {
        let asked = |label: &str| match invite {
            Some(code) => format!(r#"{{"label":"{label}","invite":"{code}"}}"#),
            None => format!(r#"{{"label":"{label}"}}"#),
        };
        let taken = masked(post(&gonk, "/auth/register-options", &asked("laptop")));
        let free = masked(post(&gonk, "/auth/register-options", &asked("phone")));
        assert_eq!(
            taken, free,
            "register-options with invite {invite:?}: a taken label answers as a free one"
        );
        assert!(
            !taken.1.contains("already labeled"),
            "nothing says the label is taken: {taken:?}"
        );
    }

    // register, with a made-up invite and with none: the ceremony a script can finish with its
    // own key, since a challenge is free to ask for.
    for invite in [Some(made_up), None] {
        let attempt = |label: &str, who: &str| {
            let (_, body) = post(&gonk, "/auth/register-options", "{}");
            let options: serde_json::Value = serde_json::from_str(&body).unwrap();
            let mut body: serde_json::Value =
                serde_json::from_str(&Authenticator::named(who).register_body_labeled(
                    options["challenge"].as_str().unwrap(),
                    made_up,
                    &origin(&gonk),
                    label,
                ))
                .unwrap();
            if invite.is_none() {
                body.as_object_mut().unwrap().remove("invite");
            }
            post(&gonk, "/auth/register", &body.to_string())
        };
        let taken = attempt("laptop", "probe-one");
        let free = attempt("phone", "probe-two");
        assert_eq!(
            taken, free,
            "register with invite {invite:?}: a taken label answers as a free one"
        );
        assert!(
            (400..500).contains(&taken.0) && !taken.1.contains("already labeled"),
            "refused, and nothing says the label is taken: {taken:?}"
        );
    }
    assert_eq!(identity::read_passkeys(&gonk.layout).unwrap().len(), 1);
}

#[test]
fn with_a_valid_invite_a_taken_label_is_refused_early_and_the_invite_stays_good() {
    let gonk = with_laptop();
    let code = invite(&gonk);

    // The early answer (#3384): refused before any challenge, naming the label.
    let (status, body) = post(
        &gonk,
        "/auth/register-options",
        &format!(r#"{{"label":"laptop","invite":"{code}"}}"#),
    );
    assert!(
        (400..500).contains(&status)
            && body.contains("`laptop`")
            && body.contains("the invite is still good"),
        "a taken label is refused before any challenge: {status} {body}"
    );
    assert!(!body.contains("challenge\""), "{body}");

    // And at register too, under the clients lock.
    let (_, body) = post(&gonk, "/auth/register-options", "{}");
    let options: serde_json::Value = serde_json::from_str(&body).unwrap();
    let phone = Authenticator::named("phone");
    let (status, body) = post(
        &gonk,
        "/auth/register",
        &phone.register_body_labeled(
            options["challenge"].as_str().unwrap(),
            &code,
            &origin(&gonk),
            "laptop",
        ),
    );
    assert!(
        (400..500).contains(&status) && body.contains("already labeled `laptop`"),
        "{status} {body}"
    );

    // The invite was spent on neither: another label enrolls with it.
    let (status, body) = post(
        &gonk,
        "/auth/register-options",
        &format!(r#"{{"label":"phone","invite":"{code}"}}"#),
    );
    assert_eq!(status, 200, "{body}");
    let options: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(options["grant"], "ada", "{body}");
    let (status, body) = post(
        &gonk,
        "/auth/register",
        &phone.register_body_labeled(
            options["challenge"].as_str().unwrap(),
            &code,
            &origin(&gonk),
            "phone",
        ),
    );
    assert_eq!(status, 200, "the invite is still good: {body}");
    assert_eq!(identity::read_passkeys(&gonk.layout).unwrap().len(), 2);
}
