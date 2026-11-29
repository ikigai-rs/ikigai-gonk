//! Ledger #3960 (workspace proposal 17), through the HTTP door: a signed-in person reads and
//! saves their OWN workspaces, and nobody else's. The store is bound in the page space
//! (`web::space_with`), and the door's capability ([`doors::http_cap`]) gives each live passkey
//! session read and write on `urn:cap:ui:workspace:{read,write}:person:{their own person}` only
//! (`grants::workspace_grants`).

mod common;

use std::net::IpAddr;
use std::sync::Arc;

use common::Authenticator;
use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Error, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::{self, Passkeys, Purpose};
use ikigai_gonk::workspace_store::Versions;
use ikigai_gonk::{doors, quic, web};
use ikigai_store::DurableStore;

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
    let rp = Arc::new(Passkeys::new(layout.clone(), 1062));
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

/// A person of their own: an invite, an enrollment, and a live session's cookie.
fn person(g: &Gonk, name: &str) -> (String, String) {
    let auth = Authenticator::named(name);
    let scopes = grants_for("default", Authority::Write).unwrap();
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
            auth.login_body(&challenge, g.rp.origin(), 1).as_bytes(),
            now,
        )
        .expect("signs in")
        .0;
    (enrolled.person, token)
}

/// The capability the HTTP door computes for a loopback `method` carrying `token`'s cookie.
fn door_cap(g: &Gonk, method: &str, token: Option<&str>) -> Capability {
    let mut headers = vec![("host".to_string(), "localhost:1062".to_string())];
    if let Some(token) = token {
        headers.push((
            "cookie".to_string(),
            format!("{}={token}", identity::SESSION_COOKIE),
        ));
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
        r#"{{"label":"{label}","layout":{{"pane":"item"}},"panes":{{"item":{{"label":"Item","content":"lens:gonk-item:resource:urn:iki:ledger:default:item:1"}}}}}}"#
    )
    .into_bytes()
}

fn save(g: &Gonk, token: Option<&str>, iri: &str, label: &str) -> Result<String, Error> {
    let request = Request::new(Verb::Sink, Iri::parse(iri).unwrap())
        .with_arg("content", ArgRef::Inline(atom(label)));
    block_on(g.kernel.issue(request, &door_cap(g, "POST", token)))
        .map(|r| String::from_utf8(r.bytes.to_vec()).unwrap())
}

fn read(g: &Gonk, token: Option<&str>, iri: &str) -> Result<String, Error> {
    let request = Request::new(Verb::Source, Iri::parse(iri).unwrap());
    block_on(g.kernel.issue(request, &door_cap(g, "GET", token)))
        .map(|r| String::from_utf8(r.bytes.to_vec()).unwrap())
}

fn denied(result: Result<String, Error>, what: &str) {
    match result {
        Err(Error::Denied(_)) => {}
        other => panic!("{what}: expected Denied, got {other:?}"),
    }
}

#[test]
fn a_person_saves_and_reads_their_own_workspace_through_the_door() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let mine = workspace(&alice);
    let saved = save(&g, Some(&at_alice), &mine, "Mine").expect("alice saves her own");
    assert!(saved.contains("\"version\":1"), "{saved}");
    assert!(read(&g, Some(&at_alice), &mine)
        .expect("alice reads her own")
        .contains("\"Mine\""));
    // Kept under the data directory the face was given.
    assert!(g.data.path().join("workspaces").is_dir());
}

#[test]
fn person_a_cannot_read_or_write_person_bs_partition_through_the_door() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let (bob, at_bob) = person(&g, "bob");
    assert_ne!(alice, bob, "two people");
    let bobs = workspace(&bob);
    save(&g, Some(&at_bob), &bobs, "Bob's").expect("bob saves his own");

    denied(read(&g, Some(&at_alice), &bobs), "alice reads bob's");
    denied(
        read(&g, Some(&at_alice), &format!("{bobs}:version:1")),
        "alice reads bob's version 1",
    );
    denied(
        read(&g, Some(&at_alice), &format!("{bobs}:versions")),
        "alice lists bob's versions",
    );
    denied(
        save(&g, Some(&at_alice), &bobs, "Alice's"),
        "alice writes bob's",
    );
    // Bob's partition is as he left it.
    let latest = read(&g, Some(&at_bob), &bobs).unwrap();
    assert!(latest.contains("\"Bob's\""), "{latest}");
    assert!(read(&g, Some(&at_bob), &format!("{bobs}:version:2")).is_err());
}

#[test]
fn a_caller_with_no_session_holds_no_workspace() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let mine = workspace(&alice);
    save(&g, Some(&at_alice), &mine, "Mine").unwrap();
    // The anonymous loopback caller writes the ledger here, and still holds no workspace.
    denied(read(&g, None, &mine), "anonymous reads alice's");
    denied(save(&g, None, &mine, "Theirs"), "anonymous writes alice's");
}
