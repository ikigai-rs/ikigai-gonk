//! Ledger #4577 (workspace proposal 16): a workspace as a page in gonk's door, ikigai-ui's
//! shell over the store's atom, read under the CALLER's capability.

mod common;

use std::io::{Read, Write};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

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
    _data: tempfile::TempDir,
    layout: quic::Layout,
    rp: Arc<Passkeys>,
    door: doors::HttpDoor,
    kernel: Arc<Kernel>,
    /// The HTTP door, served for real on this address (the same kernel and capability).
    addr: std::net::SocketAddr,
    /// The door's access lines, as the host's access log would write them (ledger #3830).
    access: Arc<Mutex<Vec<String>>>,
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
        revs: Default::default(),
        decision: Default::default(),
    });
    let door = doors::HttpDoor {
        anonymous: grants_for("default", Authority::Write).unwrap(),
        public: Vec::new(),
        bind: addr,
        passkeys: Some(Arc::clone(&rp)),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        // The same store the pages bind, as the host does (ledger #4768).
        workspaces: face.workspaces.clone(),
    };
    let access = Arc::new(Mutex::new(Vec::new()));
    let lines = Arc::clone(&access);
    let log = ikigai_gonk::access::AccessLog::to(
        ikigai_gonk::access::Door::Http,
        Arc::new(move |line: &str| {
            if line.contains(" log:Access ") {
                lines.lock().unwrap().push(line.to_string())
            }
        }),
    );
    let kernel = Arc::new(doors::http_kernel_with(hub, web::space(face), Some(log)));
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
        _data: data,
        layout,
        rp,
        door,
        access,
    }
}

/// The relying party on `layout`, its sessions lasting [`SESSION_HOURS`]: past the write bound
/// ([`identity::SESSION_SECONDS`]) a session still reads.
fn relying_party(layout: &quic::Layout, port: u16) -> Arc<Passkeys> {
    Arc::new(Passkeys::new(layout.clone(), port).with_max_seconds(SESSION_HOURS * 3_600))
}

/// `gonk.http.session_max_hours` here: longer than the write bound.
const SESSION_HOURS: u64 = 240;

/// A person of their own, invited to write the `default` ledger: an invite, an enrollment, and
/// a live session's cookie, bound at the sign-in to [`ProofKey::new`], the key the browser signs
/// with.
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

