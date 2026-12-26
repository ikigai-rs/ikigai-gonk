//! **The Views page** (ledger #2099): the named views (ledger #2006) on a page beside Layers,
//! driven over real HTTP the way a browser drives it. One test per acceptance criterion:
//!
//! 1. the page lists the README's example declaration, each exact name a link to
//!    `/view/{name}`, with the status door's state;
//! 2. add, change and remove each round-trip through the declaration and the status, and the
//!    view answers (or stops answering) after each;
//! 3. a caller without the declaration's write token gets the page with no controls at all,
//!    and a post it makes anyway is Denied by the store, changing nothing;
//! 4. a refused declaration leaves the old views in force, and the page lists those and says
//!    why the stored one was refused;
//! 5. a form drawn from a declaration that has since changed writes nothing;
//! 6. the header offers "Views" exactly to a caller whose grant reads the declaration.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, DynamicStatus, Error, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::views::{self, Views, CHECK, CHECK_QUERY, DECLARATION};
use ikigai_gonk::{doors, identity::Passkeys, quic, web};
use ikigai_store::DurableStore;

const CHROME_ACCEPT: &str =
    "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8";

fn iri(s: &str) -> Iri {
    Iri::parse(s).unwrap()
}

struct Gonk {
    addr: SocketAddr,
    hub: Arc<Kernel>,
    views: Views,
    _config: tempfile::TempDir,
}

/// A served gonk with the views started, whose anonymous loopback caller holds `anonymous`.
fn gonk(anonymous: Vec<String>) -> Gonk {
    let views = Views::new();
    let hub = Arc::new(ikigai_gonk::compose_serving(
        DurableStore::in_memory().unwrap(),
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
        None,
        Some(&views),
    ));
    views.start(&hub, Capability::root()).unwrap();
    wait_for(&views, |status| status.refusal.is_some());
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let config = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(config.path());
    let passkeys = Arc::new(Passkeys::new(layout, addr.port()));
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
        projects: ikigai_gonk::projects::Projects::parse(&[
            "work default".into(),
            "other default".into(),
        ])
        .unwrap(),
        toolbox: false,
        faces: Vec::new(),
        inquiry: None,
        workspaces: None,
        revs: Default::default(),
        decision: Default::default(),
    });
    let http = Arc::new(doors::http_kernel(Arc::clone(&hub), web::space(face)));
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
        hub,
        views,
        _config: config,
    }
}

/// The grants of a person who reads the default ledger, plus `extra`.
fn reader_plus(extra: &[String]) -> Vec<String> {
    let mut grants = grants_for("default", Authority::Read).unwrap();
    grants.extend(extra.iter().cloned());
    grants
}

fn operator() -> Vec<String> {
    reader_plus(&[views::read_grant(), views::write_grant()])
}

struct Response {
    status: u16,
    body: String,
}

