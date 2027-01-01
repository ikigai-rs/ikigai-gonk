//! Ledger [#3695](http://localhost:1062/l/default/item/3695): the `ikigai-inquiry` layers client,
//! mounted behind inquiry tokens, against a SCRATCH layer host.
//!
//! The host is the published `ikigai-layers` in process, opened on the layer files
//! `ikigai-inquiry` 0.1.0 ships (`tests/inquiry_host`), behind a door that mints Brian (a
//! person) and counts what reaches it. gonk's HTTP door is a scratch one on `127.0.0.1:0`, with
//! passkeys signed in by a software authenticator. One inquiry waits in the spam layer and one in
//! the inquiry layer.
//!
//! - [`a_reader_sees_both_views`]
//! - [`without_the_read_token_the_view_is_denied_and_the_host_hears_nothing`]
//! - [`not_spam_needs_triage_and_curate_then_moves_and_leaves_an_intent`]
//! - [`a_second_action_on_a_taken_inquiry_answers_the_conflict`]
//! - [`an_anonymous_loopback_caller_holds_none_of_the_tokens`]
//! - [`a_cross_origin_post_is_refused_and_moves_nothing`]
//! - [`no_layer_name_resolves_through_the_hub_from_the_socket`]
//! - [`an_unconfigured_gonk_serves_the_not_configured_page`]
//! - [`the_client_writes_only_as_a_person`]
//! - [`another_pages_navigation_keeps_no_inquiry_token`]
//! - [`explicit_layer_names_are_the_ones_the_view_reads`] (ledger #3980)

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;

mod common;
mod inquiry_host;

use common::Authenticator;
use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Error, Iri, Kernel, Representation, Request, Verb};
use ikigai_fn::html::url_segment as encode;
use ikigai_gonk::identity::{self, Passkeys};
use ikigai_gonk::inquiry::{Inquiry, Token};
use ikigai_gonk::layers_view::{LayersView, CAP_READ};
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_store::DurableStore;
use inquiry_host::{Host, EXAMPLE, HOLD, INQUIRY, INTENT, OWNER, SPAM};

/// The day the spam arrived, which the spam view is asked for.
const DAY: &str = "2026-11-14";

/// One inquiry in each of the two layers a person works through.
fn seeded() -> Host {
    seeded_in(Host::open())
}

/// [`seeded`], in `host`.
fn seeded_in(host: Host) -> Host {
    host.arrive(
        SPAM,
        "s1",
        "a.example",
        SPAM_TEXT,
        "2026-11-14T09:00:00.000Z",
    );
    host.arrive(
        INQUIRY,
        "q1",
        "b.example",
        "Could you speak at our meetup?",
        "2026-11-14T10:00:00.000Z",
    );
    host
}

fn tokens(words: &[Token]) -> Vec<String> {
    words.iter().map(|t| t.iri(OWNER)).collect()
}

const CHROME_ACCEPT: &str =
    "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8";

/// A scratch gonk HTTP door with the inquiry client over `host`'s door as `slug`, or none.
struct Gonk {
    addr: SocketAddr,
    http: Arc<Kernel>,
    page_space: Arc<dyn ikigai_core::Space>,
    layout: quic::Layout,
    hub: Arc<Kernel>,
    _config: tempfile::TempDir,
}

impl Gonk {
    fn invoke(&self, req: &Request) -> Result<Representation, Error> {
        use ikigai_core::{Invocation, Resolution, Scope};
        let Resolution::Hit(route) = self.page_space.resolve(req, &Scope::empty()) else {
            panic!("missing endpoint for {}", req.target);
        };
        let cap = Capability::root();
        block_on(route.endpoint.invoke(&Invocation::with_issuer(
            req,
            &route.bindings,
            &cap,
            &*self.http,
        )))
    }

    fn start(inquiry: Option<Arc<Inquiry>>, anonymous: Vec<String>) -> Gonk {
        Self::with_layers(inquiry, anonymous, None)
    }

    fn with_layers(
        inquiry: Option<Arc<Inquiry>>,
        anonymous: Vec<String>,
        layers: Option<Arc<LayersView>>,
    ) -> Gonk {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let config = tempfile::tempdir().unwrap();
        let layout = quic::Layout::in_config_home(config.path());
        let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
        let passkeys = Arc::new(Passkeys::new(layout.clone(), addr.port()));
        let face = Arc::new(web::Web {
            hub: Arc::clone(&hub),
            ledgers: vec!["default".to_string()],
            browse_roots: Vec::new().into(),
            passkeys: Arc::clone(&passkeys),
            rules: ikigai_gonk::rules::DEFAULT_RULES.into(),
            queue: ikigai_gonk::config::QueuePolicy::default(),
            epochs: None,
            holder_aliases: Default::default(),
            display: Default::default(),
            page_assets: Default::default(),
            projects: Default::default(),
            toolbox: false,
            faces: Vec::new(),
            inquiry: inquiry.as_ref().map(|i| i.owner().to_string()),
            workspaces: None,
            revs: Default::default(),
            decision: Default::default(),
        });
        let pages = web::door_space(Arc::clone(&face), layers, inquiry);
        let (http, page_space) =
            doors::http_kernel_serving_with_space(Arc::clone(&hub), pages, vec![], None);
        let http = Arc::new(http);
        let serving = Arc::clone(&http);
        let door = doors::HttpDoor {
            anonymous,
            bind: addr,
            passkeys: Some(passkeys),
            public: Vec::new(),
            anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
            public_origin: None,
            workspaces: None,
        };
        std::thread::spawn(move || {
            runtime.block_on(ikigai_web::serve_with_listener(
                serving,
                doors::http_cap(door.clone()),
                listener,
                doors::edge_config(door),
            ))
        });
        Gonk {
            addr,
            http,
            page_space,
            layout,
            hub,
            _config: config,
        }
    }

    /// Over `host`'s door as `slug`, its views and actions under `owner`.
    fn over(host: &Host, slug: &str) -> Gonk {
        let inquiry = Inquiry::new(OWNER, None, host.door(slug)).unwrap();
        Gonk::start(Some(inquiry), anonymous())
    }

    /// Enroll a passkey under a grant of `scopes`, sign in, and answer the session token.
    fn sign_in(&self, grant: &str, scopes: &[String]) -> String {
        let authenticator = Authenticator::named(grant);
        let invite = identity::invite(
            &self.layout,
            grant,
            scopes,
            false,
            30,
            identity::now_seconds(),
        )
        .unwrap();
        let json = |path: &str, body: &str| {
            let answer = self.raw(
                "POST",
                path,
                &[
                    ("Accept", "application/json".to_string()),
                    ("Content-Type", "application/json".to_string()),
                    ("Origin", self.origin()),
                    ("Sec-Fetch-Site", "same-origin".to_string()),
                ],
                body,
            );
            assert_eq!(answer.status, 200, "{answer:?}");
            serde_json::from_str::<serde_json::Value>(&answer.body).unwrap()
        };
        let challenge = |op: &str| {
            json(&format!("/auth/{op}"), "{}")["challenge"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let c = challenge("register-options");
        json(
            "/auth/register",
            &authenticator.register_body(&c, &invite, &self.origin()),
        );
        // The token rides in the HttpOnly cookie only, never the body (ledger #4542).
        let c = challenge("login-options");
        common::post_page(
            self.addr,
            "/auth/login",
            &authenticator.login_body(&c, &self.origin(), 1),
        )
        .session()
    }

    fn origin(&self) -> String {
        format!("http://localhost:{}", self.addr.port())
    }

    /// A person opening a page, signed in with `session` (or not).
    fn page(&self, path: &str, session: Option<&str>) -> Response {
        let mut headers = vec![
            ("Accept", CHROME_ACCEPT.to_string()),
            ("Sec-Fetch-Site", "none".to_string()),
            ("Sec-Fetch-Mode", "navigate".to_string()),
        ];
        if let Some(session) = session {
            headers.push(("Cookie", format!("{}={session}", identity::SESSION_COOKIE)));
        }
        self.raw("GET", path, &headers, "")
    }

    /// A view's button pressed: a form post from `origin`, signed in with `session` (or not).
    fn press(&self, path: &str, id: &str, session: Option<&str>, origin: &str) -> Response {
        let body = format!("inquiry={}", encode(id));
        let same = origin == self.origin();
        let mut headers = vec![
            ("Accept", CHROME_ACCEPT.to_string()),
            ("Origin", origin.to_string()),
            (
                "Sec-Fetch-Site",
                if same { "same-origin" } else { "cross-site" }.to_string(),
            ),
            ("Sec-Fetch-Mode", "navigate".to_string()),
            (
                "Content-Type",
                "application/x-www-form-urlencoded".to_string(),
            ),
        ];
        if let Some(session) = session {
            headers.push(("Cookie", format!("{}={session}", identity::SESSION_COOKIE)));
        }
        self.raw("POST", path, &headers, &body)
    }

    fn raw(&self, method: &str, path: &str, headers: &[(&str, String)], body: &str) -> Response {
        let mut stream = TcpStream::connect(self.addr).expect("connect");
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost:{}\r\n",
            self.addr.port()
        );
        for (k, v) in headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        if let Some(proof) = common::proof_line(self.addr, method, path, headers) {
            head.push_str(&proof);
        }
        head.push_str(&format!(
            "Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        ));
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(body.as_bytes()).unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        Response::parse(&String::from_utf8_lossy(&response))
    }
}

/// What gonk mints for any loopback process.
fn anonymous() -> Vec<String> {
    ikigai_gonk::grants::anonymous_http_grants(&["default".to_string()]).unwrap()
}

struct Response {
    status: u16,
    head: String,
    body: String,
}

impl Response {
    fn parse(response: &str) -> Response {
        let (head, body) = response.split_once("\r\n\r\n").unwrap_or((response, ""));
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse().ok())
            .unwrap_or_else(|| panic!("no status line: {response}"));
        Response {
            status,
            head: head.to_string(),
            body: body.to_string(),
        }
    }

    /// The page's status region, as served.
    fn status_region(&self) -> &str {
        let at = self
            .body
            .find("id='status'")
            .or_else(|| self.body.find("id=\"status\""))
            .unwrap_or_else(|| panic!("no status region: {self:?}"));
        let rest = &self.body[at..];
        &rest[..rest.find("</div>").unwrap_or(rest.len())]
    }
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}\n\n{}", self.head, self.body)
    }
}

/// No `style` attribute anywhere on a page: gonk's CSP (`style-src 'self'`) refuses each one.
fn no_inline_style(page: &Response) {
    assert!(!page.body.contains(" style="), "{page:?}");
}

fn spam_path() -> String {
    format!("/inquiry/view/name/spam?day={DAY}")
}

const NOT_SPAM: &str = "/inquiry/view/name/spam/action/name/not-spam";
const REMOVE: &str = "/inquiry/view/name/spam/action/name/remove";

#[test]
fn a_reader_sees_both_views() {
    let host = seeded();
    let gonk = Gonk::over(&host, "brian");
    let session = gonk.sign_in("brian", &tokens(&[Token::Read]));

    let pending = gonk.page("/inquiry/view/name/pending", Some(&session));
    assert_eq!(pending.status, 200, "{pending:?}");
    assert!(
        pending.body.contains("Could you speak at our meetup?"),
        "{pending:?}"
    );
    assert!(pending.body.contains("b.example"), "{pending:?}");
    assert!(!pending.body.contains("Cheap watches"), "{pending:?}");
    // In gonk's chrome, with the crate's buttons posting under this view's base.
    assert!(
        pending.body.contains("<title>Inquiries · gonk</title>"),
        "{pending:?}"
    );
    assert!(
        pending
            .body
            .contains("action=\"/inquiry/view/name/pending/action/name/respond\""),
        "{pending:?}"
    );
    // The header offers the client to a holder of the read token, as the current page.
    assert!(pending.body.contains(">Inquiries</a>"), "{pending:?}");
    // The full message keeps its line breaks by gonk's stylesheet (`.inquiry-message`), never an
    // inline style, which the page's CSP (`style-src 'self'`) refuses: ikigai-inquiry 0.1.1
    // writes none, and gonk strips none.
    assert!(pending.body.contains("<details>"), "{pending:?}");
    assert!(
        pending.body.contains("class=\"inquiry-message\""),
        "{pending:?}"
    );
    no_inline_style(&pending);

    let spam = gonk.page(&spam_path(), Some(&session));
    assert_eq!(spam.status, 200, "{spam:?}");
    assert!(spam.body.contains("Cheap watches"), "{spam:?}");
    assert!(spam.body.contains(&format!("Spam for {DAY}")), "{spam:?}");
    assert!(
        spam.body
            .contains("action=\"/inquiry/view/name/spam/action/name/not-spam?day=2026-11-14\""),
        "{spam:?}"
    );
    // The day picker shows the day the page is for.
    assert!(
        spam.body.contains(&format!("value='{DAY}'"))
            || spam.body.contains(&format!("value=\"{DAY}\"")),
        "{spam:?}"
    );
    no_inline_style(&spam);
    // Reading moved nothing.
    assert_eq!(host.ids(SPAM), ["s1"]);
    assert_eq!(host.ids(INQUIRY), ["q1"]);
}

