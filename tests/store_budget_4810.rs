//! Ledger #4810, at the HTTP door's real call sites: a person whose grant carries a store time
//! budget (`urn:cap:store:budget:<ms>`) keeps it on a page read with no proof of possession
//! (`doors::http_cap` → `proof_gated` → `identity::split_unproven`), and past their session's
//! write bound (`identity::Passkeys::identity` → `identity::split_past_write`). The store's own
//! budget decision ([`TimeBudget::for_capability`]) over the capability the door computes then
//! gives the read the grant's milliseconds, not the 5 s base.
//!
//! And the consequence for workspaces: a grant of reads plus a budget does not write anywhere
//! (`doors::writes_somewhere`), so it holds no workspace grant; add one write scope and it does.

mod common;

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use common::{Authenticator, ProofKey};
use ikigai_core::Capability;
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::{self, Passkeys, Purpose};
use ikigai_gonk::workspace_store::Versions;
use ikigai_gonk::{doors, quic};
use ikigai_store::budget::TimeBudget;
use p256::ecdsa::{signature::Signer, Signature};

/// The budget the grants here carry: longer than the store's 5 s base, under its ceiling.
const BUDGET: &str = "urn:cap:store:budget:15000";

/// `gonk.http.session_max_hours` here: longer than the write bound.
const SESSION_HOURS: u64 = 240;

struct Door {
    _home: tempfile::TempDir,
    _data: tempfile::TempDir,
    layout: quic::Layout,
    rp: Arc<Passkeys>,
    door: doors::HttpDoor,
}

fn relying_party(layout: &quic::Layout) -> Arc<Passkeys> {
    Arc::new(Passkeys::new(layout.clone(), 1062).with_max_seconds(SESSION_HOURS * 3_600))
}

fn door() -> Door {
    let home = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(home.path());
    let rp = relying_party(&layout);
    let door = doors::HttpDoor {
        // No anonymous scopes: everything the capability holds comes from the session.
        anonymous: Vec::new(),
        public: Vec::new(),
        bind: "127.0.0.1:1062".parse().unwrap(),
        passkeys: Some(Arc::clone(&rp)),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        workspaces: Some(Versions::at(data.path().join("workspaces"))),
    };
    Door {
        _home: home,
        _data: data,
        layout,
        rp,
        door,
    }
}

/// A person invited with `scopes`, enrolled, and signed in; their session cookie's token.
fn person(d: &Door, name: &str, scopes: &[String]) -> String {
    let auth = Authenticator::named(name);
    let now = identity::now_seconds();
    let code = identity::invite(&d.layout, name, scopes, false, 30, now).unwrap();
    let challenge = d.rp.challenge(Purpose::Register, now).unwrap();
    d.rp.register(
        auth.register_body_labeled(&challenge, &code, d.rp.origin(), &auth.label())
            .as_bytes(),
        now,
    )
    .expect("enrolls");
    let challenge = d.rp.challenge(Purpose::Login, now).unwrap();
    d.rp.login(
        ProofKey::new()
            .bind(&auth.login_body(&challenge, d.rp.origin(), 1))
            .as_bytes(),
        now,
    )
    .expect("signs in")
    .0
}

/// Move every session back by `seconds` and open the door again on the same config home.
fn backdate_and_reopen(d: &mut Door, seconds: u64) {
    let path = d.layout.sessions_json();
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for session in doc["sessions"].as_object_mut().unwrap().values_mut() {
        for field in ["issued", "expires"] {
            let at = session[field].as_u64().unwrap();
            session[field] = serde_json::Value::from(at - seconds);
        }
    }
    std::fs::write(&path, doc.to_string()).unwrap();
    d.rp = relying_party(&d.layout);
    d.door.passkeys = Some(Arc::clone(&d.rp));
}

fn proof(d: &Door) -> String {
    let now = identity::now_seconds();
    let nonce = d.rp.proof_nonce(now).unwrap();
    let message = identity::proof_message("GET", "/k", now, &nonce);
    let signature: Signature = ProofKey::new().key.sign(message.as_bytes());
    format!(
        "{now}.{nonce}.{}",
        URL_SAFE_NO_PAD.encode(signature.to_bytes())
    )
}

/// A loopback page `GET` carrying `token`'s cookie, signed or with the cookie alone.
fn get(d: &Door, token: &str, signed: bool) -> ikigai_web::HttpRequest {
    let mut headers = vec![
        ("host".to_string(), "localhost:1062".to_string()),
        (
            "cookie".to_string(),
            format!("{}={token}", identity::SESSION_COOKIE),
        ),
    ];
    if signed {
        headers.push((identity::PROOF_HEADER.to_string(), proof(d)));
    }
    ikigai_web::HttpRequest {
        method: "GET".into(),
        path: "/k".into(),
        raw_target: "/k".into(),
        query: Vec::new(),
        headers,
        body: Vec::new(),
        peer: Some("127.0.0.1".parse::<IpAddr>().unwrap()),
    }
}

