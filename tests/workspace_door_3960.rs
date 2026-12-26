//! Ledger #3960 (workspace proposal 17), through the HTTP door: a signed-in person reads and
//! saves their OWN workspaces, and nobody else's. The store is bound in the page space
//! (`web::space_with`), and the door's capability ([`doors::http_cap`]) gives each live passkey
//! session whose grant can write read and write on
//! `urn:cap:ui:workspace:{read,write}:person:{their own person}` only
//! (`grants::workspace_grants`); a read-only session gets neither (writers only, 2026-12-05),
//! unless the person saved versions while they could write: then the read of their own
//! partition alone (ledger #4768, 2026-12-06).
//!
//! ★ Both need the session's proof of possession (ledger #4543): every request here carries a
//! `Gonk-Proof` signed by the key the browser bound at its sign-in, as the page's script signs
//! its writes, and a cookie alone neither reads nor saves a workspace.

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
        revs: Default::default(),
        decision: Default::default(),
    });
    let door = doors::HttpDoor {
        anonymous: grants_for("default", Authority::Write).unwrap(),
        public: Vec::new(),
        bind: "127.0.0.1:1062".parse().unwrap(),
        passkeys: Some(Arc::clone(&rp)),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        workspaces: Some(Versions::at(data.path().join("workspaces"))),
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
        r#"{{"label":"{label}","layout":{{"pane":"item"}},"panes":{{"item":{{"label":"Item","content":"lens:gonk-item:resource:urn:iki:ledger:default:item:1"}}}}}}"#
    )
    .into_bytes()
}

fn save_as(
    g: &Gonk,
    token: Option<&str>,
    how: Proof,
    iri: &str,
    label: &str,
) -> Result<String, Error> {
    let request = Request::new(Verb::Sink, Iri::parse(iri).unwrap())
        .with_arg("content", ArgRef::Inline(atom(label)));
    block_on(g.kernel.issue(request, &door_cap(g, "POST", token, how)))
        .map(|r| String::from_utf8(r.bytes.to_vec()).unwrap())
}

fn read_as(g: &Gonk, token: Option<&str>, how: Proof, iri: &str) -> Result<String, Error> {
    let request = Request::new(Verb::Source, Iri::parse(iri).unwrap());
    block_on(g.kernel.issue(request, &door_cap(g, "GET", token, how)))
        .map(|r| String::from_utf8(r.bytes.to_vec()).unwrap())
}

/// A signed save, as the page's script makes one.
fn save(g: &Gonk, token: Option<&str>, iri: &str, label: &str) -> Result<String, Error> {
    save_as(g, token, Proof::Signed, iri, label)
}

/// A signed read, as the page's script makes one.
fn read(g: &Gonk, token: Option<&str>, iri: &str) -> Result<String, Error> {
    read_as(g, token, Proof::Signed, iri)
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

/// ★ Ledger #4543 under the store: a copied cookie with no proof of possession neither saves
/// nor reads even its own person's workspace, and nothing is written; the same session, signed,
/// does both.
#[test]
fn a_cookie_alone_neither_saves_nor_reads_a_workspace() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let mine = workspace(&alice);
    denied(
        save_as(&g, Some(&at_alice), Proof::CookieOnly, &mine, "Copied"),
        "an unsigned save of alice's own",
    );
    assert!(
        !g.data.path().join("workspaces").exists(),
        "an unsigned save wrote nothing"
    );
    save(&g, Some(&at_alice), &mine, "Mine").expect("a signed save lands");
    denied(
        read_as(&g, Some(&at_alice), Proof::CookieOnly, &mine),
        "an unsigned read of alice's own",
    );
    assert!(read(&g, Some(&at_alice), &mine)
        .unwrap()
        .contains("\"Mine\""));
}

/// ★ The save lapses with the session's write bound, as every other write a session holds does
/// (`doors::http_proven_identity`), and the read lasts the session: past the bound, a signed
/// save of the person's own workspace is `Denied` and writes nothing, and a signed read still
/// answers the version saved before.
#[test]
fn past_the_write_bound_the_save_is_denied_and_the_read_still_works() {
    let mut g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let mine = workspace(&alice);
    save(&g, Some(&at_alice), &mine, "Before").expect("a save before the write bound lands");

    backdate_and_reopen(&mut g, identity::SESSION_SECONDS + 3_600);
    denied(
        save(&g, Some(&at_alice), &mine, "After"),
        "a signed save past the write bound",
    );
    let latest = read(&g, Some(&at_alice), &mine).expect("the read outlasts the write bound");
    assert!(latest.contains("\"Before\""), "{latest}");
    assert!(
        read(&g, Some(&at_alice), &format!("{mine}:version:2")).is_err(),
        "nothing was saved past the bound"
    );
}