impl Gonk {
    fn raw(&self, method: &str, path: &str, headers: &[(&str, String)], body: &str) -> Response {
        let mut stream = TcpStream::connect(self.addr).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let mut head = format!(
            "{method} {path} HTTP/1.1\r\nHost: localhost:{}\r\n",
            self.addr.port()
        );
        for (k, v) in headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str(&format!(
            "Content-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        ));
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(body.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
        Response {
            status: head.split_whitespace().nth(1).unwrap().parse().unwrap(),
            body: body.to_string(),
        }
    }

    /// A browser navigating to `path`.
    fn page(&self, path: &str) -> Response {
        self.raw(
            "GET",
            path,
            &[
                ("Accept", CHROME_ACCEPT.to_string()),
                ("Sec-Fetch-Site", "none".to_string()),
                ("Sec-Fetch-Mode", "navigate".to_string()),
            ],
            "",
        )
    }

    /// A browser submitting one of the page's forms (a plain POST, no htmx).
    fn save(&self, fields: &[(&str, &str)]) -> Response {
        let body = fields
            .iter()
            .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        self.raw(
            "POST",
            "/views/save",
            &[
                ("Accept", CHROME_ACCEPT.to_string()),
                ("Origin", format!("http://localhost:{}", self.addr.port())),
                ("Sec-Fetch-Site", "same-origin".to_string()),
                ("Sec-Fetch-Mode", "navigate".to_string()),
                (
                    "Content-Type",
                    "application/x-www-form-urlencoded".to_string(),
                ),
            ],
            &body,
        )
    }

    /// The `base` the page's forms carry now.
    fn base(&self) -> String {
        let page = self.page("/views");
        assert_eq!(page.status, 200, "{}", page.body);
        let at = page
            .body
            .find("name='base' type='hidden' value='")
            .unwrap_or_else(|| panic!("no base in the page: {}", page.body))
            + "name='base' type='hidden' value='".len();
        page.body[at..at + page.body[at..].find('\'').unwrap()].to_string()
    }

    fn get(&self, name: &str) -> Result<Vec<u8>, Error> {
        block_on(
            self.hub
                .issue(Request::new(Verb::Source, iri(name)), &Capability::root()),
        )
        .map(|r| r.bytes)
    }

    fn stored(&self) -> String {
        String::from_utf8(self.get(DECLARATION).unwrap_or_default()).unwrap()
    }

    fn declare_as_root(&self, turtle: &str) {
        let write = Request::new(Verb::Sink, iri(DECLARATION))
            .with_arg("content", ArgRef::Inline(turtle.as_bytes().to_vec()));
        block_on(self.hub.issue(write, &Capability::root())).unwrap();
    }
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b' ' => "+".to_string(),
            other => format!("%{other:02X}"),
        })
        .collect()
}

fn wait_for(views: &Views, done: impl Fn(&DynamicStatus) -> bool) -> DynamicStatus {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let status = views.dynamic().status();
        if done(&status) {
            return status;
        }
        assert!(Instant::now() < deadline, "never reached: {status:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The README's example declaration, read out of the README as `tests/views_2006.rs` does.
fn readme_declaration() -> String {
    let readme = include_str!("../README.md");
    let section = &readme[readme.find("## Named views").unwrap()..];
    let start = section.find("```turtle\n").unwrap() + "```turtle\n".len();
    section[start..start + section[start..].find("```").unwrap()].to_string()
}

/// How many `<form` elements post to `/views/save`.
fn forms(body: &str) -> usize {
    body.matches("action='/views/save'").count()
}

// 1 ─────────────────────────────────────────────────────────────────────────────

#[test]
fn the_page_lists_the_readmes_declaration_with_links_and_the_status() {
    let gonk = gonk(operator());
    gonk.declare_as_root(&readme_declaration());
    wait_for(&gonk.views, |s| s.installs == 1);

    let page = gonk.page("/views");
    assert_eq!(page.status, 200, "{}", page.body);
    let body = &page.body;
    assert!(body.starts_with("<!DOCTYPE html>"), "{body}");
    assert!(
        body.contains(
            "<html data-theme='auto' data-ui-retry-limit='90000' data-ui-retry-base='1000' \
             lang='en'>"
        ),
        "{body}"
    );
    assert!(body.contains("<h1 id='views-title'>Views</h1>"), "{body}");
    for (name, local, target) in [
        (
            "urn:iki:gonk:view:next",
            "next",
            "urn:iki:ledger:default:next",
        ),
        (
            "urn:iki:gonk:view:open",
            "open",
            "urn:iki:ledger:default:items",
        ),
    ] {
        assert!(
            body.contains(&format!("<a href='/view/{local}'>{name}</a>")),
            "{name} links to its view: {body}"
        );
        assert!(body.contains(target), "{body}");
    }
    assert!(body.contains("<td>exact</td>"), "{body}");
    assert!(body.contains("<td>root</td>"), "{body}");
    assert!(body.contains("the 1st to bind"), "{body}");
    assert!(
        body.contains("The stored declaration is the one in force."),
        "{body}"
    );
    assert!(body.contains("none since the last bind"), "{body}");
    assert_eq!(
        forms(body),
        3,
        "two plain views and add; the existing fixed binding stays read-only"
    );
    assert!(body.contains("Change this view over the socket."), "{body}");
    // The header's Views link marks this page as the current one.
    assert!(
        body.contains("<a aria-current='page' class='navlink' href='/views'>Views</a>"),
        "{body}"
    );
    // A link from the page reaches the view, which answers what its target answers.
    let view = gonk.raw(
        "GET",
        "/view/open",
        &[("Accept", "text/turtle".to_string())],
        "",
    );
    assert_eq!(view.status, 200, "{}", view.body);
}

// 2 ─────────────────────────────────────────────────────────────────────────────

#[test]
fn add_change_and_remove_each_round_trip_through_the_declaration_and_the_status() {
    let gonk = gonk(operator());
    let page = gonk.page("/views").body;
    assert!(page.contains("No views are in force."), "{page}");
    assert_eq!(forms(&page), 1, "only the add form: {page}");
    assert!(
        page.contains("<h2 id='views-add-title'>Add a view</h2>"),
        "{page}"
    );

    // Add.
    let added = gonk.save(&[
        ("op", "add"),
        ("base", &gonk.base()),
        ("name", "rule"),
        ("target", CHECK),
        ("kind", "exact"),
    ]);
    assert_eq!(added.status, 200, "{}", added.body);
    assert!(
        added
            .body
            .contains("Added the view urn:iki:gonk:view:rule. The views space bound it"),
        "{}",
        added.body
    );
    assert!(added.body.contains("data-announce=''"), "{}", added.body);
    assert!(gonk.stored().contains("\"urn:iki:gonk:view:rule\""));
    assert_eq!(gonk.views.dynamic().status().installs, 1);
    assert_eq!(
        gonk.get("urn:iki:gonk:view:rule").unwrap(),
        CHECK_QUERY.as_bytes()
    );
    assert_eq!(
        forms(&added.body),
        2,
        "a form for the view and the add form"
    );
    assert!(added.body.contains("the 1st to bind"), "{}", added.body);

    // Change: a new name, and a prefix rather than one name.
    let changed = gonk.save(&[
        ("op", "change"),
        ("base", &gonk.base()),
        ("was", "urn:iki:gonk:view:rule"),
        ("was-kind", "exact"),
        ("name", "rules:"),
        ("target", "urn:iki:gonk:views:"),
        ("kind", "prefix"),
    ]);
    assert_eq!(changed.status, 200, "{}", changed.body);
    assert!(
        changed
            .body
            .contains("Changed the view urn:iki:gonk:view:rules:. The views space bound it"),
        "{}",
        changed.body
    );
    let stored = gonk.stored();
    assert!(!stored.contains("\"urn:iki:gonk:view:rule\""), "{stored}");
    assert!(stored.contains("\"prefix\""), "{stored}");
    assert_eq!(gonk.views.dynamic().status().installs, 2);
    assert!(matches!(
        gonk.get("urn:iki:gonk:view:rule"),
        Err(Error::Unresolved(_))
    ));
    assert_eq!(
        gonk.get("urn:iki:gonk:view:rules:check").unwrap(),
        CHECK_QUERY.as_bytes()
    );
    // A prefix is a namespace, not a name: listed, not linked.
    assert!(changed.body.contains("<td>prefix</td>"), "{}", changed.body);
    assert!(
        !changed.body.contains("href='/view/rules"),
        "{}",
        changed.body
    );

    // Remove.
    let removed = gonk.save(&[
        ("op", "remove"),
        ("base", &gonk.base()),
        ("was", "urn:iki:gonk:view:rules:"),
        ("was-kind", "prefix"),
    ]);
    assert_eq!(removed.status, 200, "{}", removed.body);
    assert!(
        removed
            .body
            .contains("Removed the view urn:iki:gonk:view:rules:. The views space bound it"),
        "{}",
        removed.body
    );
    assert!(
        removed.body.contains("No views are in force."),
        "{}",
        removed.body
    );
    assert_eq!(gonk.views.dynamic().status().installs, 3);
    assert!(matches!(
        gonk.get("urn:iki:gonk:view:rules:check"),
        Err(Error::Unresolved(_))
    ));
}

// 3 ─────────────────────────────────────────────────────────────────────────────

#[test]
fn a_caller_without_the_write_grant_sees_no_controls_and_changes_nothing() {
    let gonk = gonk(reader_plus(&[views::read_grant()]));
    gonk.declare_as_root(&readme_declaration());
    wait_for(&gonk.views, |s| s.installs == 1);

    let page = gonk.page("/views");
    assert_eq!(page.status, 200, "{}", page.body);
    assert!(
        page.body.contains("urn:iki:gonk:view:open"),
        "{}",
        page.body
    );
    assert_eq!(forms(&page.body), 0, "no form at all: {}", page.body);
    for absent in ["<form", "<button", "Add a view", "disabled"] {
        assert!(
            !page.body[page.body.find("<main").unwrap()..].contains(absent),
            "{absent} in {}",
            page.body
        );
    }
    assert!(
        page.body.contains(&format!(
            "You may read the views but not change them: that takes the grant {}.",
            views::write_grant()
        )),
        "{}",
        page.body
    );

    // A post made anyway is the store's to refuse, and it does.
    let before = gonk.stored();
    // The base a form would carry, so the post reaches the write.
    let base = ikigai_core::ContentId::of(before.as_bytes()).to_string();
    let refused = gonk.save(&[
        ("op", "add"),
        ("base", &base),
        ("name", "mine"),
        ("target", CHECK),
        ("kind", "exact"),
    ]);
    assert_eq!(refused.status, 403, "{}", refused.body);
    assert!(
        refused.body.contains(&views::write_grant()),
        "{}",
        refused.body
    );
    assert_eq!(gonk.stored(), before, "nothing was written");
    // And the store itself refuses the same caller's write, page or no page.
    let reader = Capability::root().attenuate(reader_plus(&[views::read_grant()]));
    let write = Request::new(Verb::Sink, iri(DECLARATION))
        .with_arg("content", ArgRef::Inline(readme_declaration().into_bytes()));
    let denied = block_on(gonk.hub.issue(write, &reader)).unwrap_err();
    assert!(matches!(denied, Error::Denied(_)), "{denied}");
    let raw = Request::new(Verb::Sink, iri("urn:iki:store:graph-update"))
        .with_arg("graph", ArgRef::Inline(DECLARATION.as_bytes().to_vec()))
        .with_arg(
            "content",
            ArgRef::Inline(format!("CLEAR SILENT GRAPH <{DECLARATION}>").into_bytes()),
        );
    let denied = block_on(gonk.hub.issue(raw, &reader)).unwrap_err();
    assert!(matches!(denied, Error::Denied(_)), "{denied}");
    assert!(
        denied.to_string().contains("urn:cap:store:write:graph:"),
        "{denied}"
    );
    assert_eq!(gonk.views.dynamic().status().installs, 1);
    assert!(matches!(
        gonk.get("urn:iki:gonk:view:mine"),
        Err(Error::Unresolved(_))
    ));
}

// 4 ─────────────────────────────────────────────────────────────────────────────

#[test]
fn a_refused_declaration_leaves_the_old_views_and_the_page_says_why() {
    let gonk = gonk(operator());
    let added = gonk.save(&[
        ("op", "add"),
        ("base", &gonk.base()),
        ("name", "rule"),
        ("target", CHECK),
        ("kind", "exact"),
    ]);
    assert!(added.body.contains("it is in force"), "{}", added.body);

    // An operator, over the socket, declares a name outside the views' namespace.
    let refused = readme_declaration().replace("urn:iki:gonk:view:next", "urn:iki:gonk:elsewhere");
    gonk.declare_as_root(&refused);
    wait_for(&gonk.views, |s| s.refusal.is_some());

    let page = gonk.page("/views").body;
    assert!(
        page.contains(
            "The stored declaration was refused, so the views listed below are the \
                       ones that bound before it."
        ),
        "{page}"
    );
    assert!(
        page.contains("the host&apos;s check refused it")
            || page.contains("the host's check refused it"),
        "{page}"
    );
    assert!(page.contains(CHECK), "{page}");
    assert!(
        page.contains("urn:iki:gonk:view:rule"),
        "the old view is listed: {page}"
    );
    assert!(
        !page.contains("urn:iki:gonk:view:open"),
        "the refused one is not: {page}"
    );
    assert_eq!(
        gonk.get("urn:iki:gonk:view:rule").unwrap(),
        CHECK_QUERY.as_bytes(),
        "the old view still answers"
    );

    // The next save from the page builds on what is IN FORCE, so it repairs the declaration.
    let repaired = gonk.save(&[
        ("op", "add"),
        ("base", &gonk.base()),
        ("name", "next"),
        ("target", "urn:iki:ledger:default:next"),
        ("kind", "exact"),
    ]);
    assert!(
        repaired.body.contains("it is in force"),
        "{}",
        repaired.body
    );
    assert!(!gonk.stored().contains("urn:iki:gonk:elsewhere"));
    assert_eq!(
        gonk.get("urn:iki:gonk:view:rule").unwrap(),
        CHECK_QUERY.as_bytes()
    );
}

// 5 ─────────────────────────────────────────────────────────────────────────────

#[test]
fn a_form_drawn_before_the_declaration_changed_writes_nothing() {
    let gonk = gonk(operator());
    let stale = gonk.base();
    // This test needs editable aliases; the README also contains a fixed binding.
    let mut editable = ikigai_core::Topology::from_turtle(&readme_declaration()).unwrap();
    let ikigai_core::SpaceKind::Alias { rules, .. } = &mut editable.kind else {
        panic!("the README declares an alias")
    };
    rules.retain(|rule| !rule.is_named_request());
    gonk.declare_as_root(&editable.to_turtle());
    wait_for(&gonk.views, |s| s.installs == 1);
    let before = gonk.stored();
    let answer = gonk.save(&[
        ("op", "add"),
        ("base", &stale),
        ("name", "late"),
        ("target", CHECK),
        ("kind", "exact"),
    ]);
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(
        answer
            .body
            .contains("Nothing was saved: the declaration changed after this page was drawn."),
        "{}",
        answer.body
    );
    assert!(answer.body.contains("role='alert'"), "{}", answer.body);
    assert_eq!(gonk.stored(), before);

    // And a form that names a view twice is refused before anything is written.
    let twice = gonk.save(&[
        ("op", "add"),
        ("base", &gonk.base()),
        ("name", "open"),
        ("target", CHECK),
        ("kind", "exact"),
    ]);
    assert!(twice.body.contains("already declared"), "{}", twice.body);
    assert_eq!(gonk.stored(), before);
}

// 6 ─────────────────────────────────────────────────────────────────────────────

#[test]
fn the_header_offers_views_exactly_to_a_caller_who_reads_them() {
    let reader = gonk(reader_plus(&[views::read_grant()]));
    let home = reader.page("/l").body;
    assert!(
        home.contains("<a class='navlink' href='/views'>Views</a>"),
        "{home}"
    );

    let ledger_only = gonk(reader_plus(&[]));
    let home = ledger_only.page("/l").body;
    assert!(!home.contains("href='/views'"), "{home}");
    let page = ledger_only.page("/views");
    assert_eq!(page.status, 403, "{}", page.body);
    assert!(page.body.contains(&views::read_grant()), "{}", page.body);
}

/// Ledger #2784: two forms from one page must never silently replace each other.
#[test]
fn two_saves_from_one_page_lose_neither_view() {
    let gonk = gonk(operator());
    for round in 0..10 {
        let base = gonk.base();
        let names = [format!("race-{round}-a"), format!("race-{round}-b")];
        let barrier = std::sync::Barrier::new(2);
        let answers = std::thread::scope(|scope| {
            let handles: Vec<_> = names
                .iter()
                .map(|name| {
                    let (gonk, base, barrier) = (&gonk, &base, &barrier);
                    scope.spawn(move || {
                        barrier.wait();
                        gonk.save(&[
                            ("op", "add"),
                            ("base", base),
                            ("name", name),
                            ("target", CHECK),
                            ("kind", "exact"),
                        ])
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect::<Vec<_>>()
        });
        let stored = gonk.stored();
        for (name, answer) in names.iter().zip(&answers) {
            assert_eq!(answer.status, 200, "{}", answer.body);
            assert!(
                answer.body.contains("Nothing was saved")
                    || stored.contains(&format!("urn:iki:gonk:view:{name}")),
                "round {round}: save of {name} was lost without a refusal: {}\nstored: {stored}",
                answer.body
            );
        }
        assert!(answers.iter().any(|a| a.body.contains("it is in force")));
    }
}

/// The write itself must reject a stale digest, even without the form's early check.
#[test]
fn the_declaration_sink_compares_the_base_before_replacing() {
    let gonk = gonk(operator());
    let conditional = |base: &str, turtle: &str| {
        block_on(
            gonk.hub.issue(
                Request::new(Verb::Sink, iri(DECLARATION))
                    .with_arg("base", ArgRef::Inline(base.as_bytes().to_vec()))
                    .with_arg("content", ArgRef::Inline(turtle.as_bytes().to_vec())),
                &Capability::root(),
            ),
        )
    };
    let empty = ikigai_gonk::views_page::declaration(&[], 8);
    conditional("none", &empty).unwrap();
    let before = gonk.stored();
    let base = ikigai_core::ContentId::of(before.as_bytes()).to_string();
    assert!(matches!(
        conditional("none", &readme_declaration()),
        Err(Error::Conflict(_))
    ));
    assert_eq!(gonk.stored(), before);

    // An unconditional declaration write (for example, from the socket) participates too.
    gonk.declare_as_root(&readme_declaration());
    let changed = gonk.stored();
    assert_ne!(changed, before);
    assert!(matches!(
        conditional(&base, &empty),
        Err(Error::Conflict(_))
    ));
    assert_eq!(gonk.stored(), changed);
    let current = ikigai_core::ContentId::of(changed.as_bytes()).to_string();
    conditional(&current, &empty).unwrap();
    assert_eq!(gonk.stored(), before);
}

#[test]
fn a_filter_can_be_saved_from_its_listing() {
    let g = gonk(operator());
    let page = g.page("/l/default?labels=bug&without=blocked&text=needle&status=all");
    assert_eq!(page.status, 200, "{}", page.body);
    assert!(page.body.contains("Save this filter"), "{}", page.body);
}

#[test]
fn saving_a_filter_round_trips_arguments_and_preserves_other_views() {
    let g = gonk(operator());
    let added = g.save(&[
        ("op", "save-filter"),
        ("base", &g.base()),
        ("name", "triage"),
        ("ledger", "default"),
        ("projects", "work,other"),
        ("ledgers", "default"),
        ("labels", "bug,help"),
        ("without", "blocked"),
        ("priority", "1,none"),
        ("status", "all"),
        ("text", "needle & <tag>"),
        ("sort", "priority,-number"),
    ]);
    assert_eq!(added.status, 200, "{}", added.body);
    assert!(added.body.contains("it is in force"), "{}", added.body);
    let stored = g.stored();
    let topology = ikigai_core::Topology::from_turtle(&stored).unwrap();
    let ikigai_core::SpaceKind::Alias { rules, .. } = topology.kind else {
        panic!()
    };
    assert_eq!(rules.len(), 1);
    for (key, value) in [
        ("projects", "work,other"),
        ("ledgers", "default"),
        ("labels", "bug,help"),
        ("without", "blocked"),
        ("priority", "1,none"),
        ("status", "all"),
        ("text", "needle & <tag>"),
        ("sort", "priority,-number"),
    ] {
        assert!(
            rules[0]
                .fixes
                .contains(&ikigai_core::FixedArgument::value(key, value)),
            "{rules:?}"
        );
    }
    let page = g.page("/view/triage");
    assert_eq!(page.status, 200, "{}", page.body);
    assert!(page.body.contains("Projects: work,other."), "{}", page.body);
    assert!(g
        .page("/l/default?projects=work")
        .body
        .contains("href='/view/triage'"));
    let other = g.save(&[
        ("op", "add"),
        ("base", &g.base()),
        ("name", "rule"),
        ("target", CHECK),
    ]);
    assert!(other.body.contains("it is in force"), "{}", other.body);
    let after = ikigai_core::Topology::from_turtle(&g.stored()).unwrap();
    let ikigai_core::SpaceKind::Alias { rules: after, .. } = after.kind else {
        panic!()
    };
    let kept = after.iter().find(|r| r.from.ends_with(":triage")).unwrap();
    assert_eq!(kept.fixes, rules[0].fixes);
    let override_attempt = g.page("/view/triage?status=open");
    assert_eq!(override_attempt.status, 400, "{}", override_attempt.body);
    let unchanged = g.stored();
    let duplicate = g.save(&[
        ("op", "save-filter"),
        ("base", &g.base()),
        ("name", "triage"),
        ("ledger", "default"),
    ]);
    assert!(
        duplicate.body.contains("already declared"),
        "{}",
        duplicate.body
    );
    assert_eq!(g.stored(), unchanged);
    let mut edited: Vec<(String, String)> = kept
        .fixes
        .iter()
        .map(|arg| {
            let ikigai_core::FixedValue::Value(value) = &arg.value else {
                panic!()
            };
            (
                format!("filter-{}", arg.name),
                if arg.name == "projects" {
                    "other".into()
                } else {
                    value.clone()
                },
            )
        })
        .collect();
    edited.extend([
        ("op".into(), "change".into()),
        ("base".into(), g.base()),
        ("was".into(), "urn:iki:gonk:view:triage".into()),
        ("was-kind".into(), "exact".into()),
        ("name".into(), "triage".into()),
        ("target".into(), kept.to.clone()),
    ]);
    let refs: Vec<(&str, &str)> = edited
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    let changed = g.save(&refs);
    assert!(changed.body.contains("it is in force"), "{}", changed.body);
    assert!(!g
        .page("/l/default?projects=work")
        .body
        .contains("href='/view/triage'"));
    assert!(g
        .page("/l/default?projects=other")
        .body
        .contains("href='/view/triage'"));
    let removed = g.save(&[
        ("op", "remove"),
        ("base", &g.base()),
        ("was", "urn:iki:gonk:view:triage"),
        ("was-kind", "exact"),
    ]);
    assert!(removed.body.contains("it is in force"), "{}", removed.body);
    assert_eq!(g.page("/view/triage").status, 404);
    assert_eq!(
        g.get("urn:iki:gonk:view:rule").unwrap(),
        CHECK_QUERY.as_bytes()
    );
}

#[test]
fn saving_a_filter_requires_the_declarations_write_token() {
    let g = gonk(reader_plus(&[views::read_grant()]));
    assert!(!g.page("/l/default").body.contains("Save this filter"));
    let result = g.save(&[
        ("op", "save-filter"),
        ("base", "none"),
        ("name", "triage"),
        ("ledger", "default"),
    ]);
    assert_eq!(result.status, 403, "{}", result.body);
    assert!(g.stored().is_empty());
}

fn page_filter_declaration(projects: &str, ledgers: &str) -> String {
    ikigai_gonk::views_page::declaration(
        &[ikigai_gonk::views_page::Rule {
            kind: "exact",
            name: "urn:iki:gonk:view:triage".into(),
            target: "urn:iki:gonk:page:ledger:default".into(),
            at: "root",
            original: None,
            filters: [
                ("projects", projects),
                ("ledgers", ledgers),
                ("status", "open"),
            ]
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect(),
        }],
        8,
    )
}

#[test]
fn a_saved_page_view_uses_the_viewers_ledger_grants_without_a_declaration_grant() {
    let g = gonk(reader_plus(&[]));
    g.declare_as_root(&page_filter_declaration("work", "crew"));
    wait_for(&g.views, |status| status.installs == 1);
    for (ledger, title) in [("default", "Visible task"), ("crew", "Private task title")] {
        block_on(
            g.hub.issue(
                Request::new(Verb::Sink, iri(&format!("urn:iki:ledger:{ledger}:append")))
                    .with_arg("content", ArgRef::Inline(title.as_bytes().to_vec())),
                &Capability::root(),
            ),
        )
        .unwrap();
    }
    let page = g.page("/view/triage");
    assert_eq!(page.status, 200, "{}", page.body);
    assert!(page.body.contains("Visible task"), "{}", page.body);
    assert!(!page.body.contains("Private task title"), "{}", page.body);
    assert!(
        page.body
            .contains("Left out, because this grant cannot read it: crew."),
        "{}",
        page.body
    );
    assert!(!page.body.contains("Save this filter"));
    let denied = gonk(Vec::new());
    denied.declare_as_root(&page_filter_declaration("work", ""));
    wait_for(&denied.views, |status| status.installs == 1);
    assert_eq!(denied.page("/view/triage").status, 403);
}

#[test]
fn priority_and_sort_affect_rows_counts_and_survive_navigation() {
    let g = gonk(operator());
    for (title, priority) in [
        ("First priority", "1"),
        ("Second priority", "1"),
        ("Excluded priority", "3"),
    ] {
        block_on(
            g.hub.issue(
                Request::new(Verb::Sink, iri("urn:iki:ledger:default:append"))
                    .with_arg("content", ArgRef::Inline(title.as_bytes().to_vec()))
                    .with_arg("priority", ArgRef::Inline(priority.as_bytes().to_vec())),
                &Capability::root(),
            ),
        )
        .unwrap();
    }
    let page = g.page("/l/default?priority=1&sort=number");
    assert_eq!(page.status, 200, "{}", page.body);
    assert!(!page.body.contains("Excluded priority"), "{}", page.body);
    assert!(page.body.find("First priority").unwrap() < page.body.find("Second priority").unwrap());
    assert!(
        page.body
            .contains("Showing 2 of 2 open items. Sort: number."),
        "{}",
        page.body
    );
    assert!(
        page.body.contains("priority=1&amp;sort=number"),
        "{}",
        page.body
    );
    let reverse = g.page("/l/default?priority=1&sort=-number&limit=1");
    assert!(reverse.body.contains("Second priority"));
    assert!(!reverse.body.contains("First priority"));
    assert!(
        reverse
            .body
            .contains("limit=2&amp;priority=1&amp;sort=-number"),
        "{}",
        reverse.body
    );
    let offset = g.page("/l/default?priority=1&sort=-number&limit=1&offset=1");
    assert!(offset.body.contains("First priority"));
    assert!(!offset.body.contains("Second priority"));
    let facet = g.page("/l/default/facet?priority=1&sort=number&page=true");
    assert_eq!(facet.status, 200, "{}", facet.body);
    assert!(facet.body.contains("p1"), "{}", facet.body);
    assert!(!facet.body.contains("p3"), "{}", facet.body);
}

#[test]
fn saving_beside_an_existing_named_request_retains_its_complete_rule() {
    let g = gonk(operator());
    g.declare_as_root(&readme_declaration());
    wait_for(&g.views, |status| status.installs == 1);
    let before = ikigai_core::Topology::from_turtle(&g.stored()).unwrap();
    assert!(g
        .page("/l/default?projects=work")
        .body
        .contains("Save this filter"));
    let saved = g.save(&[
        ("op", "save-filter"),
        ("base", &g.base()),
        ("name", "triage"),
        ("ledger", "default"),
        ("projects", "work"),
    ]);
    assert!(saved.body.contains("it is in force"), "{}", saved.body);
    let after = ikigai_core::Topology::from_turtle(&g.stored()).unwrap();
    let ikigai_core::SpaceKind::Alias { rules: before, .. } = before.kind else {
        panic!()
    };
    let ikigai_core::SpaceKind::Alias { rules: after, .. } = after.kind else {
        panic!()
    };
    for rule in before {
        assert!(
            after.contains(&rule),
            "{rule:?} was not preserved in {after:?}"
        );
    }
}
