//! Ledger #4577 (workspace proposal 16): a workspace as a page in gonk's door, ikigai-ui's
//! shell over the store's atom, read under the CALLER's capability.

#![allow(dead_code)]
mod common;

use std::net::IpAddr;
use std::sync::Arc;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use common::{Authenticator, ProofKey};
use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Error, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::{self, Passkeys, Purpose};
use ikigai_gonk::workspace_store::Versions;
use ikigai_gonk::{doors, quic, web};
use ikigai_store::DurableStore;
use p256::ecdsa::{signature::Signer, Signature};

struct Gonk {
    _home: tempfile::TempDir,
    data: tempfile::TempDir,
    layout: quic::Layout,
    rp: Arc<Passkeys>,
    door: doors::HttpDoor,
    kernel: Kernel,
}

fn gonk() -> Gonk {
    let home = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(home.path());
    let rp = relying_party(&layout);
    let hub = Arc::new(ikigai_gonk::compose(DurableStore::in_memory().unwrap()));
    let face = Arc::new(web::Web {
        hub: Arc::clone(&hub),
        ledgers: vec!["default".to_string()],
        browse_roots: Vec::new().into(),
        passkeys: Arc::clone(&rp),
        rules: ikigai_gonk::rules::DEFAULT_RULES.into(),
        queue: ikigai_gonk::config::QueuePolicy::default(),
        epochs: None,
        holder_aliases: Default::default(),
        display: Default::default(),
        page_assets: Default::default(),
        projects: Default::default(),
        toolbox: false,
        faces: Vec::new(),
        inquiry: None,
        workspaces: Some(Versions::at(data.path().join("workspaces"))),
    });
    let door = doors::HttpDoor {
        anonymous: grants_for("default", Authority::Write).unwrap(),
        public: Vec::new(),
        bind: "127.0.0.1:1062".parse().unwrap(),
        passkeys: Some(Arc::clone(&rp)),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
    };
    Gonk {
        kernel: doors::http_kernel(hub, web::space(face)),
        _home: home,
        data,
        layout,
        rp,
        door,
    }
}

/// The relying party on `layout`, its sessions lasting [`SESSION_HOURS`]: past the write bound
/// ([`identity::SESSION_SECONDS`]) a session still reads.
fn relying_party(layout: &quic::Layout) -> Arc<Passkeys> {
    Arc::new(Passkeys::new(layout.clone(), 1062).with_max_seconds(SESSION_HOURS * 3_600))
}

/// `gonk.http.session_max_hours` here: longer than the write bound.
const SESSION_HOURS: u64 = 240;

/// Move every session back by `seconds`, as if it had signed in that much earlier, and open
/// the door again on the same config home, as a restart does: it reads `sessions.json` afresh.
fn backdate_and_reopen(g: &mut Gonk, seconds: u64) {
    let path = g.layout.sessions_json();
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for session in doc["sessions"].as_object_mut().unwrap().values_mut() {
        for field in ["issued", "expires"] {
            let at = session[field].as_u64().unwrap();
            session[field] = serde_json::Value::from(at - seconds);
        }
    }
    std::fs::write(&path, doc.to_string()).unwrap();
    g.rp = relying_party(&g.layout);
    g.door.passkeys = Some(Arc::clone(&g.rp));
}

/// A person of their own: an invite, an enrollment, and a live session's cookie, bound at the
/// sign-in to [`ProofKey::new`], the key the browser signs with.
fn person(g: &Gonk, name: &str) -> (String, String) {
    person_with(g, name, Authority::Write)
}

/// [`person`], invited with `authority` on the `default` ledger.
fn person_with(g: &Gonk, name: &str, authority: Authority) -> (String, String) {
    let auth = Authenticator::named(name);
    let scopes = grants_for("default", authority).unwrap();
    let code =
        identity::invite(&g.layout, name, &scopes, false, 30, identity::now_seconds()).unwrap();
    let now = identity::now_seconds();
    let challenge = g.rp.challenge(Purpose::Register, now).unwrap();
    let enrolled =
        g.rp.register(
            auth.register_body_labeled(&challenge, &code, g.rp.origin(), &auth.label())
                .as_bytes(),
            now,
        )
        .expect("enrolls");
    let challenge = g.rp.challenge(Purpose::Login, now).unwrap();
    let token =
        g.rp.login(
            ProofKey::new()
                .bind(&auth.login_body(&challenge, g.rp.origin(), 1))
                .as_bytes(),
            now,
        )
        .expect("signs in")
        .0;
    (enrolled.person, token)
}