/// ★ The session's own workspace scopes the door gives `token`, signed: those that name the
/// workspace store's read or write family.
fn workspace_scopes(g: &Gonk, token: &str) -> Vec<String> {
    workspace_scopes_as(g, token, Proof::Signed)
}

/// [`workspace_scopes`], signed or with the cookie alone.
fn workspace_scopes_as(g: &Gonk, token: &str, how: Proof) -> Vec<String> {
    let mut headers = vec![
        ("host".to_string(), "localhost:1062".to_string()),
        (
            "cookie".to_string(),
            format!("{}={token}", identity::SESSION_COOKIE),
        ),
    ];
    if how == Proof::Signed {
        headers.push((identity::PROOF_HEADER.to_string(), proof(g, "GET")));
    }
    let request = ikigai_web::HttpRequest {
        method: "GET".into(),
        path: "/k".into(),
        raw_target: "/k".into(),
        query: Vec::new(),
        headers,
        body: Vec::new(),
        peer: Some("127.0.0.1".parse::<IpAddr>().unwrap()),
    };
    doors::http_scopes(&g.door, &request, identity::now_seconds())
        .into_iter()
        .filter(|s| {
            s.contains(ikigai_gonk::workspace_store::READ)
                || s.contains(ikigai_gonk::workspace_store::WRITE)
        })
        .collect()
}

/// ★ Writers only (Brian, 2026-12-05): a session whose grant cannot write anywhere, here a
/// read-only invite, is given NO workspace grant: no scope (nor unproven marker) for its own
/// partition, and a signed read and a signed save of it are both `Denied`, writing nothing.
#[test]
fn a_read_only_invite_holds_no_workspace_neither_read_nor_save() {
    let g = gonk();
    let (reader, at_reader) = person_with(&g, "reader", Authority::Read);
    assert_eq!(
        workspace_scopes(&g, &at_reader),
        Vec::<String>::new(),
        "a read-only session holds no workspace scope"
    );
    let mine = workspace(&reader);
    // The sentence the person sees names the grant the session lacks.
    let refused = save(&g, Some(&at_reader), &mine, "Mine").unwrap_err();
    assert!(matches!(refused, Error::Denied(_)), "{refused:?}");
    assert!(
        refused
            .to_string()
            .contains("capability does not grant `urn:cap:ui:workspace:write:*`"),
        "{refused}"
    );
    let refused = read(&g, Some(&at_reader), &mine).unwrap_err();
    assert!(matches!(refused, Error::Denied(_)), "{refused:?}");
    assert!(
        refused
            .to_string()
            .contains("capability does not grant `urn:cap:ui:workspace:read:*`"),
        "{refused}"
    );
    assert!(
        !g.data.path().join("workspaces").exists(),
        "a read-only session wrote nothing"
    );
    // A writer on the same door still holds both, for its own partition alone.
    let (_, at_writer) = person(&g, "writer");
    assert_eq!(workspace_scopes(&g, &at_writer).len(), 2);
}

/// ★ Writers only judges the session's WHOLE grant: a writer past its write bound, whose writes
/// the door has moved to `restore`, keeps its own workspace READ (the save lapses,
/// [`past_the_write_bound_the_save_is_denied_and_the_read_still_works`]).
#[test]
fn a_writer_past_the_write_bound_keeps_its_workspace_read() {
    let mut g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let mine = workspace(&alice);
    save(&g, Some(&at_alice), &mine, "Before").expect("a save before the write bound lands");
    backdate_and_reopen(&mut g, identity::SESSION_SECONDS + 3_600);
    assert_eq!(
        workspace_scopes(&g, &at_alice),
        [format!("{}{alice}", ikigai_gonk::workspace_store::READ)],
        "past the write bound, the read alone"
    );
    let latest = read(&g, Some(&at_alice), &mine).expect("the lapsed writer reads its own");
    assert!(latest.contains("\"Before\""), "{latest}");
}

// ── Ledger #4768: a writer downgraded to read-only keeps reading what they saved ──────────────
//
// Decision (Brian, 2026-12-06): a person whose grant can no longer write, and who has saved
// workspace versions, keeps the READ of their own partition and nothing more. The owner
// downgrades and upgrades a person the way the command line does (`passkey grant add`, then
// `passkey remove-grant`), and the session's next request sees the person's new grants.

/// The grant a read-only person holds on `default`, defined once in `grants.json`.
const READ_ONLY: &str = "read-only";
/// The grant a writer holds on `default`, defined once in `grants.json`.
const WRITER: &str = "writer-again";