#[test]
fn without_the_read_token_the_view_is_denied_and_the_host_hears_nothing() {
    let host = seeded();
    let gonk = Gonk::over(&host, "brian");
    // Every action's token, and another owner's read token: none of them reads Brian's.
    let mut scopes = tokens(&[Token::Triage, Token::Curate, Token::Block, Token::Respond]);
    scopes.push(Token::Read.iri("chris"));
    let session = gonk.sign_in("brian", &scopes);
    for path in ["/inquiry/view/name/pending".to_string(), spam_path()] {
        let page = gonk.page(&path, Some(&session));
        assert_eq!(page.status, 403, "{path}: {page:?}");
        assert!(
            page.body.contains(&Token::Read.iri(OWNER)),
            "the refusal names the token: {page:?}"
        );
        assert!(!page.body.contains("Cheap watches"), "{page:?}");
        assert!(!page.body.contains("meetup"), "{page:?}");
        assert!(
            !page.body.contains(">Inquiries</a>"),
            "no header link: {page:?}"
        );
    }
    assert_eq!(host.seen(), 0, "the layer host saw {:?}", host.targets());
}

#[test]
fn not_spam_needs_triage_and_curate_then_moves_and_leaves_an_intent() {
    let host = seeded();
    let gonk = Gonk::over(&host, "brian");

    let triage = gonk.sign_in("triage", &tokens(&[Token::Read, Token::Triage]));
    let refused = gonk.press(NOT_SPAM, "s1", Some(&triage), &gonk.origin());
    assert_eq!(refused.status, 403, "{refused:?}");
    assert!(
        refused.body.contains(&Token::Curate.iri(OWNER)),
        "the refusal names the missing token: {refused:?}"
    );
    assert_eq!(host.seen(), 0, "the layer host saw {:?}", host.targets());
    assert_eq!(host.ids(SPAM), ["s1"]);
    assert_eq!(host.ids(INQUIRY), ["q1"]);
    assert!(host.pending(INTENT).is_empty());

    let both = gonk.sign_in(
        "curator",
        &tokens(&[Token::Read, Token::Triage, Token::Curate]),
    );
    // Pressed on that day's page, whose buttons carry the day.
    let moved = gonk.press(
        &format!("{NOT_SPAM}?day={DAY}"),
        "s1",
        Some(&both),
        &gonk.origin(),
    );
    assert_eq!(moved.status, 200, "{moved:?}");
    // Back on the view the button was on, the crate's sentence in the status region.
    assert!(
        moved
            .status_region()
            .contains("Moved inquiry s1 from spam to your inquiries."),
        "{}",
        moved.status_region()
    );
    assert!(
        moved
            .body
            .contains(&format!("<title>Spam for {DAY} · gonk</title>")),
        "{moved:?}"
    );
    no_inline_style(&moved);
    assert!(host.ids(SPAM).is_empty());
    let mut ids = host.ids(INQUIRY);
    ids.sort();
    assert_eq!(ids, ["q1", "s1"]);
    // Written by the person the door names, never by this server.
    let copy = host
        .pending(INQUIRY)
        .into_iter()
        .find(|n| n["inquiry"] == "s1")
        .unwrap();
    assert_eq!(copy["attributedTo"], inquiry_host::participant("brian"));
    let intents = host.pending(INTENT);
    assert_eq!(intents.len(), 1, "{intents:?}");
    assert_eq!(intents[0]["intent"], "train-ham");
    assert_eq!(intents[0]["inquiry"], "s1");
}

#[test]
fn a_second_action_on_a_taken_inquiry_answers_the_conflict() {
    let host = seeded();
    let gonk = Gonk::over(&host, "brian");
    let session = gonk.sign_in("brian", &tokens(&[Token::Read, Token::Triage]));
    let first = gonk.press(REMOVE, "s1", Some(&session), &gonk.origin());
    assert_eq!(first.status, 200, "{first:?}");
    assert!(
        first
            .status_region()
            .contains("Removed inquiry s1 from spam."),
        "{}",
        first.status_region()
    );
    assert!(host.ids(SPAM).is_empty());
    // A page loaded before the first press, pressed again.
    let again = gonk.press(REMOVE, "s1", Some(&session), &gonk.origin());
    assert_eq!(again.status, 200, "{again:?}");
    let region = again.status_region();
    assert!(region.contains("flash error"), "{region}");
    assert!(
        region.contains(&inquiry_host::participant("brian")),
        "the Conflict names who took it: {region}"
    );
    assert!(host.ids(SPAM).is_empty());
    assert_eq!(host.ids(INQUIRY), ["q1"]);
}

#[test]
fn an_anonymous_loopback_caller_holds_none_of_the_tokens() {
    let anonymous = anonymous();
    assert!(
        !anonymous.iter().any(|s| s.starts_with("urn:cap:inquiry:")),
        "{anonymous:?}"
    );
    let host = seeded();
    let gonk = Gonk::over(&host, "brian");
    for path in ["/inquiry/view/name/pending".to_string(), spam_path()] {
        let page = gonk.page(&path, None);
        assert_eq!(page.status, 403, "{path}: {page:?}");
        assert!(
            page.body.contains("Sign in to read the inquiries."),
            "{page:?}"
        );
        assert!(
            !page.body.contains(">Inquiries</a>"),
            "no header link: {page:?}"
        );
    }
    for action in [
        "remove",
        "not-spam",
        "confirm-spam",
        "flag-spam",
        "block",
        "unblock",
        "respond",
    ] {
        let path = format!("/inquiry/view/name/spam/action/name/{action}");
        let refused = gonk.press(&path, "s1", None, &gonk.origin());
        assert_eq!(refused.status, 403, "{action}: {refused:?}");
    }
    assert_eq!(host.seen(), 0, "the layer host saw {:?}", host.targets());
    assert_eq!(host.ids(SPAM), ["s1"]);
    assert_eq!(host.ids(INQUIRY), ["q1"]);
}

#[test]
fn a_cross_origin_post_is_refused_and_moves_nothing() {
    let host = seeded();
    let gonk = Gonk::over(&host, "brian");
    let session = gonk.sign_in(
        "brian",
        &tokens(&[Token::Read, Token::Triage, Token::Curate]),
    );
    for origin in ["https://evil.example", "http://localhost:8090"] {
        let refused = gonk.press(NOT_SPAM, "s1", Some(&session), origin);
        assert_eq!(refused.status, 403, "{origin}: {refused:?}");
    }
    assert_eq!(host.seen(), 0, "the layer host saw {:?}", host.targets());
    assert_eq!(host.ids(SPAM), ["s1"]);
}

#[test]
fn no_layer_name_resolves_through_the_hub_from_the_socket() {
    let host = seeded();
    let gonk = Gonk::over(&host, "brian");
    // The socket door as `main` builds it, under the owner's root capability.
    let socket = doors::door_kernel(Arc::clone(&gonk.hub));
    for (verb, target) in [
        (Verb::Source, format!("urn:layer:{SPAM}:tuples")),
        (Verb::Source, format!("urn:layer:{INQUIRY}:tuples")),
        (Verb::Sink, format!("urn:layer:{INQUIRY}:tuples")),
        (Verb::Source, "urn:layers:me".to_string()),
        (Verb::Source, "urn:collab:inquiry".to_string()),
        (Verb::Source, ikigai_inquiry::PENDING_VIEW.to_string()),
        (Verb::Source, ikigai_inquiry::SPAM_VIEW.to_string()),
        (Verb::Sink, "urn:iki:inquiry:action:name:remove".to_string()),
    ] {
        let request = Request::new(verb, Iri::parse(target.as_str()).unwrap())
            .with_arg("inquiry", ArgRef::Inline(b"s1".to_vec()));
        let answer = block_on(socket.issue(request, &Capability::root()));
        assert!(answer.is_err(), "{target} resolved through the hub");
    }
    assert_eq!(host.seen(), 0, "the layer host saw {:?}", host.targets());
    assert_eq!(host.ids(SPAM), ["s1"]);
}

#[test]
fn an_unconfigured_gonk_serves_the_not_configured_page() {
    let gonk = Gonk::start(None, anonymous());
    // Anyone may read that it is not configured: there is nothing behind it to protect.
    for path in ["/inquiry/view/name/pending", "/inquiry/view/name/spam"] {
        let page = gonk.page(path, None);
        assert_eq!(page.status, 200, "{path}: {page:?}");
        assert!(page.body.contains("not configured"), "{page:?}");
        assert!(page.body.contains("gonk.inquiry.owner"), "{page:?}");
        assert!(page.body.contains("gonk.layers.view"), "{page:?}");
    }
    let session = gonk.sign_in("brian", &tokens(&[Token::Read, Token::Triage]));
    let action = gonk.press(REMOVE, "s1", Some(&session), &gonk.origin());
    assert_eq!(action.status, 404, "{action:?}");
    // And the rest of gonk serves as before.
    let home = gonk.page("/", None);
    assert_eq!(home.status, 200, "{home:?}");
    assert!(!home.body.contains(">Inquiries</a>"), "{home:?}");
}

#[test]
fn the_client_writes_only_as_a_person() {
    let host = seeded();
    // A door whose certificate is a machine's, holding Brian's verbs at the host.
    let gonk = Gonk::over(&host, "plasma-gonk");
    let session = gonk.sign_in("brian", &tokens(&[Token::Read, Token::Triage]));
    let spam = gonk.page(&spam_path(), Some(&session));
    assert_eq!(spam.status, 200, "reading is allowed: {spam:?}");
    let refused = gonk.press(REMOVE, "s1", Some(&session), &gonk.origin());
    assert_eq!(refused.status, 403, "{refused:?}");
    assert!(refused.body.contains("not a person"), "{refused:?}");
    assert_eq!(host.ids(SPAM), ["s1"]);
    assert!(
        !host.targets().iter().any(|t| !t.starts_with("Source ")),
        "only reads reached the host: {:?}",
        host.targets()
    );
}

#[test]
fn another_pages_navigation_keeps_no_inquiry_token() {
    let all = tokens(&[
        Token::Read,
        Token::Triage,
        Token::Curate,
        Token::Block,
        Token::Respond,
    ]);
    let kept = ikigai_gonk::admit::foreign_page_scopes(&all);
    assert_eq!(kept, [ikigai_gonk::admit::FOREIGN_PAGE], "{kept:?}");
}

/// Ledger #3980: with `gonk.inquiry.layers` naming the edge's layers (`inquiry`, not
/// `inquiry-brian`), the pending view's sub-requests go to `urn:layer:inquiry:` through the
/// fixture door, and none to the owner-suffixed names `for_owner` would make.
#[test]
fn explicit_layer_names_are_the_ones_the_view_reads() {
    let host = seeded();
    let edge = "inquiry=inquiry spam=inquiry-spam holding=inquiry-hold \
                examples=inquiry-example intents=inquiry-intent";
    let layers = ikigai_gonk::inquiry::parse_layers(&[edge.to_string()], true)
        .unwrap()
        .unwrap();
    let inquiry = Inquiry::new(OWNER, Some(layers), host.door("brian")).unwrap();
    let gonk = Gonk::start(Some(inquiry), anonymous());
    let session = gonk.sign_in("brian", &tokens(&[Token::Read]));
    gonk.page("/inquiry/view/name/pending", Some(&session));
    let targets = host.targets();
    assert!(
        targets.iter().any(|t| t.contains("urn:layer:inquiry:")),
        "the view never read urn:layer:inquiry: {targets:?}"
    );
    assert!(
        !targets
            .iter()
            .any(|t| t.contains(&format!("urn:layer:{INQUIRY}:"))),
        "the view read the owner-suffixed layer: {targets:?}"
    );
}

#[test]
fn an_invalid_spam_day_is_refused_before_an_action_moves_the_inquiry() {
    let host = seeded();
    let gonk = Gonk::over(&host, "brian");
    let session = gonk.sign_in(
        "day-check",
        &tokens(&[Token::Read, Token::Triage, Token::Curate]),
    );
    assert_eq!(
        gonk.page("/inquiry/view/name/spam", Some(&session)).status,
        200
    );
    assert_eq!(gonk.page(&spam_path(), Some(&session)).status, 200);

    let path = format!("{NOT_SPAM}?day=yesterday");
    let refusal = gonk.press(&path, "s1", Some(&session), &gonk.origin());
    assert_eq!(refusal.status, 400, "{refusal:?}");
    assert!(
        refusal.body.contains("day") && refusal.body.contains("YYYY-MM-DD"),
        "{refusal:?}"
    );
    assert_eq!(host.ids(SPAM), ["s1"]);

    let path = format!("{NOT_SPAM}?day={DAY}");
    let response = gonk.press(&path, "s1", Some(&session), &gonk.origin());
    assert_eq!(response.status, 200, "{response:?}");
    assert!(host.ids(SPAM).is_empty());
}

