//! Ledger [#5357](http://localhost:1062/l/default/item/5357), second round: a server holding
//! MORE sessions than `gonk.http.sessions.max` (an operator lowered it). A refused action there
//! ended sessions before it found the table still full: a refused sign-in cost the person one
//! session and somebody else two idle ones, a refused "Reopen writes" signed the person out, and
//! "Add grant" answered "this server is full" after it had added the grant and spent the invite.
//!
//! - [`a_refused_sign_in_leaves_every_unexpired_session`]
//! - [`reopen_writes_on_an_over_full_server_keeps_the_person_signed_in`]
//! - [`add_grant_on_an_over_full_server_succeeds_whole`]
//! - [`every_action_says_how_many_were_signed_out`]

mod common;

use common::Authenticator;
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::{self, Passkeys, Purpose, SignedIn};
use ikigai_gonk::quic;
use serde_json::Value;

const NOW: u64 = 1_800_000_000;
/// Sixteen minutes on: `idle`'s sessions have gone unused past the 15-minute mark.
const LATER: u64 = NOW + 16 * 60;

fn invite(layout: &quic::Layout, grant: &str, authority: Authority, now: u64) -> String {
    let scopes = grants_for("default", authority).unwrap();
    identity::invite(layout, grant, &scopes, false, 30, now).unwrap()
}

fn enroll(rp: &Passkeys, auth: &Authenticator, code: &str) {
    let challenge = rp.challenge(Purpose::Register, NOW).unwrap();
    rp.register(
        auth.register_body(&challenge, code, rp.origin()).as_bytes(),
        NOW,
    )
    .expect("enrolls");
}

fn sign_in(rp: &Passkeys, auth: &Authenticator, count: u32, now: u64) -> Result<String, String> {
    let challenge = rp.challenge(Purpose::Login, now).unwrap();
    rp.login(
        auth.login_body(&challenge, rp.origin(), count).as_bytes(),
        now,
    )
    .map(|(token, _)| token)
}

fn sessions_on_disk(layout: &quic::Layout) -> usize {
    let text = std::fs::read_to_string(layout.sessions_json()).unwrap();
    serde_json::from_str::<Value>(&text).unwrap()["sessions"]
        .as_object()
        .map_or(0, |s| s.len())
}

/// Six sessions, written by a server whose bound was 8: `busy` holds three used just now,
/// `idle` two unused for sixteen minutes, `other` one used just now. Then the server restarts
/// with `gonk.http.sessions.max = 2` and `gonk.http.sessions.per_person = 2`.
struct OverFull {
    _home: tempfile::TempDir,
    layout: quic::Layout,
    rp: Passkeys,
    busy: Authenticator,
    tokens: Vec<String>,
}

fn over_full() -> OverFull {
    let home = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(home.path());
    let first = Passkeys::new_at(layout.clone(), 1062, NOW).with_max_sessions(8);
    let (busy, idle, other) = (
        Authenticator::named("busy"),
        Authenticator::named("idle"),
        Authenticator::named("other"),
    );
    for auth in [&busy, &idle, &other] {
        enroll(
            &first,
            auth,
            &invite(&layout, "viewer", Authority::Read, NOW),
        );
    }
    let mut tokens = Vec::new();
    for n in 1..=2 {
        tokens.push(sign_in(&first, &idle, n, NOW).unwrap());
    }
    for n in 1..=3 {
        tokens.push(sign_in(&first, &busy, n, LATER).unwrap());
    }
    tokens.push(sign_in(&first, &other, 1, LATER).unwrap());
    drop(first);
    assert_eq!(sessions_on_disk(&layout), 6);
    let rp = Passkeys::new_at(layout.clone(), 1062, LATER)
        .with_max_sessions(2)
        .with_sessions_per_person(2);
    OverFull {
        _home: home,
        layout,
        rp,
        busy,
        tokens,
    }
}

/// Every session the fixture opened still signs in, at `now`.
fn all_signed_in(f: &OverFull, now: u64) {
    for (n, token) in f.tokens.iter().enumerate() {
        assert!(
            f.rp.identity(token, now).is_some(),
            "session {n} was ended by a refused action"
        );
    }
}

