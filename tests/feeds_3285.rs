//! Ledger [#3285](http://localhost:1062/l/default/item/3285): the Feeds page, its per-viewer
//! subscriptions and concept filters, and a subscribed feed in the Layers view, against a SCRATCH
//! layer host (the published `ikigai-layers` with a `feed = true` layer, in process) and a scratch
//! gonk HTTP door. Nothing here touches a live service.
//!
//! The reader `brian` is the case that matters: a feed's manifest names only its publishers
//! (ledger #3284), so the page finds that identity's feeds by asking, not from the manifest.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

mod common;
mod layers_key;

use common::Authenticator;
use futures::executor::block_on;
use ikigai_core::{
    ArgRef, Capability, Error, Fallback, Iri, Kernel, Representation, Request, Space, SystemClock,
    Verb,
};
use ikigai_fn::html::url_segment as encode;
use ikigai_gonk::identity::{self, Passkeys};
use ikigai_gonk::layer::Door;
use ikigai_gonk::layers_view::{self, LayersView, Waits, CAP_READ, CAP_SAY};
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_store::DurableStore;

const RELEASE: &str = "urn:t:concept:release";
const PATCH: &str = "urn:t:concept:patch";
const FEATURE: &str = "urn:t:concept:feature";

const PREFIXES: &str = r#"@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix dcterms: <http://purl.org/dc/terms/> .
@prefix prov: <http://www.w3.org/ns/prov#> .
@prefix ik: <https://ikigai-rs.dev/ns#> .
"#;

const STAMPS: &str =
    "[ sh:path prov:wasAttributedTo ; sh:minCount 1 ; sh:maxCount 1 ; sh:nodeKind sh:IRI ] , \
     [ sh:path dcterms:created ; sh:minCount 1 ; sh:maxCount 1 ; sh:datatype xsd:dateTime ] , \
     [ sh:path ik:seq ; sh:minCount 1 ; sh:maxCount 1 ; sh:datatype xsd:integer ]";

/// A talk channel's shapes: a message or a question, which may be about a feed entry.
fn channel_shapes() -> String {
    format!(
        "{PREFIXES}<urn:t:shape:talk> a sh:NodeShape ; sh:targetClass ik:Message , ik:Question ; \
         sh:closed true ; sh:ignoredProperties ( rdf:type ) ; sh:property \
         [ sh:path ik:body ; sh:minCount 1 ; sh:maxCount 1 ; sh:datatype xsd:string ] , \
         [ sh:path dcterms:subject ; sh:nodeKind sh:IRI ] , {STAMPS} .\n"
    )
}

fn feed_shapes() -> String {
    format!(
        "{PREFIXES}<urn:t:shape:announcement> a sh:NodeShape ; sh:targetClass ik:Message ; \
         sh:closed true ; sh:ignoredProperties ( rdf:type ) ; sh:property \
         [ sh:path dcterms:title ; sh:minCount 1 ; sh:maxCount 1 ; sh:datatype xsd:string ] , \
         [ sh:path ik:body ; sh:maxCount 1 ; sh:datatype xsd:string ] , \
         [ sh:path dcterms:subject ; sh:nodeKind sh:IRI ] , {STAMPS} .\n"
    )
}

const CONTEXT: &str = r#"{ "@context": {
  "ik": "https://ikigai-rs.dev/ns#", "dcterms": "http://purl.org/dc/terms/",
  "Message": "ik:Message", "Question": "ik:Question",
  "title": "dcterms:title", "body": "ik:body",
  "subject": { "@id": "dcterms:subject", "@type": "@id" }
} }"#;

const SCHEME: &str = r#"@prefix skos: <http://www.w3.org/2004/02/skos/core#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
<urn:t:scheme:releases> a skos:ConceptScheme ; rdfs:label "Release types" .
<urn:t:concept:release> a skos:Concept ; skos:prefLabel "Release" ; skos:notation "1" .
<urn:t:concept:patch> a skos:Concept ; skos:prefLabel "Patch" ; skos:notation "1.1" ;
  skos:broader <urn:t:concept:release> .
<urn:t:concept:feature> a skos:Concept ; skos:prefLabel "Feature" ; skos:notation "2" .
"#;

const PARTICIPANTS: &str = r#"@prefix foaf: <http://xmlns.com/foaf/0.1/> .
<urn:collab:participant:brian> a foaf:Person .
<urn:collab:participant:bobby> a foaf:Person .
<urn:collab:participant:chris> a foaf:Person .
<urn:collab:participant:dana> a foaf:Person .
<urn:collab:participant:erin> a foaf:Person .
"#;

const CREW: &str = r#"[[mount]]
layer = "talk"
brian = ["read", "feed", "say"]
bobby = ["read", "feed", "say"]
chris = ["read", "feed"]
dana = ["read", "feed", "say"]
erin = ["read"]

[[mount]]
layer = "ops"
bobby = ["read", "feed", "say"]
dana = ["read", "feed", "say"]

[[mount]]
layer = "releases"
bobby = ["read", "feed", "say"]
brian = ["read", "feed"]
chris = ["read", "feed"]
dana = ["read", "feed"]
"#;

fn scopes(slug: &str) -> Vec<String> {
    let mut held = vec!["urn:cap:collab:read:crew".to_string()];
    if slug == "erin" {
        // Reads `talk` without its feed: the view reads it with no feed position to count from.
        held.push("urn:cap:layer:read:talk".to_string());
        return held;
    }
    let talk: &[&str] = if slug == "chris" {
        &["read", "feed"]
    } else {
        &["read", "feed", "say"]
    };
    let releases: &[&str] = if slug == "bobby" {
        &["read", "feed", "say"]
    } else {
        &["read", "feed"]
    };
    held.extend(talk.iter().map(|v| format!("urn:cap:layer:{v}:talk")));
    if slug == "bobby" || slug == "dana" {
        held.extend(
            ["read", "feed", "say"]
                .iter()
                .map(|v| format!("urn:cap:layer:{v}:ops")),
        );
    }
    held.extend(
        releases
            .iter()
            .map(|v| format!("urn:cap:layer:{v}:releases")),
    );
    held
}

struct As {
    kernel: Arc<Kernel>,
    capability: Capability,
}

impl Door for As {
    fn call(&self, request: Request) -> Result<Representation, Error> {
        block_on(Kernel::issue(&self.kernel, request, &self.capability))
    }
}

/// A door that keeps the cursors the follower asked its long poll to wait on.
struct Recording {
    inner: Arc<dyn Door>,
    waits: Mutex<Vec<String>>,
}