fn scopes(d: &Door, token: &str, signed: bool) -> Vec<String> {
    doors::http_scopes(&d.door, &get(d, token, signed), identity::now_seconds())
}

fn cap(d: &Door, token: &str, signed: bool) -> Capability {
    doors::http_cap(d.door.clone())(&get(d, token, signed))
}

/// The store's own budget for what the door gives this request: the default store (5 s base).
fn store_budget(d: &Door, token: &str, signed: bool) -> Duration {
    TimeBudget::default().for_capability(&cap(d, token, signed))
}

fn reads_and(extra: &[&str]) -> Vec<String> {
    let mut scopes = grants_for("default", Authority::Read).unwrap();
    scopes.extend(extra.iter().map(|s| s.to_string()));
    scopes
}

fn workspace_scopes(d: &Door, token: &str) -> Vec<String> {
    scopes(d, token, true)
        .into_iter()
        .filter(|s| {
            s.contains(ikigai_gonk::workspace_store::READ)
                || s.contains(ikigai_gonk::workspace_store::WRITE)
        })
        .collect()
}

/// ★ Step 1 of ledger #4810, at the door: a page `GET` with no `Gonk-Proof` keeps the budget, so the
/// store gives the read 15 s rather than its 5 s base. The writes are held back as before.
#[test]
fn an_unproven_page_read_keeps_the_store_budget_grant() {
    let d = door();
    let write = grants_for("default", Authority::Write).unwrap();
    let mut grant = write.clone();
    grant.push(BUDGET.to_string());
    let token = person(&d, "budgeted", &grant);

    let unproven = scopes(&d, &token, false);
    assert!(
        unproven.contains(&BUDGET.to_string()),
        "a cookie alone keeps the budget: {unproven:?}"
    );
    assert!(
        !unproven
            .iter()
            .any(|s| s.contains(":write:") && !s.starts_with(ikigai_gonk::admit::UNPROVEN_PREFIX)),
        "and still no write: {unproven:?}"
    );
    assert_eq!(
        store_budget(&d, &token, false),
        Duration::from_millis(15_000)
    );
    assert_eq!(
        store_budget(&d, &token, true),
        Duration::from_millis(15_000)
    );
}

/// ★ Step 1 of ledger #4810, past the write bound: the session's scopes from
/// `Passkeys::identity` hold the budget, `restore` does not, and both a signed and an unsigned
/// page read get the grant's 15 s from the store.
#[test]
fn past_the_write_bound_a_session_keeps_the_store_budget_grant() {
    let mut d = door();
    let mut grant = grants_for("default", Authority::Write).unwrap();
    grant.push(BUDGET.to_string());
    let token = person(&d, "budgeted", &grant);
    backdate_and_reopen(&mut d, identity::SESSION_SECONDS + 3_600);

    let now = identity::now_seconds();
    let who =
        d.rp.identity(&token, now)
            .expect("still reads past the write bound");
    assert!(
        who.scopes.contains(&BUDGET.to_string()),
        "the budget is kept past the write bound: {:?}",
        who.scopes
    );
    assert!(
        !who.restore.contains(&BUDGET.to_string()),
        "and a fresh sign-in has no budget to restore: {:?}",
        who.restore
    );
    assert!(who.restore.iter().any(|s| s.contains(":write:")));
    assert_eq!(who.write_seconds(now), 0);
    assert_eq!(
        store_budget(&d, &token, false),
        Duration::from_millis(15_000)
    );
    assert_eq!(
        store_budget(&d, &token, true),
        Duration::from_millis(15_000)
    );
}

/// A grant of reads plus a budget changes no state: its session's write is 0 from sign-in.
#[test]
fn a_reads_and_budget_grant_has_no_write_from_sign_in() {
    let d = door();
    let token = person(&d, "reader", &reads_and(&[BUDGET]));
    let now = identity::now_seconds();
    let who = d.rp.identity(&token, now).unwrap();
    assert_eq!(who.write_seconds(now), 0);
    assert!(who.restore.is_empty(), "{:?}", who.restore);
    assert_eq!(
        store_budget(&d, &token, false),
        Duration::from_millis(15_000)
    );
}

