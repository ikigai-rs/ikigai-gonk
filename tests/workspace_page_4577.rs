//! Ledger #4577 (workspace proposal 16): a workspace as a page in gonk's door, ikigai-ui's
//! shell over the store's atom, read under the CALLER's capability.

#![allow(dead_code)]
mod common;

use std::io::{Read, Write};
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
    kernel: Arc<Kernel>,
    /// The HTTP door, served for real on this address (the same kernel and capability).
    addr: std::net::SocketAddr,
}

fn gonk() -> Gonk {
    let home = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(home.path());
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let rp = relying_party(&layout, addr.port());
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
        bind: addr,
        passkeys: Some(Arc::clone(&rp)),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
    };
    let kernel = Arc::new(doors::http_kernel(hub, web::space(face)));
    {
        let (kernel, door) = (Arc::clone(&kernel), door.clone());
        std::thread::spawn(move || {
            runtime.block_on(ikigai_web::serve_with_listener(
                kernel,
                doors::http_cap(door.clone()),
                listener,
                doors::edge_config(door),
            ))
        });
    }
    Gonk {
        kernel,
        addr,
        _home: home,
        data,
        layout,
        rp,
        door,
    }
}

/// The relying party on `layout`, its sessions lasting [`SESSION_HOURS`]: past the write bound
/// ([`identity::SESSION_SECONDS`]) a session still reads.
fn relying_party(layout: &quic::Layout, port: u16) -> Arc<Passkeys> {
    Arc::new(Passkeys::new(layout.clone(), port).with_max_seconds(SESSION_HOURS * 3_600))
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
    g.rp = relying_party(&g.layout, g.addr.port());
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
    let mut headers = vec![("host".to_string(), format!("localhost:{}", g.addr.port()))];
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

/// One GET over real HTTP, as a browser sends it: the session cookie, and with `signed` the
/// `Gonk-Proof` the page's script signs (a navigation carries none). Status and body.
fn get(g: &Gonk, path: &str, token: Option<&str>, signed: bool) -> (u16, String) {
    let mut head = format!(
        "GET {path} HTTP/1.1\r\nHost: localhost:{}\r\nAccept: text/html,*/*;q=0.8\r\nSec-Fetch-Site: same-origin\r\nConnection: close\r\n",
        g.addr.port()
    );
    if let Some(token) = token {
        head.push_str(&format!("Cookie: gonk_session={token}\r\n"));
        if signed {
            let (name, value) = ProofKey::new().header(g.addr, token, "GET", path);
            head.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    head.push_str("\r\n");
    let mut stream = std::net::TcpStream::connect(g.addr).unwrap();
    stream.write_all(head.as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let response = String::from_utf8_lossy(&raw).into_owned();
    let status = response
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or_else(|| panic!("no status for GET {path}: {response}"));
    (status, response)
}

/// One POST over real HTTP, as the shell's form sends it, with the proof when `signed`.
fn post(g: &Gonk, path: &str, token: &str, signed: bool, body: &str) -> (u16, String) {
    let mut head = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: text/html,*/*;q=0.8\r\nOrigin: http://localhost:{port}\r\nContent-Type: application/json\r\nSec-Fetch-Site: same-origin\r\nCookie: gonk_session={token}\r\nContent-Length: {len}\r\nConnection: close\r\n",
        port = g.addr.port(),
        len = body.len()
    );
    if signed {
        let (name, value) = ProofKey::new().header(g.addr, token, "POST", path);
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    head.push_str(body);
    let mut stream = std::net::TcpStream::connect(g.addr).unwrap();
    stream.write_all(head.as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let response = String::from_utf8_lossy(&raw).into_owned();
    let status = response
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or_else(|| panic!("no status for POST {path}: {response}"));
    (status, response)
}

fn save(g: &Gonk, person: &str, token: &str, label: &str) -> String {
    let ws = workspace(person);
    issue(
        g,
        Verb::Sink,
        &ws,
        &[("content", std::str::from_utf8(&atom(label)).unwrap())],
        Some(token),
    )
    .unwrap();
    ws
}

fn path_of(ws: &str) -> String {
    format!("/workspace/{ws}")
}

#[test]
fn a_navigation_with_only_the_cookie_gets_the_shell_and_a_signed_fetch_gets_the_workspace() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let ws = save(&g, &alice, &at_alice, "Alice's desk");
    // The navigation: the cookie, no proof. The shell and a note, never the workspace.
    let (status, nav) = get(&g, &path_of(&ws), Some(&at_alice), false);
    assert_eq!(status, 200, "{nav}");
    assert!(nav.contains("data-workspace-pending"), "{nav}");
    assert!(nav.contains("/static/workspace.js"), "{nav}");
    assert!(!nav.contains("First pane"), "{nav}");
    // The region, as the page's script asks for it: refused unsigned, served signed.
    let region = format!("/workspace-region/resource/{ws}");
    let (status, _) = get(&g, &region, Some(&at_alice), false);
    assert_eq!(status, 403, "the cookie alone reads no workspace");
    let (status, body) = get(&g, &region, Some(&at_alice), true);
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("First pane") && body.contains("Second pane"),
        "{body}"
    );
    // The page itself, signed, is the whole workspace.
    let (status, body) = get(&g, &path_of(&ws), Some(&at_alice), true);
    assert_eq!(status, 200);
    assert!(body.contains("First pane"), "{body}");
    // No session: no workspace, and no shell with a note to be filled in.
    let (status, body) = get(&g, &path_of(&ws), None, false);
    assert_eq!(status, 403, "{body}");
    assert!(!body.contains("data-workspace-pending"), "{body}");
}

#[test]
fn person_a_cannot_read_person_bs_workspace_through_the_route() {
    let g = gonk();
    let (_alice, at_alice) = person(&g, "alice");
    let (bob, at_bob) = person(&g, "bob");
    let bobs = save(&g, &bob, &at_bob, "Bob's secret desk");
    for path in [path_of(&bobs), format!("/workspace-region/resource/{bobs}")] {
        let (status, body) = get(&g, &path, Some(&at_alice), true);
        assert_eq!(status, 403, "{path}: {body}");
        assert!(!body.contains("secret"), "{path}: {body}");
    }
}

fn sink_path(ws: &str, op: &str) -> String {
    format!("/workspace-sink/resource/{ws}:{op}")
}

#[test]
fn an_unsigned_save_post_is_refused_today() {
    // ★ Saving from the page waits on ikigai-ui's host fetch hook (ledger #4771): the shell's own
    // fetch carries the cookie and no proof, so its save is refused. Pinned so the day the hook
    // is wired this test is the one to change.
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let ws = save(&g, &alice, &at_alice, "Alice's desk");
    let unsigned = post(
        &g,
        &sink_path(&ws, "edit"),
        &at_alice,
        false,
        r#"{"op":"collapse","pane":"a","if-version":"1"}"#,
    );
    assert_eq!(unsigned.0, 403, "{unsigned:?}");
    let latest = issue(&g, Verb::Source, &ws, &[], Some(&at_alice)).unwrap();
    assert!(
        latest.contains("Alice's desk") && !latest.contains("collapsed"),
        "{latest}"
    );
}

#[test]
fn the_sink_route_saves_for_its_owner_and_for_no_one_else() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let (bob, at_bob) = person(&g, "bob");
    let bobs = save(&g, &bob, &at_bob, "Bob's secret desk");
    // Alice, signed, posts an edit of Bob's workspace: refused, and Bob's is still version 1.
    let (status, body) = post(
        &g,
        &sink_path(&bobs, "edit"),
        &at_alice,
        true,
        r#"{"op":"collapse","pane":"a","if-version":"1"}"#,
    );
    assert_eq!(status, 403, "{body}");
    let versions = issue(
        &g,
        Verb::Source,
        &format!("{bobs}:versions"),
        &[],
        Some(&at_bob),
    )
    .unwrap();
    assert_eq!(versions.matches("\"version\"").count(), 1, "{versions}");
    // Nor can she copy it: it is not shared with her.
    let (status, body) = post(
        &g,
        &sink_path(&bobs, "copy"),
        &at_alice,
        true,
        r#"{"label":"Mine"}"#,
    );
    assert_eq!(status, 403, "{body}");
    // The owner's own edit goes through the route, signed, and a stale one is a Conflict.
    let mine = save(&g, &alice, &at_alice, "Alice's desk");
    let (status, body) = post(
        &g,
        &sink_path(&mine, "edit"),
        &at_alice,
        true,
        r#"{"op":"collapse","pane":"a","if-version":"1"}"#,
    );
    assert_eq!(status, 200, "{body}");
    let (status, body) = post(
        &g,
        &sink_path(&mine, "edit"),
        &at_alice,
        true,
        r#"{"op":"expand","pane":"a","if-version":"1"}"#,
    );
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("changed in another window"), "{body}");
    // A copy is a new workspace of her own.
    let (status, body) = post(
        &g,
        &sink_path(&mine, "copy"),
        &at_alice,
        true,
        r#"{"label":"Alice second desk"}"#,
    );
    assert_eq!(status, 200, "{body}");
}

/// What an anonymous caller is served by name: none of ikigai-ui's operations, forms, outline
/// compilers or descriptors. ★ The screens and the example lenses the page draws are resolved
/// through the same names the page's own rendering uses, so those (and the static example data
/// they read) stay reachable by name; a lens reads under the caller's capability and says so in
/// words when it may not.
#[test]
fn an_anonymous_caller_is_served_none_of_ikigais_space_by_name() {
    let g = gonk();
    for path in ["/iki/ui/lens/name/operations", "/iki/ui/outline/compile"] {
        let (status, body) = get(&g, path, None, false);
        assert!(
            matches!(status, 403 | 404),
            "anonymous `{path}` answered {status}: {body}"
        );
    }
}

/// Every link and form of the page resolves: none answers 404 at the door.
#[test]
fn every_href_and_form_action_on_the_page_resolves() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let ws = save(&g, &alice, &at_alice, "Alice's desk");
    let (status, page) = get(&g, &path_of(&ws), Some(&at_alice), true);
    assert_eq!(status, 200);
    let attr = |name: &str| -> Vec<String> {
        page.split(&format!(" {name}=\""))
            .skip(1)
            .filter_map(|rest| rest.split('"').next())
            .map(|v| v.replace("&amp;", "&"))
            .collect()
    };
    let mut seen = 0;
    for href in attr("href").into_iter().chain(attr("src")) {
        if href.starts_with('#') || !href.starts_with('/') {
            continue;
        }
        seen += 1;
        let (status, body) = get(&g, &href, Some(&at_alice), true);
        assert_ne!(status, 404, "href `{href}` answers 404: {body}");
    }
    assert!(
        seen >= 5,
        "the page links its stylesheets and scripts: {seen}"
    );
    for action in attr("action") {
        let (status, body) = post(&g, &action, &at_alice, true, "");
        assert_ne!(status, 404, "form action `{action}`: {body}");
    }
    // Lensed views, as a page: a lens by name is served at the route the page links to.
    let lens = "/lens/name/contact-list/resource/urn%3Aiki%3Aui%3Aexample%3Agraph%3Acontact";
    let (status, body) = get(&g, lens, Some(&at_alice), true);
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("/ui/shell.js"), "{body}");
}

#[test]
fn the_page_draws_ikigai_uis_example_lenses_in_its_panes() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let ws = save(&g, &alice, &at_alice, "Alice's desk");
    let (_, body) = get(&g, &path_of(&ws), Some(&at_alice), true);
    // The contact list lens draws the example contacts; the graph lens draws its scene.
    assert!(body.contains("Second pane"), "{body}");
    assert!(body.to_lowercase().contains("contact"), "{body}");
}