/// The capability the HTTP door computes for a loopback `method` carrying `token`'s cookie and
/// the proof the page's script signs.
fn door_cap(g: &Gonk, method: &str, token: Option<&str>) -> Capability {
    let mut headers = vec![("host".to_string(), format!("localhost:{}", g.addr.port()))];
    if let Some(token) = token {
        headers.push((
            "cookie".to_string(),
            format!("{}={token}", identity::SESSION_COOKIE),
        ));
        headers.push((identity::PROOF_HEADER.to_string(), proof(g, method)));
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
    block_on(g.kernel.issue(request, &door_cap(g, method, token)))
        .map(|r| String::from_utf8(r.bytes.to_vec()).unwrap())
}

fn page(g: &Gonk, ws: &str, token: Option<&str>) -> Result<String, Error> {
    issue(
        g,
        Verb::Source,
        &format!("urn:iki:gonk:ui:door:page:workspace:{ws}"),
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

const FORM: &str = "application/x-www-form-urlencoded";
const JSON: &str = "application/json";

/// One POST of `body` as `media` over real HTTP, as the shell's form sends it (a form, [`FORM`]),
/// with the proof when `signed`.
fn post(g: &Gonk, path: &str, token: &str, signed: bool, media: &str, body: &str) -> (u16, String) {
    let mut head = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: text/html,*/*;q=0.8\r\nOrigin: http://localhost:{port}\r\nContent-Type: {media}\r\nSec-Fetch-Site: same-origin\r\nCookie: gonk_session={token}\r\nContent-Length: {len}\r\nConnection: close\r\n",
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
        FORM,
        "op=collapse&pane=a&if-version=1",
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
        FORM,
        "op=collapse&pane=a&if-version=1",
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
        FORM,
        "label=Mine",
    );
    assert_eq!(status, 403, "{body}");
    // The owner's own edit goes through the route, signed, and a stale one is a Conflict.
    let mine = save(&g, &alice, &at_alice, "Alice's desk");
    let (status, body) = post(
        &g,
        &sink_path(&mine, "edit"),
        &at_alice,
        true,
        FORM,
        "op=collapse&pane=a&if-version=1",
    );
    assert_eq!(status, 200, "{body}");
    let (status, body) = post(
        &g,
        &sink_path(&mine, "edit"),
        &at_alice,
        true,
        FORM,
        "op=expand&pane=a&if-version=1",
    );
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("changed in another window"), "{body}");
    // A copy is a new workspace of her own.
    let (status, body) = post(
        &g,
        &sink_path(&mine, "copy"),
        &at_alice,
        true,
        FORM,
        "label=Alice+second+desk",
    );
    assert_eq!(status, 200, "{body}");
}

/// A pattern with each `{var}` filled, so a template names one concrete resource.
fn concrete(pattern: &str) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let close = rest[open..].find('}').map_or(rest.len(), |c| open + c + 1);
        out.push_str("urn:iki:ui:example:graph:contact");
        rest = &rest[close..];
    }
    out.push_str(rest);
    out
}

/// ★ Only the routed names are public. Every name inside the workspace page's level (gonk's
/// header and waiting note, ikigai-ui's `Pages` family, every [`UI_SERVED`] and
/// [`EXAMPLE_SERVED`] name, gonk's lens lists) is asked for by name, from the door's root,
/// anonymously and as a signed-in person: none is resolved. The same names over HTTP, through
/// the door's `/iki/` mapping, and the paths a first review found open, answer 404.
///
/// [`UI_SERVED`]: ikigai_gonk::workspace_page::UI_SERVED
/// [`EXAMPLE_SERVED`]: ikigai_gonk::workspace_page::EXAMPLE_SERVED
#[test]
fn an_anonymous_caller_is_served_no_name_inside_the_level() {
    use ikigai_gonk::workspace_page::{inside_entries, spaces, DOOR, EXAMPLE_SERVED, UI_SERVED};
    let g = gonk();
    let (_alice, at_alice) = person(&g, "alice");
    // The door lists only its public names; the level, everything.
    for space in spaces() {
        for entry in space.entries().expect("the door lists its names") {
            assert!(entry.pattern.starts_with(DOOR), "{}", entry.pattern);
        }
    }
    let entries = inside_entries();
    for name in UI_SERVED.iter().chain(EXAMPLE_SERVED.iter()) {
        assert!(
            entries.iter().any(|e| e.endpoint == *name),
            "`{name}` is listed inside the level"
        );
    }
    let mut asked = 0;
    for entry in &entries {
        if entry.pattern.starts_with(DOOR) {
            continue;
        }
        let iri = concrete(&entry.pattern);
        for token in [None, Some(at_alice.as_str())] {
            let answer = issue(&g, Verb::Source, &iri, &[], token);
            assert!(
                matches!(answer, Err(Error::Unresolved(_))),
                "`{iri}` ({}) from outside the level, {}: {answer:?}",
                entry.endpoint,
                if token.is_some() {
                    "signed in"
                } else {
                    "anonymous"
                }
            );
        }
        if let Some(rest) = iri.strip_prefix("urn:iki:") {
            let path = format!("/iki/{}", rest.replace(':', "/"));
            let (status, body) = get(&g, &path, None, false);
            assert_eq!(status, 404, "anonymous `{path}`: {body}");
        }
        asked += 1;
    }
    assert!(asked >= UI_SERVED.len() + EXAMPLE_SERVED.len(), "{asked}");
    let any = "urn%3Aiki%3Aui%3Aexample%3Agraph%3Acontact";
    for path in [
        format!("/iki/ui/html/screen/lens/contact-list/resource/{any}"),
        format!("/lens/name/operations/resource/{any}"),
        format!("/lens/name/contact-dashboard/resource/{any}"),
        format!("/lens/name/shacl-violations/resource/{any}"),
        "/iki/ui/lens/name/contact-list".into(),
        "/iki/ui/lens/name/contact-list/query".into(),
        "/iki/ui/lens/name/contact-list/prepared".into(),
        "/iki/ui/target/name/html".into(),
        "/iki/ui/setting/name/density".into(),
        "/iki/ui/renderer/name/table".into(),
        "/iki/ui/template/kind/text".into(),
        "/iki/ui/example/graph/contact".into(),
        "/iki/gonk/ui/shell/page/waiting".into(),
        "/iki/ui/lens/name/operations".into(),
        "/iki/ui/outline/compile".into(),
    ] {
        let (status, body) = get(&g, &path, None, false);
        assert_eq!(status, 404, "anonymous `{path}`: {body}");
    }
}

/// The value of each `name="…"` attribute in `html`, `&amp;` decoded.
fn attrs(html: &str, name: &str) -> Vec<String> {
    html.split(&format!(" {name}=\""))
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .map(|v| {
            v.replace("&quot;", "\"")
                .replace("&#39;", "'")
                .replace("&amp;", "&")
        })
        .collect()
}

/// One attribute of the tag that starts `tag`, if it has it.
fn attr(tag: &str, name: &str) -> Option<String> {
    let end = tag.find('>').unwrap_or(tag.len());
    attrs(&tag[..end], name).into_iter().next()
}

/// A form as a browser submits it: its action, method, and each submission it can make, one per
/// option of each `select` (the others at their first option).
struct Form {
    action: String,
    method: String,
    submissions: Vec<Vec<(String, String)>>,
}

fn forms(html: &str) -> Vec<Form> {
    let mut out = Vec::new();
    for chunk in html.split("<form").skip(1) {
        let body = chunk.split("</form>").next().unwrap_or(chunk);
        let action = attr(body, "action").unwrap_or_default();
        let method = attr(body, "method")
            .unwrap_or_else(|| "get".into())
            .to_ascii_lowercase();
        let mut fixed = Vec::new();
        // Radio groups are choices, like a select's options; a checkbox goes only when checked.
        let mut radios: Vec<(String, Vec<String>)> = Vec::new();
        for input in body.split("<input").skip(1) {
            let tag = input.split('>').next().unwrap_or(input);
            let kind = attr(input, "type").unwrap_or_else(|| "text".into());
            let Some(name) = attr(input, "name") else {
                continue;
            };
            let value = attr(input, "value").unwrap_or_default();
            match kind.as_str() {
                "submit" | "button" => {}
                "checkbox" if !tag.contains(" checked") => {}
                "radio" => match radios.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, values)) => values.push(value),
                    None => radios.push((name, vec![value])),
                },
                _ => fixed.push((name, value)),
            }
        }
        for area in body.split("<textarea").skip(1) {
            if let Some(name) = attr(area, "name") {
                let text = area.split_once('>').map_or("", |(_, t)| t);
                fixed.push((name, text.split("</textarea>").next().unwrap_or("").into()));
            }
        }
        let mut selects = radios;
        for select in body.split("<select").skip(1) {
            let inner = select.split("</select>").next().unwrap_or(select);
            if let Some(name) = attr(select, "name") {
                let options: Vec<String> = inner
                    .split("<option")
                    .skip(1)
                    .filter_map(|o| attr(o, "value"))
                    .collect();
                selects.push((name, options));
            }
        }
        let first: Vec<(String, String)> = selects
            .iter()
            .filter_map(|(n, o)| o.first().map(|v| (n.clone(), v.clone())))
            .collect();
        let mut submissions = vec![fixed.iter().cloned().chain(first.clone()).collect()];
        for (name, options) in &selects {
            for option in options.iter().skip(1) {
                submissions.push(
                    fixed
                        .iter()
                        .cloned()
                        .chain(first.iter().map(|(n, v)| {
                            if n == name {
                                (n.clone(), option.clone())
                            } else {
                                (n.clone(), v.clone())
                            }
                        }))
                        .collect(),
                );
            }
        }
        out.push(Form {
            action,
            method,
            submissions,
        });
    }
    out
}

fn urlencode(fields: &[(String, String)]) -> String {
    let one = |t: &str| {
        t.bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect::<String>()
    };
    fields
        .iter()
        .map(|(k, v)| format!("{}={}", one(k), one(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn content_type(response: &str) -> String {
    response
        .lines()
        .find_map(|l| {
            l.to_ascii_lowercase()
                .strip_prefix("content-type:")
                .map(|v| v.trim().to_string())
        })
        .unwrap_or_default()
}

/// Every link and form of the page, followed and submitted the way a browser does. The page is
/// what a browser holds: the shell a navigation gets (the session cookie, no proof), with the
/// region `web/workspace.js` fetches signed put where the note was. Each link is a navigation or
/// a subresource load, so it carries the cookie alone, and answers 200 (a page it links is HTML
/// in the shell). Each `method="get"` form is a navigation too, with its fields in the query,
/// once per option of its chooser, and answers 200. Each `method="post"` form is posted as the
/// shell posts it today, with the cookie alone, and answers exactly 403 (saving waits on ledger
/// #4771); posted signed, as the host fetch hook will, from a fresh region each time (so its
/// `if-version` is the latest), it answers exactly 200.
#[test]
fn every_link_and_form_on_the_page_works_as_a_browser_uses_it() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let ws = save(&g, &alice, &at_alice, "Alice's desk");
    let (status, shell) = get(&g, &path_of(&ws), Some(&at_alice), false);
    assert_eq!(status, 200, "{shell}");
    assert!(shell.contains("data-workspace-pending"), "{shell}");
    let region_path = format!("/workspace-region/resource/{ws}");
    let region = |g: &Gonk| {
        let (status, region) = get(g, &region_path, Some(&at_alice), true);
        assert_eq!(status, 200, "{region}");
        region
    };
    let page = format!("{shell}{}", region(&g));
    let mut links = 0;
    for href in attrs(&page, "href").into_iter().chain(attrs(&page, "src")) {
        if href.starts_with('#') || !href.starts_with('/') {
            continue;
        }
        links += 1;
        let (status, body) = get(&g, &href, Some(&at_alice), false);
        assert_eq!(status, 200, "`{href}`, the cookie alone: {body}");
        if href.starts_with("/lens/") || href.starts_with("/ui/view/") {
            assert!(
                content_type(&body).starts_with("text/html"),
                "`{href}` is a page a browser shows: {body}"
            );
            assert!(
                body.contains("/ui/shell.js"),
                "`{href}` in the shell: {body}"
            );
        }
    }
    assert!(
        links >= 5,
        "the page links its stylesheets and scripts: {links}"
    );
    let drawn = forms(&page);
    assert!(
        drawn.iter().any(|f| f.method == "get") && drawn.iter().any(|f| f.method == "post"),
        "the page draws the chooser and the layout forms"
    );
    let mut lenses_offered = std::collections::BTreeSet::new();
    let (mut gets, mut posts) = (0, 0);
    for form in &drawn {
        let action = |form: &Form| {
            if form.action.is_empty() {
                path_of(&ws)
            } else {
                form.action.clone()
            }
        };
        for fields in &form.submissions {
            for (k, v) in fields {
                if k == "lens" {
                    lenses_offered.insert(v.clone());
                }
            }
            if form.method == "post" {
                let (status, body) = post(
                    &g,
                    &action(form),
                    &at_alice,
                    false,
                    FORM,
                    &urlencode(fields),
                );
                assert_eq!(
                    status,
                    403,
                    "form `{}` with {fields:?}, the cookie alone: {body}",
                    action(form)
                );
                // Signed, as the host fetch hook will send it, to the layout the form was drawn
                // over: that layout saved again as the newest version (an earlier submission
                // changed it), at the version a region drawn now carries.
                save(&g, &alice, &at_alice, "Alice's desk");
                let latest = forms(&region(&g))
                    .iter()
                    .flat_map(|f| f.submissions.iter().flatten())
                    .find(|(k, _)| k == "if-version")
                    .map(|(_, v)| v.clone());
                let fields: Vec<(String, String)> = fields
                    .iter()
                    .map(|(k, v)| match (k.as_str(), &latest) {
                        ("if-version", Some(now)) => (k.clone(), now.clone()),
                        _ => (k.clone(), v.clone()),
                    })
                    .collect();
                let fields = &fields;
                let (status, body) =
                    post(&g, &action(form), &at_alice, true, FORM, &urlencode(fields));
                assert_eq!(
                    status,
                    200,
                    "form `{}` with {fields:?}, signed: {body}",
                    action(form)
                );
                posts += 1;
            } else {
                let action = action(form);
                let sep = if action.contains('?') { '&' } else { '?' };
                let path = format!("{action}{sep}{}", urlencode(fields));
                let (status, body) = get(&g, &path, Some(&at_alice), false);
                assert_eq!(status, 200, "form `{path}`, the cookie alone: {body}");
                gets += 1;
            }
        }
    }
    assert!(gets > 0 && posts > 0, "{gets} navigations, {posts} posts");
    // The chooser offers exactly the lenses this door serves.
    assert_eq!(
        lenses_offered
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        {
            let mut served = ikigai_gonk::workspace_page::LENSES.to_vec();
            served.sort_unstable();
            served
        },
        "{page}"
    );
}

/// The chooser offers only the lenses this door serves, and each is a page in the shell.
#[test]
fn every_lens_offered_is_served_and_no_other() {
    use ikigai_gonk::workspace_page::LENSES;
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let any = "urn%3Aiki%3Aui%3Aexample%3Agraph%3Acontact";
    // Her workspace, so that each route below has something to answer for a served lens.
    let ws = save(&g, &alice, &at_alice, "Alice's desk");
    for lens in LENSES {
        let path = format!("/lens/name/{lens}/resource/{any}");
        let (status, body) = get(&g, &path, Some(&at_alice), true);
        assert_eq!(status, 200, "`{path}`: {body}");
        assert!(body.contains("/ui/shell.js"), "{body}");
    }
    // A resource outside the example graph: the default lens, which is served.
    let (status, body) = get(
        &g,
        "/lens/name/graph/resource/urn:example:elsewhere",
        Some(&at_alice),
        true,
    );
    assert_eq!(status, 200, "{body}");
    // The view the screen links a resource to is a page in the shell, never the raw document.
    let (status, body) = get(
        &g,
        &format!("/ui/view/resource/{any}"),
        Some(&at_alice),
        true,
    );
    assert_eq!(status, 200, "{body}");
    assert!(content_type(&body).starts_with("text/html"), "{body}");
    for lens in [
        "contact-dashboard",
        "shacl-violations",
        "operations",
        "demo-board",
    ] {
        let (status, body) = get(
            &g,
            &format!("/lens/name/{lens}/resource/{any}"),
            Some(&at_alice),
            true,
        );
        assert_eq!(status, 404, "`{lens}` is not served: {body}");
        // ikigai-ui's `lens::fold` lets a request's `lens=` replace the screen's lens: the
        // query form is checked as the path's is, on both routes, anonymous and signed in.
        for path in [
            format!("/lens/name/graph/resource/urn:iki:ledger:default:items?lens={lens}"),
            format!("/lens/name/contact-list/resource/{any}?lens={lens}"),
            format!("/ui/view/resource/urn:iki:ledger:default:items?lens={lens}"),
            format!("/ui/view/resource/{any}?lens={lens}"),
            // The workspace page and its region forward their arguments too: each checked on
            // its own (with the check gone from one, that route answers 200 signed in, 403
            // anonymous).
            format!("{}?lens={lens}", path_of(&ws)),
            format!("/workspace-region/resource/{ws}?lens={lens}"),
        ] {
            for (token, signed) in [(None, false), (Some(at_alice.as_str()), true)] {
                let (status, body) = get(&g, &path, token, signed);
                assert_eq!(
                    status,
                    404,
                    "`{path}` ({}): {body}",
                    if signed { "signed in" } else { "anonymous" }
                );
                assert!(
                    body.contains("is not a lens this door serves"),
                    "`{path}`: {body}"
                );
            }
        }
        // A pane naming it, stored by another writer: the workspace opens, the pane says the
        // lens is not served here, and the lens is not drawn.
        let odd = atom_with(
            "Stored elsewhere",
            &format!("lens:{lens}:resource:{}", ikigai_ui::scene::EXAMPLE_GRAPH),
        );
        issue(&g, Verb::Sink, &ws, &[("content", &odd)], Some(&at_alice)).unwrap();
        let (status, body) = get(
            &g,
            &format!("/workspace-region/resource/{ws}"),
            Some(&at_alice),
            true,
        );
        assert_eq!(status, 200, "a pane naming `{lens}`: {body}");
        assert!(body.contains("First pane"), "{body}");
        assert!(
            body.contains("which this page does not serve") && body.contains(lens),
            "a pane naming `{lens}` says so: {body}"
        );
        assert!(!drew_operations(&body), "{body}");
    }
    // A served lens in the query is still served.
    for lens in LENSES {
        let path = format!("/ui/view/resource/{any}?lens={lens}");
        let (status, body) = get(&g, &path, Some(&at_alice), true);
        assert_eq!(status, 200, "`{path}`: {body}");
    }
}

/// ★ Inside the level, ikigai-ui's space and its example lenses are narrowed to what the page
/// draws with: an endpoint found inside the level asks the level's space for every other name
/// they bind (each one that ikigai-ui's own space answers by that endpoint) and is answered by
/// none. A `Narrowed` that served all of its inner space would answer each.
#[test]
fn inside_the_level_no_name_of_ikigai_ui_beyond_the_served_lists_resolves() {
    use ikigai_core::{Resolution, Scope, Space};
    use ikigai_gonk::workspace_page::{inside, EXAMPLE_SERVED, UI_SERVED};
    let level = inside();
    let mut asked = Vec::new();
    for (space, served) in [
        (
            Box::new(ikigai_ui::space()) as Box<dyn Space>,
            &UI_SERVED[..],
        ),
        (Box::new(ikigai_ui::lens::examples()), &EXAMPLE_SERVED[..]),
    ] {
        let mut from_this = 0;
        for entry in space.entries().expect("ikigai-ui lists its names") {
            let endpoint = entry.endpoint.as_str().to_string();
            if served.contains(&endpoint.as_str()) {
                continue;
            }
            let request = Request::new(Verb::Source, Iri::parse(concrete(&entry.pattern)).unwrap());
            // Only a name ikigai-ui itself answers by this endpoint says anything here.
            match space.resolve(&request, &Scope::empty()) {
                Resolution::Hit(hit) if hit.endpoint.name() == endpoint => {}
                _ => continue,
            }
            if let Resolution::Hit(hit) = level.resolve(&request, &Scope::empty()) {
                assert_ne!(
                    hit.endpoint.name(),
                    endpoint,
                    "`{}` is served inside the level by `{endpoint}`, which is not in the list",
                    request.target
                );
            }
            asked.push(endpoint);
            from_this += 1;
        }
        assert!(from_this > 0, "asked for at least one name of each space");
    }
    assert!(
        asked.iter().any(|a| a.starts_with("ui-lens-")),
        "an example lens not served was asked for: {asked:?}"
    );
}

/// A pane's "Open alone" is a lensed view as a page (`Pages::lenses`): the shell, titled by the
/// lens's legend. With lenses off in the family this route answers 404. The pane itself says in
/// words that the caller may not read the lens's data (no session holds the example graph's read).
#[test]
fn a_pane_opens_alone_as_a_lens_page_and_says_when_its_data_is_withheld() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let ws = save(&g, &alice, &at_alice, "Alice's desk");
    let (_, page) = get(&g, &path_of(&ws), Some(&at_alice), true);
    let alone: Vec<String> = attrs(&page, "href")
        .into_iter()
        .filter(|h| h.starts_with("/lens/name/"))
        .collect();
    assert!(
        alone
            .iter()
            .any(|h| h.starts_with("/lens/name/contact-list/")),
        "each pane links its lens alone: {page}"
    );
    for href in &alone {
        let (status, body) = get(&g, href, Some(&at_alice), true);
        assert_eq!(status, 200, "`{href}`: {body}");
        let title = body
            .split("<title>")
            .nth(1)
            .and_then(|t| t.split("</title>").next())
            .unwrap_or_default();
        assert!(
            title.to_lowercase().contains("contact"),
            "`{href}` is titled by its lens: {title}"
        );
    }
    assert!(page.contains("withheld"), "the pane says why: {page}");
}

/// The Sink route forwards only to a workspace's Sink: any other name, inside the level or out,
/// is not found, and says so.
#[test]
fn the_sink_route_forwards_to_a_workspace_and_to_nothing_else() {
    let g = gonk();
    let (_alice, at_alice) = person(&g, "alice");
    for name in [
        "urn:iki:gonk:ui:shell:header",
        "urn:iki:gonk:ui:door:page:workspace:x",
        "urn:iki:gonk:act",
        "urn:iki:ui:target:name:html",
    ] {
        let (status, body) = post(
            &g,
            &format!("/workspace-sink/resource/{name}"),
            &at_alice,
            true,
            FORM,
            "label=x",
        );
        assert_eq!(status, 404, "`{name}`: {body}");
        assert!(body.contains("is not a workspace"), "`{name}`: {body}");
    }
}

/// The door decodes a path once: a `%` left in the name is refused, never decoded again (which
/// would let `%2525…` name what `%25…` names).
#[test]
fn a_name_still_percent_encoded_after_the_door_is_refused() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let ws = save(&g, &alice, &at_alice, "Alice's desk");
    let twice = ws.replace(':', "%253A");
    for path in [
        format!("/workspace-region/resource/{twice}"),
        format!("/workspace/{twice}"),
        format!("/lens/name/contact-list/resource/{twice}"),
    ] {
        let (status, body) = get(&g, &path, Some(&at_alice), true);
        assert_eq!(status, 400, "`{path}`: {body}");
        assert!(body.contains("carries no %"), "`{path}`: {body}");
        assert!(!body.contains("First pane"), "`{path}`: {body}");
    }
}

/// The content type decides how a body is read, never its shape: a form's fields are the
/// Sink's arguments; a JSON body to the bare name is the atom it saves, even one whose members
/// are all strings.
#[test]
fn a_form_is_fields_and_a_json_body_is_content() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let ws = save(&g, &alice, &at_alice, "Alice's desk");
    let (status, body) = post(
        &g,
        &sink_path(&ws, "edit"),
        &at_alice,
        true,
        JSON,
        r#"{"op":"collapse","pane":"a","if-version":"1"}"#,
    );
    assert_ne!(
        status, 200,
        "a JSON body to :edit is not its fields: {body}"
    );
    let (status, body) = post(
        &g,
        &format!("/workspace-sink/resource/{ws}"),
        &at_alice,
        true,
        JSON,
        r#"{"label":"flat"}"#,
    );
    assert_ne!(status, 200, "{body}");
    assert!(
        !body.contains("missing required argument"),
        "the JSON is the content: {body}"
    );
    let whole = String::from_utf8(atom("Saved whole")).unwrap();
    let (status, body) = post(
        &g,
        &format!("/workspace-sink/resource/{ws}"),
        &at_alice,
        true,
        JSON,
        &whole,
    );
    assert_eq!(status, 200, "{body}");
    let latest = issue(&g, Verb::Source, &ws, &[], Some(&at_alice)).unwrap();
    assert!(latest.contains("Saved whole"), "{latest}");
    // A form, %-escaped as a browser sends it, is the Sink's fields.
    let (status, body) = post(
        &g,
        &sink_path(&ws, "copy"),
        &at_alice,
        true,
        FORM,
        "label=Desk%20%26+more",
    );
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("Desk &amp; more") || body.contains("Desk & more"),
        "{body}"
    );
}

/// `:revert` through the route: the earlier content saved as the next version.
#[test]
fn revert_through_the_route_saves_the_earlier_version_as_the_next() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let ws = save(&g, &alice, &at_alice, "First desk");
    issue(
        &g,
        Verb::Sink,
        &ws,
        &[
            (
                "content",
                std::str::from_utf8(&atom("Second desk")).unwrap(),
            ),
            ("if-version", "1"),
        ],
        Some(&at_alice),
    )
    .unwrap();
    let (status, body) = post(
        &g,
        &sink_path(&ws, "revert"),
        &at_alice,
        true,
        FORM,
        "to-version=1&if-version=2",
    );
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("Reverted to version 1, saved as version 3."),
        "{body}"
    );
    let latest = issue(&g, Verb::Source, &ws, &[], Some(&at_alice)).unwrap();
    assert!(latest.contains("First desk"), "{latest}");
    let (status, body) = post(
        &g,
        &sink_path(&ws, "revert"),
        &at_alice,
        false,
        FORM,
        "to-version=2&if-version=3",
    );
    assert_eq!(status, 403, "unsigned: {body}");
}

/// The shell's artifacts answer as what they are: each stylesheet `text/css`, each script
/// `text/javascript`, the two the workspace page routes (`/ui/base.css`,
/// `/ui/scene-renderer.js`) as the shared ones do.
#[test]
fn the_shells_artifacts_answer_as_what_they_are() {
    let g = gonk();
    for (path, media) in [
        ("/ui/base.css", "text/css"),
        ("/ui/scene-renderer.js", "text/javascript"),
        ("/ui/tokens.css", "text/css"),
        ("/ui/shell.js", "text/javascript"),
        ("/ui/htmx", "text/javascript"),
    ] {
        let (status, response) = get(&g, path, None, false);
        assert_eq!(status, 200, "`{path}`: {response}");
        assert!(
            content_type(&response).starts_with(media),
            "`{path}` is {media}: {}",
            content_type(&response)
        );
    }
    // What each routed artifact is DECLARED as (`ARTIFACTS`, which names its endpoint and its
    // description's output) is what its file is: the response above is right whatever the
    // declaration says, so the declaration is pinned here, by the file's extension and by the
    // endpoint the door lists for it.
    let entries = ikigai_gonk::workspace_page::inside_entries();
    for (path, file, _, declared) in ikigai_gonk::workspace_page::ARTIFACTS {
        let expected = if file.ends_with(".css") {
            "text/css"
        } else if file.ends_with(".js") {
            "text/javascript"
        } else {
            panic!("`{file}`: an artifact of a kind this test does not know")
        };
        assert_eq!(declared, expected, "`{path}` is declared as what it is");
        let (_, response) = get(&g, path, None, false);
        assert!(content_type(&response).starts_with(declared), "`{path}`");
        let endpoint = entries
            .iter()
            .find(|e| e.pattern == format!("urn:iki:gonk:ui:door:artifact:{file}"))
            .unwrap_or_else(|| panic!("`{path}` is routed"))
            .endpoint
            .as_str()
            .to_string();
        let kind = if expected == "text/css" { "css" } else { "js" };
        assert_eq!(
            endpoint,
            format!("gonk-workspace-artifact-{kind}"),
            "`{path}`'s endpoint"
        );
    }
    // Cached as the shared ones are, for the same caller: the two routed through the door's
    // `artifact` names answer the `Cache-Control` `/ui/tokens.css` answers.
    let (_alice, at_alice) = person(&g, "alice");
    let cache = |path: &str, token: Option<&str>| {
        let (_, response) = get(&g, path, token, false);
        response
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("cache-control:"))
            .map(|l| l.to_ascii_lowercase())
            .unwrap_or_default()
    };
    for token in [None, Some(at_alice.as_str())] {
        let shared = cache("/ui/tokens.css", token);
        eprintln!("signed in: {}, /ui/tokens.css: {shared}", token.is_some());
        for path in [
            "/ui/base.css",
            "/ui/scene-renderer.js",
            "/ui/shell.js",
            "/ui/htmx",
        ] {
            assert_eq!(cache(path, token), shared, "`{path}`");
        }
    }
}

/// The lenses ikigai-ui knows and this door does not serve, as the review drew them: one
/// ikigai-ui's own space would draw (`operations`), one nothing here binds (`contact-dashboard`).
const UNSERVED: [&str; 2] = ["operations", "contact-dashboard"];

/// An atom whose first pane is a served lens and whose second names `second` as its content.
fn atom_with(label: &str, second: &str) -> String {
    format!(
        r#"{{"label":"{label}","layout":{{"split":"row","children":[{{"share":400,"pane":"a"}},{{"share":600,"pane":"b"}}]}},"panes":{{"a":{{"label":"First pane","content":"lens:contact-graph:resource:urn:iki:ui:example:graph:contact"}},"b":{{"label":"Odd pane","content":"{second}"}}}}}}"#
    )
}

/// What ikigai-ui's Operations lens draws, which a pane naming it must never show here.
fn drew_operations(body: &str) -> bool {
    body.contains("Drop resources or literals") || body.contains("Lens operations")
}

fn version_count(g: &Gonk, ws: &str, token: &str) -> usize {
    issue(g, Verb::Source, &format!("{ws}:versions"), &[], Some(token))
        .unwrap()
        .matches("\"version\"")
        .count()
}

/// ★ A save through the page's Sink route whose pane names a lens this page does not serve is
/// refused in words (the lens, the pane and the lenses served) and writes nothing: the bare
/// name's JSON save, `:revert` to a version holding one, and `:copy` of a workspace holding one.
/// Cookie-only, the same posts are 403 and write nothing either.
#[test]
fn a_save_naming_a_lens_this_page_does_not_serve_is_refused_and_writes_nothing() {
    use ikigai_gonk::workspace_page::LENSES;
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let ws = save(&g, &alice, &at_alice, "Alice's desk");
    for lens in UNSERVED {
        for content in [
            format!("lens:{lens}:resource:urn:iki:ledger:default:items"),
            format!("urn:iki:ui:screen:name:lens:{lens}:resource:urn:iki:ledger:default:items"),
        ] {
            let before = version_count(&g, &ws, &at_alice);
            let body = atom_with("Odd desk", &content);
            let path = format!("/workspace-sink/resource/{ws}");
            let (status, answer) = post(&g, &path, &at_alice, true, JSON, &body);
            assert_eq!(status, 400, "`{content}`: {answer}");
            assert!(
                answer.contains(&format!("`{lens}`")) && answer.contains(&LENSES.join(", ")),
                "names the lens and the served ones: {answer}"
            );
            assert!(answer.contains("Nothing was saved"), "{answer}");
            let (status, answer) = post(&g, &path, &at_alice, false, JSON, &body);
            assert_eq!(status, 403, "cookie-only: {answer}");
            assert_eq!(version_count(&g, &ws, &at_alice), before, "nothing written");
        }
    }
    // A served lens through the same route is saved.
    let served = atom_with(
        "Served desk",
        "lens:contact-table:resource:urn:iki:ui:example:graph:contact",
    );
    let (status, answer) = post(
        &g,
        &format!("/workspace-sink/resource/{ws}"),
        &at_alice,
        true,
        JSON,
        &served,
    );
    assert_eq!(status, 200, "{answer}");
    // Another writer stored one (the store's own name takes any lens): reverting to it, or
    // copying it, through the page's route is refused and writes nothing.
    for lens in UNSERVED {
        let odd = atom_with(
            "Stored elsewhere",
            &format!("lens:{lens}:resource:urn:iki:ledger:default:items"),
        );
        issue(&g, Verb::Sink, &ws, &[("content", &odd)], Some(&at_alice)).unwrap();
        let odd_version = version_count(&g, &ws, &at_alice);
        issue(
            &g,
            Verb::Sink,
            &ws,
            &[("content", &served)],
            Some(&at_alice),
        )
        .unwrap();
        let before = version_count(&g, &ws, &at_alice);
        let (status, answer) = post(
            &g,
            &sink_path(&ws, "revert"),
            &at_alice,
            true,
            FORM,
            &format!("to-version={odd_version}"),
        );
        assert_eq!(status, 400, "revert: {answer}");
        assert!(answer.contains(&format!("`{lens}`")), "{answer}");
        assert_eq!(version_count(&g, &ws, &at_alice), before, "revert wrote");
        issue(&g, Verb::Sink, &ws, &[("content", &odd)], Some(&at_alice)).unwrap();
        let copy = format!("urn:iki:ui:workspace:person:{alice}:name:odd-copy");
        let (status, answer) = post(
            &g,
            &sink_path(&ws, "copy"),
            &at_alice,
            true,
            FORM,
            "label=Odd+copy",
        );
        assert_eq!(status, 400, "copy: {answer}");
        assert!(answer.contains(&format!("`{lens}`")), "{answer}");
        assert!(
            issue(&g, Verb::Source, &copy, &[], Some(&at_alice)).is_err(),
            "copy wrote"
        );
        // Closing the pane that names it is an edit whose result names none: saved.
        let latest = version_count(&g, &ws, &at_alice);
        let (status, answer) = post(
            &g,
            &sink_path(&ws, "edit"),
            &at_alice,
            true,
            FORM,
            &format!("op=close&pane=b&if-version={latest}"),
        );
        assert_eq!(status, 200, "closing the odd pane: {answer}");
        issue(
            &g,
            Verb::Sink,
            &ws,
            &[("content", &served)],
            Some(&at_alice),
        )
        .unwrap();
    }
}

/// ★ A workspace already stored with a pane naming a lens this page does not serve still opens:
/// that pane says in words that the lens is not served here, the other pane draws, and the
/// unserved lens is never drawn. Signed: the page and the region are 200. Cookie-only: the page
/// is the shell and its note (200), the region 403, and neither draws the lens.
#[test]
fn a_stored_pane_naming_an_unserved_lens_says_so_and_the_page_still_opens() {
    use ikigai_gonk::workspace_page::unserved_words;
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let ws = workspace(&alice);
    for lens in UNSERVED {
        for content in [
            format!("lens:{lens}:resource:urn:iki:ledger:default:items"),
            format!("urn:iki:ui:screen:name:lens:{lens}:resource:urn:iki:ledger:default:items"),
        ] {
            // Another writer: the store's own name, which keeps any lens.
            let odd = atom_with("Stored elsewhere", &content);
            issue(&g, Verb::Sink, &ws, &[("content", &odd)], Some(&at_alice)).unwrap();
            let words = unserved_words(lens);
            for path in [path_of(&ws), format!("/workspace-region/resource/{ws}")] {
                let (status, body) = get(&g, &path, Some(&at_alice), true);
                assert_eq!(status, 200, "`{path}` with `{content}`: {body}");
                assert!(body.contains("First pane"), "the other pane draws: {body}");
                assert!(body.contains("Odd pane"), "the pane is there: {body}");
                let said =
                    body.contains(&words) || body.contains(&words.replace('\u{201c}', "&#8220;"));
                assert!(said, "the pane says why, in words: {body}");
                assert!(!drew_operations(&body), "drew the lens: {body}");
            }
            let (status, nav) = get(&g, &path_of(&ws), Some(&at_alice), false);
            assert_eq!(status, 200, "cookie-only: {nav}");
            assert!(nav.contains("data-workspace-pending"), "{nav}");
            assert!(!drew_operations(&nav), "{nav}");
            let region = format!("/workspace-region/resource/{ws}");
            let (status, body) = get(&g, &region, Some(&at_alice), false);
            assert_eq!(status, 403, "cookie-only region: {body}");
            assert!(!drew_operations(&body), "{body}");
        }
    }
}

// ── Ledger #4769: a read-only session is told in plain words, and offered no Save ─────────────

/// A person invited to READ the `default` ledger, and nothing more: no workspace grant at all
/// (writers only, ledger #3960). Their live session's cookie.
fn reader(g: &Gonk, name: &str) -> (String, String) {
    let auth = Authenticator::named(name);
    let scopes = grants_for("default", Authority::Read).unwrap();
    let now = identity::now_seconds();
    let code = identity::invite(&g.layout, name, &scopes, false, 30, now).unwrap();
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

/// `name`, invited as a writer, moved to a read-only grant as the owner does at the command
/// line (the new grant first, since a person's last grant cannot be removed).
fn downgrade(g: &Gonk, name: &str) {
    ikigai_gonk::quic::put_grant(
        &g.layout,
        "read-only",
        &grants_for("default", Authority::Read).unwrap(),
        true,
    )
    .unwrap();
    let label = Authenticator::named(name).label();
    identity::add_grant(&g.layout, identity::Which::Label(&label), "read-only", 0)
        .expect("grant added");
    identity::remove_grant(&g.layout, identity::Which::Label(&label), name, 0)
        .expect("grant removed");
}

/// Whether `html` offers any control that saves a workspace: a form posting to the page's Sink
/// route, or a button or submit named Save.
fn offers_save(html: &str) -> bool {
    html.contains("/workspace-sink/")
        || forms(html)
            .iter()
            .any(|f| f.action.contains("workspace-sink"))
        || html.contains(">Save")
        || html.contains("value=\"Save")
}

/// The plain sentence, as the page or the refusal carries it (raw, or HTML-escaped).
fn says_plainly(body: &str) -> bool {
    let words = ikigai_gonk::workspace_page::READ_ONLY_WORDS;
    body.contains(words) || body.contains(&words.replace('\'', "&#39;"))
}

/// ★ A read-only session (a read-only invite, nothing saved) that opens a workspace page gets
/// the plain sentence, in a region the shell announces, and no Save control; its save posted
/// through the page's Sink route is refused in the same words, never the kernel's `urn:cap:`
/// sentence, and writes nothing.
#[test]
fn a_read_only_session_is_told_in_plain_words_and_offered_no_save() {
    let g = gonk();
    let (carol, at_carol) = reader(&g, "carol");
    let ws = workspace(&carol);
    for signed in [false, true] {
        let (status, body) = get(&g, &path_of(&ws), Some(&at_carol), signed);
        assert!(says_plainly(&body), "signed {signed}, {status}: {body}");
        assert!(body.contains("data-workspace-read-only"), "{body}");
        assert!(!body.contains("urn:cap:"), "no capability token: {body}");
        assert!(!offers_save(&body), "no Save control: {body}");
    }
    // The region, as a script would ask: refused, in the same words.
    let (status, body) = get(
        &g,
        &format!("/workspace-region/resource/{ws}"),
        Some(&at_carol),
        true,
    );
    assert_eq!(status, 403, "{body}");
    assert!(says_plainly(&body), "{body}");
    assert!(!body.contains("urn:cap:"), "{body}");
    // A save, signed, through the page's Sink route: refused plainly, nothing written.
    let whole = String::from_utf8(atom("Carol's desk")).unwrap();
    for (path, media, body) in [
        (
            format!("/workspace-sink/resource/{ws}"),
            JSON,
            whole.as_str(),
        ),
        (
            sink_path(&ws, "edit"),
            FORM,
            "op=collapse&pane=a&if-version=1",
        ),
        (sink_path(&ws, "copy"), FORM, "label=Mine"),
    ] {
        let (status, answer) = post(&g, &path, &at_carol, true, media, body);
        assert_eq!(status, 403, "{path}: {answer}");
        assert!(says_plainly(&answer), "{path}: {answer}");
        assert!(!answer.contains("urn:cap:"), "{path}: {answer}");
    }
    assert!(!g
        .door
        .workspaces
        .as_ref()
        .unwrap()
        .has_saved(&carol)
        .unwrap());
}

/// ★ Ledger #4769, rework: the read-only refusal carries the scope the person lacks, so the
/// access log's line for it names that scope in `needs=` (ledger #3830), while the person still
/// reads the plain sentence alone, no `urn:cap:` token.
#[test]
fn a_read_only_refusal_names_its_scope_in_the_access_log_not_to_the_person() {
    let g = gonk();
    let (carol, at_carol) = reader(&g, "carol");
    let ws = workspace(&carol);
    let needs = format!(" needs=urn:cap:ui:workspace:write:person:{carol}");
    let whole = String::from_utf8(atom("Carol's desk")).unwrap();
    for (path, verb) in [
        (format!("/workspace-region/resource/{ws}"), "source"),
        (format!("/workspace-sink/resource/{ws}"), "sink"),
    ] {
        g.access.lock().unwrap().clear();
        let (status, body) = if verb == "sink" {
            post(&g, &path, &at_carol, true, JSON, &whole)
        } else {
            get(&g, &path, Some(&at_carol), true)
        };
        assert_eq!(status, 403, "{path}: {body}");
        assert!(says_plainly(&body), "{path}: {body}");
        assert!(
            !body.contains("urn:cap:"),
            "{path}: no capability token: {body}"
        );
        let lines = g.access.lock().unwrap().clone();
        let line = lines
            .iter()
            .find(|line| {
                line.contains(&format!(" verb={verb} outcome=denied ")) && line.contains(&ws)
            })
            .unwrap_or_else(|| panic!("{path}: no denied line in {lines:#?}"));
        assert!(line.contains(&needs), "{path}: {line}");
    }
}

/// ★ A writer downgraded to read-only keeps reading what they saved (ledger #4768): the page
/// draws the workspace with the plain sentence and no Save control. A writer still sees Save.
#[test]
fn a_downgraded_writer_reads_their_workspace_with_no_save_and_a_writer_sees_save() {
    let g = gonk();
    let (alice, at_alice) = person(&g, "alice");
    let (bob, at_bob) = person(&g, "bob");
    let alices = save(&g, &alice, &at_alice, "Alice's desk");
    let bobs = save(&g, &bob, &at_bob, "Bob's desk");
    downgrade(&g, "alice");
    let region = |ws: &str| format!("/workspace-region/resource/{ws}");
    // The navigation: the shell and the note, which the page's signed fetch fills in.
    let (status, nav) = get(&g, &path_of(&alices), Some(&at_alice), false);
    assert_eq!(status, 200, "{nav}");
    assert!(nav.contains("data-workspace-pending"), "{nav}");
    for path in [region(&alices), path_of(&alices)] {
        let (status, body) = get(&g, &path, Some(&at_alice), true);
        assert_eq!(status, 200, "{path}: {body}");
        assert!(body.contains("First pane"), "{path}: still reads: {body}");
        assert!(says_plainly(&body), "{path}: {body}");
        assert!(body.contains("data-workspace-read-only"), "{path}: {body}");
        assert!(!offers_save(&body), "{path}: no Save control: {body}");
    }
    // The writer: the workspace and its Save, and no read-only sentence.
    for path in [region(&bobs), path_of(&bobs)] {
        let (status, body) = get(&g, &path, Some(&at_bob), true);
        assert_eq!(status, 200, "{path}: {body}");
        assert!(
            body.contains("Save layout"),
            "{path}: the writer's Save: {body}"
        );
        assert!(offers_save(&body), "{path}: {body}");
        assert!(!says_plainly(&body), "{path}: {body}");
        assert!(!body.contains("data-workspace-read-only"), "{path}: {body}");
    }
}