#[test]
fn inquiry_requests_refuse_unreadable_day_and_form_values() {
    let host = seeded();
    let gonk = Gonk::over(&host, "brian");
    let view = Request::new(
        Verb::Source,
        Iri::parse("urn:iki:gonk:page:inquiry:view:name:spam").unwrap(),
    );
    let action = Request::new(
        Verb::Sink,
        Iri::parse("urn:iki:gonk:inquiry:view:name:spam:action:name:not-spam").unwrap(),
    )
    .with_arg("content", ArgRef::Inline(b"inquiry=s1".to_vec()));
    let before = host.seen();
    for (request, name) in [(&view, "day"), (&action, "day"), (&action, "content")] {
        for arg in [
            ArgRef::Inline(vec![0xff]),
            ArgRef::Reference(Iri::parse("urn:test:value").unwrap()),
            ArgRef::Content(ikigai_core::ContentId::of(b"value")),
        ] {
            let result = gonk
                .invoke(&request.clone().with_arg(name, arg))
                .map(|rep| rep.repr_type.media_type);
            assert!(
                matches!(&result, Err(Error::InvalidArgument { name: actual, .. })
                if actual == name),
                "{result:?}"
            );
        }
    }
    assert_eq!(
        host.seen(),
        before,
        "invalid arguments did not reach the layer host"
    );
}

// Ledger #4862: exercise the real Confirm as spam POST and the holding stage's example
// decoder, without an Ollama service.
const SPAM_TEXT: &str = "Cheap watches, today only";
const EMBED_MODEL: &str = "embeddinggemma:latest";

struct FakeEmbedding(bool);

#[async_trait::async_trait]
impl ikigai_gonk::inquiry::Embedder for FakeEmbedding {
    async fn embed(
        &self,
        model: &str,
        text: &str,
    ) -> Result<ikigai_inquiry::funnel::Embedding, String> {
        assert_eq!(model, EMBED_MODEL);
        assert_eq!(text, SPAM_TEXT);
        if self.0 {
            Ok(ikigai_inquiry::funnel::Embedding {
                vector: vec![0.75, -0.25],
                model: model.into(),
                digest: "abc123".into(),
            })
        } else {
            Err("fake model unavailable".into())
        }
    }
}

fn confirm_spam(backend: Option<FakeEmbedding>) -> serde_json::Value {
    let host = seeded();
    let embedding = backend.map(|backend| {
        (
            EMBED_MODEL.to_string(),
            Arc::new(backend) as Arc<dyn ikigai_gonk::inquiry::Embedder>,
        )
    });
    let inquiry = Inquiry::new_with_embedder(OWNER, None, host.door("brian"), embedding).unwrap();
    let gonk = Gonk::start(Some(inquiry), anonymous());
    let session = gonk.sign_in("brian", &tokens(&[Token::Read, Token::Curate]));
    let response = gonk.press(
        "/inquiry/view/name/spam/action/name/confirm-spam",
        "s1",
        Some(&session),
        &gonk.origin(),
    );
    assert_eq!(response.status, 200, "{response:?}");
    assert!(
        response.status_region().contains("kept it as an example"),
        "{response:?}"
    );
    // ikigai-inquiry 0.5.0 keeps the whole message in spam, marked confirmed (ledger #5306).
    assert_eq!(host.ids(SPAM), ["s1"]);
    assert_eq!(
        host.pending(SPAM)[0]["reason"],
        "confirmed",
        "{:?}",
        host.pending(SPAM)
    );
    assert_eq!(host.pending(INTENT).len(), 1);
    let examples = host.examples();
    assert_eq!(examples.len(), 1, "{examples:?}");
    let example = &examples[0];
    assert_eq!(example["text"], SPAM_TEXT, "{example}");
    example.clone()
}

#[test]
fn confirm_spam_saves_an_embedding() {
    let stored = confirm_spam(Some(FakeEmbedding(true)));
    let example = ikigai_inquiry::example::SpamExample::from_node(&stored).unwrap();
    assert_eq!(example.inquiry, "s1");
    assert_eq!(example.vector, [0.75, -0.25]);
    assert_eq!(example.model, EMBED_MODEL);
    assert_eq!(example.digest, "abc123");
}

fn assert_example_has_no_vector(stored: &serde_json::Value) {
    for field in ["embedding", "embeddingModel", "embeddingDigest"] {
        assert!(stored.get(field).is_none(), "{stored}");
    }
    assert!(ikigai_inquiry::example::SpamExample::from_node(stored).is_none());
}

#[test]
fn confirm_spam_without_an_embedder_saves_the_example_without_a_vector() {
    assert_example_has_no_vector(&confirm_spam(None));
}

#[test]
fn a_failed_embedder_saves_the_example_without_a_vector_and_logs_the_failure() {
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "failed_embedder_child",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        result.status.success(),
        "{}\n{stderr}",
        String::from_utf8_lossy(&result.stdout)
    );
    assert_eq!(
        stderr
            .lines()
            .filter(|line| line.contains("embedding failed (fake model unavailable)"))
            .count(),
        1,
        "{stderr}"
    );
    assert!(
        stderr.contains("saving the spam example without a vector"),
        "{stderr}"
    );
    assert!(!stderr.contains(SPAM_TEXT), "{stderr}");
}

#[test]
#[ignore = "child process for the stderr assertion"]
fn failed_embedder_child() {
    assert_example_has_no_vector(&confirm_spam(Some(FakeEmbedding(false))));
}

// ------------------------------------------------- ledger #4909: ikigai-inquiry 0.4.0's held list

const HELD_NOT_SPAM: &str = "/inquiry/view/name/pending/action/name/held-not-spam";
const HELD_SPAM: &str = "/inquiry/view/name/pending/action/name/held-spam";

/// [`seeded`], and one inquiry the holding stage has not judged.
fn seeded_with_held() -> Host {
    held_in(Host::open())
}

/// [`seeded_with_held`], in `host`.
fn held_in(host: Host) -> Host {
    let host = seeded_in(host);
    host.arrive(
        HOLD,
        "h1",
        "c.example",
        HELD_TEXT_1,
        "2026-11-14T11:00:00.000Z",
    );
    host
}

/// How many pending tuples of `layer` are inquiry `id`.
fn count(host: &Host, layer: &str, id: &str) -> usize {
    host.ids(layer).iter().filter(|i| *i == id).count()
}

#[test]
fn the_pending_view_lists_the_held_inquiries_with_their_two_buttons() {
    let host = seeded_with_held();
    let gonk = Gonk::over(&host, "brian");
    let session = gonk.sign_in("brian", &tokens(&[Token::Read]));
    let pending = gonk.page("/inquiry/view/name/pending", Some(&session));
    assert_eq!(pending.status, 200, "{pending:?}");
    assert!(pending.body.contains("Not yet judged"), "{pending:?}");
    assert!(
        pending.body.contains("Is this a real question?"),
        "{pending:?}"
    );
    for path in [HELD_NOT_SPAM, HELD_SPAM] {
        assert!(
            pending.body.contains(&format!("action=\"{path}\"")),
            "{path}: {pending:?}"
        );
    }
    no_inline_style(&pending);
    assert_eq!(host.ids(HOLD), ["h1"], "reading moved nothing");
}

#[test]
fn held_not_spam_needs_triage_and_curate_then_moves_the_held_inquiry_once() {
    let host = seeded_with_held();
    let gonk = Gonk::over(&host, "brian");

    // Every token but curate: refused, naming it, and the host hears nothing.
    let short = gonk.sign_in(
        "short",
        &tokens(&[Token::Read, Token::Triage, Token::Block, Token::Respond]),
    );
    let refused = gonk.press(HELD_NOT_SPAM, "h1", Some(&short), &gonk.origin());
    assert_eq!(refused.status, 403, "{refused:?}");
    assert!(
        refused.body.contains(&Token::Curate.iri(OWNER)),
        "the refusal names the missing token: {refused:?}"
    );
    // Curate alone: refused, naming triage.
    let curate = gonk.sign_in("curate", &tokens(&[Token::Read, Token::Curate]));
    let refused = gonk.press(HELD_NOT_SPAM, "h1", Some(&curate), &gonk.origin());
    assert_eq!(refused.status, 403, "{refused:?}");
    assert!(
        refused.body.contains(&Token::Triage.iri(OWNER)),
        "the refusal names the missing token: {refused:?}"
    );
    assert_eq!(host.seen(), 0, "the layer host saw {:?}", host.targets());
    assert_eq!(host.ids(HOLD), ["h1"]);
    assert_eq!(host.ids(INQUIRY), ["q1"]);
    assert!(host.pending(INTENT).is_empty());

    let both = gonk.sign_in(
        "curator",
        &tokens(&[Token::Read, Token::Triage, Token::Curate]),
    );
    let moved = gonk.press(HELD_NOT_SPAM, "h1", Some(&both), &gonk.origin());
    assert_eq!(moved.status, 200, "{moved:?}");
    assert!(
        moved
            .status_region()
            .contains("Moved inquiry h1 from not yet judged to your inquiries."),
        "{}",
        moved.status_region()
    );
    no_inline_style(&moved);
    assert!(host.ids(HOLD).is_empty());
    assert_eq!(count(&host, INQUIRY, "h1"), 1);
    let intents = host.pending(INTENT);
    assert_eq!(intents.len(), 1, "{intents:?}");
    assert_eq!(intents[0]["intent"], "train-ham");
    assert_eq!(intents[0]["inquiry"], "h1");

    // A page loaded before the first press, pressed again: the Conflict, and nothing moves.
    let again = gonk.press(HELD_NOT_SPAM, "h1", Some(&both), &gonk.origin());
    assert_eq!(again.status, 200, "{again:?}");
    assert!(
        again.status_region().contains("flash error"),
        "{}",
        again.status_region()
    );
    assert_eq!(count(&host, INQUIRY, "h1"), 1, "moved exactly once");
    assert!(host.ids(HOLD).is_empty());
    assert_eq!(host.pending(INTENT).len(), 1, "no second intent");
}

#[test]
fn held_spam_needs_curate_then_moves_the_held_inquiry_once() {
    let host = seeded_with_held();
    let gonk = Gonk::over(&host, "brian");

    let short = gonk.sign_in(
        "short",
        &tokens(&[Token::Read, Token::Triage, Token::Block, Token::Respond]),
    );
    let refused = gonk.press(HELD_SPAM, "h1", Some(&short), &gonk.origin());
    assert_eq!(refused.status, 403, "{refused:?}");
    assert!(
        refused.body.contains(&Token::Curate.iri(OWNER)),
        "the refusal names the missing token: {refused:?}"
    );
    assert_eq!(host.seen(), 0, "the layer host saw {:?}", host.targets());
    assert_eq!(host.ids(HOLD), ["h1"]);
    assert_eq!(host.ids(SPAM), ["s1"]);
    assert!(host.examples().is_empty());

    let curate = gonk.sign_in("curate", &tokens(&[Token::Read, Token::Curate]));
    let moved = gonk.press(HELD_SPAM, "h1", Some(&curate), &gonk.origin());
    assert_eq!(moved.status, 200, "{moved:?}");
    assert!(
        moved
            .status_region()
            .contains("Moved inquiry h1 from not yet judged to spam"),
        "{}",
        moved.status_region()
    );
    assert!(host.ids(HOLD).is_empty());
    assert_eq!(count(&host, SPAM, "h1"), 1);
    assert_eq!(count(&host, INQUIRY, "h1"), 0);
    let copy = host
        .pending(SPAM)
        .into_iter()
        .find(|n| n["inquiry"] == "h1")
        .unwrap();
    assert_eq!(copy["reason"], "confirmed");
    assert_eq!(copy["attributedTo"], inquiry_host::participant("brian"));
    assert_eq!(host.examples().len(), 1);
    let intents = host.pending(INTENT);
    assert_eq!(intents.len(), 1, "{intents:?}");
    assert_eq!(intents[0]["intent"], "train-spam");

    let again = gonk.press(HELD_SPAM, "h1", Some(&curate), &gonk.origin());
    assert_eq!(again.status, 200, "{again:?}");
    assert!(
        again.status_region().contains("flash error"),
        "{}",
        again.status_region()
    );
    assert_eq!(count(&host, SPAM, "h1"), 1, "moved exactly once");
    assert_eq!(host.examples().len(), 1, "no second example");
    assert_eq!(host.pending(INTENT).len(), 1, "no second intent");
}

// ------------------------------------ ledger #4944: Spam on a held inquiry embeds its example

/// Made-up text of the second held inquiry.
const HELD_TEXT_2: &str = "Win a prize, reply now";
/// Made-up text of the first held inquiry (`held_in`).
const HELD_TEXT_1: &str = "Is this a real question?";

/// An embedder that records the texts it is asked for, and answers a vector of its own per
/// text (or fails every time).
#[derive(Clone)]
struct Recording {
    works: bool,
    texts: Arc<std::sync::Mutex<Vec<String>>>,
}

impl Recording {
    fn new(works: bool) -> Recording {
        Recording {
            works,
            texts: Arc::default(),
        }
    }