#[test]
fn a_refused_sign_in_leaves_every_unexpired_session() {
    let f = over_full();
    let refused = sign_in(&f.rp, &f.busy, 4, LATER).expect_err("the server is over full");
    assert!(refused.contains("this server is full"), "{refused}");
    assert_eq!(sessions_on_disk(&f.layout), 6, "{refused}");
    all_signed_in(&f, LATER);
}

#[test]
fn reopen_writes_on_an_over_full_server_keeps_the_person_signed_in() {
    let f = over_full();
    let own = f.tokens[4].clone();
    let challenge = f.rp.challenge(Purpose::Reassert, LATER).unwrap();
    let mut body: Value =
        serde_json::from_str(&f.busy.login_body(&challenge, f.rp.origin(), 4)).unwrap();
    body["session"] = own.clone().into();
    let (token, who) =
        f.rp.reassert(body.to_string().as_bytes(), SignedIn::Token(&own), LATER)
            .expect("reopening writes replaces the person's own session: it needs no room");
    assert!(f.rp.identity(&token, LATER).is_some(), "signed in");
    assert!(
        f.rp.identity(&own, LATER).is_none(),
        "the old session was replaced"
    );
    // `busy` held three besides the replaced one's place: one more than its bound of 2.
    assert_eq!(who.signed_out, 1);
    // Nobody else's session ended.
    for token in [&f.tokens[0], &f.tokens[1], &f.tokens[5]] {
        assert!(f.rp.identity(token, LATER).is_some());
    }
}

#[test]
fn add_grant_on_an_over_full_server_succeeds_whole() {
    let f = over_full();
    let own = f.tokens[4].clone();
    let code = invite(&f.layout, "writer", Authority::Write, LATER);
    let challenge = f.rp.challenge(Purpose::AddGrant, LATER).unwrap();
    let mut body: Value =
        serde_json::from_str(&f.busy.login_body(&challenge, f.rp.origin(), 4)).unwrap();
    body["session"] = own.clone().into();
    body["invite"] = code.clone().into();
    let (token, who, added) =
        f.rp.add_grant(body.to_string().as_bytes(), LATER)
            .expect("adding a grant replaces the person's own sessions: it needs no room");
    assert_eq!(added, "writer");
    assert_eq!(who.enrolled.grants, ["viewer", "writer"]);
    assert!(f.rp.identity(&token, LATER).is_some(), "signed in");
    for token in [&f.tokens[0], &f.tokens[1], &f.tokens[5]] {
        assert!(f.rp.identity(token, LATER).is_some());
    }
}

/// The sentence every action answers as `signedOutNotice`, with the number, and the page
/// (`web/gonk.js`) says it after a sign-in, "Reopen writes" and "Add grant" alike.
#[test]
fn every_action_says_how_many_were_signed_out() {
    assert_eq!(identity::signed_out_notice(8, 0), None);
    assert_eq!(
        identity::signed_out_notice(8, 1).as_deref(),
        Some("You are signed in on 8 devices. The oldest was signed out.")
    );
    assert_eq!(
        identity::signed_out_notice(8, 5).as_deref(),
        Some("You are signed in on 8 devices. The 5 oldest were signed out.")
    );
    assert_eq!(
        identity::signed_out_notice(1, 1).as_deref(),
        Some("You are signed in on 1 device. The oldest was signed out.")
    );
    let js = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/web/gonk.js")).unwrap();
    assert!(
        !js.contains("The oldest was signed out."),
        "the page must not fix the number"
    );
    for action in ["/auth/login\"", "/auth/reassert\"", "/auth/add-grant\""] {
        let at = js
            .find(&format!("await post(\"{}", action.trim_end_matches('"')))
            .unwrap_or_else(|| panic!("{action} is posted"));
        let after = &js[at..];
        let end = after.find("location.reload()").unwrap();
        assert!(
            after[..end].contains("done.signedOutNotice"),
            "{action}: the page does not say how many were signed out"
        );
    }
}