impl Door for Recording {
    fn call(&self, request: Request) -> Result<Representation, Error> {
        if request.target.as_str() == "urn:layers:feed" {
            if let Some(ArgRef::Inline(after)) = request.args.get("after") {
                self.waits
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(after).into_owned());
            }
        }
        self.inner.call(request)
    }
}

/// Park one selected call without allowing a failing test to strand the door thread.
#[derive(Default)]
struct ReadHold {
    entered: AtomicBool,
    released: Mutex<bool>,
    ready: Condvar,
}

impl ReadHold {
    fn wait(&self) -> Result<(), Error> {
        self.entered.store(true, Ordering::SeqCst);
        let (released, _) = self
            .ready
            .wait_timeout_while(
                self.released.lock().unwrap(),
                Duration::from_secs(30),
                |open| !*open,
            )
            .unwrap();
        if *released {
            Ok(())
        } else {
            Err(Error::Endpoint(
                "test forgot to release the door read".to_string(),
            ))
        }
    }

    fn wait_until_entered(&self) {
        assert!(
            eventually(Duration::from_secs(10), || self
                .entered
                .load(Ordering::SeqCst)),
            "the held door read was never reached"
        );
    }

    fn release(&self) {
        *self.released.lock().unwrap() = true;
        self.ready.notify_all();
    }
}

/// Hold the follower's long poll while ordinary door reads remain available.
struct HeldFeed {
    inner: Arc<dyn Door>,
    hold: ReadHold,
}

impl Door for HeldFeed {
    fn call(&self, request: Request) -> Result<Representation, Error> {
        if request.target.as_str() == "urn:layers:feed" {
            self.hold.wait()?;
        }
        self.inner.call(request)
    }
}

enum PostRead {
    Fail,
    Hold(ReadHold),
}

/// Intercept the first talk feed-position read after each successful post.
struct AfterPost {
    inner: Arc<dyn Door>,
    posted: AtomicBool,
    reads: AtomicUsize,
    read: PostRead,
}

impl AfterPost {
    fn new(inner: Arc<dyn Door>, read: PostRead) -> Self {
        Self {
            inner,
            posted: AtomicBool::new(false),
            reads: AtomicUsize::new(0),
            read,
        }
    }
}

impl Door for AfterPost {
    fn call(&self, request: Request) -> Result<Representation, Error> {
        let target = request.target.as_str();
        let say = target == "urn:layer:talk:say";
        if target == "urn:layer:talk:feed" && self.posted.swap(false, Ordering::SeqCst) {
            self.reads.fetch_add(1, Ordering::SeqCst);
            match &self.read {
                PostRead::Fail => {
                    return Err(Error::Endpoint("test feed read failure".to_string()))
                }
                PostRead::Hold(hold) => hold.wait()?,
            }
        }
        let answer = self.inner.call(request);
        if say && answer.is_ok() {
            self.posted.store(true, Ordering::SeqCst);
        }
        answer
    }
}

/// Park the follower's second long poll, once its first has answered: the gap between two polls
/// (ledger #5290). Every other call goes straight through.
struct GapFeed {
    inner: Arc<dyn Door>,
    polls: AtomicUsize,
    hold: ReadHold,
}

impl Door for GapFeed {
    fn call(&self, request: Request) -> Result<Representation, Error> {
        if request.target.as_str() == "urn:layers:feed"
            && self.polls.fetch_add(1, Ordering::SeqCst) == 1
        {
            self.hold.wait()?;
        }
        self.inner.call(request)
    }
}

struct HeldEntries {
    inner: Arc<dyn Door>,
    armed: AtomicBool,
    hold: ReadHold,
    feed_reads: AtomicUsize,
}

impl Door for HeldEntries {
    fn call(&self, request: Request) -> Result<Representation, Error> {
        match request.target.as_str() {
            "urn:layer:talk:entries" if self.armed.swap(false, Ordering::SeqCst) => {
                self.hold.wait()?
            }
            "urn:layer:talk:feed" if self.hold.entered.load(Ordering::SeqCst) => {
                self.feed_reads.fetch_add(1, Ordering::SeqCst);
            }
            _ => {}
        }
        self.inner.call(request)
    }
}

struct Host {
    _config: tempfile::TempDir,
    _state: tempfile::TempDir,
    _layers: Arc<ikigai_layers::Host>,
    kernel: Arc<Kernel>,
}

impl Host {
    fn open() -> Host {
        Host::with_budget(None)
    }