    fn texts(&self) -> Vec<String> {
        self.texts.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl ikigai_gonk::inquiry::Embedder for Recording {
    async fn embed(
        &self,
        model: &str,
        text: &str,
    ) -> Result<ikigai_inquiry::funnel::Embedding, String> {
        assert_eq!(model, EMBED_MODEL);
        self.texts.lock().unwrap().push(text.to_string());
        if self.works {
            Ok(ikigai_inquiry::funnel::Embedding {
                vector: vec![text.len() as f32, -0.25],
                model: model.into(),
                digest: "abc123".into(),
            })
        } else {
            Err("fake model unavailable".into())
        }
    }
}

/// [`seeded_with_held`], and a second held inquiry, h2.
fn seeded_with_two_held() -> Host {
    let host = seeded_with_held();
    host.arrive(
        HOLD,
        "h2",
        "d.example",
        HELD_TEXT_2,
        "2026-11-14T12:00:00.000Z",
    );
    host
}

/// Press Spam on each of `ids`, held in `host`, through a client with `embedding`; each press
/// answers the page and moves its inquiry. The saved examples, in the order pressed.
fn held_spam_with(
    host: &Host,
    embedding: Option<(String, Arc<dyn ikigai_gonk::inquiry::Embedder>)>,
    ids: &[&str],
) -> Vec<serde_json::Value> {
    let inquiry = Inquiry::new_with_embedder(OWNER, None, host.door("brian"), embedding).unwrap();
    let gonk = Gonk::start(Some(inquiry), anonymous());
    let session = gonk.sign_in("brian", &tokens(&[Token::Read, Token::Curate]));
    for id in ids {
        let moved = gonk.press(HELD_SPAM, id, Some(&session), &gonk.origin());
        assert_eq!(moved.status, 200, "{moved:?}");
        assert!(
            moved.status_region().contains(&format!(
                "Moved inquiry {id} from not yet judged to spam and kept it as an example."
            )),
            "{}",
            moved.status_region()
        );
        assert_eq!(count(host, HOLD, id), 0);
        assert_eq!(count(host, SPAM, id), 1, "moved exactly once");
    }
    let examples = host.examples();
    assert_eq!(examples.len(), ids.len(), "{examples:?}");
    ids.iter()
        .map(|id| {
            examples
                .iter()
                .find(|e| e["inquiry"] == *id)
                .unwrap_or_else(|| panic!("no example of {id}: {examples:?}"))
                .clone()
        })
        .collect()
}

fn recorded(backend: &Recording) -> Option<(String, Arc<dyn ikigai_gonk::inquiry::Embedder>)> {
    Some((
        EMBED_MODEL.to_string(),
        Arc::new(backend.clone()) as Arc<dyn ikigai_gonk::inquiry::Embedder>,
    ))
}

/// The stderr of this test binary's ignored test `name`, which must pass.
fn child_stderr(name: &str) -> String {
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--ignored", "--nocapture"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&result.stderr).to_string();
    assert!(
        result.status.success(),
        "{}\n{stderr}",
        String::from_utf8_lossy(&result.stdout)
    );
    stderr
}

#[test]
fn held_spam_saves_an_embedding() {
    let backend = Recording::new(true);
    let host = seeded_with_held();
    let stored = held_spam_with(&host, recorded(&backend), &["h1"]);
    let example = ikigai_inquiry::example::SpamExample::from_node(&stored[0]).unwrap();
    assert_eq!(example.inquiry, "h1");
    assert_eq!(example.vector, [HELD_TEXT_1.len() as f32, -0.25]);
    assert_eq!(example.model, EMBED_MODEL);
    assert_eq!(example.digest, "abc123");
    assert_eq!(backend.texts(), [HELD_TEXT_1]);
}

#[test]
fn two_held_spam_actions_in_a_row_each_save_their_own_embedding() {
    let backend = Recording::new(true);
    let host = seeded_with_two_held();
    let stored = held_spam_with(&host, recorded(&backend), &["h1", "h2"]);
    for (node, (id, text)) in stored
        .iter()
        .zip([("h1", HELD_TEXT_1), ("h2", HELD_TEXT_2)])
    {
        let example = ikigai_inquiry::example::SpamExample::from_node(node).unwrap();
        assert_eq!(example.inquiry, id);
        assert_eq!(example.vector, [text.len() as f32, -0.25], "{node}");
    }
    assert_eq!(backend.texts(), [HELD_TEXT_1, HELD_TEXT_2]);
    let intents = host.pending(INTENT);
    assert_eq!(intents.len(), 2, "{intents:?}");
}

#[test]
fn held_spam_without_an_endpoint_saves_no_vector_and_says_nothing() {
    let stderr = child_stderr("held_spam_without_an_endpoint_child");
    assert!(!stderr.contains("embedding failed"), "{stderr}");
    assert!(!stderr.contains(HELD_TEXT_1), "{stderr}");
}

#[test]
#[ignore = "child process for the stderr assertion"]
fn held_spam_without_an_endpoint_child() {
    let host = seeded_with_held();
    assert_example_has_no_vector(&held_spam_with(&host, None, &["h1"])[0]);
}

#[test]
fn a_failed_embedder_on_held_spam_saves_the_example_without_a_vector_and_logs_the_failure() {
    let stderr = child_stderr("failed_held_embedder_child");
    assert_eq!(
        stderr
            .lines()
            .filter(|line| line.contains("embedding failed (fake model unavailable)"))
            .count(),
        1,
        "{stderr}"
    );
    assert!(
        stderr.contains("saving the spam example without a vector"),
        "{stderr}"
    );
    assert!(!stderr.contains(HELD_TEXT_1), "{stderr}");
}

#[test]
#[ignore = "child process for the stderr assertion"]
fn failed_held_embedder_child() {
    let backend = Recording::new(false);
    let host = seeded_with_held();
    assert_example_has_no_vector(&held_spam_with(&host, recorded(&backend), &["h1"])[0]);
    assert_eq!(backend.texts(), [HELD_TEXT_1], "asked once, not retried");
}

/// A stand-in for a local Ollama on `127.0.0.1:0`: `/api/tags` lists the model after
/// `tags_hold`, and `/api/embed` holds its connection open for `hold` before it answers a
/// vector. Its base URL, and how many embed requests reached it.
fn slow_ollama(
    tags_hold: std::time::Duration,
    hold: std::time::Duration,
) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let embeds = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&embeds);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let counted = Arc::clone(&counted);
            std::thread::spawn(move || {
                let mut request = Vec::new();
                let mut buf = [0u8; 4096];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => request.extend_from_slice(&buf[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&request).to_string();
                let body = if head.starts_with("GET /api/tags ") {
                    std::thread::sleep(tags_hold);
                    r#"{"models":[{"model":"embeddinggemma:latest","digest":"abc123"}]}"#
                } else if head.starts_with("POST /api/embed ") {
                    counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    std::thread::sleep(hold);
                    r#"{"embeddings":[[0.5,0.5]]}"#
                } else {
                    return;
                };
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            });
        }
    });
    (base, embeds)
}

/// The Ollama source gonk builds from `gonk.inquiry.embed.endpoint = "<base>"`, as `main` does,
/// from a scratch config and data home.
fn configured_ollama(base: &str) -> (String, Arc<dyn ikigai_gonk::inquiry::Embedder>) {
    let dir = tempfile::tempdir().unwrap();
    let certs = dir.path().join("layer-certs");
    std::fs::create_dir(&certs).unwrap();
    for file in ["client.crt", "client.key", "server.crt"] {
        // The Layers door is lazy: these files are never read here.
        std::fs::write(certs.join(file), "unused").unwrap();
    }
    let homes = ikigai_gonk::config::Homes {
        home: dir.path().to_path_buf(),
        config: dir.path().join("config"),
        data: dir.path().join("data"),
    };
    let text = format!(
        "gonk.layers.view = \"quic://127.0.0.1:1 {}\"\ngonk.inquiry.owner = \"{OWNER}\"\n\
         gonk.inquiry.embed.endpoint = \"{base}\"\ngonk.inquiry.embed.model = \"{EMBED_MODEL}\"\n",
        certs.display()
    );
    let settings =
        ikigai_gonk::config::settings(&ikigai_gonk::config::Flags::default(), &text, &homes)
            .unwrap();
    settings
        .inquiry_embedding
        .expect("the endpoint is configured")
        .ollama()
}

#[test]
fn an_embedding_slower_than_the_clients_15_seconds_saves_no_vector_and_the_page_answers() {
    let stderr = child_stderr("slow_embedder_child");
    let failed: Vec<&str> = stderr
        .lines()
        .filter(|line| line.contains("embedding failed"))
        .collect();
    assert_eq!(failed.len(), 1, "{stderr}");
    assert!(
        failed[0].contains("Ollama /api/embed failed"),
        "{}",
        failed[0]
    );
    assert!(!stderr.contains(HELD_TEXT_1), "{stderr}");
}

#[test]
#[ignore = "child process for the stderr assertion"]
fn slow_embedder_child() {
    let (base, embeds) = slow_ollama(
        std::time::Duration::ZERO,
        std::time::Duration::from_secs(25),
    );
    let host = seeded_with_held();
    let stored = held_spam_with(&host, Some(configured_ollama(&base)), &["h1"]);
    // The stand-in would answer a vector at 25 seconds: none saved means the client gave up.
    assert_example_has_no_vector(&stored[0]);
    assert_eq!(embeds.load(std::sync::atomic::Ordering::SeqCst), 1);
}

/// The 15 seconds are for the whole embedding, `/api/tags` and `/api/embed` together: each
/// request here answers within 15 seconds, but the two take 20, so no vector is saved and the
/// page answers (round 2 of ledger #4944).
#[test]
fn the_15_seconds_cover_both_ollama_requests_together() {
    let stderr = child_stderr("slow_tags_and_embed_child");
    let failed: Vec<&str> = stderr
        .lines()
        .filter(|line| line.contains("embedding failed"))
        .collect();
    assert_eq!(failed.len(), 1, "{stderr}");
    assert!(
        failed[0].contains("Ollama /api/embed failed"),
        "{}",
        failed[0]
    );
    assert!(!stderr.contains(HELD_TEXT_1), "{stderr}");
}

#[test]
#[ignore = "child process for the stderr assertion"]
fn slow_tags_and_embed_child() {
    let (base, embeds) = slow_ollama(
        std::time::Duration::from_secs(10),
        std::time::Duration::from_secs(10),
    );
    let host = seeded_with_held();
    let stored = held_spam_with(&host, Some(configured_ollama(&base)), &["h1"]);
    // Each request alone is within 15 seconds, so with a limit per request the stand-in's
    // vector would be saved at 20 seconds: none saved means the two shared one limit.
    assert_example_has_no_vector(&stored[0]);
    assert_eq!(embeds.load(std::sync::atomic::Ordering::SeqCst), 1);
}

// ------------------------------------- round 2 of ledger #4944: two presses on one inquiry

/// A slow embedder: each call counts itself, then waits until the test opens the gate, so a
/// second press can arrive while the first one is still embedding. A gate, not a sleep, so the
/// test does not depend on timing.
#[derive(Clone)]
struct Gated {
    calls: Arc<std::sync::atomic::AtomicUsize>,
    gate: Arc<tokio::sync::Semaphore>,
}

impl Gated {
    fn new() -> Gated {
        Gated {
            calls: Arc::default(),
            gate: Arc::new(tokio::sync::Semaphore::new(0)),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn open(&self) {
        self.gate.add_permits(1000);
    }
}

/// Opens the gate when dropped, so a failed assertion never leaves a press waiting on it.
struct OpenOnDrop<'a>(&'a Gated);

impl Drop for OpenOnDrop<'_> {
    fn drop(&mut self) {
        self.0.open();
    }
}

#[async_trait::async_trait]
impl ikigai_gonk::inquiry::Embedder for Gated {
    async fn embed(
        &self,
        model: &str,
        text: &str,
    ) -> Result<ikigai_inquiry::funnel::Embedding, String> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.gate.acquire().await.unwrap().forget();
        Ok(ikigai_inquiry::funnel::Embedding {
            vector: vec![text.len() as f32, 0.5],
            model: model.into(),
            digest: "abc123".into(),
        })
    }
}