/// ★ The consequence ledger #4810 brings (`doors::writes_somewhere` judges by `split_unproven`):
/// a grant of reads plus a budget no longer counts as writing, so with nothing saved it holds
/// no workspace grant (writers only, 2026-12-05). One write scope beside them and it holds both.
#[test]
fn a_reads_and_budget_grant_holds_no_workspace_save() {
    let d = door();
    let reader = person(&d, "reader", &reads_and(&[BUDGET]));
    assert_eq!(
        workspace_scopes(&d, &reader),
        Vec::<String>::new(),
        "reads plus a budget, nothing saved: no workspace grant"
    );
    let writer = person(
        &d,
        "writer",
        &reads_and(&[BUDGET, "urn:cap:ledger:comment:default"]),
    );
    let held = workspace_scopes(&d, &writer);
    assert_eq!(held.len(), 2, "reads, a budget and a write: both {held:?}");
    assert!(held
        .iter()
        .any(|s| s.starts_with(ikigai_gonk::workspace_store::WRITE)));
}

/// Ledger #4768 beside ledger #4810: a person of reads plus a budget who saved versions while
/// they could write keeps the READ of their own partition, and still never the save.
#[test]
fn a_reads_and_budget_person_with_saved_versions_keeps_the_read_not_the_save() {
    let d = door();
    let token = person(&d, "downgraded", &reads_and(&[BUDGET]));
    let now = identity::now_seconds();
    let person_iri = d.rp.identity(&token, now).unwrap().enrolled.person;
    let atom = br#"{"label":"Mine","layout":{"pane":"item"},"panes":{"item":{"label":"Item","content":"lens:gonk-item:resource:urn:iki:ledger:default:item:1"}}}"#;
    d.door
        .workspaces
        .as_ref()
        .unwrap()
        .save(
            &format!("urn:iki:ui:workspace:person:{person_iri}:name:item"),
            atom,
            chrono::Utc::now(),
            None,
        )
        .expect("a saved version");
    assert_eq!(
        workspace_scopes(&d, &token),
        vec![format!(
            "{}{person_iri}",
            ikigai_gonk::workspace_store::READ
        )],
        "the read of their own partition, and no save"
    );
}

/// A slow read small enough to run in milliseconds: nine rows, each growing a string of a
/// million characters. It outlasts a 1 ms base and is nowhere near a 15 s grant.
const SLOW_READ: &str = r#"SELECT*WHERE{VALUES?a{"1""2""3"}VALUES?b{"1""2""3"}BIND(STRLEN(REPLACE(REPLACE(REPLACE(REPLACE(REPLACE(CONCAT(?a,?b,"xxxxxxxxxx"),"x","xxxxxxxxxx"),"x","xxxxxxxxxx"),"x","xxxxxxxxxx"),"x","xxxxxxxxxx"),"x","xxxxxxxxxx"))AS?n)}"#;

/// ★ Between the door and the store: a hub whose base is 1 ms, and a read that outlasts it,
/// issued under the capability the door computes for a page `GET` with no `Gonk-Proof`. With
/// the budget in the grant it is answered; the same grant without the budget is refused
/// over-budget.
#[test]
fn a_read_past_the_base_is_answered_under_the_budget_and_refused_without_it() {
    use futures::executor::block_on;
    use ikigai_core::{ArgRef, Error, Iri, Request, Verb};

    let d = door();
    let store = ikigai_store::DurableStore::in_memory()
        .unwrap()
        .with_time_budget(TimeBudget::new(Duration::from_millis(1)).with_max_overdue(64));
    let hub = ikigai_gonk::compose(store);
    block_on(
        hub.issue(
            Request::new(Verb::Sink, Iri::parse("urn:iki:ledger:append").unwrap())
                .with_arg("content", ArgRef::Inline(b"seed".to_vec())),
            &Capability::root(),
        ),
    )
    .expect("a seed item");
    let select = || {
        Request::new(
            Verb::Source,
            Iri::parse("urn:iki:store:graph-select").unwrap(),
        )
        .with_arg("query", ArgRef::Inline(SLOW_READ.as_bytes().to_vec()))
        .with_arg(
            "graph",
            ArgRef::Inline(b"urn:iki:ledger:graph:default".to_vec()),
        )
    };

    let budgeted = person(&d, "budgeted", &reads_and(&[BUDGET]));
    let answered = block_on(hub.issue(select(), &cap(&d, &budgeted, false)))
        .expect("under the budget grant the read is answered");
    assert!(!answered.bytes.is_empty());

    let plain = person(&d, "plain", &reads_and(&[]));
    match block_on(hub.issue(select(), &cap(&d, &plain, false))) {
        Err(Error::OverBudget { detail }) | Err(Error::Timeout(detail)) => {
            assert!(detail.contains("time budget"), "{detail}")
        }
        other => panic!("without the budget the read is refused over-budget, got {other:?}"),
    }
}