    /// A host whose entries answers end at `max_bytes` (`[entries] max_bytes` in its
    /// `layers.toml`, ikigai-layers 0.14.1), each layer's `entry_max` lowered to 1KiB so a small
    /// budget is a valid one; `None`, the host of every other test here.
    fn with_budget(max_bytes: Option<&str>) -> Host {
        let config = tempfile::tempdir().unwrap();
        let write = |rel: &str, text: &str| {
            let path = config.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let entry_max = if let Some(max_bytes) = max_bytes {
            write(
                "layers.toml",
                &format!("[entries]\nmax_bytes = \"{max_bytes}\"\n"),
            );
            "entry_max = \"1KiB\"\n"
        } else {
            ""
        };
        write("layers/talk.shapes.ttl", &channel_shapes());
        write("layers/feed.shapes.ttl", &feed_shapes());
        write("layers/c.context.jsonld", CONTEXT);
        write("layers/releases.scheme.ttl", SCHEME);
        write(
            "layers/talk.toml",
            &format!("model = \"channel\"\nlabel = \"Talk\"\nshapes = \"talk.shapes.ttl\"\ncontext = \"c.context.jsonld\"\n{entry_max}"),
        );
        write(
            "layers/ops.toml",
            &format!("model = \"channel\"\nlabel = \"Ops\"\nshapes = \"talk.shapes.ttl\"\ncontext = \"c.context.jsonld\"\n{entry_max}"),
        );
        write(
            "layers/releases.toml",
            &format!("model = \"channel\"\nlabel = \"Releases\"\nshapes = \"feed.shapes.ttl\"\ncontext = \"c.context.jsonld\"\nfeed = true\npublic = true\npublishers = [\"bobby\"]\nscheme = \"releases.scheme.ttl\"\n{entry_max}"),
        );
        write("participants.ttl", PARTICIPANTS);
        write("collabs/crew.toml", CREW);
        let state = tempfile::tempdir().unwrap();
        let key = layers_key::state_key(config.path());
        let layers = ikigai_layers::Host::open(config.path(), state.path(), &key).expect("host");
        let spaces: Vec<Arc<dyn Space>> = vec![Arc::new(ikigai_layers::space(&layers))];
        let kernel = Arc::new(
            Kernel::with_meta_renderer(
                Arc::new(Fallback::new(spaces)),
                Arc::new(ikigai_vocab::TurtleRenderer),
            )
            .with_clock(Arc::new(SystemClock)),
        );
        Host {
            _config: config,
            _state: state,
            _layers: layers,
            kernel,
        }
    }

    fn door(&self, slug: &str) -> Arc<dyn Door> {
        Arc::new(As {
            kernel: Arc::clone(&self.kernel),
            capability: Capability::scoped(scopes(slug))
                .with_principal(&format!("urn:collab:participant:{slug}"))
                .unwrap(),
        })
    }

    /// Publish one entry on `releases`, as its publisher, under `concepts`; its IRI.
    fn publish(&self, title: &str, concepts: &[&str]) -> String {
        let subjects: String = concepts
            .iter()
            .map(|c| format!(" dcterms:subject <{c}> ;"))
            .collect();
        let content = format!(
            "@prefix ik: <https://ikigai-rs.dev/ns#> .\n@prefix dcterms: <http://purl.org/dc/terms/> .\n\
             <urn:layer:new> a ik:Message ;{subjects} dcterms:title \"{title}\" ; ik:body \"About {title}.\" .\n"
        );
        let request = Request::new(Verb::Sink, Iri::parse("urn:layer:releases:say").unwrap())
            .with_arg("content", ArgRef::Inline(content.into_bytes()));
        let answer = self.door("bobby").call(request).expect("a publisher says");
        String::from_utf8(answer.bytes).unwrap().trim().to_string()
    }

    /// Say a message on `talk` as Bobby.
    fn talk(&self, body: &str) {
        let content = format!(
            "@prefix ik: <https://ikigai-rs.dev/ns#> .\n<urn:layer:new> a ik:Message ; ik:body \"{body}\" .\n"
        );
        let request = Request::new(Verb::Sink, Iri::parse("urn:layer:talk:say").unwrap())
            .with_arg("content", ArgRef::Inline(content.into_bytes()));
        self.door("bobby")
            .call(request)
            .expect("Bobby says on talk");
    }

    fn entries(&self, layer: &str) -> String {
        let answer = self
            .door("bobby")
            .call(Request::new(
                Verb::Source,
                Iri::parse(format!("urn:layer:{layer}:entries")).unwrap(),
            ))
            .unwrap();
        String::from_utf8(answer.bytes).unwrap()
    }
}

fn view_as(host: &Host, slug: &str, cursors: Option<std::path::PathBuf>) -> Arc<LayersView> {
    let view = LayersView::new(
        host.door(slug),
        "scratch-door".to_string(),
        cursors,
        Waits { feed_secs: 1 },
    );
    view.refresh().expect("the scratch door answers");
    view
}

struct Response {
    status: u16,
    body: String,
}

struct Gonk {
    addr: SocketAddr,
    view: Option<Arc<LayersView>>,
    layout: quic::Layout,
    _config: tempfile::TempDir,
}

const CHROME_ACCEPT: &str =
    "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8";

impl Gonk {
    fn start(view: Option<Arc<LayersView>>, anonymous: Vec<String>) -> Gonk {
        Self::serve(view, anonymous, tokio::runtime::Runtime::new().unwrap())
    }

    fn serve(
        view: Option<Arc<LayersView>>,
        anonymous: Vec<String>,
        runtime: tokio::runtime::Runtime,
    ) -> Gonk {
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
            inquiry: None,
            workspaces: None,
            revs: Default::default(),
            decision: Default::default(),
        });
        let pages = layers_view::bind(web::space(Arc::clone(&face)), &face, view.clone());
        let http = Arc::new(doors::http_kernel(Arc::clone(&hub), pages));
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
                http,
                doors::http_cap(door.clone()),
                listener,
                doors::edge_config(door),
            ))
        });
        Gonk {
            addr,
            view,
            layout,
            _config: config,
        }
    }

    fn origin(&self) -> String {
        format!("http://localhost:{}", self.addr.port())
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
        let response = String::from_utf8_lossy(&response).into_owned();
        let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
        Response {
            status: head.split_whitespace().nth(1).unwrap().parse().unwrap(),
            body: body.to_string(),
        }
    }

    fn page_with(&self, path: &str, session: Option<&str>) -> Response {
        let mut headers = vec![
            ("Accept", CHROME_ACCEPT.to_string()),
            ("Sec-Fetch-Site", "none".to_string()),
        ];
        if let Some(session) = session {
            headers.push(("Cookie", format!("{}={session}", identity::SESSION_COOKIE)));
        }
        self.raw("GET", path, &headers, "")
    }

    fn page(&self, path: &str) -> Response {
        self.page_with(path, None)
    }

    fn post_with(&self, path: &str, fields: &[(&str, &str)], session: Option<&str>) -> Response {
        let body = fields
            .iter()
            .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        let mut headers = vec![
            ("Accept", CHROME_ACCEPT.to_string()),
            ("Origin", self.origin()),
            ("Sec-Fetch-Site", "same-origin".to_string()),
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

    fn post(&self, path: &str, fields: &[(&str, &str)]) -> Response {
        self.post_with(path, fields, None)
    }

    /// Enroll a passkey under `grant`, sign in, and answer the session token.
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
            assert_eq!(answer.status, 200, "{}", answer.body);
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
        let c = challenge("login-options");
        common::post_page(
            self.addr,
            "/auth/login",
            &authenticator.login_body(&c, &self.origin(), 1),
        )
        .session()
    }
}

fn tokens() -> Vec<String> {
    vec![CAP_READ.to_string(), CAP_SAY.to_string()]
}