/// Move `name`'s person from the grant `from` to the grant `to` (defined with `authority`), as
/// the owner does at the command line: the new grant first, since a person's last grant
/// cannot be removed.
fn regrant(g: &Gonk, name: &str, from: &str, to: &str, authority: Authority) {
    ikigai_gonk::quic::put_grant(
        &g.layout,
        to,
        &grants_for("default", authority).unwrap(),
        true,
    )
    .unwrap();
    let label = Authenticator::named(name).label();
    identity::add_grant(&g.layout, identity::Which::Label(&label), to, 0).expect("grant added");
    identity::remove_grant(&g.layout, identity::Which::Label(&label), from, 0)
        .expect("grant removed");
}

/// `name`, invited as a writer, downgraded to read-only.
fn downgrade(g: &Gonk, name: &str) {
    regrant(g, name, name, READ_ONLY, Authority::Read);
}

/// ★ A writer saves, is downgraded, and still lists and reads every version saved; the door
/// gives the read of their own partition alone, never the save.
#[test]
fn a_downgraded_writer_lists_and_reads_every_version_saved() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let mine = workspace(&alice);
    save(&g, Some(&at_alice), &mine, "First").unwrap();
    save(&g, Some(&at_alice), &mine, "Second").unwrap();

    downgrade(&g, "alice");
    assert_eq!(
        workspace_scopes(&g, &at_alice),
        [format!("{}{alice}", ikigai_gonk::workspace_store::READ)],
        "downgraded: the read of their own partition, and no save"
    );
    let listed = read(&g, Some(&at_alice), &format!("{mine}:versions")).expect("lists");
    assert!(
        listed.contains("\"version\":1") && listed.contains("\"version\":2"),
        "{listed}"
    );
    for (n, label) in [(1, "First"), (2, "Second")] {
        let version = read(&g, Some(&at_alice), &format!("{mine}:version:{n}")).expect("reads");
        assert!(version.contains(&format!("\"{label}\"")), "{version}");
    }
    assert!(read(&g, Some(&at_alice), &mine)
        .expect("reads the latest")
        .contains("\"Second\""));
}

/// ★ A save after the downgrade is refused, the refusal names the write it needs, and nothing
/// is written.
#[test]
fn a_downgraded_writer_cannot_save() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let mine = workspace(&alice);
    save(&g, Some(&at_alice), &mine, "Before").unwrap();

    downgrade(&g, "alice");
    let refused = save(&g, Some(&at_alice), &mine, "After").unwrap_err();
    assert!(matches!(refused, Error::Denied(_)), "{refused:?}");
    // The kernel refuses the save at the Sink's floor, naming the write it needs: the endpoint
    // is never entered.
    let refused = refused.to_string();
    assert!(
        refused.contains("capability does not grant `urn:cap:ui:workspace:write:*`"),
        "the refusal names the write it lacks: {refused}"
    );
    assert!(
        read(&g, Some(&at_alice), &format!("{mine}:version:2")).is_err(),
        "nothing was saved after the downgrade"
    );
}

/// ★ Reading never crosses people: a downgraded A reads their own, and not B's.
#[test]
fn a_downgraded_writer_cannot_read_another_persons_workspaces() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let (bob, at_bob) = person(&g, "bob");
    save(&g, Some(&at_alice), &workspace(&alice), "Alice's").unwrap();
    let bobs = workspace(&bob);
    save(&g, Some(&at_bob), &bobs, "Bob's").unwrap();

    downgrade(&g, "alice");
    assert!(read(&g, Some(&at_alice), &workspace(&alice)).is_ok());
    denied(
        read(&g, Some(&at_alice), &bobs),
        "downgraded alice reads bob's",
    );
    denied(
        read(&g, Some(&at_alice), &format!("{bobs}:versions")),
        "downgraded alice lists bob's",
    );
    denied(
        read(&g, Some(&at_alice), &format!("{bobs}:version:1")),
        "downgraded alice reads bob's version 1",
    );
}

/// ★ A writer downgraded before saving anything holds no workspace, as a read-only invite
/// holds none ([`a_read_only_invite_holds_no_workspace_neither_read_nor_save`]).
#[test]
fn a_downgraded_writer_with_nothing_saved_holds_no_workspace() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    downgrade(&g, "alice");
    assert_eq!(workspace_scopes(&g, &at_alice), Vec::<String>::new());
    denied(
        read(&g, Some(&at_alice), &workspace(&alice)),
        "a read of nothing saved",
    );
}

/// ★ Upgraded back to write, the person saves again, on top of the versions they had.
#[test]
fn an_upgrade_back_to_write_saves_on_top_of_the_versions_kept() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let mine = workspace(&alice);
    save(&g, Some(&at_alice), &mine, "First").unwrap();
    downgrade(&g, "alice");
    assert!(save(&g, Some(&at_alice), &mine, "Refused").is_err());

    regrant(&g, "alice", READ_ONLY, WRITER, Authority::Write);
    assert_eq!(workspace_scopes(&g, &at_alice).len(), 2, "both again");
    let saved = save(&g, Some(&at_alice), &mine, "Second").expect("saves again");
    assert!(saved.contains("\"version\":2"), "{saved}");
    assert!(read(&g, Some(&at_alice), &format!("{mine}:version:1"))
        .unwrap()
        .contains("\"First\""));
}