/// Poll `done` until it holds; a minute at most.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !done() {
        assert!(
            std::time::Instant::now() < until,
            "waited a minute for {what}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// A client over `host` whose embedder is a shut [`Gated`], its gonk, and a session with the
/// read, triage and curate tokens.
fn gated(host: &Host) -> (Gated, Arc<Inquiry>, Gonk, String) {
    let backend = Gated::new();
    let inquiry = Inquiry::new_with_embedder(
        OWNER,
        None,
        host.door("brian"),
        Some((
            EMBED_MODEL.to_string(),
            Arc::new(backend.clone()) as Arc<dyn ikigai_gonk::inquiry::Embedder>,
        )),
    )
    .unwrap();
    let gonk = Gonk::start(Some(Arc::clone(&inquiry)), anonymous());
    let session = gonk.sign_in(
        "brian",
        &tokens(&[Token::Read, Token::Triage, Token::Curate]),
    );
    (backend, inquiry, gonk, session)
}

/// Press `first` on `id`, and while it is still embedding (when it embeds at all), press
/// `second` on the same `id`; only once the second is waiting its turn (or has answered, which
/// is the defect) open the embedder's gate. Both answers, and the embedder.
fn two_presses(host: &Host, first: &str, second: &str, id: &str) -> (Response, Response, Gated) {
    let (backend, inquiry, gonk, session) = gated(host);
    let (a, b) = std::thread::scope(|scope| {
        let _open = OpenOnDrop(&backend);
        let a = scope.spawn(|| gonk.press(first, id, Some(&session), &gonk.origin()));
        wait_until("the first press to embed or answer", || {
            backend.calls() == 1 || a.is_finished()
        });
        let b = scope.spawn(|| gonk.press(second, id, Some(&session), &gonk.origin()));
        // Waiting its turn is the fix; answering, or embedding too, is the defect.
        wait_until("the second press to wait, embed or answer", || {
            inquiry.acting_on(id) == 2 || backend.calls() == 2 || b.is_finished()
        });
        backend.open();
        (a.join().unwrap(), b.join().unwrap())
    });
    assert_eq!(a.status, 200, "{a:?}");
    assert_eq!(b.status, 200, "{b:?}");
    assert_eq!(inquiry.acting_on(id), 0);
    assert_eq!(inquiry.turns_held(), 0, "the turn table keeps nothing");
    (a, b, backend)
}

fn assert_refused(page: &Response) {
    assert!(
        page.status_region().contains("flash error"),
        "{}",
        page.status_region()
    );
}

fn held_example_of(host: &Host, id: &str) -> ikigai_inquiry::example::SpamExample {
    let examples = host.examples();
    assert_eq!(examples.len(), 1, "one example: {examples:?}");
    let example = ikigai_inquiry::example::SpamExample::from_node(&examples[0])
        .unwrap_or_else(|| panic!("the example has its vector: {examples:?}"));
    assert_eq!(example.inquiry, id);
    example
}

#[test]
fn held_spam_then_not_spam_while_it_embeds_leaves_it_only_in_spam() {
    let host = seeded_with_held();
    let (spam, not_spam, backend) = two_presses(&host, HELD_SPAM, HELD_NOT_SPAM, "h1");
    assert!(
        spam.status_region()
            .contains("Moved inquiry h1 from not yet judged to spam"),
        "{}",
        spam.status_region()
    );
    assert_refused(&not_spam);
    assert!(host.ids(HOLD).is_empty());
    assert_eq!(count(&host, SPAM, "h1"), 1);
    assert_eq!(count(&host, INQUIRY, "h1"), 0, "not also in the inquiries");
    held_example_of(&host, "h1");
    let intents = host.pending(INTENT);
    assert_eq!(intents.len(), 1, "{intents:?}");
    assert_eq!(intents[0]["intent"], "train-spam");
    assert_eq!(backend.calls(), 1);
}

#[test]
fn held_spam_twice_while_it_embeds_keeps_one_example() {
    let host = seeded_with_held();
    let (first, again, backend) = two_presses(&host, HELD_SPAM, HELD_SPAM, "h1");
    assert!(
        first
            .status_region()
            .contains("Moved inquiry h1 from not yet judged to spam"),
        "{}",
        first.status_region()
    );
    assert_refused(&again);
    assert_eq!(count(&host, SPAM, "h1"), 1);
    held_example_of(&host, "h1");
    assert_eq!(host.pending(INTENT).len(), 1, "no second intent");
    assert_eq!(backend.calls(), 1, "the second press embeds nothing");
}

#[test]
fn held_not_spam_then_spam_keeps_no_example() {
    let host = seeded_with_held();
    let (not_spam, spam, backend) = two_presses(&host, HELD_NOT_SPAM, HELD_SPAM, "h1");
    assert!(
        not_spam
            .status_region()
            .contains("Moved inquiry h1 from not yet judged to your inquiries."),
        "{}",
        not_spam.status_region()
    );
    assert_refused(&spam);
    assert!(host.ids(HOLD).is_empty());
    assert_eq!(count(&host, INQUIRY, "h1"), 1);
    assert_eq!(count(&host, SPAM, "h1"), 0);
    assert!(host.examples().is_empty());
    assert_eq!(backend.calls(), 0);
}

#[test]
fn confirm_spam_then_not_spam_while_it_embeds_leaves_it_only_in_spam() {
    let host = seeded();
    let (confirm, not_spam, backend) = two_presses(&host, CONFIRM_SPAM, NOT_SPAM, "s1");
    assert!(
        confirm.status_region().contains("kept it as an example"),
        "{}",
        confirm.status_region()
    );
    assert_refused(&not_spam);
    assert_eq!(host.ids(SPAM), ["s1"]);
    assert_eq!(host.pending(SPAM)[0]["reason"], "confirmed");
    assert_eq!(count(&host, INQUIRY, "s1"), 0, "not also in the inquiries");
    held_example_of(&host, "s1");
    assert_eq!(host.pending(INTENT).len(), 1);
    assert_eq!(backend.calls(), 1);
}

#[test]
fn confirm_spam_twice_while_it_embeds_keeps_one_example() {
    let host = seeded();
    let (confirm, again, backend) = two_presses(&host, CONFIRM_SPAM, CONFIRM_SPAM, "s1");
    assert!(
        confirm.status_region().contains("kept it as an example"),
        "{}",
        confirm.status_region()
    );
    // After its turn, the second press finds s1 already confirmed: the crate answers its
    // sentence again and keeps nothing more, as it does without an embedder.
    assert!(
        again.status_region().contains("kept it as an example"),
        "{}",
        again.status_region()
    );
    assert_eq!(host.ids(SPAM), ["s1"]);
    held_example_of(&host, "s1");
    assert_eq!(host.pending(INTENT).len(), 1, "no second intent");
    assert_eq!(backend.calls(), 1, "the second press embeds nothing");
}

#[test]
fn not_spam_then_confirm_spam_keeps_no_example() {
    let host = seeded();
    let (not_spam, confirm, backend) = two_presses(&host, NOT_SPAM, CONFIRM_SPAM, "s1");
    assert!(
        !not_spam.status_region().contains("flash error"),
        "{not_spam:?}"
    );
    assert_refused(&confirm);
    assert!(host.ids(SPAM).is_empty());
    assert_eq!(count(&host, INQUIRY, "s1"), 1);
    assert!(host.examples().is_empty());
    assert_eq!(backend.calls(), 0);
}

/// The held-spam action on `id`, as the page space answers a POST to it, under the root
/// authority.
fn held_spam_request(id: &str) -> Request {
    Request::new(
        Verb::Sink,
        Iri::parse("urn:iki:gonk:inquiry:view:name:pending:action:name:held-spam").unwrap(),
    )
    .with_arg(
        "content",
        ArgRef::Inline(format!("inquiry={id}").into_bytes()),
    )
}

/// Drive `request` on `gonk`'s page space until `ready` holds, then drop it unfinished, as a
/// request whose browser went away is dropped.
fn drop_when(gonk: &Gonk, request: &Request, what: &str, mut ready: impl FnMut() -> bool) {
    use ikigai_core::{Invocation, Resolution, Scope};
    let Resolution::Hit(route) = gonk.page_space.resolve(request, &Scope::empty()) else {
        panic!("missing endpoint for {}", request.target);
    };
    let cap = Capability::root();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let invocation = Invocation::with_issuer(request, &route.bindings, &cap, &*gonk.http);
        let mut working = std::pin::pin!(route.endpoint.invoke(&invocation));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            assert!(
                futures::poll!(working.as_mut()).is_pending(),
                "the request answered before {what}"
            );
            if ready() {
                break;
            }
            assert!(
                std::time::Instant::now() < until,
                "waited a minute for {what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    });
}

#[test]
fn a_press_dropped_while_it_embeds_leaves_the_inquiry_free() {
    let host = seeded_with_held();
    let (backend, inquiry, gonk, session) = gated(&host);
    drop_when(&gonk, &held_spam_request("h1"), "the embedding", || {
        backend.calls() == 1
    });
    assert_eq!(
        inquiry.acting_on("h1"),
        0,
        "the dropped press holds nothing"
    );
    assert_eq!(inquiry.turns_held(), 0, "the turn table keeps nothing");
    assert_eq!(host.ids(HOLD), ["h1"], "the dropped press wrote nothing");
    // The next press is not kept waiting by the dropped one.
    let moved = gonk.press(HELD_NOT_SPAM, "h1", Some(&session), &gonk.origin());
    assert_eq!(moved.status, 200, "{moved:?}");
    assert!(
        moved
            .status_region()
            .contains("Moved inquiry h1 from not yet judged to your inquiries."),
        "{}",
        moved.status_region()
    );
    assert!(host.examples().is_empty());
    assert_eq!(inquiry.turns_held(), 0);
}

#[test]
fn a_press_dropped_while_it_waits_leaves_the_turn_to_the_first() {
    let host = seeded_with_two_held();
    let (backend, inquiry, gonk, session) = gated(&host);
    std::thread::scope(|scope| {
        let _open = OpenOnDrop(&backend);
        let first = scope.spawn(|| gonk.press(HELD_SPAM, "h1", Some(&session), &gonk.origin()));
        wait_until("the first press to embed", || backend.calls() == 1);
        drop_when(&gonk, &held_spam_request("h1"), "the wait", || {
            inquiry.acting_on("h1") == 2 || backend.calls() == 2
        });
        assert_eq!(inquiry.acting_on("h1"), 1, "only the first press is left");
        // An action on another inquiry does not wait for h1's.
        let other = gonk.press(HELD_NOT_SPAM, "h2", Some(&session), &gonk.origin());
        assert!(
            other
                .status_region()
                .contains("Moved inquiry h2 from not yet judged to your inquiries."),
            "{}",
            other.status_region()
        );
        assert!(!first.is_finished());
        backend.open();
        let first = first.join().unwrap();
        assert!(
            first
                .status_region()
                .contains("Moved inquiry h1 from not yet judged to spam"),
            "{}",
            first.status_region()
        );
    });
    assert_eq!(backend.calls(), 1);
    held_example_of(&host, "h1");
    assert_eq!(inquiry.turns_held(), 0, "the turn table keeps nothing");
}

/// The spam view's day links on the page an action's POST answers with, whose URL is the
/// action's path: they name the view's own path (`Mount::spam_view_path`). A relative `?day=…`
/// would resolve against the action path and GET the action, not the view.
#[test]
fn a_day_link_after_an_action_points_at_the_view_path() {
    let host = seeded();
    let gonk = Gonk::over(&host, "brian");
    let session = gonk.sign_in("brian", &tokens(&[Token::Read, Token::Triage]));

    let read = gonk.page(&spam_path(), Some(&session));
    assert_eq!(read.status, 200, "{read:?}");
    let previous = "href=\"/inquiry/view/name/spam?day=2026-11-13\"";
    let next = "href=\"/inquiry/view/name/spam?day=2026-11-15\"";
    assert!(read.body.contains(previous), "{read:?}");

    let answered = gonk.press(
        &format!("{REMOVE}?day={DAY}"),
        "s1",
        Some(&session),
        &gonk.origin(),
    );
    assert_eq!(answered.status, 200, "{answered:?}");
    assert!(
        answered.body.contains(&format!("Spam for {DAY}")),
        "{answered:?}"
    );
    assert!(answered.body.contains(previous), "{answered:?}");
    assert!(answered.body.contains(next), "{answered:?}");
    assert!(!answered.body.contains("href=\"?day="), "{answered:?}");
    assert!(
        !answered
            .body
            .contains("href=\"/inquiry/view/name/spam/action/"),
        "{answered:?}"
    );
}

/// An operator who upgrades without the new grants (ledger #4909): the identity holds `read`
/// on the holding layer but not `take`. The held list is still shown; a held action is refused
/// by the layer host, and the refusal names the grant it lacks.
#[test]
fn without_take_on_holding_the_held_list_shows_and_the_buttons_are_refused() {
    let host = seeded_with_held();
    let gonk = Gonk::over(&host, "olive");
    let session = gonk.sign_in(
        "olive",
        &tokens(&[Token::Read, Token::Triage, Token::Curate]),
    );
    let pending = gonk.page("/inquiry/view/name/pending", Some(&session));
    assert_eq!(pending.status, 200, "{pending:?}");
    assert!(
        pending.body.contains("Is this a real question?"),
        "{pending:?}"
    );
    // Held Spam reads the examples layer first since ikigai-inquiry 0.5.0 (ledger #5306), and
    // Olive's grant has no `read` there either.
    let take = format!("urn:cap:layer:take:{HOLD}");
    let read_examples = format!("urn:cap:layer:read:{EXAMPLE}");
    for (path, missing) in [(HELD_NOT_SPAM, &take), (HELD_SPAM, &read_examples)] {
        let refused = gonk.press(path, "h1", Some(&session), &gonk.origin());
        assert_eq!(refused.status, 403, "{path}: {refused:?}");
        assert!(
            refused.body.contains(missing),
            "{path}: the refusal names the missing grant: {refused:?}"
        );
        // The inquiry stays held. (ikigai-inquiry 0.4.0 puts the copy out before the take is
        // refused, so a copy is left behind; the CHANGELOG's upgrade note says so.)
        assert_eq!(host.ids(HOLD), ["h1"], "{path}");
    }
    assert!(host.pending(INTENT).is_empty(), "no training intent");
}

// Ledger #5295. The auditor can read all five layers, including examples and intents.
fn layers_gonk(host: &Host, inquiry: Option<Arc<Inquiry>>) -> Gonk {
    let view = LayersView::new(
        host.door("auditor"),
        "layers.example".into(),
        None,
        Default::default(),
    );
    view.refresh().unwrap();
    Gonk::with_layers(inquiry, anonymous(), Some(view))
}

fn layer_html(gonk: &Gonk, path: &str, session: Option<&str>) -> String {
    let page = gonk.page(path, session);
    assert_eq!(page.status, 200, "{path}: {page:?}");
    for private in [
        "Ada Example",
        "ada@example.org",
        SPAM_TEXT,
        "Could you speak at our meetup?",
        "Is this a real question?",
    ] {
        assert!(!page.body.contains(private), "{path} exposed {private}");
    }
    page.body
}

const PENDING_LINK: &str = "<a href='/inquiry/view/name/pending'>Pending inquiries</a>";
const SPAM_LINK: &str = "<a href='/inquiry/view/name/spam'>Spam inquiries</a>";
const EXAMPLES_NOTE: &str =
    "This layer holds spam a person confirmed so the server can compare later inquiries with it.";
const INTENTS_NOTE: &str =
    "This layer holds decisions waiting for the server that runs the contact form to apply them.";
const INTENTS_NOTHING_TO_DO: &str =
    "none of them is a new message, and nothing here is for you to do.";
const CONFIRMED_LINK: &str = "<a href='/inquiry/view/name/confirmed'>Confirmed spam</a>";
const WAITING_LINK: &str = "<a href='/inquiry/view/name/pending'>Waiting inquiries</a>";
const SPAM_ROW_LINK: &str = "<a href='/inquiry/view/name/spam'>Spam</a>";
const CONFIRMED_ROW_LINK: &str = CONFIRMED_LINK;

/// The Inquiries row of a Layers page (ledger #5401).
fn inquiries_row(html: &str) -> &str {
    html.split_once("class='layer-row inquiries-row'")
        .unwrap_or_else(|| panic!("no Inquiries row: {html}"))
        .1
        .split_once("</ul>")
        .unwrap()
        .0
}

#[test]
fn inquiry_layers_guide_a_reader_without_showing_the_messages() {
    let host = seeded_with_held();
    let gonk = layers_gonk(
        &host,
        Some(Inquiry::new(OWNER, None, host.door("auditor")).unwrap()),
    );
    let reader = gonk.sign_in("reader", &[CAP_READ.into(), Token::Read.iri(OWNER)]);
    let get = |path: &str| layer_html(&gonk, path, Some(&reader));
    for (name, hint) in [
        (INQUIRY, PENDING_LINK),
        (HOLD, PENDING_LINK),
        (SPAM, SPAM_LINK),
        (EXAMPLE, EXAMPLES_NOTE),
        (INTENT, INTENTS_NOTE),
    ] {
        let html = get(&format!("/layers/{name}"));
        let panel = html.split_once("id='layer-title'").unwrap().1;
        let before_rows = panel.split_once("<ol").unwrap().0;
        if [INQUIRY, HOLD, SPAM].contains(&name) {
            assert!(panel.contains("class='entry-head'"), "{name}: {panel}");
            assert!(
                before_rows.contains(&format!("Read these entries in {hint}.")),
                "{name}: {before_rows}"
            );
        } else if name == EXAMPLE {
            // Ledger #5401: the examples page leads to where a person reads them.
            assert!(before_rows.contains(hint));
            assert!(before_rows.contains(CONFIRMED_LINK), "{before_rows}");
            assert_eq!(panel.matches("/inquiry/").count(), 1, "{panel}");
        } else {
            assert!(before_rows.contains(hint));
            assert!(before_rows.contains(INTENTS_NOTHING_TO_DO), "{before_rows}");
            assert!(!panel.contains("/inquiry/"));
        }
    }
    // Ledger #5401: the five are ONE row, with the three pages a person uses.
    for path in [
        "/layers",
        "/layers/kind/other",
        "/layers/~/wait?after=0&kind=other",
    ] {
        let html = get(path);
        for name in [INQUIRY, HOLD, SPAM, EXAMPLE, INTENT] {
            assert!(
                !html.contains(&format!("href='/layers/{name}'")),
                "{path}: {name}"
            );
        }
        let row = inquiries_row(&html);
        for link in [WAITING_LINK, SPAM_ROW_LINK, CONFIRMED_ROW_LINK] {
            assert!(row.contains(link), "{path}: {link} in {row}");
        }
        assert!(
            row.contains("Waiting: 1 inquiry, 1 held message and 1 spam message."),
            "{row}"
        );
        // Each of the five layers' pages was opened above, which reads it.
        assert!(row.contains("nothing new"), "{row}");
    }
}

#[test]
fn inquiry_layers_use_configured_roles_and_ignore_an_unrelated_layer() {
    let host = seeded_with_held();
    let names = format!(
        "inquiry={SPAM} spam={INQUIRY} holding=elsewhere examples={INTENT} intents={EXAMPLE}"
    );
    let layers = ikigai_gonk::inquiry::parse_layers(&[names], true).unwrap();
    let gonk = layers_gonk(
        &host,
        Some(Inquiry::new(OWNER, layers, host.door("auditor")).unwrap()),
    );
    let reader = gonk.sign_in("reader", &[CAP_READ.into(), Token::Read.iri(OWNER)]);
    let page = |name: &str| layer_html(&gonk, &format!("/layers/{name}"), Some(&reader));
    assert!(page(INQUIRY).contains(SPAM_LINK));
    assert!(page(SPAM).contains(PENDING_LINK));
    assert!(page(INTENT).contains(EXAMPLES_NOTE));
    assert!(page(EXAMPLE).contains(INTENTS_NOTE));
    assert!(!page(HOLD).contains("Read these entries"));
    // Ledger #5401: the named four are the one row; the layer the configuration does not name
    // (holding is `elsewhere` here) stays a row of its own, as before.
    let overview = layer_html(&gonk, "/layers", Some(&reader));
    assert_eq!(
        overview.matches("class='layer-row inquiries-row'").count(),
        1
    );
    assert!(overview.contains(&format!("href='/layers/{HOLD}'")));
    for name in [INQUIRY, SPAM, EXAMPLE, INTENT] {
        assert!(
            !overview.contains(&format!("href='/layers/{name}'")),
            "{name}"
        );
    }
}

#[test]
fn inquiry_layers_need_both_a_client_and_its_owners_read_grant() {
    let host = seeded_with_held();
    for mounted in [true, false] {
        let inquiry = mounted.then(|| Inquiry::new(OWNER, None, host.door("auditor")).unwrap());
        let gonk = layers_gonk(&host, inquiry);
        let owner = if mounted { "another" } else { OWNER };
        let reader = gonk.sign_in("reader", &[CAP_READ.into(), Token::Read.iri(owner)]);
        for session in [Some(reader.as_str()), None] {
            // Ledger #5401: with the client mounted, a viewer without its read token sees none
            // of the five layers, so no tab holds a layer: `/layers/kind/other` has no page.
            let tabs: &[&str] = if mounted {
                &["/layers"]
            } else {
                &["/layers", "/layers/kind/other"]
            };
            let paths = tabs.iter().map(|p| p.to_string());
            for path in paths
                .into_iter()
                .chain([INQUIRY, SPAM, HOLD, EXAMPLE, INTENT].map(|name| format!("/layers/{name}")))
            {
                let html = layer_html(&gonk, &path, session);
                assert_eq!(
                    html.contains("Sign in to read the layers."),
                    session.is_none()
                );
                for hint in [
                    "/inquiry/",
                    EXAMPLES_NOTE,
                    INTENTS_NOTE,
                    "Read these entries",
                ] {
                    assert!(!html.contains(hint), "{path}: {hint}");
                }
            }
        }
    }
}

// ------------------------------------------------------------------ ledger #5306: confirmed spam

const CONFIRMED_PAGE: &str = "/inquiry/view/name/confirmed";
const CONFIRM_SPAM: &str = "/inquiry/view/name/spam/action/name/confirm-spam";
const CONFIRMED_NOT_SPAM: &str = "/inquiry/view/name/confirmed/action/name/confirmed-not-spam";
const CONFIRMED_REMOVE: &str = "/inquiry/view/name/confirmed/action/name/confirmed-remove";

/// `seeded`, with s1 confirmed as spam through gonk's own door, and a second day of spam.
fn confirmed() -> (Host, Gonk) {
    let host = seeded();
    host.arrive(
        SPAM,
        "s2",
        "c.example",
        "Win a prize at example dot test",
        "2026-11-12T08:00:00.000Z",
    );
    let gonk = Gonk::over(&host, "brian");
    let curator = gonk.sign_in("confirmer", &tokens(&[Token::Read, Token::Curate]));
    let done = gonk.press(
        &format!("{CONFIRM_SPAM}?day={DAY}"),
        "s1",
        Some(&curator),
        &gonk.origin(),
    );
    assert_eq!(done.status, 200, "{done:?}");
    assert_eq!(host.examples().len(), 1);
    (host, gonk)
}

/// Whether the examples channel holds a withdrawal of `id`'s example.
fn withdrawn(host: &Host, id: &str) -> bool {
    host.examples()
        .iter()
        .any(|e| e["inquiry"] == id && e.to_string().contains("ExampleWithdrawal"))
}

#[test]
fn the_confirmed_page_shows_confirmed_spam_and_links_to_the_spam_page() {
    let (host, gonk) = confirmed();
    let session = gonk.sign_in("brian", &tokens(&[Token::Read]));

    let page = gonk.page(CONFIRMED_PAGE, Some(&session));
    assert_eq!(page.status, 200, "{page:?}");
    assert!(page.body.contains("Cheap watches"), "{page:?}");
    assert!(page.body.contains("a.example"), "{page:?}");
    // In gonk's chrome, its tab the current one, its buttons under its own base.
    assert!(
        page.body.contains(
            "<a aria-current='page' href='/inquiry/view/name/confirmed'>Confirmed spam</a>"
        ),
        "{page:?}"
    );
    for action in ["confirmed-not-spam", "confirmed-remove"] {
        assert!(
            page.body.contains(&format!(
                "action=\"/inquiry/view/name/confirmed/action/name/{action}\""
            )),
            "{action}: {page:?}"
        );
    }
    // It links to the spam page, and the spam page back to it.
    assert!(
        page.body.contains("href=\"/inquiry/view/name/spam\""),
        "{page:?}"
    );
    no_inline_style(&page);

    let spam = gonk.page(&spam_path(), Some(&session));
    assert_eq!(spam.status, 200, "{spam:?}");
    assert!(
        spam.body.contains("href=\"/inquiry/view/name/confirmed\""),
        "{spam:?}"
    );
    // Confirmed spam is not waiting: it leaves the spam page, which lists the days that are.
    assert!(!spam.body.contains("Cheap watches"), "{spam:?}");
    assert!(
        spam.body
            .contains("href=\"/inquiry/view/name/spam?day=2026-11-12\""),
        "the list of days links the day with spam: {spam:?}"
    );
    assert!(spam.body.contains("2026-11-12: 1 waiting"), "{spam:?}");
    no_inline_style(&spam);

    // Reading moved nothing.
    let mut ids = host.ids(SPAM);
    ids.sort();
    assert_eq!(ids, ["s1", "s2"]);
}

#[test]
fn the_confirmed_page_needs_the_read_token() {
    let (host, gonk) = confirmed();
    let before = host.seen();
    let mut scopes = tokens(&[Token::Triage, Token::Curate, Token::Block, Token::Respond]);
    scopes.push(Token::Read.iri("chris"));
    let session = gonk.sign_in("brian", &scopes);
    for session in [Some(session.as_str()), None] {
        let page = gonk.page(CONFIRMED_PAGE, session);
        assert_eq!(page.status, 403, "{page:?}");
        assert!(!page.body.contains("Cheap watches"), "{page:?}");
    }
    assert_eq!(
        host.seen(),
        before,
        "the layer host saw {:?}",
        host.targets()
    );
}

#[test]
fn confirmed_not_spam_needs_triage_and_curate_and_the_same_site() {
    let (host, gonk) = confirmed();
    let before = host.seen();

    // Refused without the token: Triage alone lacks Curate.
    let triage = gonk.sign_in("triage", &tokens(&[Token::Read, Token::Triage]));
    let refused = gonk.press(CONFIRMED_NOT_SPAM, "s1", Some(&triage), &gonk.origin());
    assert_eq!(refused.status, 403, "{refused:?}");
    assert!(
        refused.body.contains(&Token::Curate.iri(OWNER)),
        "{refused:?}"
    );
    let refused = gonk.press(CONFIRMED_NOT_SPAM, "s1", None, &gonk.origin());
    assert_eq!(refused.status, 403, "{refused:?}");

    // Refused from another site, with every token.
    let both = gonk.sign_in(
        "curator",
        &tokens(&[Token::Read, Token::Triage, Token::Curate]),
    );
    for origin in ["https://evil.example", "http://localhost:8090"] {
        let refused = gonk.press(CONFIRMED_NOT_SPAM, "s1", Some(&both), origin);
        assert_eq!(refused.status, 403, "{origin}: {refused:?}");
    }
    assert_eq!(
        host.seen(),
        before,
        "the layer host saw {:?}",
        host.targets()
    );
    assert!(host.ids(SPAM).contains(&"s1".to_string()));
    assert!(!withdrawn(&host, "s1"));

    // Allowed: back to the inquiries, trained as ham, its example withdrawn.
    let moved = gonk.press(CONFIRMED_NOT_SPAM, "s1", Some(&both), &gonk.origin());
    assert_eq!(moved.status, 200, "{moved:?}");
    assert!(
        moved.status_region().contains("flash ok"),
        "{}",
        moved.status_region()
    );
    assert!(
        moved.body.contains("<title>Confirmed spam · gonk</title>"),
        "back on the confirmed page: {moved:?}"
    );
    no_inline_style(&moved);
    assert_eq!(host.ids(SPAM), ["s2"]);
    let mut ids = host.ids(INQUIRY);
    ids.sort();
    assert_eq!(ids, ["q1", "s1"]);
    assert!(host
        .pending(INTENT)
        .iter()
        .any(|i| i["intent"] == "train-ham" && i["inquiry"] == "s1"));
    assert!(withdrawn(&host, "s1"), "{:?}", host.examples());
}

#[test]
fn confirmed_remove_needs_triage_and_the_same_site() {
    let (host, gonk) = confirmed();
    let before = host.seen();

    // Refused without the token: Curate is not Triage.
    let curator = gonk.sign_in("curator", &tokens(&[Token::Read, Token::Curate]));
    let refused = gonk.press(CONFIRMED_REMOVE, "s1", Some(&curator), &gonk.origin());
    assert_eq!(refused.status, 403, "{refused:?}");
    assert!(
        refused.body.contains(&Token::Triage.iri(OWNER)),
        "{refused:?}"
    );
    let refused = gonk.press(CONFIRMED_REMOVE, "s1", None, &gonk.origin());
    assert_eq!(refused.status, 403, "{refused:?}");

    // Refused from another site, with the token.
    let triage = gonk.sign_in("triage", &tokens(&[Token::Read, Token::Triage]));
    for origin in ["https://evil.example", "http://localhost:8090"] {
        let refused = gonk.press(CONFIRMED_REMOVE, "s1", Some(&triage), origin);
        assert_eq!(refused.status, 403, "{origin}: {refused:?}");
    }
    assert_eq!(
        host.seen(),
        before,
        "the layer host saw {:?}",
        host.targets()
    );
    assert!(host.ids(SPAM).contains(&"s1".to_string()));

    // Allowed: the kept message leaves spam, and the example stays.
    let removed = gonk.press(CONFIRMED_REMOVE, "s1", Some(&triage), &gonk.origin());
    assert_eq!(removed.status, 200, "{removed:?}");
    assert!(
        removed.status_region().contains("flash ok"),
        "{}",
        removed.status_region()
    );
    assert_eq!(host.ids(SPAM), ["s2"]);
    assert_eq!(host.ids(INQUIRY), ["q1"]);
    assert!(!withdrawn(&host, "s1"));
    assert_eq!(host.examples().len(), 1);
}

/// What a person sees when the identity's host grant has `say` on the examples layer and no
/// `read`, the grant before ikigai-inquiry 0.5.0: Confirm as spam is refused, the refusal names
/// the grant, and nothing moves.
#[test]
fn confirm_spam_without_read_on_examples_is_refused_and_names_the_grant() {
    let host = seeded();
    let gonk = Gonk::over(&host, "olive");
    let session = gonk.sign_in("olive", &tokens(&[Token::Read, Token::Curate]));
    let read_examples = format!("urn:cap:layer:read:{EXAMPLE}");
    let refused = gonk.press(CONFIRM_SPAM, "s1", Some(&session), &gonk.origin());
    assert_eq!(refused.status, 403, "{refused:?}");
    assert!(refused.body.contains(&read_examples), "{refused:?}");
    assert_eq!(host.ids(SPAM), ["s1"]);
    assert_ne!(host.pending(SPAM)[0]["reason"], "confirmed");
    assert!(host.examples().is_empty());
    assert!(host.pending(INTENT).is_empty());
    // Nor can the confirmed page be read, and its refusal names the same grant.
    let page = gonk.page(CONFIRMED_PAGE, Some(&session));
    assert_eq!(page.status, 403, "{page:?}");
    assert!(page.body.contains(&read_examples), "{page:?}");
}

#[test]
fn the_confirmed_page_refuses_a_malformed_place_and_carries_a_good_one() {
    let (host, gonk) = confirmed();
    let session = gonk.sign_in("brian", &tokens(&[Token::Read]));
    let before = host.seen();
    for query in ["before=x", "after=-1", "before=1&after=2"] {
        let page = gonk.page(&format!("{CONFIRMED_PAGE}?{query}"), Some(&session));
        assert_eq!(page.status, 400, "{query}: {page:?}");
    }
    assert_eq!(
        host.seen(),
        before,
        "the layer host saw {:?}",
        host.targets()
    );
    let page = gonk.page(&format!("{CONFIRMED_PAGE}?before=999999"), Some(&session));
    assert_eq!(page.status, 200, "{page:?}");
    assert!(
        page.body.contains(
            "action=\"/inquiry/view/name/confirmed/action/name/confirmed-remove?before=999999\""
        ),
        "{page:?}"
    );
}

// ------------------------------------------------------------------ ledger #5401: one Inquiries row

/// A Layers view reading as Brian, the person the inquiry client acts as, its cursors at
/// `cursors`, and a gonk serving both.
fn brians_gonk(host: &Host, cursors: &std::path::Path) -> (Gonk, Arc<LayersView>) {
    let view = brians_view(host, cursors);
    let inquiry = Inquiry::new(OWNER, None, host.door("brian")).unwrap();
    let gonk = Gonk::with_layers(Some(inquiry), anonymous(), Some(Arc::clone(&view)));
    (gonk, view)
}

fn brians_view(host: &Host, cursors: &std::path::Path) -> Arc<LayersView> {
    let view = LayersView::new(
        host.door("brian"),
        "layers.example".into(),
        Some(cursors.to_path_buf()),
        Default::default(),
    );
    view.poll().unwrap();
    view
}

/// What every place that counts says: the header's number, whether the tab is marked new, the
/// Inquiries row (`None` without one), and the overview's total (its poll's `seen=`).
#[derive(Debug, PartialEq)]
struct Said {
    header: Option<u64>,
    tab_new: bool,
    row: Option<String>,
    total: u64,
}

fn said(gonk: &Gonk, session: &str) -> Said {
    let count = gonk.raw(
        "GET",
        "/layers/~/count?kinds=1",
        &[
            ("Accept", "*/*".to_string()),
            ("Sec-Fetch-Site", "same-origin".to_string()),
            ("Sec-Fetch-Mode", "cors".to_string()),
            ("HX-Request", "true".to_string()),
            ("Cookie", format!("{}={session}", identity::SESSION_COOKIE)),
        ],
        "",
    );
    assert_eq!(count.status, 200, "{count:?}");
    let header = count
        .body
        .split_once("class='layers-count'>")
        .and_then(|(_, rest)| rest.split('<').next()?.parse().ok());
    let tab_new = count
        .body
        .split_once("id='layers-kind-new-other'>")
        .is_some_and(|(_, rest)| rest.starts_with("<span class='sr-only'>, new messages"));
    let page = layer_html(gonk, "/layers", Some(session));
    let row = page
        .contains("class='layer-row inquiries-row'")
        .then(|| inquiries_row(&page).to_string());
    let total = page
        .split_once("/layers/~/wait?")
        .and_then(|(_, rest)| rest.split_once("seen="))
        .and_then(|(_, rest)| {
            rest.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .ok()
        })
        .unwrap_or_else(|| panic!("no poll on the overview: {page}"));
    Said {
        header,
        tab_new,
        row,
        total,
    }
}

/// `said`, asserting every place agrees on `new`.
fn all_say(gonk: &Gonk, session: &str, new: u64) -> String {
    let said = said(gonk, session);
    let row = said.row.clone().expect("an Inquiries row");
    let words = match new {
        0 => "nothing new".to_string(),
        n => format!("{n} new"),
    };
    assert!(row.contains(&words), "{words}: {said:?}");
    assert_eq!(said.header, (new > 0).then_some(new), "{said:?}");
    assert_eq!(said.tab_new, new > 0, "{said:?}");
    assert_eq!(said.total, new, "{said:?}");
    row
}

/// The one viewer the cursors file names: the signed-in person.
fn the_viewer(cursors: &std::path::Path) -> String {
    let map: serde_json::Value = serde_json::from_slice(&std::fs::read(cursors).unwrap()).unwrap();
    let viewers: Vec<&String> = map.as_object().unwrap().keys().collect();
    assert_eq!(viewers.len(), 1, "{map}");
    viewers[0].clone()
}

#[test]
fn confirming_six_spam_messages_leaves_nothing_new_5401() {
    confirming_six_spam_messages(false);
}

#[test]
fn confirming_six_spam_messages_with_the_feed_grant_leaves_nothing_new_5401() {
    confirming_six_spam_messages(true);
}

fn confirming_six_spam_messages(feed: bool) {
    let host = Host::open_with(feed);
    for n in 1..=6 {
        host.arrive(
            SPAM,
            &format!("s{n}"),
            "a.example",
            SPAM_TEXT,
            "2026-11-14T09:00:00.000Z",
        );
    }
    host.arrive(
        INQUIRY,
        "q1",
        "b.example",
        "Could you speak at our meetup?",
        "2026-11-14T10:00:00.000Z",
    );
    let dir = tempfile::tempdir().unwrap();
    let cursors = dir.path().join("cursors.json");
    let (gonk, view) = brians_gonk(&host, &cursors);
    let brian = gonk.sign_in(
        "brian",
        &[
            CAP_READ.into(),
            Token::Read.iri(OWNER),
            Token::Curate.iri(OWNER),
        ],
    );
    all_say(&gonk, &brian, 7);
    // Brian has seen everything: both views, and each layer's own page.
    for path in ["/inquiry/view/name/pending".to_string(), spam_path()] {
        assert_eq!(gonk.page(&path, Some(&brian)).status, 200, "{path}");
    }
    for name in [INQUIRY, HOLD, SPAM, EXAMPLE] {
        layer_html(&gonk, &format!("/layers/{name}"), Some(&brian));
    }
    all_say(&gonk, &brian, 0);
    // Six presses of Confirm as spam: each an example, a kept copy, a removal and an intent.
    for n in 1..=6 {
        let done = gonk.press(
            &format!("{CONFIRM_SPAM}?day={DAY}"),
            &format!("s{n}"),
            Some(&brian),
            &gonk.origin(),
        );
        assert_eq!(done.status, 200, "{done:?}");
    }
    assert_eq!(host.examples().len(), 6);
    view.poll().unwrap();
    let row = all_say(&gonk, &brian, 0);
    assert!(
        row.contains("Waiting: 1 inquiry, no held message and no spam message."),
        "{row}"
    );
    // A restart keeps the answer: a new copy over the same cursors.
    let person = the_viewer(&cursors);
    let layers = ikigai_inquiry::Layers::for_owner(OWNER).unwrap();
    assert_eq!(view.unread_with_inquiries(&person, &layers), Some(0));
    let again = brians_view(&host, &cursors);
    assert_eq!(again.unread_with_inquiries(&person, &layers), Some(0));
    assert_eq!(again.unread(&person, None), view.unread(&person, None));
}

#[test]
fn each_page_clears_what_it_shows_and_a_removal_never_counts_5401() {
    each_page_clears_what_it_shows(false);
}

#[test]
fn each_page_clears_with_the_feed_grant_and_a_removal_never_counts_5401() {
    each_page_clears_what_it_shows(true);
}

fn each_page_clears_what_it_shows(feed: bool) {
    let host = held_in(Host::open_with(feed));
    let dir = tempfile::tempdir().unwrap();
    let cursors = dir.path().join("cursors.json");
    let (gonk, view) = brians_gonk(&host, &cursors);
    let brian = gonk.sign_in(
        "brian",
        &[
            CAP_READ.into(),
            Token::Read.iri(OWNER),
            Token::Triage.iri(OWNER),
            Token::Curate.iri(OWNER),
        ],
    );
    let row = all_say(&gonk, &brian, 3);
    assert!(
        row.contains("Waiting: 1 inquiry, 1 held message and 1 spam message."),
        "{row}"
    );
    // The spam page clears spam, and no more.
    assert_eq!(gonk.page(&spam_path(), Some(&brian)).status, 200);
    all_say(&gonk, &brian, 2);
    // The waiting page clears inquiries and holding.
    assert_eq!(gonk.page(PENDING, Some(&brian)).status, 200);
    all_say(&gonk, &brian, 0);
    // A new spam message and a new held one count; each page clears its own.
    host.arrive(
        SPAM,
        "s2",
        "c.example",
        SPAM_TEXT,
        "2026-11-14T12:00:00.000Z",
    );
    host.arrive(
        HOLD,
        "h2",
        "d.example",
        "Another question?",
        "2026-11-14T12:00:00.000Z",
    );
    view.poll().unwrap();
    all_say(&gonk, &brian, 2);
    assert_eq!(gonk.page(PENDING, Some(&brian)).status, 200);
    all_say(&gonk, &brian, 1);
    assert_eq!(gonk.page(&spam_path(), Some(&brian)).status, 200);
    all_say(&gonk, &brian, 0);
    // A removal by the server does not count.
    host.take_as("plasma-gonk", HOLD, "h2");
    view.poll().unwrap();
    all_say(&gonk, &brian, 0);
    // Not spam, Brian's own move, does not count.
    let moved = gonk.press(
        &format!("{NOT_SPAM}?day={DAY}"),
        "s1",
        Some(&brian),
        &gonk.origin(),
    );
    assert_eq!(moved.status, 200, "{moved:?}");
    view.poll().unwrap();
    all_say(&gonk, &brian, 0);
    // A message something else moves after Brian saw it counts once more, in its new place.
    host.take_as("plasma-gonk", HOLD, "h1");
    host.arrive(
        INQUIRY,
        "h1",
        "c.example",
        "Is this a real question?",
        "2026-11-14T11:00:00.000Z",
    );
    view.poll().unwrap();
    all_say(&gonk, &brian, 1);
    // A restart keeps the answer.
    let person = the_viewer(&cursors);
    let layers = ikigai_inquiry::Layers::for_owner(OWNER).unwrap();
    let again = brians_view(&host, &cursors);
    assert_eq!(again.unread_with_inquiries(&person, &layers), Some(1));
}

const PENDING: &str = "/inquiry/view/name/pending";

#[test]
fn without_the_read_token_the_five_are_not_listed_or_counted_5401() {
    let host = seeded_with_held();
    let dir = tempfile::tempdir().unwrap();
    let (gonk, _view) = brians_gonk(&host, &dir.path().join("cursors.json"));
    let reader = gonk.sign_in("reader", &[CAP_READ.into()]);
    let said = said(&gonk, &reader);
    assert_eq!(
        said,
        Said {
            header: None,
            tab_new: false,
            row: None,
            total: 0
        }
    );
    let html = layer_html(&gonk, "/layers", Some(&reader));
    for name in [INQUIRY, HOLD, SPAM, EXAMPLE, INTENT] {
        assert!(!html.contains(&format!("href='/layers/{name}'")), "{name}");
    }
}

#[test]
fn without_the_client_every_layer_stays_listed_5401() {
    let host = seeded_with_held();
    let gonk = layers_gonk(&host, None);
    let reader = gonk.sign_in("reader", &[CAP_READ.into(), Token::Read.iri(OWNER)]);
    let html = layer_html(&gonk, "/layers", Some(&reader));
    assert!(!html.contains("inquiries-row"));
    for name in [INQUIRY, HOLD, SPAM, EXAMPLE, INTENT] {
        assert!(html.contains(&format!("href='/layers/{name}'")), "{name}");
    }
    let said = said(&gonk, &reader);
    assert_eq!(said.row, None);
    // Three arrivals by the edge, each an event the auditor's page did not make.
    assert_eq!(said.header, Some(3));
    assert_eq!(said.total, 3);
}

fn signed_in_brian(gonk: &Gonk) -> String {
    gonk.sign_in(
        "brian",
        &[
            CAP_READ.into(),
            Token::Read.iri(OWNER),
            Token::Triage.iri(OWNER),
            Token::Curate.iri(OWNER),
        ],
    )
}

/// Confirmed copies stay pending in spam, oldest first: more of them than one page of the
/// host's must not hide the new messages behind them (ledger #5401).
fn past_a_page_of_confirmed_copies(feed: bool) {
    let host = Host::open_with(feed);
    for n in 1..=120 {
        host.confirmed_copy(&format!("c{n}"));
    }
    let dir = tempfile::tempdir().unwrap();
    let (gonk, view) = brians_gonk(&host, &dir.path().join("cursors.json"));
    let brian = signed_in_brian(&gonk);
    let row = all_say(&gonk, &brian, 0);
    assert!(row.contains("no spam message"), "{row}");
    for n in 1..=3 {
        host.arrive(
            SPAM,
            &format!("s{n}"),
            "a.example",
            SPAM_TEXT,
            "2026-11-14T09:00:00.000Z",
        );
    }
    view.poll().unwrap();
    let row = all_say(&gonk, &brian, 3);
    assert!(row.contains("3 spam messages"), "{row}");
    assert!(!row.contains("or more"), "{row}");
    for n in 1..=3 {
        let done = gonk.press(
            &format!("{CONFIRM_SPAM}?day={DAY}"),
            &format!("s{n}"),
            Some(&brian),
            &gonk.origin(),
        );
        assert_eq!(done.status, 200, "{done:?}");
    }
    view.poll().unwrap();
    let row = all_say(&gonk, &brian, 0);
    assert!(row.contains("no spam message"), "{row}");
    assert!(!row.contains("or more"), "{row}");
}

#[test]
fn past_a_page_of_confirmed_copies_new_spam_counts_5401() {
    past_a_page_of_confirmed_copies(false);
}

#[test]
fn past_a_page_of_confirmed_copies_with_the_feed_grant_new_spam_counts_5401() {
    past_a_page_of_confirmed_copies(true);
}

/// A layer longer than one feed page: after a restart, the viewer's own events stay not new
/// (ledger #5401).
#[test]
fn own_events_on_a_long_layer_stay_not_new_after_a_restart_5401() {
    let host = Host::with_feed();
    for n in 1..=1100 {
        host.arrive(
            INQUIRY,
            &format!("q{n}"),
            "b.example",
            "An invented question.",
            "2026-11-14T10:00:00.000Z",
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let cursors = dir.path().join("cursors.json");
    let (gonk, view) = brians_gonk(&host, &cursors);
    let brian = signed_in_brian(&gonk);
    for name in [INQUIRY, HOLD, SPAM, EXAMPLE] {
        layer_html(&gonk, &format!("/layers/{name}"), Some(&brian));
    }
    let person = the_viewer(&cursors);
    assert_eq!(view.unread(&person, None), Some(0));
    for n in 1..=5 {
        host.out_as_brian(INQUIRY, &format!("mine{n}"));
    }
    host.arrive(
        INQUIRY,
        "theirs",
        "c.example",
        "Another invented question.",
        "2026-11-14T11:00:00.000Z",
    );
    view.poll().unwrap();
    assert_eq!(view.unread(&person, None), Some(1));
    let again = brians_view(&host, &cursors);
    assert_eq!(again.unread(&person, None), Some(1));
}

/// A layer's own page: Brian's own posts are not new there, in its badge, its "older" sentence
/// or its live announcement; somebody else's is (ledger #5401).
#[test]
fn a_layers_own_page_does_not_call_the_viewers_own_posts_new_5401() {
    for feed in [false, true] {
        let host = held_in(Host::open_with(feed));
        let dir = tempfile::tempdir().unwrap();
        let (gonk, view) = brians_gonk(&host, &dir.path().join("cursors.json"));
        let brian = signed_in_brian(&gonk);
        let page = layer_html(&gonk, &format!("/layers/{INQUIRY}"), Some(&brian));
        assert!(page.contains("Inquiry from edge"), "feed={feed}: {page}");
        // The held arrival is new on this first opening, which marks it seen.
        assert_eq!(page.matches("New</span>").count(), 1, "feed={feed}: {page}");
        for n in 1..=3 {
            host.out_as_brian(INQUIRY, &format!("mine{n}"));
        }
        host.arrive(
            INQUIRY,
            "theirs",
            "c.example",
            "Another invented question.",
            "2026-11-14T11:00:00.000Z",
        );
        view.poll().unwrap();
        let page = layer_html(&gonk, &format!("/layers/{INQUIRY}"), Some(&brian));
        // Somebody else's arrival is the one New badge; Brian's three are not.
        assert_eq!(page.matches("New</span>").count(), 1, "feed={feed}: {page}");
        assert!(
            !page.contains("more new entries are older"),
            "feed={feed}: {page}"
        );
    }
}

/// Past the bound a catch-up reads pending tuples to (10,000; here 2, set small), the row says
/// "or more", and with the feed grant every later position counts as new, never "nothing new"
/// (ledger #5401).
#[test]
fn past_the_pending_bound_the_row_says_or_more_5401() {
    for feed in [true, false] {
        let host = Host::open_with(feed);
        let dir = tempfile::tempdir().unwrap();
        let (gonk, view) = brians_gonk(&host, &dir.path().join("cursors.json"));
        let brian = signed_in_brian(&gonk);
        all_say(&gonk, &brian, 0);
        view.bound_pending(2, 1);
        for n in 1..=5 {
            host.arrive(
                INQUIRY,
                &format!("q{n}"),
                "b.example",
                "An invented question.",
                "2026-11-14T10:00:00.000Z",
            );
        }
        view.poll().unwrap();
        let said = said(&gonk, &brian);
        let row = said.row.clone().expect("an Inquiries row");
        assert!(row.contains("2 or more"), "feed={feed}: {said:?}");
        assert!(!row.contains("nothing new"), "feed={feed}: {said:?}");
        if feed {
            // The three positions past what was read count as new.
            all_say(&gonk, &brian, 5);
        } else {
            // Without the feed there is no later position to count: the two read are new.
            all_say(&gonk, &brian, 2);
        }
    }
}

/// The Waiting inquiries link with `words` inside it, so they are part of its name (ledger #5499).
fn waiting_link_saying(words: &str) -> String {
    format!(
        "<a href='/inquiry/view/name/pending'>Waiting inquiries<span class='unread has-unread'>, {words}</span></a>"
    )
}

fn spam_link_saying(words: &str) -> String {
    format!(
        "<a href='/inquiry/view/name/spam'>Spam<span class='unread has-unread'>, {words}</span></a>"
    )
}

/// The row says which page has the new messages: beside each link, inside its name, and in
/// the heading when every new one is spam. Opening the spam page clears only the spam count
/// (ledger #5499).
#[test]
fn the_inquiries_row_says_which_page_has_the_new_messages_5499() {
    let host = Host::open_with(false);
    let dir = tempfile::tempdir().unwrap();
    let (gonk, view) = brians_gonk(&host, &dir.path().join("cursors.json"));
    let brian = signed_in_brian(&gonk);
    let heading = |row: &str| {
        row.split_once("<span class='unread")
            .unwrap()
            .1
            .split_once('>')
            .unwrap()
            .1
            .split_once('<')
            .unwrap()
            .0
            .to_string()
    };
    // None: plain links, "nothing new".
    let row = all_say(&gonk, &brian, 0);
    assert_eq!(heading(&row), "nothing new");
    assert!(
        row.contains(WAITING_LINK) && row.contains(SPAM_ROW_LINK),
        "{row}"
    );
    // Only in spam: the heading says so, and only the Spam link has a count.
    host.arrive(
        SPAM,
        "s1",
        "a.example",
        SPAM_TEXT,
        "2026-11-14T09:00:00.000Z",
    );
    view.poll().unwrap();
    let row = all_say(&gonk, &brian, 1);
    assert_eq!(heading(&row), "1 new, in spam");
    assert!(row.contains(WAITING_LINK), "{row}");
    assert!(row.contains(&spam_link_saying("1 new")), "{row}");
    assert_eq!(gonk.page(&spam_path(), Some(&brian)).status, 200);
    all_say(&gonk, &brian, 0);
    // Only in inquiry.
    host.arrive(
        INQUIRY,
        "q1",
        "b.example",
        "Could you speak at our meetup?",
        "2026-11-14T10:00:00.000Z",
    );
    view.poll().unwrap();
    let row = all_say(&gonk, &brian, 1);
    assert_eq!(heading(&row), "1 new");
    assert!(row.contains(&waiting_link_saying("1 new")), "{row}");
    assert!(row.contains(SPAM_ROW_LINK), "{row}");
    // In several: inquiry and holding together on the waiting link, spam on its own.
    host.arrive(
        HOLD,
        "h1",
        "c.example",
        "Is this a real question?",
        "2026-11-14T11:00:00.000Z",
    );
    host.arrive(
        SPAM,
        "s2",
        "a.example",
        SPAM_TEXT,
        "2026-11-14T12:00:00.000Z",
    );
    view.poll().unwrap();
    let row = all_say(&gonk, &brian, 3);
    assert_eq!(heading(&row), "3 new");
    assert!(row.contains(&waiting_link_saying("2 new")), "{row}");
    assert!(row.contains(&spam_link_saying("1 new")), "{row}");
    // Opening the spam page clears only the spam count.
    assert_eq!(gonk.page(&spam_path(), Some(&brian)).status, 200);
    let row = all_say(&gonk, &brian, 2);
    assert_eq!(heading(&row), "2 new");
    assert!(row.contains(&waiting_link_saying("2 new")), "{row}");
    assert!(row.contains(SPAM_ROW_LINK), "{row}");
    assert_eq!(gonk.page(PENDING, Some(&brian)).status, 200);
    all_say(&gonk, &brian, 0);
    // Only in holding.
    host.arrive(
        HOLD,
        "h2",
        "d.example",
        "Another question?",
        "2026-11-14T13:00:00.000Z",
    );
    view.poll().unwrap();
    let row = all_say(&gonk, &brian, 1);
    assert_eq!(heading(&row), "1 new");
    assert!(row.contains(&waiting_link_saying("1 new")), "{row}");
    assert!(row.contains(SPAM_ROW_LINK), "{row}");
}