/// A `Gonk-Proof` for `method` to `/k` by the browser's key, over a fresh door-issued nonce.
fn proof(g: &Gonk, method: &str) -> String {
    let now = identity::now_seconds();
    let nonce = g.rp.proof_nonce(now).unwrap();
    let message = identity::proof_message(method, "/k", now, &nonce);
    let signature: Signature = ProofKey::new().key.sign(message.as_bytes());
    format!(
        "{now}.{nonce}.{}",
        URL_SAFE_NO_PAD.encode(signature.to_bytes())
    )
}

/// How a request proves its session: signed, as the page's script signs, or the cookie alone.
#[derive(Clone, Copy, PartialEq)]
enum Proof {
    Signed,
    CookieOnly,
}

/// The capability the HTTP door computes for a loopback `method` carrying `token`'s cookie,
/// signed or not.
fn door_cap(g: &Gonk, method: &str, token: Option<&str>, how: Proof) -> Capability {
    let mut headers = vec![("host".to_string(), "localhost:1062".to_string())];
    if let Some(token) = token {
        headers.push((
            "cookie".to_string(),
            format!("{}={token}", identity::SESSION_COOKIE),
        ));
        if how == Proof::Signed {
            headers.push((identity::PROOF_HEADER.to_string(), proof(g, method)));
        }
    }
    let request = ikigai_web::HttpRequest {
        method: method.into(),
        path: "/k".into(),
        raw_target: "/k".into(),
        query: Vec::new(),
        headers,
        body: Vec::new(),
        peer: Some("127.0.0.1".parse::<IpAddr>().unwrap()),
    };
    doors::http_cap(g.door.clone())(&request)
}

fn workspace(person: &str) -> String {
    format!("urn:iki:ui:workspace:person:{person}:name:item")
}

fn atom(label: &str) -> Vec<u8> {
    format!(
        r#"{{"label":"{label}","layout":{{"split":"row","children":[{{"share":400,"pane":"a"}},{{"share":600,"pane":"b"}}]}},"panes":{{"a":{{"label":"First pane","content":"lens:contact-graph:resource:urn:iki:ui:example:graph:contact"}},"b":{{"label":"Second pane","content":"lens:contact-list:resource:urn:iki:ui:example:graph:contact"}}}}}}"#
    )
    .into_bytes()
}

fn issue(
    g: &Gonk,
    verb: Verb,
    iri: &str,
    args: &[(&str, &str)],
    token: Option<&str>,
) -> Result<String, Error> {
    let method = if verb == Verb::Sink { "POST" } else { "GET" };
    let request = args
        .iter()
        .fold(Request::new(verb, Iri::parse(iri).unwrap()), |r, (n, v)| {
            r.with_arg(*n, ArgRef::Inline(v.as_bytes().to_vec()))
        });
    block_on(
        g.kernel
            .issue(request, &door_cap(g, method, token, Proof::Signed)),
    )
    .map(|r| String::from_utf8(r.bytes.to_vec()).unwrap())
}

fn page(g: &Gonk, ws: &str, token: Option<&str>) -> Result<String, Error> {
    issue(
        g,
        Verb::Source,
        &format!("urn:iki:gonk:ui:page:workspace:{ws}"),
        &[],
        token,
    )
}

#[test]
fn a_person_opens_their_own_workspace_as_a_page_in_the_shell() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let mine = workspace(&alice);
    issue(
        &g,
        Verb::Sink,
        &mine,
        &[(
            "content",
            std::str::from_utf8(&atom("Alice's desk")).unwrap(),
        )],
        Some(&at_alice),
    )
    .unwrap();
    let html = page(&g, &mine, Some(&at_alice)).expect("the page");
    assert!(html.contains("<title>Alice"), "{html}");
    assert!(
        html.contains("First pane") && html.contains("Second pane"),
        "{html}"
    );
    assert!(html.contains("/ui/shell.js"), "{html}");
    assert!(
        html.contains("aria-label=\"gonk\""),
        "the gonk header: {html}"
    );
}

#[test]
fn person_a_cannot_open_person_bs_workspace_page() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let (bob, at_bob) = person(&g, "bob");
    let bobs = workspace(&bob);
    issue(
        &g,
        Verb::Sink,
        &bobs,
        &[(
            "content",
            std::str::from_utf8(&atom("Bob's secret desk")).unwrap(),
        )],
        Some(&at_bob),
    )
    .unwrap();
    assert!(
        page(&g, &bobs, Some(&at_bob))
            .unwrap()
            .contains("Bob&#39;s secret desk")
            || page(&g, &bobs, Some(&at_bob))
                .unwrap()
                .contains("Bob's secret desk")
    );
    match page(&g, &bobs, Some(&at_alice)) {
        Err(e) => assert!(!e.to_string().contains("secret"), "{e}"),
        Ok(html) => panic!("alice opened bob's page: {html}"),
    }
    let _ = alice;
    assert!(page(&g, &bobs, None).is_err(), "no session, no page");
}