/// ★ The kept read needs the session's proof of possession, as every workspace grant does
/// (ledger #4543): a downgraded person with saved versions who presents the cookie alone holds
/// only the read's unproven marker, and neither the read nor the `:versions` list answers.
#[test]
fn a_downgraded_writers_kept_read_needs_the_proof_of_possession() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let mine = workspace(&alice);
    save(&g, Some(&at_alice), &mine, "Saved").unwrap();
    downgrade(&g, "alice");

    let read_scope = format!("{}{alice}", ikigai_gonk::workspace_store::READ);
    assert_eq!(
        workspace_scopes_as(&g, &at_alice, Proof::CookieOnly),
        [format!(
            "{}{read_scope}",
            ikigai_gonk::admit::UNPROVEN_PREFIX
        )],
        "the cookie alone: the unproven marker, and no read"
    );
    denied(
        read_as(&g, Some(&at_alice), Proof::CookieOnly, &mine),
        "an unsigned read of alice's kept workspace",
    );
    denied(
        read_as(
            &g,
            Some(&at_alice),
            Proof::CookieOnly,
            &format!("{mine}:versions"),
        ),
        "an unsigned list of alice's kept versions",
    );
}

/// ★ [`a_downgraded_writers_kept_read_needs_the_proof_of_possession`]'s twin: the same
/// session, signed, holds the read, and both answer.
#[test]
fn a_downgraded_writers_kept_read_answers_with_the_proof_of_possession() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let mine = workspace(&alice);
    save(&g, Some(&at_alice), &mine, "Saved").unwrap();
    downgrade(&g, "alice");

    assert_eq!(
        workspace_scopes_as(&g, &at_alice, Proof::Signed),
        [format!("{}{alice}", ikigai_gonk::workspace_store::READ)]
    );
    assert!(read_as(&g, Some(&at_alice), Proof::Signed, &mine)
        .expect("a signed read answers")
        .contains("\"Saved\""));
    assert!(read_as(
        &g,
        Some(&at_alice),
        Proof::Signed,
        &format!("{mine}:versions")
    )
    .expect("a signed list answers")
    .contains("\"version\":1"));
}

/// ★ A store the door cannot read gives no read (`doors::has_saved`): a downgraded person with
/// saved versions, judged against a store whose partition cannot be listed, holds no workspace
/// scope. A disk error never widens a grant.
#[test]
fn a_store_that_cannot_be_read_keeps_no_read() {
    let mut g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    save(&g, Some(&at_alice), &workspace(&alice), "Saved").unwrap();
    downgrade(&g, "alice");
    assert_eq!(
        workspace_scopes(&g, &at_alice).len(),
        1,
        "readable: the read"
    );

    // A store rooted at a plain file: listing any person's partition fails with an error that
    // is not "not found".
    let file = g.data.path().join("not-a-directory");
    std::fs::write(&file, b"").unwrap();
    assert!(
        Versions::at(&file).has_saved(&alice).is_err(),
        "the store answers an error"
    );
    g.door.workspaces = Some(Versions::at(&file));
    assert_eq!(
        workspace_scopes(&g, &at_alice),
        Vec::<String>::new(),
        "a store that cannot be read gives no workspace scope"
    );
}

/// ★ What an action declares is what it enforces: `urn:kernel:actions` offers the workspace
/// store's Sink to a writer and not to a downgraded person who can only read, and still offers
/// that person its Source.
#[test]
fn the_actions_list_offers_a_downgraded_person_no_save() {
    const STORE: &str = "urn:iki:ui:workspace:person:{rest}";
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    save(&g, Some(&at_alice), &workspace(&alice), "Saved").unwrap();
    let offered = |g: &Gonk, verb: &str| -> bool {
        let request = Request::new(Verb::Source, Iri::parse("urn:kernel:actions").unwrap())
            .with_arg("verb", ArgRef::Inline(verb.as_bytes().to_vec()));
        let cap = door_cap(g, "GET", Some(&at_alice), Proof::Signed);
        let list = block_on(g.kernel.issue(request, &cap)).expect("the actions list answers");
        String::from_utf8_lossy(&list.bytes)
            .lines()
            .any(|line| line.trim() == STORE)
    };
    assert!(offered(&g, "sink"), "a writer is offered the save");
    assert!(offered(&g, "source"), "a writer is offered the read");
    downgrade(&g, "alice");
    assert!(offered(&g, "source"), "the read is still offered");
    assert!(
        !offered(&g, "sink"),
        "the save is not offered to a person who cannot save"
    );
}