fn eventually(within: Duration, mut check: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + within;
    while Instant::now() < end {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    check()
}

/// Whether `check` holds within `within`, asked again each time the view's copy changes: a wait
/// on the follower's own signal, with no clock between two asks (ledger #5290). `within` only
/// bounds a test that would otherwise hang.
fn on_change(view: &LayersView, within: Duration, mut check: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + within;
    loop {
        let seen = view.epoch();
        if check() {
            return true;
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        view.wait_past(seen, left);
    }
}

impl Gonk {
    /// [`on_change`] on this server's view.
    fn on_change(&self, within: Duration, check: impl FnMut() -> bool) -> bool {
        on_change(self.view.as_ref().expect("a Layers view"), within, check)
    }
}

fn subscribe(gonk: &Gonk) {
    let answer = gonk.post(
        "/feed/subscribe",
        &[("feed", "releases"), ("action", "subscribe")],
    );
    assert_eq!(answer.status, 200, "{}", answer.body);
}

fn entry_id(iri: &str) -> &str {
    iri.rsplit(':').next().unwrap()
}

#[test]
fn the_header_link_is_offered_only_with_the_read_grant() {
    let host = Host::open();
    let reader = Gonk::start(Some(view_as(&host, "brian", None)), tokens());
    let page = reader.page("/layers");
    assert!(page.body.contains("href='/feed'"), "{}", page.body);
    assert!(page.body.contains(">Feeds<"), "{}", page.body);
    let own = reader.page("/feed").body;
    assert!(own.contains("aria-current='page'"), "{own}");

    let stranger = Gonk::start(Some(view_as(&host, "brian", None)), Vec::new());
    let page = stranger.page("/l/default");
    assert!(!page.body.contains("href='/feed'"), "{}", page.body);
}

#[test]
fn feed_lists_only_feed_layers_with_the_newest_entry() {
    let host = Host::open();
    host.publish("Version 1.2", &[RELEASE]);
    host.publish("Version 1.3", &[RELEASE]);
    let gonk = Gonk::start(Some(view_as(&host, "brian", None)), tokens());
    let page = gonk.page("/feed").body;
    assert!(page.contains("Releases"), "{page}");
    assert!(page.contains("(releases)"), "{page}");
    assert!(!page.contains("(talk)"), "a channel is not a feed: {page}");
    assert!(page.contains("Version 1.3"), "the newest entry: {page}");
    assert!(!page.contains("Version 1.2"), "only the newest: {page}");
    assert!(page.contains("<time"), "{page}");
    assert!(
        page.contains("Subscribe"),
        "a feed starts unsubscribed: {page}"
    );
    assert!(!page.contains("Unsubscribe"), "{page}");
}

#[test]
fn subscribe_and_unsubscribe_round_trip_per_viewer() {
    let host = Host::open();
    let dir = tempfile::tempdir().unwrap();
    let cursors = dir.path().join("layers-view").join("cursors.json");
    let view = view_as(&host, "brian", Some(cursors));
    let gonk = Gonk::start(Some(Arc::clone(&view)), Vec::new());
    let a = gonk.sign_in("a", &[CAP_READ.to_string()]);
    let b = gonk.sign_in("b", &[CAP_READ.to_string()]);

    let page = gonk.page_with("/feed", Some(&a)).body;
    assert!(page.contains(">Subscribe"), "{page}");

    let answer = gonk.post_with(
        "/feed/subscribe",
        &[("feed", "releases"), ("action", "subscribe")],
        Some(&a),
    );
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(
        answer.body.contains("Subscribed to Releases"),
        "{}",
        answer.body
    );

    let page_a = gonk.page_with("/feed", Some(&a)).body;
    assert!(page_a.contains("Unsubscribe"), "{page_a}");
    let page_b = gonk.page_with("/feed", Some(&b)).body;
    assert!(
        page_b.contains(">Subscribe") && !page_b.contains("Unsubscribe"),
        "another viewer is unaffected: {page_b}"
    );
    assert!(
        gonk.page_with("/layers", Some(&a))
            .body
            .contains("/layers/releases"),
        "the subscriber sees it in Layers"
    );
    assert!(
        !gonk
            .page_with("/layers", Some(&b))
            .body
            .contains("/layers/releases"),
        "the other viewer does not"
    );

    let saved = std::fs::read_to_string(dir.path().join("layers-view/subscription.json")).unwrap();
    assert!(saved.contains(r#""feed": "releases""#), "{saved}");
    assert!(saved.contains(r#""concepts": []"#), "{saved}");

    let answer = gonk.post_with(
        "/feed/subscribe",
        &[("feed", "releases"), ("action", "unsubscribe")],
        Some(&a),
    );
    assert_eq!(answer.status, 200, "{}", answer.body);
    let page_a = gonk.page_with("/feed", Some(&a)).body;
    assert!(
        page_a.contains(">Subscribe") && !page_a.contains("Unsubscribe"),
        "{page_a}"
    );
}

#[test]
fn a_subscription_needs_the_read_grant_and_the_same_origin() {
    let host = Host::open();
    let gonk = Gonk::start(Some(view_as(&host, "brian", None)), Vec::new());
    let answer = gonk.post(
        "/feed/subscribe",
        &[("feed", "releases"), ("action", "subscribe")],
    );
    assert_ne!(answer.status, 200, "{}", answer.body);

    let reader = Gonk::start(Some(view_as(&host, "brian", None)), tokens());
    let refused = reader.raw(
        "POST",
        "/feed/subscribe",
        &[
            ("Origin", "http://evil.example".to_string()),
            ("Sec-Fetch-Site", "cross-site".to_string()),
            (
                "Content-Type",
                "application/x-www-form-urlencoded".to_string(),
            ),
        ],
        "feed=releases&action=subscribe",
    );
    assert_ne!(refused.status, 200, "{}", refused.body);
}

#[test]
fn a_concept_filter_narrows_the_page_and_includes_narrower_concepts() {
    let host = Host::open();
    host.publish("A release", &[RELEASE]);
    host.publish("A patch", &[PATCH]);
    host.publish("A feature", &[FEATURE]);
    let gonk = Gonk::start(Some(view_as(&host, "brian", None)), tokens());
    subscribe(&gonk);

    // A subscribed feed draws its scheme as a tree of checkboxes.
    let feeds = gonk.page("/feed").body;
    assert!(feeds.contains("type='checkbox'"), "{feeds}");
    assert!(feeds.contains("name='concept'"), "{feeds}");
    assert!(feeds.contains("Filter Releases by concept"), "{feeds}");
    assert!(feeds.contains("<fieldset"), "{feeds}");
    let release = feeds.find(">Release<").expect("the broader concept");
    let patch = feeds.find(">Patch<").expect("the narrower concept");
    assert!(patch > release, "narrower drawn under broader: {feeds}");
    assert!(
        feeds[release..patch].contains("<ul class='concepts'>"),
        "a nested list: {feeds}"
    );

    // None checked: the whole feed.
    let whole = gonk.page("/layers/releases").body;
    for title in ["A release", "A patch", "A feature"] {
        assert!(whole.contains(title), "{title}: {whole}");
    }
    assert!(whole.contains("Showing the whole feed"), "{whole}");

    let answer = gonk.post(
        "/feed/subscribe",
        &[
            ("feed", "releases"),
            ("action", "filter"),
            ("concept", RELEASE),
        ],
    );
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("Filter saved"), "{}", answer.body);

    let filtered = gonk.page("/layers/releases").body;
    assert!(filtered.contains("A release"), "{filtered}");
    assert!(filtered.contains("A patch"), "narrower: {filtered}");
    assert!(!filtered.contains("A feature"), "{filtered}");
    assert!(filtered.contains("Showing only Release"), "{filtered}");

    let answer = gonk.post(
        "/feed/subscribe",
        &[
            ("feed", "releases"),
            ("action", "filter"),
            ("concept", "urn:t:concept:nope"),
        ],
    );
    assert_ne!(answer.status, 200, "an unknown concept is refused");
}

#[test]
fn unread_counts_respect_the_filter() {
    let host = Host::open();
    host.publish("Before subscribing", &[RELEASE]);
    let view = view_as(&host, "brian", None);
    let gonk = Gonk::start(Some(Arc::clone(&view)), tokens());
    subscribe(&gonk);
    assert_eq!(
        view.unread("anonymous", None),
        Some(0),
        "what was published before is not new to a new subscriber"
    );
    gonk.post(
        "/feed/subscribe",
        &[
            ("feed", "releases"),
            ("action", "filter"),
            ("concept", FEATURE),
        ],
    );
    host.publish("A patch", &[PATCH]);
    host.publish("A feature", &[FEATURE]);
    assert!(
        on_change(&view, Duration::from_secs(10), || {
            view.unread("anonymous", None) == Some(1)
        }),
        "only the feature is new: {:?}",
        view.unread("anonymous", None)
    );
    let overview = gonk.page("/layers").body;
    assert!(overview.contains("1 new"), "{overview}");
}

/// On a FILTERED feed too, what the page's own identity published is not new; the same entry is
/// new to somebody else (ledger #5401).
#[test]
fn own_posts_on_a_filtered_feed_are_not_new_5401() {
    let host = Host::open();
    host.publish("Before subscribing", &[FEATURE]);
    // Bobby publishes; Brian only reads.
    for (who, new) in [("bobby", 0), ("brian", 1)] {
        let view = view_as(&host, who, None);
        let gonk = Gonk::start(Some(Arc::clone(&view)), tokens());
        subscribe(&gonk);
        gonk.post(
            "/feed/subscribe",
            &[
                ("feed", "releases"),
                ("action", "filter"),
                ("concept", FEATURE),
            ],
        );
        let title = format!("A feature, as {who} reads");
        host.publish(&title, &[FEATURE]);
        view.poll().unwrap();
        assert_eq!(view.unread("anonymous", None), Some(new), "{who}");
        let page = gonk.page("/layers/releases").body;
        assert!(page.contains("Showing only Feature"), "{who}: {page}");
        assert!(page.contains(&title), "{who}: {page}");
        assert_eq!(page.matches("New<").count() as u64, new, "{who}: {page}");
    }
}

#[test]
fn an_unsubscribed_feed_is_absent_from_layers_and_the_followers_wait() {
    let host = Host::open();
    let door: Arc<dyn Door> = host.door("brian");
    let recording = Arc::new(Recording {
        inner: door,
        waits: Mutex::new(Vec::new()),
    });
    let view = LayersView::new(
        Arc::clone(&recording) as Arc<dyn Door>,
        "scratch-door".to_string(),
        None,
        Waits { feed_secs: 1 },
    );
    view.refresh().unwrap();
    let gonk = Gonk::start(Some(Arc::clone(&view)), tokens());
    let page = gonk.page("/layers").body;
    assert!(!page.contains("Releases"), "{page}");
    assert_eq!(view.unread("anonymous", None), Some(0));
    let refused = gonk.page("/layers/releases");
    assert_eq!(refused.status, 404, "{}", refused.body);
    view.start();
    assert!(eventually(Duration::from_secs(10), || !recording
        .waits
        .lock()
        .unwrap()
        .is_empty()));
    assert!(
        recording
            .waits
            .lock()
            .unwrap()
            .iter()
            .all(|w| !w.contains("releases")),
        "{:?}",
        recording.waits.lock().unwrap()
    );

    subscribe(&gonk);
    assert!(
        eventually(Duration::from_secs(10), || recording
            .waits
            .lock()
            .unwrap()
            .iter()
            .any(|w| w.contains("releases"))),
        "{:?}",
        recording.waits.lock().unwrap()
    );
    assert!(gonk.page("/layers").body.contains("Releases"));
}

#[test]
fn a_feed_page_has_no_post_form_even_for_its_publisher() {
    let host = Host::open();
    host.publish("Version 2", &[RELEASE]);
    // Bobby is the feed's publisher and holds `say` on it.
    let gonk = Gonk::start(Some(view_as(&host, "bobby", None)), tokens());
    subscribe(&gonk);
    let page = gonk.page("/layers/releases").body;
    assert!(page.contains("Version 2"), "{page}");
    assert!(!page.contains("id='say'"), "{page}");
    assert!(!page.contains("/layers/releases/say"), "{page}");
    let refused = gonk.post("/layers/releases/say", &[("body", "nope")]);
    assert_eq!(refused.status, 403, "{}", refused.body);
    assert!(
        !host.entries("releases").contains("nope"),
        "nothing was said"
    );
}

#[test]
fn posts_show_immediately_even_when_the_feed_is_held() {
    let host = Host::open();
    let entry = host.publish("Held release", &[RELEASE]);
    let door = host.door("brian");
    let held = Arc::new(HeldFeed {
        inner: Arc::clone(&door),
        hold: ReadHold::default(),
    });
    let view = LayersView::with_feed_door(
        door,
        held.clone(),
        "scratch-door".to_string(),
        None,
        Waits { feed_secs: 1 },
    );
    view.refresh().unwrap();
    let gonk = Gonk::start(Some(Arc::clone(&view)), tokens());
    subscribe(&gonk);
    held.hold.wait_until_entered();
    let id = entry_id(&entry);
    let answer = gonk.post(
        "/feed/ask",
        &[
            ("feed", "releases"),
            ("entry", id),
            ("channel", "talk"),
            ("body", "Held question"),
        ],
    );
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(!answer.body.contains("door&apos;s feed"), "{}", answer.body);
    // Ledger #5401: the page's own post is not new to its viewer (it used to count until seen).
    assert_eq!(
        view.unread("anonymous", None),
        Some(0),
        "the page's own post is not new"
    );
    let page = gonk.page("/layers/talk").body;
    assert!(
        page.contains("Held question") && page.contains(&format!("/layers/releases#entry-{id}")),
        "{page}"
    );
    let answer = gonk.post("/layers/talk/say", &[("body", "Held message")]);
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(!answer.body.contains("door&apos;s feed"), "{}", answer.body);
    assert_eq!(view.unread("anonymous", None), Some(0));
    let page = gonk.page("/layers/talk").body;
    assert!(page.contains("Held message"), "{page}");
    // This entry can only be added by the follower. Its appearance proves the held
    // feed delivery has been applied to the channel before we count either post.
    host.talk("After held posts");
    held.hold.release();
    let page = talk_page_with(&gonk, "After held posts");
    assert_eq!(page.matches("Held message").count(), 1, "{page}");
    assert_eq!(page.matches("Held question").count(), 1, "{page}");
}

fn talk_page_with(gonk: &Gonk, text: &str) -> String {
    let mut page = String::new();
    assert!(
        gonk.on_change(Duration::from_secs(10), || {
            page = gonk.page("/layers/talk").body;
            page.contains(text)
        }),
        "channel did not show {text:?}: {page}"
    );
    page
}

const SAY_FALLBACK: &str = "It appears in the list when the door&apos;s feed carries it.";
const ASK_FALLBACK: &str = "It appears there when the door&apos;s feed carries it.";
const TEST_POST_TIMEOUT: Duration = Duration::from_secs(2);

fn assert_fallback(answer: &Response, sentence: &str) {
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains(sentence), "{}", answer.body);
}

#[test]
fn failed_post_read_falls_back_and_feed_delivers_once() {
    let host = Host::open();
    let entry = host.publish("Fallback release", &[RELEASE]);
    let door = host.door("brian");
    let held = Arc::new(HeldFeed {
        inner: Arc::clone(&door),
        hold: ReadHold::default(),
    });
    let failing = Arc::new(AfterPost::new(door, PostRead::Fail));
    let view = LayersView::with_feed_door(
        failing.clone(),
        held.clone(),
        "scratch-door".to_string(),
        None,
        Waits { feed_secs: 1 },
    );
    view.refresh().unwrap();
    let gonk = Gonk::start(Some(view), tokens());
    subscribe(&gonk);
    held.hold.wait_until_entered();
    let answer = gonk.post("/layers/talk/say", &[("body", "Fallback message")]);
    assert_fallback(&answer, SAY_FALLBACK);
    let answer = gonk.post(
        "/feed/ask",
        &[
            ("feed", "releases"),
            ("entry", entry_id(&entry)),
            ("channel", "talk"),
            ("body", "Fallback question"),
        ],
    );
    assert_fallback(&answer, ASK_FALLBACK);
    assert_eq!(failing.reads.load(Ordering::SeqCst), 2);
    held.hold.release();
    let page = talk_page_with(&gonk, "Fallback question");
    assert_eq!(page.matches("Fallback message").count(), 1, "{page}");
    assert_eq!(page.matches("Fallback question").count(), 1, "{page}");
}

#[test]
fn timed_out_post_read_falls_back_and_entry_arrives_once() {
    let host = Host::open();
    let door = host.door("brian");
    let follower = Arc::new(HeldFeed {
        inner: Arc::clone(&door),
        hold: ReadHold::default(),
    });
    let posting = Arc::new(AfterPost::new(door, PostRead::Hold(ReadHold::default())));
    let PostRead::Hold(hold) = &posting.read else {
        unreachable!();
    };
    let view = LayersView::with_feed_door_and_post_timeout(
        posting.clone(),
        follower.clone(),
        "scratch-door".to_string(),
        None,
        Waits { feed_secs: 1 },
        TEST_POST_TIMEOUT,
    );
    view.refresh().unwrap();
    let gonk = Arc::new(Gonk::start(Some(view), tokens()));
    assert_eq!(gonk.page("/layers/talk").status, 200);
    follower.hold.wait_until_entered();
    let rx = request_in_background({
        let gonk = Arc::clone(&gonk);
        move || gonk.post("/layers/talk/say", &[("body", "Timed out message")])
    });
    hold.wait_until_entered();
    let answer = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the post answers while its door read is still held");
    assert_fallback(&answer, SAY_FALLBACK);
    let page = gonk.page("/layers/talk").body;
    assert!(!page.contains("Timed out message"), "{page}");
    hold.release();
    talk_page_with(&gonk, "Timed out message");
    host.talk("After timed out post");
    follower.hold.release();
    let page = talk_page_with(&gonk, "After timed out post");
    assert_eq!(page.matches("Timed out message").count(), 1, "{page}");
}

fn request_in_background(
    request: impl FnOnce() -> Response + Send + 'static,
) -> std::sync::mpsc::Receiver<Response> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(request());
    });
    rx
}

#[test]
fn posting_waits_for_follower_catch_up_without_blocking_the_runtime() {
    let host = Host::open();
    let door = host.door("brian");
    let held = Arc::new(HeldEntries {
        inner: Arc::clone(&door),
        armed: AtomicBool::new(false),
        hold: ReadHold::default(),
        feed_reads: AtomicUsize::new(0),
    });
    let view = LayersView::with_feed_door_and_post_timeout(
        held.clone(),
        door,
        "scratch-door".to_string(),
        None,
        Waits { feed_secs: 1 },
        TEST_POST_TIMEOUT,
    );
    view.refresh().unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let gonk = Arc::new(Gonk::serve(Some(view), tokens(), runtime));
    assert_eq!(gonk.page("/layers/talk").status, 200);
    held.armed.store(true, Ordering::SeqCst);
    host.talk("Follower event");
    held.hold.wait_until_entered();
    let rx = request_in_background({
        let gonk = Arc::clone(&gonk);
        move || gonk.post("/layers/talk/say", &[("body", "Concurrent post")])
    });
    assert!(eventually(Duration::from_secs(10), || host
        .entries("talk")
        .contains("Concurrent post")));
    let peer = request_in_background({
        let gonk = Arc::clone(&gonk);
        move || gonk.page("/feed")
    });
    assert_eq!(
        peer.recv_timeout(Duration::from_secs(10))
            .expect("another request runs on the only runtime worker while the lock is held")
            .status,
        200
    );
    let answer = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the post answers at its deadline without releasing the follower");
    assert_eq!(
        held.feed_reads.load(Ordering::SeqCst),
        0,
        "the post cannot read the channel's feed position while the follower holds the lock"
    );
    assert_fallback(&answer, SAY_FALLBACK);
    held.hold.release();
    assert!(
        eventually(Duration::from_secs(10), || held
            .feed_reads
            .load(Ordering::SeqCst)
            == 1),
        "the post's queued read reaches the door only after the follower releases the lock"
    );
    talk_page_with(&gonk, "Concurrent post");
}

#[test]
fn the_ask_form_posts_a_question_with_its_subject_to_the_viewers_own_channel() {
    let host = Host::open();
    let entry = host.publish("Version 3", &[RELEASE]);
    let gonk = Gonk::start(Some(view_as(&host, "brian", None)), tokens());
    subscribe(&gonk);
    let id = entry_id(&entry);
    let page = gonk.page("/layers/releases").body;
    assert!(page.contains("Ask a question about this"), "{page}");
    assert!(
        page.contains("name='channel' type='hidden' value='talk'"),
        "the one own channel: {page}"
    );

    let answer = gonk.post(
        "/feed/ask",
        &[
            ("feed", "releases"),
            ("entry", id),
            ("channel", "talk"),
            ("body", "Does this break config?"),
        ],
    );
    assert_eq!(answer.status, 200, "{}", answer.body);
    let talk = host.entries("talk");
    assert!(talk.contains("Question"), "{talk}");
    assert!(talk.contains("Does this break config?"), "{talk}");
    assert!(talk.contains(&entry), "the subject names the entry: {talk}");
    assert!(
        talk.contains("dcterms:subject") || talk.contains("http://purl.org/dc/terms/subject"),
        "{talk}"
    );

    // In that channel the question links back to the feed entry.
    let mut channel = String::new();
    assert!(
        gonk.on_change(Duration::from_secs(10), || {
            channel = gonk.page("/layers/talk").body;
            channel.contains(&format!("/layers/releases#entry-{id}"))
        }),
        "{channel}"
    );
    assert!(channel.contains("an entry of Releases"), "{channel}");
}

/// An entry stored while the follower is between two long polls is answered by the next poll
/// at once (ledger #5290): that poll starts after the last position read, so the entry is
/// already past it. The follower waits 60 seconds at the door; a missed entry would show only
/// when that wait ran out, and the test gives it far less.
#[test]
fn an_entry_stored_between_two_polls_shows_without_waiting_for_the_poll_to_time_out_5290() {
    let host = Host::open();
    let gap = Arc::new(GapFeed {
        inner: host.door("brian"),
        polls: AtomicUsize::new(0),
        hold: ReadHold::default(),
    });
    let view = LayersView::new(
        Arc::clone(&gap) as Arc<dyn Door>,
        "scratch-door".to_string(),
        None,
        Waits { feed_secs: 60 },
    );
    view.refresh().unwrap();
    let gonk = Gonk::start(Some(Arc::clone(&view)), tokens());
    view.start();

    // The first poll answers with this entry; the follower reads it and polls again, and that
    // second poll is held before it reaches the door.
    host.talk("Before the gap");
    gap.hold.wait_until_entered();
    let before = gonk.page("/layers/talk").body;
    assert!(before.contains("Before the gap"), "{before}");
    assert!(!before.contains("In the gap"), "{before}");

    // Stored in the gap, with no poll at the door.
    host.talk("In the gap");
    let held = view.mark(&["talk"]);
    let released = Instant::now();
    gap.hold.release();

    // The copy moves when the follower reads the entry; the page draws what the copy holds.
    assert!(
        on_change(&view, Duration::from_secs(20), || view.mark(&["talk"])
            != held),
        "the follower never read the entry stored between its polls"
    );
    let shown = released.elapsed();
    // ⚠ Fails now and then on a loaded machine: the follower's position moves past the entry
    // while its read of `entries` does not bring it, and the page never shows it. That is the
    // skip-for-good case ledger #5380 holds the fix for; this test is its reproduction.
    let page = gonk.page("/layers/talk").body;
    assert!(
        page.contains("In the gap"),
        "the follower moved to {} and the host holds the entry ({}), yet the page lacks it: {page}",
        view.mark(&["talk"]),
        host.entries("talk").contains("In the gap"),
    );
    eprintln!("an entry stored between two polls was shown {shown:?} after the poll went out");
}

#[test]
fn the_ask_form_refuses_a_feed_and_a_channel_outside_the_identitys() {
    let host = Host::open();
    let entry = host.publish("Version 4", &[RELEASE]);
    let gonk = Gonk::start(Some(view_as(&host, "bobby", None)), tokens());
    subscribe(&gonk);
    // `releases` is a channel the publisher may say on, but it is a feed.
    let refused = gonk.post(
        "/feed/ask",
        &[
            ("feed", "releases"),
            ("entry", entry_id(&entry)),
            ("channel", "releases"),
            ("body", "x"),
        ],
    );
    assert_eq!(refused.status, 403, "{}", refused.body);
}

#[test]
fn the_ask_form_is_hidden_when_the_identity_may_say_nowhere() {
    let host = Host::open();
    host.publish("Version 5", &[RELEASE]);
    // Chris reads the feed and talk, and may say on neither.
    let gonk = Gonk::start(Some(view_as(&host, "chris", None)), tokens());
    subscribe(&gonk);
    let page = gonk.page("/layers/releases").body;
    assert!(page.contains("Version 5"), "{page}");
    assert!(!page.contains("Ask a question about this"), "{page}");
}

#[test]
fn the_ask_form_offers_a_choice_when_the_identity_has_several_channels() {
    let host = Host::open();
    let entry = host.publish("Version 7", &[RELEASE]);
    let gonk = Gonk::start(Some(view_as(&host, "dana", None)), tokens());
    subscribe(&gonk);
    let page = gonk.page("/layers/releases").body;
    let id = entry_id(&entry);
    assert!(
        page.contains(&format!("<label for='ask-{id}-channel'>Ask in</label>")),
        "{page}"
    );
    assert!(page.contains("<option value='ops'>Ops</option>"), "{page}");
    assert!(
        page.contains("<option value='talk'>Talk</option>"),
        "{page}"
    );
    let answer = gonk.post(
        "/feed/ask",
        &[
            ("feed", "releases"),
            ("entry", id),
            ("channel", "ops"),
            ("body", "Which ops window?"),
        ],
    );
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(host.entries("ops").contains("Which ops window?"));
    assert!(!host.entries("talk").contains("Which ops window?"));
}

#[test]
fn the_form_is_hidden_without_the_post_token() {
    let host = Host::open();
    host.publish("Version 6", &[RELEASE]);
    let gonk = Gonk::start(
        Some(view_as(&host, "brian", None)),
        vec![CAP_READ.to_string()],
    );
    subscribe(&gonk);
    let page = gonk.page("/layers/releases").body;
    assert!(page.contains("Version 6"), "{page}");
    assert!(!page.contains("Ask a question about this"), "{page}");
}

/// What `/rev/feed` answers this page's caller: the token in its `data-rev`.
fn feed_rev(gonk: &Gonk) -> String {
    let body = gonk.page("/rev/feed").body;
    let start = body.find("data-rev=\"").expect("a data-rev") + "data-rev=\"".len();
    let end = start + body[start..].find('"').unwrap();
    assert!(body.contains("data-every=\"15\""), "{body}");
    body[start..end].to_string()
}

/// Ledger #4682, group 6: the Feeds page's token (`/rev/feed`) is this process's copy of the
/// layers, read from memory. An entry published elsewhere and read into the copy moves it; with
/// no change it stands; a caller without the read grant is answered `-`. The inquiry pages'
/// token reads the same copy by layer name, where a layer it does not follow is `-`.
#[test]
fn the_feed_token_moves_with_the_copy_and_stands_without() {
    let host = Host::open();
    let view = view_as(&host, "brian", None);
    let gonk = Gonk::start(Some(Arc::clone(&view)), tokens());
    let unsubscribed = feed_rev(&gonk);
    assert_eq!(unsubscribed, feed_rev(&gonk), "no change, no news");
    // A subscription made in another tab is news to this viewer's page; and it is what makes
    // the copy follow the feed.
    subscribe(&gonk);
    let first = feed_rev(&gonk);
    assert_ne!(unsubscribed, first, "a subscription is news");
    let by_name = view.mark(&["releases", "no-such-layer"]);
    assert!(by_name.ends_with(".-"), "a layer not followed: {by_name}");

    host.publish("Version 2.0", &[RELEASE]);
    view.refresh().expect("the scratch door answers");
    assert!(
        gonk.on_change(Duration::from_secs(5), || feed_rev(&gonk) != first),
        "an entry read into the copy is news"
    );
    let now = feed_rev(&gonk);
    assert_eq!(now, feed_rev(&gonk), "and then it stands");

    let stranger = Gonk::start(Some(view_as(&host, "brian", None)), Vec::new());
    assert_eq!(feed_rev(&stranger), "-", "no read grant, no token");
}

/// Some text to make each entry a few hundred bytes, so a 3KiB budget holds only a few.
const PADDING: &str = "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod \
     tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud \
     exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.";

/// Ledger #4758: every place the Layers view pages a layer's entries reads all of them, whether
/// or not the host's byte budget ends its answers early (`layers:continueAfter`).
///
/// - `releases` (a feed, 30 entries): its newest on the Feeds page before anyone subscribes
///   (`last=1`), every entry once subscribed (paged from a feed position), and every entry
///   under one concept once filtered (`last=` with `concept=`).
/// - `talk` (60 entries, more than the view keeps), read by `erin`, who holds no feed grant: the
///   view asks for the newest it keeps (`last=`) and has every one of them.
fn every_entry_is_read(budget: Option<&str>) {
    let host = Host::with_budget(budget);
    let title = |n: usize| format!("Entry {n:02}");
    for n in 1..=30 {
        let concept = if n % 2 == 0 { RELEASE } else { FEATURE };
        let content = format!(
            "@prefix ik: <https://ikigai-rs.dev/ns#> .\n@prefix dcterms: <http://purl.org/dc/terms/> .\n\
             <urn:layer:new> a ik:Message ; dcterms:subject <{concept}> ; dcterms:title \"{}\" ; \
             ik:body \"{PADDING}\" .\n",
            title(n)
        );
        let request = Request::new(Verb::Sink, Iri::parse("urn:layer:releases:say").unwrap())
            .with_arg("content", ArgRef::Inline(content.into_bytes()));
        host.door("bobby").call(request).expect("a publisher says");
    }
    for n in 1..=60 {
        host.talk(&format!("Talk {n:02}. {PADDING}"));
    }
    // The budget really ends an answer early, or there is nothing to follow.
    let continued = host.entries("releases").contains("continueAfter");
    assert_eq!(continued, budget.is_some(), "{}", host.entries("releases"));

    let gonk = Gonk::start(Some(view_as(&host, "brian", None)), tokens());
    let feeds = gonk.page("/feed").body;
    assert!(feeds.contains("Entry 30"), "the newest entry: {feeds}");
    assert!(!feeds.contains("Entry 29"), "only the newest: {feeds}");

    subscribe(&gonk);
    let whole = gonk.page("/layers/releases").body;
    for n in 1..=30 {
        assert!(whole.contains(&title(n)), "{}: {whole}", title(n));
    }

    let answer = gonk.post(
        "/feed/subscribe",
        &[
            ("feed", "releases"),
            ("action", "filter"),
            ("concept", RELEASE),
        ],
    );
    assert_eq!(answer.status, 200, "{}", answer.body);
    let filtered = gonk.page("/layers/releases").body;
    assert!(filtered.contains("Showing only Release"), "{filtered}");
    for n in 1..=30 {
        assert_eq!(
            filtered.contains(&title(n)),
            n % 2 == 0,
            "{}: {filtered}",
            title(n)
        );
    }

    let erin = view_as(&host, "erin", None);
    let snapshot = erin.snapshot();
    let talk = &snapshot.layers["talk"];
    let bodies: Vec<String> = talk
        .entries
        .iter()
        .map(|e| e.body.clone().unwrap_or_default()[..7].to_string())
        .collect();
    let newest: Vec<String> = (11..=60).map(|n| format!("Talk {n:02}")).collect();
    assert_eq!(bodies, newest, "the newest the view keeps, every one");
    assert_eq!(talk.last, talk.entries.last().unwrap().seq);
}

#[test]
fn a_budget_cut_answer_is_followed_to_every_entry() {
    every_entry_is_read(Some("3KiB"));
}

#[test]
fn without_a_budget_every_entry_is_read_as_before() {
    every_entry_is_read(None);
}
