//! The HTML face, driven over real HTTP the way a browser drives it.
//!
//! ⚠ **Every browser-shaped request here sends Chrome's `Accept` header**, never curl's
//! `*/*`. `ikigai-web` negotiates `Accept` against the faces a resource declares (since
//! ikigai-cli PR #333), and Chrome's header prefers `text/html`, so a page whose HTML face went
//! missing would be answered in another face — or `406` — while every `*/*` test passed.
//!
//! - [`a_listing_renders_a_bounded_number_of_rows_and_says_what_it_left_out`]
//! - [`a_browser_gets_html_pages_and_a_readable_404`]
//! - [`a_hostile_ledger_link_is_refused_never_resolved`]
//! - [`a_person_files_edits_comments_and_closes_through_forms`]
//! - [`a_form_can_send_only_what_the_ledger_declares`]
//! - [`a_cross_site_write_and_a_rebound_host_get_nothing`]
//! - [`sparql_is_confined_to_one_ledger_graph`]
//! - [`every_sample_query_returns_rows`]
//! - [`the_sparql_page_offers_the_samples_without_running_them`]
//! - [`the_cross_graph_example_is_shown_and_never_loadable`]
//! - [`a_ledger_iri_reads_as_its_local_name_only_in_the_html_face`]
//! - [`a_passkey_identity_adds_its_grant_and_only_its_grant`]
//! - [`a_signed_in_form_write_is_attributed_to_the_passkey_and_renders_its_label`]
//! - [`an_anonymous_form_write_has_no_author_and_a_form_may_not_name_one`]
//! - [`the_mechanical_door_carries_the_principal_and_the_ledger_ignores_it`]
//! - [`an_http_delete_answers_with_the_ledgers_text`]
//! - [`a_post_expecting_100_continue_is_invited_at_once`]
//! - [`a_result_column_is_never_narrower_than_its_own_word`]
//! - [`a_sample_button_is_a_toggle_the_server_renders_unpressed`]
//! - [`the_active_sample_is_cleared_by_typing_in_the_editor`]
//! - [`the_doctor_says_what_it_judged_against_on_one_line`]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod common;

use common::Authenticator;
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::{self, Passkeys};
use ikigai_gonk::{doors, quic, web};
use ikigai_store::DurableStore;
use p256::ecdsa::SigningKey;

/// One facet row as the stylesheet writes it (ledger #3193): the term, then its count, before
/// any Include and Exclude links. The term is not repeated on screen.
fn facet_row(term: &str, count: usize) -> String {
    format!("<span class='facet-term'>{term}</span> <span class='facet-count'>({count})</span>")
}

const CHROME_ACCEPT: &str =
    "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8";

struct Server {
    addr: SocketAddr,
    layout: quic::Layout,
    /// The hub behind the door, for a test that must seed what no door may write.
    hub: Arc<ikigai_core::Kernel>,
    http: Arc<ikigai_core::Kernel>,
    _config: tempfile::TempDir,
}

impl Server {
    fn start() -> Server {
        Server::start_with_rules(ikigai_gonk::rules::DEFAULT_RULES)
    }

    /// A server whose render rules are `rules` rather than the shipped table — what a
    /// deployment gets by dropping its own `gonk/render-rules.ttl` beside `grants.json`.
    fn start_with_rules(rules: &str) -> Server {
        Server::start_configured(rules, grants_for("default", Authority::Write).unwrap())
    }

    /// A server whose ANONYMOUS loopback caller holds `anonymous` — empty, for a caller that
    /// may read no ledger. (A rebound `Host` used to be that caller; since ledger #864 it is
    /// refused outright, so it holds nothing to render a page with.)
    fn start_configured(rules: &str, anonymous: Vec<String>) -> Server {
        Server::start_with_roots(rules, anonymous, Vec::new())
    }

    /// [`Server::start_configured`] with browse ROOT NAMES configured: the header's entry
    /// points are computed from them. No browse family is mounted behind them.
    fn start_with_roots(rules: &str, anonymous: Vec<String>, browse_roots: Vec<String>) -> Server {
        Self::start_with_ledgers(rules, anonymous, browse_roots, &["default"])
    }

    fn start_with_ledgers(
        rules: &str,
        anonymous: Vec<String>,
        browse_roots: Vec<String>,
        ledgers: &[&str],
    ) -> Server {
        Self::start_with_lifecycles(rules, anonymous, browse_roots, ledgers, Default::default())
    }

    fn start_with_lifecycles(
        rules: &str,
        anonymous: Vec<String>,
        browse_roots: Vec<String>,
        ledgers: &[&str],
        lifecycles: ikigai_ledger::Lifecycles,
    ) -> Server {
        Self::start_with_projects(
            rules,
            anonymous,
            browse_roots,
            ledgers,
            lifecycles,
            Default::default(),
        )
    }

    fn start_with_projects(
        rules: &str,
        anonymous: Vec<String>,
        browse_roots: Vec<String>,
        ledgers: &[&str],
        lifecycles: ikigai_ledger::Lifecycles,
        projects: ikigai_gonk::projects::Projects,
    ) -> Server {
        Self::start_with_display(
            rules,
            anonymous,
            browse_roots,
            ledgers,
            lifecycles,
            projects,
            Default::default(),
        )
    }

    fn start_with_display(
        rules: &str,
        anonymous: Vec<String>,
        browse_roots: Vec<String>,
        ledgers: &[&str],
        lifecycles: ikigai_ledger::Lifecycles,
        projects: ikigai_gonk::projects::Projects,
        display: ikigai_gonk::display::Rules,
    ) -> Server {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let config = tempfile::tempdir().unwrap();
        let layout = quic::Layout::in_config_home(config.path());
        let hub = Arc::new(
            ikigai_gonk::compose_serving_with_lifecycles(
                DurableStore::in_memory().unwrap(),
                None,
                Vec::new(),
                Vec::new(),
                None,
                None,
                None,
                None,
                lifecycles,
            )
            .0,
        );
        let passkeys = Arc::new(Passkeys::new(layout.clone(), addr.port()));
        let face = Arc::new(web::Web {
            hub: Arc::clone(&hub),
            ledgers: ledgers.iter().map(|name| name.to_string()).collect(),
            browse_roots: browse_roots.into(),
            passkeys: Arc::clone(&passkeys),
            rules: rules.into(),
            queue: ikigai_gonk::config::QueuePolicy::default(),
            epochs: None,
            holder_aliases: Default::default(),
            display,
            page_assets: Default::default(),
            projects,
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
        let http_for_test = Arc::clone(&http);
        std::thread::spawn(move || {
            runtime.block_on(ikigai_web::serve_with_listener(
                http,
                doors::http_cap(door.clone()),
                listener,
                doors::edge_config(door),
            ))
        });
        Server {
            addr,
            layout,
            hub,
            http: http_for_test,
            _config: config,
        }
    }

    fn origin(&self) -> String {
        format!("http://localhost:{}", self.addr.port())
    }

    fn raw(&self, method: &str, path: &str, headers: &[(&str, String)], body: &str) -> Response {
        let mut stream = TcpStream::connect(self.addr).expect("connect");
        let mut head = format!("{method} {path} HTTP/1.1\r\n");
        let has_host = headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host"));
        if !has_host {
            head.push_str(&format!("Host: localhost:{}\r\n", self.addr.port()));
        }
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
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        Response::parse(&response)
    }

    /// A browser navigation.
    fn page(&self, path: &str, cookie: Option<&str>) -> Response {
        let mut headers = vec![
            ("Accept", CHROME_ACCEPT.to_string()),
            ("Sec-Fetch-Site", "none".to_string()),
        ];
        if let Some(cookie) = cookie {
            headers.push(("Cookie", format!("{}={cookie}", identity::SESSION_COOKIE)));
        }
        self.raw("GET", path, &headers, "")
    }

    /// An htmx form post from this origin.
    fn form(&self, fields: &[(&str, &str)], cookie: Option<&str>) -> Response {
        let body = fields
            .iter()
            .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        let mut headers = vec![
            ("Accept", "*/*".to_string()),
            ("Origin", self.origin()),
            ("Sec-Fetch-Site", "same-origin".to_string()),
            ("HX-Request", "true".to_string()),
            (
                "Content-Type",
                "application/x-www-form-urlencoded".to_string(),
            ),
        ];
        if let Some(cookie) = cookie {
            headers.push(("Cookie", format!("{}={cookie}", identity::SESSION_COOKIE)));
        }
        self.raw("POST", "/act", &headers, &body)
    }

    /// A same-origin JSON post, as gonk.js makes one.
    fn json(&self, path: &str, body: &str) -> Response {
        self.raw(
            "POST",
            path,
            &[
                ("Accept", "application/json".to_string()),
                ("Content-Type", "application/json".to_string()),
                ("Origin", self.origin()),
                ("Sec-Fetch-Site", "same-origin".to_string()),
            ],
            body,
        )
    }

    /// A passkey step as the page sends it: the session in the cookie, no body (ledger #4543:
    /// over HTTP a body names no token).
    fn json_as(&self, path: &str, token: &str) -> Response {
        self.raw(
            "POST",
            path,
            &[
                ("Accept", "application/json".to_string()),
                ("Content-Type", "application/json".to_string()),
                ("Origin", self.origin()),
                ("Sec-Fetch-Site", "same-origin".to_string()),
                ("Cookie", format!("{}={token}", identity::SESSION_COOKIE)),
            ],
            "",
        )
    }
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
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}\n\n{}", self.head, self.body)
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

/// The first `urn:iki:ledger:default:item:{id}` in `text`, as `(iri, id)`.
fn first_item(text: &str) -> (String, String) {
    let at = text
        .find("urn:iki:ledger:default:item:")
        .unwrap_or_else(|| panic!("no item IRI in: {text}"));
    let id: String = text[at + "urn:iki:ledger:default:item:".len()..]
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    (format!("urn:iki:ledger:default:item:{id}"), id)
}

fn file(server: &Server, content: &str) -> (String, String) {
    let filed = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "append"),
            ("_then", "items"),
            ("content", content),
        ],
        None,
    );
    assert_eq!(filed.status, 200, "{filed:?}");
    first_item(&filed.body)
}

#[test]
fn ledger_label_filters_use_the_ledgers_count_and_listing() {
    let server = Server::start();
    let mut filed = Vec::new();
    for (title, labels) in [
        ("Matching queue", "needs-person,book:ikigai"),
        ("Other queue", "decide"),
        ("Excluded queue", "needs-person,book:ikigai,blocked"),
        ("Closed queue", "needs-person,book:ikigai"),
        ("Matching elsewhere", "needs-person"),
        ("Encoded queue", ""),
    ] {
        let response = server.form(
            &[
                ("_ledger", "default"),
                ("_action", "append"),
                ("_then", "items"),
                ("content", title),
                ("labels", labels),
            ],
            None,
        );
        assert_eq!(response.status, 200, "{response:?}");
        assert!(
            response
                .body
                .contains("name='limit' type='hidden' value='50'"),
            "a form response without an explicit limit still has a valid search form: {response:?}"
        );
        filed.push(first_item(&response.body));
    }
    // Seed a pre-0.21.0 label directly: the write grammar now refuses these characters,
    // but stored labels must still survive URL and HTML escaping in filters and listings.
    let term = "c++ & café/?#%=yes";
    load(
        &server,
        "urn:iki:ledger:graph:default",
        &format!(
            "<{}> <https://ikigai-rs.dev/ns/ledger#label> {} .",
            filed[5].0,
            serde_json::to_string(term).unwrap()
        ),
    );
    let closed = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "close"),
            ("_then", "items"),
            ("item", &filed[3].0),
        ],
        None,
    );
    assert_eq!(closed.status, 200, "{closed:?}");

    for (filter, titles) in [
        (
            "labels=needs-person",
            vec!["Matching queue", "Excluded queue", "Matching elsewhere"],
        ),
        ("without=needs-person", vec!["Other queue", "Encoded queue"]),
        (
            "labels=needs-person,book%3Aikigai&without=blocked&text=queue",
            vec!["Matching queue"],
        ),
        (
            "status=closed&labels=needs-person&without=blocked&text=queue",
            vec!["Closed queue"],
        ),
        (
            "status=all&labels=needs-person&without=blocked&text=queue",
            vec!["Matching queue", "Closed queue"],
        ),
        ("labels=missing", vec![]),
        ("labels=needs-person&without=needs-person", vec![]),
    ] {
        let count = server.raw(
            "GET",
            &format!("/iki/ledger/count?as=application%2Fjson&{filter}"),
            &[("Accept", "application/json".into())],
            "",
        );
        assert_eq!(count.status, 200, "{count:?}");
        let count: serde_json::Value = serde_json::from_str(&count.body).unwrap();
        assert_eq!(count["total"], titles.len(), "{filter}");
        // Facets mirror the ledger's filter even though they run as one grouped query.
        // These items all have unset priority, so that bucket equals the ledger total.
        let facets = server.page(&format!("/l/default/facet?{filter}"), None);
        assert_eq!(facets.status, 200, "{facets:?}");
        if titles.is_empty() {
            assert!(
                facets.body.contains("No labels or priorities match."),
                "{facets:?}"
            );
        } else {
            assert!(
                facets.body.contains(&facet_row("unset", titles.len())),
                "{facets:?}"
            );
        }
        for path in ["/l/default", "/l/default/items"] {
            let page = server.page(&format!("{path}?{filter}"), None);
            assert_eq!(page.status, 200, "{page:?}");
            assert_eq!(
                page.body.matches("<li class='row ").count(),
                titles.len(),
                "{page:?}"
            );
            for title in &titles {
                assert!(page.body.contains(title), "{page:?}");
            }
            if titles.is_empty() {
                assert!(page.body.contains("No items match."), "{page:?}");
            } else {
                assert!(
                    page.body.contains(&format!(
                        "{} {} items",
                        titles.len(),
                        if filter.starts_with("status=closed") {
                            "closed"
                        } else {
                            "open"
                        }
                    )) || (filter.starts_with("status=all") && page.body.contains("2 items")),
                    "{page:?}"
                );
            }
        }
    }
    let filtered = server.page(
        "/l/default?labels=needs-person&without=absent&text=queue&limit=1",
        None,
    );
    assert!(
        filtered
            .body
            .contains("limit=2&amp;text=queue&amp;labels=needs-person&amp;without=absent"),
        "{filtered:?}"
    );
    assert!(
        filtered.body.contains(
            "status=closed&amp;labels=needs-person&amp;without=absent&amp;text=queue&amp;limit=1"
        ),
        "{filtered:?}"
    );
    // Row chips add a term to either side, preserving the other filters and resetting paging.
    assert!(filtered.body.contains("href='/l/default?status=open&amp;limit=1&amp;text=queue&amp;labels=needs-person%2Cbook%3Aikigai&amp;without=absent'"), "{filtered:?}");
    assert!(filtered.body.contains("href='/l/default?status=open&amp;limit=1&amp;text=queue&amp;labels=needs-person&amp;without=absent%2Cbook%3Aikigai'"), "{filtered:?}");
    // Active terms can be removed or moved, including an excluded term.
    for url in [
        "?status=open&amp;limit=1&amp;text=queue&amp;without=absent",
        "?status=open&amp;limit=1&amp;text=queue&amp;without=absent%2Cneeds-person",
        "?status=open&amp;limit=1&amp;text=queue&amp;labels=needs-person%2Cabsent",
    ] {
        assert!(filtered.body.contains(url), "{filtered:?}");
    }
    let encoded = ikigai_fn::html::url_segment(term);
    let all = server.page("/l/default", None);
    assert!(
        all.body.contains(&format!(
            "href='/l/default?status=open&amp;limit=50&amp;labels={encoded}'"
        )),
        "{all:?}"
    );
    let encoded_page = server.page(&format!("/l/default?labels={encoded}"), None);
    assert_eq!(encoded_page.status, 200, "{encoded_page:?}");
    assert!(
        encoded_page.body.contains("Encoded queue"),
        "{encoded_page:?}"
    );
    assert_eq!(
        encoded_page.body.matches("<li class='row ").count(),
        1,
        "{encoded_page:?}"
    );
    assert!(
        encoded_page.body.contains("value='c++ &amp; café/?#%=yes'"),
        "{encoded_page:?}"
    );
    let closed = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "close"),
            ("_then", "items"),
            ("item", &filed[0].0),
            ("_labels", "needs-person,book:ikigai"),
            ("_without", "blocked"),
            ("_text", "queue"),
            ("_limit", "1"),
        ],
        None,
    );
    assert_eq!(closed.status, 200, "{closed:?}");
    assert!(closed.body.contains("No items match."), "{closed:?}");
    assert!(
        closed.body.contains("value='needs-person,book:ikigai'"),
        "{closed:?}"
    );
    assert!(closed.body.contains("value='blocked'"), "{closed:?}");
    assert!(closed.body.contains("value='queue'"), "{closed:?}");
}

#[test]
fn ledger_label_filters_do_not_widen_the_viewers_capability() {
    for grants in [Vec::new(), vec!["urn:cap:ledger:read:default".to_string()]] {
        let server = Server::start_configured(ikigai_gonk::rules::DEFAULT_RULES, grants);
        for path in [
            "/l/default?labels=private",
            "/l/default/items?without=private",
            "/l/default/facet?labels=private",
        ] {
            let response = server.page(path, None);
            assert_eq!(response.status, 403, "{response:?}");
        }
    }
}

#[test]
fn listing_facets_count_the_whole_match_without_blocking_the_list() {
    let server = Server::start();
    for (title, labels, priority) in [
        ("Matching first", "team,shared", "1"),
        ("Matching second", "team,shared,extra", "2"),
        ("Matching blocked", "team,blocked", "1"),
        ("Other", "other", "0"),
    ] {
        assert_eq!(
            server
                .form(
                    &[
                        ("_ledger", "default"),
                        ("_action", "append"),
                        ("_then", "items"),
                        ("content", title),
                        ("labels", labels),
                        ("priority", priority),
                    ],
                    None
                )
                .status,
            200
        );
    }
    let filter = "status=open&labels=team&without=blocked&text=Matching&limit=1";
    let page = server.page(&format!("/l/default?{filter}"), None);
    assert_eq!(page.status, 200, "{page:?}");
    assert!(
        page.body.contains("id='listing-facet'"),
        "missing independent facet load: {page:?}"
    );
    assert!(
        !page.body.contains(&facet_row("shared", 2)),
        "counts must load separately"
    );
    let start = Instant::now();
    let facets = server.page(&format!("/l/default/facet?{filter}"), None);
    eprintln!("facet HTTP request: {:?}", start.elapsed());
    assert_eq!(facets.status, 200, "{facets:?}");
    assert!(facets.body.contains(&facet_row("shared", 2)), "{facets:?}");
    assert!(facets.body.contains(&facet_row("extra", 1)), "{facets:?}");
    assert!(facets.body.contains(&facet_row("p1", 1)), "{facets:?}");
    assert!(facets.body.contains(&facet_row("p2", 1)), "{facets:?}");
    assert!(
        !facets.body.contains("class='facet-term'>other<"),
        "{facets:?}"
    );
    assert!(
        !facets.body.contains("class='facet-term'>blocked<"),
        "{facets:?}"
    );
    assert!(facets.body.contains("labels=team%2Cshared"), "{facets:?}");
    assert!(
        facets.body.contains("without=blocked%2Cshared"),
        "{facets:?}"
    );
}

#[test]
fn priority_counts_stay_text_while_the_list_filters_through_ledger_resources() {
    use ikigai_core::{Capability, Iri, Request, Verb};
    let server = Server::start();
    seed(&server);
    let trace = Arc::new(FacetTrace::default());
    server.hub.set_tracer(trace.clone());
    for resource in [
        "urn:iki:gonk:page:ledger:default",
        "urn:iki:gonk:fragment:items:default",
    ] {
        let mut request = Request::new(Verb::Source, Iri::parse(resource).unwrap());
        for (name, value) in [
            ("status", "open"),
            ("labels", "repo:ikigai-gonk"),
            ("without", "absent"),
            ("text", "Refuse"),
            ("priority", "1"),
        ] {
            request =
                request.with_arg(name, ikigai_core::ArgRef::Inline(value.as_bytes().to_vec()));
        }
        let response = futures::executor::block_on(server.http.issue_traced(
            request,
            &Capability::scoped(grants_for("default", Authority::Read).unwrap()),
            Arc::new(FacetTrace::default()),
        ))
        .unwrap();
        let body = String::from_utf8_lossy(&response.bytes);
        assert!(
            body.contains("<label for='search-priority'>Priority (any may match)</label>"),
            "{body}"
        );
        assert!(
            body.contains("id='search-priority' name='priority' type='text' value='1'"),
            "{body}"
        );
        let events = std::mem::take(&mut *trace.0.lock().unwrap());
        for suffix in ["count", "items"] {
            assert!(
                events
                    .iter()
                    .any(|e| e.target == format!("urn:iki:ledger:default:{suffix}")),
                "missing ledger {suffix}: {events:?}"
            );
        }
        assert!(
            !events
                .iter()
                .any(|e| e.target == "urn:iki:store:graph-construct"),
            "list bypassed ledger: {events:?}"
        );
    }
    server.hub.clear_tracer();
    let facets = server.page("/l/default/facet?labels=repo:ikigai-gonk", None);
    assert!(facets.body.contains(&facet_row("p1", 2)), "{facets:?}");
    assert!(
        !facets.body.contains("priority="),
        "priority link remains: {facets:?}"
    );
    assert!(
        !facets.body.contains("<span class='sr-only'> label p"),
        "{facets:?}"
    );
}

#[test]
fn facets_respect_grants_named_ledgers_empty_matches_and_escaped_terms() {
    let server = Server::start_with_ledgers(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants_for("default", Authority::Read).unwrap(),
        Vec::new(),
        &["default", "private"],
    );
    let ttl = r#"@prefix l: <https://ikigai-rs.dev/ns/ledger#> .
        @prefix d: <http://purl.org/dc/terms/> .
        <urn:facet:one> a l:Item; l:number 1; d:title "Café <script>"; l:status l:open;
          l:label "team", "c++ & café/?#%=yes" .
        <urn:facet:two> a l:Item; l:number 2; d:title "Closed"; l:status l:closed;
          l:label "team", "closed-only"; l:priority 0 .
        <urn:facet:three> a l:Item; l:number 3; d:title "Unlabeled priority";
          l:status l:open; l:priority 2 .
        <urn:facet:four> a l:Item; l:number 4; d:title "Unlabeled unset";
          l:status l:open ."#;
    load(&server, "urn:iki:ledger:graph:default", ttl);
    load(
        &server,
        "urn:iki:ledger:graph:private",
        &ttl.replace("team", "private-label"),
    );
    let response = server.page(
        "/l/default/facet?labels=team&without=closed-only&text=caf%C3%A9",
        None,
    );
    assert_eq!(response.status, 200, "{response:?}");
    assert!(
        response
            .body
            .contains(&facet_row("c++ &amp; café/?#%=yes", 1)),
        "{response:?}"
    );
    assert!(
        response.body.contains(&facet_row("unset", 1)),
        "{response:?}"
    );
    assert!(
        response
            .body
            .contains("team%2Cc%2B%2B%20%26%20caf%C3%A9%2F%3F%23%25%3Dyes"),
        "{response:?}"
    );
    assert!(!response.body.contains("private-label"));
    for path in ["/l/private/facet", "/l/missing/facet"] {
        assert_eq!(server.page(path, None).status, 403, "{path}");
    }
    let unlabeled = server.page("/l/default/facet?text=Unlabeled", None);
    assert_eq!(unlabeled.status, 200, "{unlabeled:?}");
    assert!(
        unlabeled.body.contains(&facet_row("unset", 1)),
        "{unlabeled:?}"
    );
    assert!(
        unlabeled.body.contains(&facet_row("p2", 1)),
        "{unlabeled:?}"
    );
    let closed = server.page("/l/default/facet?status=closed&labels=team", None);
    assert_eq!(closed.status, 200, "{closed:?}");
    assert!(
        closed.body.contains(&facet_row("closed-only", 1)),
        "{closed:?}"
    );
    let all = server.page("/l/default/facet?status=all&labels=team", None);
    assert!(all.body.contains(&facet_row("team", 2)), "{all:?}");
    for filter in [
        "labels=team&without=team",
        "labels=missing",
        "text=%22%7D%20UNION%20%7B%3Fs%20%3Fp%20%3Fo",
    ] {
        let empty = server.page(&format!("/l/default/facet?{filter}"), None);
        assert_eq!(empty.status, 200, "{empty:?}");
        assert!(
            empty.body.contains("No labels or priorities match."),
            "{empty:?}"
        );
    }
    let page = server.page("/l/default/facet?page=true", None);
    assert_eq!(page.status, 200, "{page:?}");
    assert!(
        page.body.contains("<h1>Labels and priority counts</h1>"),
        "{page:?}"
    );
}

#[derive(Default)]
struct FacetTrace(std::sync::Mutex<Vec<ikigai_core::TraceEvent>>);

impl ikigai_core::Tracer for FacetTrace {
    fn record(&self, event: ikigai_core::TraceEvent) {
        self.0.lock().unwrap().push(event);
    }
}

/// Two grouped reads, labels and priorities (ledger #4140; one crossed read before it).
#[test]
fn facets_issue_two_grouped_store_reads_and_no_item_reads() {
    use ikigai_core::{Capability, Iri, Request, Verb};
    let server = Server::start();
    load(
        &server,
        "urn:iki:ledger:graph:default",
        r#"
        @prefix l: <https://ikigai-rs.dev/ns/ledger#> .
        @prefix d: <http://purl.org/dc/terms/> .
        <urn:facet:one> a l:Item; l:number 1; d:title "One"; l:status l:open;
          l:label "a", "b", "c"; l:priority 1 ."#,
    );
    let trace = Arc::new(FacetTrace::default());
    server.hub.set_tracer(trace.clone());
    let response = futures::executor::block_on(server.http.issue_traced(
        Request::new(
            Verb::Source,
            Iri::parse("urn:iki:gonk:fragment:facet:ledger:default").unwrap(),
        ),
        &Capability::scoped(grants_for("default", Authority::Read).unwrap()),
        Arc::new(FacetTrace::default()),
    ))
    .unwrap();
    server.hub.clear_tracer();
    assert!(String::from_utf8_lossy(&response.bytes).contains(&facet_row("p1", 1)));
    let events = trace.0.lock().unwrap();
    let reads: Vec<_> = events
        .iter()
        .filter(|e| e.target.starts_with("urn:iki:store:"))
        .collect();
    assert_eq!(reads.len(), 2, "{reads:?}");
    assert!(
        reads
            .iter()
            .all(|r| r.target == "urn:iki:store:graph-select"),
        "{reads:?}"
    );
    assert!(
        events
            .iter()
            .all(|e| !e.target.starts_with("urn:iki:ledger:")),
        "{events:?}"
    );
}

/// Repeatable cost measurement, deliberately outside the ordinary test gate.
#[test]
#[ignore = "whole-match facet cost measurement: run with --ignored --nocapture"]
fn measure_listing_facets_3193() {
    for size in [100, 1000, 5000] {
        let server = Server::start();
        let mut ttl = String::from("@prefix l: <https://ikigai-rs.dev/ns/ledger#> . @prefix d: <http://purl.org/dc/terms/> .\n");
        for n in 0..size {
            ttl.push_str(&format!(
                "<urn:facet-cost:{n}> a l:Item; l:number {n}; d:title \"Item {n}\"; \
                 l:status l:open; l:priority {}; l:label \"team\", \"bucket:{}\"; \
                 d:created \"2026-11-06T00:00:00Z\"; d:modified \"2026-11-06T00:00:00Z\" .\n",
                n % 5,
                n % 50
            ));
        }
        load(&server, "urn:iki:ledger:graph:default", &ttl);
        // This feature starts after a list was drawn: stylesheet initialization and the
        // ordinary list's reads have already happened. Keep them outside the facet time.
        assert_eq!(server.page("/l/default?limit=1", None).status, 200);
        for (kind, query) in [
            ("all", ""),
            ("narrow", "?labels=team,bucket:1&without=absent&text=Item"),
        ] {
            for pass in 0..2 {
                let start = Instant::now();
                let response = server.page(&format!("/l/default/facet{query}"), None);
                let elapsed = start.elapsed();
                assert_eq!(response.status, 200, "{response:?}");
                assert!(
                    response.body.contains("class='facet-term'>team<"),
                    "{response:?}"
                );
                eprintln!(
                    "facet: items={size}, filter={kind}, pass={pass}, HTTP+render={elapsed:?}"
                );
            }
        }
    }
}

/// ★ **A listing renders a BOUNDED number of rows and says so.** `xrust` costs ~6–15 ms per
/// row and the cost per row GROWS with the set, so 410 rows measured 6.5 s on the live
/// server — a page whose slowness reads as an outage (ledger #443). The bound is only half
/// of it: a page that silently showed its first fifty would repeat the defect ledger #419
/// records on the text face, where a page's length is reported as a total.
#[test]
fn a_listing_renders_a_bounded_number_of_rows_and_says_what_it_left_out() {
    let server = Server::start();
    for n in 1..=6 {
        file(&server, &format!("Item number {n}"));
    }

    let three = server.page("/l/default?limit=3", None);
    assert_eq!(three.status, 200, "{three:?}");
    assert_eq!(
        three.body.matches("<li class='row open'>").count(),
        3,
        "three rows, not six: {three:?}"
    );
    assert!(
        three
            .body
            .contains("showing the 3 most recently updated of 6 open items"),
        "the page says what it rendered and out of what: {three:?}"
    );
    // The NEWEST three, which is the order the stylesheet sorts in — not an arbitrary three.
    assert!(
        three.body.contains("Item number 6")
            && three.body.contains("Item number 4")
            && !three.body.contains("Item number 3"),
        "{three:?}"
    );
    assert!(
        three.body.contains(">Show 6</a>")
            && three
                .body
                .contains("href='/l/default?status=open&amp;limit=6'"),
        "and offers the rest: {three:?}"
    );

    let all = server.page("/l/default?limit=all", None);
    assert_eq!(
        all.body.matches("<li class='row open'>").count(),
        6,
        "{all:?}"
    );
    assert!(
        all.body.contains("6 open items") && !all.body.contains("Show 6"),
        "nothing is left out, so nothing is offered: {all:?}"
    );

    // A search narrows the total the page reports, and the link carries the search on.
    let searched = server.page("/l/default?limit=1&text=number", None);
    assert!(
        searched
            .body
            .contains("showing the 1 most recently updated of 6 open items")
            && searched.body.contains("limit=6&amp;text=number"),
        "{searched:?}"
    );

    let refused = server.page("/l/default?limit=none", None);
    assert_eq!(refused.status, 400, "{refused:?}");
    assert!(
        refused
            .body
            .contains("`none` is not a positive number of rows"),
        "{refused:?}"
    );

    // ★ Ledger #480: a count past the cap is the queue page's rule too — drawn at the cap,
    // never refused, and the page says what it drew. (The clause naming the cap when it is
    // what stopped the page is pinned in `ikigai_gonk::rows`; six items never reach it.)
    let past = server.page(
        &format!("/l/default?limit={}", ikigai_gonk::rows::MAX_ROWS + 500),
        None,
    );
    assert_eq!(past.status, 200, "{past:?}");
    assert!(
        past.body.matches("<li class='row open'>").count() == 6
            && past.body.contains("6 open items"),
        "{past:?}"
    );

    // ★ Ledger #419, gonk's half: the page reads only the rows it draws, from `offset=`, and
    // states the ledger's own total — so every item is reachable a page at a time, and the
    // count is never a floor of what one read held.
    let second = server.page("/l/default?limit=2&offset=2", None);
    assert_eq!(second.status, 200, "{second:?}");
    assert_eq!(
        second.body.matches("<li class='row open'>").count(),
        2,
        "{second:?}"
    );
    assert!(
        second.body.contains("Item number 4")
            && second.body.contains("Item number 3")
            && !second.body.contains("Item number 5")
            && !second.body.contains("Item number 2"),
        "the third and fourth most recently updated: {second:?}"
    );
    assert!(
        second
            .body
            .contains("showing 3–4 of 6 open items, most recently updated first"),
        "{second:?}"
    );
    assert!(
        second
            .body
            .contains("href='/l/default?status=open&amp;limit=4&amp;offset=2'"),
        "it can grow to the four that remain from its start: {second:?}"
    );
    for (bad, says) in [
        (
            "offset=6",
            "offset=6 is past the last of the 6 matching item(s)",
        ),
        ("offset=ten", "`ten` is not a number of items to skip"),
    ] {
        let refused = server.page(&format!("/l/default?{bad}"), None);
        assert_eq!(refused.status, 400, "{bad}: {refused:?}");
        assert!(refused.body.contains(says), "{bad}: {refused:?}");
    }
}

#[test]
fn a_browser_gets_html_pages_and_a_readable_404() {
    let server = Server::start();
    for path in ["/", "/l/default", "/sparql"] {
        let page = server.page(path, None);
        assert_eq!(page.status, 200, "{path}: {page:?}");
        assert!(page.head.contains("text/html"), "{path}: {page:?}");
        assert!(page.body.starts_with("<!DOCTYPE html>"), "{path}: {page:?}");
        // ★ The HTML serialization, not XML's: a self-closed script would swallow the page.
        // (xrust writes attributes in name order, so nothing here depends on their order.)
        assert!(
            page.body.contains("src='/static/htmx.min.js'></script>"),
            "{path}: {page:?}"
        );
        for tag in ["script", "textarea", "div", "section", "ol", "select"] {
            let self_closed = page
                .body
                .split(&format!("<{tag}"))
                .skip(1)
                .any(|rest| rest.split('>').next().unwrap_or("").ends_with('/'));
            assert!(!self_closed, "{path}: a <{tag}> was self-closed: {page:?}");
        }
    }
    let home = server.page("/", None);
    assert!(home.body.contains("No items match."), "{home:?}");
    assert!(
        home.body.contains("File an item"),
        "anonymous loopback may write: {home:?}"
    );
    let fragment = server.page("/l/default/items?status=closed", None);
    assert_eq!(fragment.status, 200, "{fragment:?}");
    assert!(
        fragment
            .body
            .starts_with("<section class='ledger' data-rev-at='")
            && fragment
                .body
                .contains("data-rev-src='/l/default/rev' id='ledger'>"),
        "a fragment is the section alone, no page around it: {fragment:?}"
    );
    for asset in [
        "gonk.css",
        "gonk.js",
        "htmx.min.js",
        "proof.js",
        "workspace.js",
    ] {
        let got = server.raw("GET", &format!("/static/{asset}"), &[], "");
        assert_eq!(got.status, 200, "{asset}: {got:?}");
    }

    // ★ The hub's finding: an unrouted path was a 500 echoing the resolver. It is a 404, and
    // since ledger #3 it is the LIBRARY's 404 — gonk's own catch-all is gone, so this is the
    // pin that `ikigai-web` still maps the kernel's `Unresolved` to 404 and not to 500. The
    // body is the kernel's sentence, naming the IRI the path became.
    for (path, iri) in [
        ("/favicon.ico", "urn:favicon.ico"),
        ("/no/such/page", "urn:no:such:page"),
    ] {
        let missing = server.page(path, None);
        assert_eq!(missing.status, 404, "{path}: {missing:?}");
        assert!(
            missing
                .body
                .contains(&format!("no endpoint resolved for {iri}")),
            "{missing:?}"
        );
    }
    // Every verb, not only a read: a write or a delete to a name nothing binds is a 404 too,
    // never a 500 and never a `204` from the DELETE tombstone path (which answers only a
    // bound endpoint's `NotFound`).
    for method in ["POST", "DELETE"] {
        let missing = server.raw(method, "/no/such/page", &[], "");
        assert_eq!(missing.status, 404, "{method}: {missing:?}");
    }
    let missing_item = server.page("/l/default/item/0000000000zzzzzz", None);
    assert_eq!(missing_item.status, 404, "{missing_item:?}");
}

/// ★ **A hostile ledger link is refused and never resolved: at the edge when it carries a
/// delimiter, at the page when it is merely not a ledger name.**
///
/// `rules` escapes a ledger name with `ikigai_fn::html::url_segment` before it goes into a
/// link, so a hostile name `../../etc` becomes `/l/..%2F..%2Fetc/item/244` (pinned in
/// `rules`'s own unit test). Where that link is refused has moved with `ikigai-web` twice:
///
/// - Through 0.1.29 the decoder turned `%2F` back into a separator, the path had six segments,
///   no route matched, and the mechanical mapping answered.
/// - From 0.1.30 an encoded slash is data inside its segment (RFC 3986 §2.2), so the path had
///   FOUR segments and matched `/l/{ledger}/item/{id}` with the ledger `../../etc`; what
///   refused it was the page, through `Ledger::parse`.
/// - From 0.1.37 (ledger #740) a route variable is STRICT: `{ledger}` refuses a decoded value
///   carrying any of `: / ? # [ ] @` with a FINAL `400` that names the variable, so neither a
///   later route nor the mechanical mapping answers, and the page never sees the name.
///
/// So this pins two refusals, on every page shape that takes a `{ledger}`: a name carrying a
/// delimiter (`..%2F..%2Fetc`, `default%2F`) is refused at the EDGE, and a name that is only
/// wrong by the ledger's own rule (`Default`: lowercase letters, digits, `-` and `_`) still
/// reaches the page and is refused THERE. Both are a `400` naming the rule, and neither reads
/// anything.
///
/// A `:` is pinned beside the slash because it is the character that could re-split the page
/// IRI, `urn:iki:gonk:page:item:{ledger}:{id}`. Through 0.1.36 it was not refused: the template
/// bound `{ledger}` to the colon-free run before the first `:`, so `default%3Aitem%3A1` read as
/// the ledger `default` with the item id `item:1:1` and answered `404`. That could not reach
/// another ledger, but it resolved a name the link never spelled. Strict `{ledger}` closes the
/// re-split at the edge, and `{id}` is strict the same way.
#[test]
fn a_hostile_ledger_link_is_refused_never_resolved() {
    let server = Server::start();
    let item = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "append"),
            ("content", "the one real item"),
        ],
        None,
    );
    assert_eq!(item.status, 200, "{item:?}");

    let pages = |name: &str| {
        [
            format!("/l/{name}"),
            format!("/l/{name}/items"),
            format!("/l/{name}/item/1"),
            format!("/l/{name}/item/1/card"),
        ]
    };

    // What the renderer emits for a hostile ledger name — the exact href `rules` pins — and
    // the other delimiter-carrying spellings: refused by the edge, before any page runs.
    let hostile = ikigai_fn::html::url_segment("../../etc");
    assert_eq!(hostile, "..%2F..%2Fetc");
    let colon = ikigai_fn::html::url_segment("default:item:1");
    assert_eq!(colon, "default%3Aitem%3A1");
    for (name, delim) in [
        (hostile.as_str(), '/'),
        ("default%2F", '/'),
        (colon.as_str(), ':'),
    ] {
        for path in pages(name) {
            let got = server.page(&path, None);
            assert_eq!(got.status, 400, "{path}: {got:?}");
            // A browser's refusal is the door's minimal HTML page since ikigai-web 0.1.63
            // (ledger #117), its sentence escaped: the same words, through the shared escaper.
            assert!(
                got.body.contains(&ikigai_fn::html::html_text(&format!(
                    "route variable {{ledger}} cannot carry '{delim}'"
                ))),
                "refused at the edge, naming the variable: {path}: {got:?}"
            );
            assert!(
                !got.body.contains("is not a ledger name"),
                "{path}: {got:?}"
            );
            assert!(!got.body.contains("the one real item"), "{path}: {got:?}");
        }
    }
    let got = server.page("/l/default/item/1%3A1", None);
    assert_eq!(got.status, 400, "{got:?}");
    assert!(
        got.body.contains(&ikigai_fn::html::html_text(
            "route variable {id} cannot carry ':'"
        )),
        "{got:?}"
    );

    // A name with no delimiter in it passes the edge, and the page refuses it by the
    // ledger's own rule.
    for path in pages("Default") {
        let got = server.page(&path, None);
        assert_eq!(got.status, 400, "{path}: {got:?}");
        assert!(got.body.contains("is not a ledger name"), "{path}: {got:?}");
        assert!(!got.body.contains("the one real item"), "{path}: {got:?}");
    }

    // …and the edge refuses a malformed escape before gonk sees the request at all.
    for path in ["/l/%zz/item/1", "/l/default/item/%", "/l/%E9/item/1"] {
        let got = server.page(path, None);
        assert_eq!(got.status, 400, "{path}: {got:?}");
    }
}

#[test]
fn a_person_files_edits_comments_and_closes_through_forms() {
    let server = Server::start();
    let (iri, id) = file(
        &server,
        "Wire gonk <into> the cli\n\nIt needs a README & tests.",
    );
    let listing = server.page("/", None);
    assert!(
        listing.body.contains("Wire gonk &lt;into&gt; the cli"),
        "a title is escaped, not interpreted: {listing:?}"
    );

    let item = server.page(&format!("/l/default/item/{id}"), None);
    assert_eq!(item.status, 200, "{item:?}");
    assert!(
        item.body.contains("It needs a README &amp; tests."),
        "{item:?}"
    );
    assert!(item.body.contains("Work on it"), "{item:?}");
    assert!(
        !item.body.contains("id='delete-title'") && !item.body.contains("id='purge-title'"),
        "an anonymous caller holds neither delete nor purge, so neither is offered: {item:?}"
    );

    let edited = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "item"),
            ("_id", &id),
            ("_then", "card"),
            ("content", "Wire gonk into the cli\n\nRenamed body."),
            ("priority", "1"),
        ],
        None,
    );
    assert_eq!(edited.status, 200, "{edited:?}");
    assert!(
        edited.body.starts_with("<article class='item-page' "),
        "{edited:?}"
    );
    // Ledger #5265: the card carries the token it was drawn at, which web/gonk.js polls from.
    assert!(
        edited
            .body
            .split('>')
            .next()
            .unwrap()
            .contains(" id='item'")
            && edited.body.contains("data-rev-src='/l/default/rev'"),
        "{edited:?}"
    );
    assert!(
        edited.body.contains("Renamed body.") && edited.body.contains("p1"),
        "{edited:?}"
    );

    let commented = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "comment"),
            ("_id", &id),
            ("_then", "card"),
            ("item", &iri),
            ("content", "Looked at it."),
        ],
        None,
    );
    assert_eq!(commented.status, 200, "{commented:?}");
    assert!(commented.body.contains("Looked at it."), "{commented:?}");

    let closed = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "close"),
            ("_verb", "Sink"),
            ("_id", &id),
            ("_then", "card"),
            ("item", &iri),
            ("reason", "wontfix"),
        ],
        None,
    );
    assert_eq!(closed.status, 200, "{closed:?}");
    assert!(closed.body.contains("closed · wontfix"), "{closed:?}");
    assert!(
        closed.body.contains(">Reopen<"),
        "a closed item offers reopen: {closed:?}"
    );
    let open_list = server.page("/l/default/items", None);
    assert!(open_list.body.contains("No items match."), "{open_list:?}");
    let closed_list = server.page("/l/default/items?status=closed", None);
    assert!(
        closed_list.body.contains("Wire gonk into the cli"),
        "{closed_list:?}"
    );

    // Deleting needs the delete grant, which an anonymous caller does not hold.
    let refused = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "item"),
            ("_verb", "Delete"),
            ("_id", &id),
            ("_then", "gone"),
        ],
        None,
    );
    assert_eq!(refused.status, 403, "{refused:?}");
    assert!(
        refused.body.contains("urn:cap:ledger:delete"),
        "{refused:?}"
    );
}

/// Ledger [#1501](http://localhost:1062/l/default/item/1501): an item's page lists its
/// CHILDREN, the inbound `ledger:parent` edges ikigai-ledger 0.12.0 puts in the item's Turtle
/// face, as links into each child's page; a child's page names its parent and lists none.
#[test]
fn an_item_page_lists_its_children_as_links() {
    let server = Server::start();
    let (parent_iri, parent_id) = file(&server, "The epic");
    let mut children = Vec::new();
    for title in ["First step", "Second step"] {
        let (child_iri, child_id) = file(&server, title);
        let linked = server.form(
            &[
                ("_ledger", "default"),
                ("_action", "link"),
                ("_verb", "Sink"),
                ("_id", &child_id),
                ("_then", "card"),
                ("item", &child_iri),
                ("type", "parent"),
                ("content", &parent_iri),
            ],
            None,
        );
        assert_eq!(linked.status, 200, "{linked:?}");
        children.push(child_id);
    }
    children.sort();

    let page = server.page(&format!("/l/default/item/{parent_id}"), None);
    assert_eq!(page.status, 200, "{page:?}");
    let section = page
        .body
        .split("<section aria-labelledby='children-title' class='panel children'>")
        .nth(1)
        .unwrap_or_else(|| panic!("no Children section: {page:?}"));
    let section = &section[..section.find("</section>").expect("a closed section")];
    assert!(
        section.contains("<h2 id='children-title'>Children</h2>"),
        "{section}"
    );
    let links: Vec<&str> = section.matches("<li><a href=").collect();
    assert_eq!(links.len(), 2, "one link per child: {section}");
    let first = section
        .find(&format!(
            "<a href='/l/default/item/{}'>default {}</a>",
            children[0], children[0]
        ))
        .unwrap_or_else(|| panic!("no link to {}: {section}", children[0]));
    let second = section
        .find(&format!(
            "<a href='/l/default/item/{}'>default {}</a>",
            children[1], children[1]
        ))
        .unwrap_or_else(|| panic!("no link to {}: {section}", children[1]));
    assert!(first < second, "children in a stable order: {section}");

    // The child names its parent among its links, and has no children of its own.
    let child = server.page(&format!("/l/default/item/{}", children[0]), None);
    assert_eq!(child.status, 200, "{child:?}");
    assert!(
        child.body.contains(&format!(
            "<a class='title' href='/l/default/item/{parent_id}'>The epic<span class='sr-only'> (in default)</span></a>"
        )),
        "{child:?}"
    );
    assert!(!child.body.contains("children-title"), "{child:?}");
}

#[test]
fn a_form_can_send_only_what_the_ledger_declares() {
    let server = Server::start();
    let (iri, _) = file(&server, "A target");
    let smuggled = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "close"),
            ("item", &iri),
            ("graph", "urn:iki:ledger:graph:acme"),
        ],
        None,
    );
    assert_eq!(smuggled.status, 400, "{smuggled:?}");
    assert!(
        smuggled.body.contains("does not declare this input"),
        "{smuggled:?}"
    );
    let elsewhere = server.form(&[("_ledger", "default"), ("_action", "update")], None);
    assert_eq!(elsewhere.status, 400, "{elsewhere:?}");
    let wrong_verb = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "append"),
            ("_verb", "Delete"),
        ],
        None,
    );
    assert_eq!(wrong_verb.status, 400, "{wrong_verb:?}");
    let other_ledger = server.form(
        &[("_ledger", "acme"), ("_action", "append"), ("content", "x")],
        None,
    );
    assert_eq!(other_ledger.status, 403, "{other_ledger:?}");
}

#[test]
fn a_cross_site_write_and_a_rebound_host_get_nothing() {
    let server = Server::start();
    let body = "_ledger=default&_action=append&content=forged";
    let urlencoded = (
        "Content-Type",
        "application/x-www-form-urlencoded".to_string(),
    );
    let forged = server.raw(
        "POST",
        "/act",
        &[
            ("Origin", "https://evil.example".to_string()),
            urlencoded.clone(),
        ],
        body,
    );
    assert_eq!(forged.status, 403, "a foreign Origin: {forged:?}");
    let forged = server.raw(
        "POST",
        "/iki/ledger/append",
        &[("Sec-Fetch-Site", "cross-site".to_string())],
        "forged",
    );
    assert_eq!(
        forged.status, 403,
        "the first arc's door is covered too: {forged:?}"
    );
    let rebound = server.raw(
        "GET",
        "/iki/ledger/items",
        &[("Host", format!("evil.example:{}", server.addr.port()))],
        "",
    );
    assert_eq!(
        rebound.status, 421,
        "a rebound Host reads nothing, and is told it named another server: {rebound:?}"
    );
    // ★ Not even the page: a rebound Host is REFUSED before dispatch (ledger #864, R2, and
    // PENDING item 2). It used to be answered with an empty capability, which still served
    // every capability-free resource — this page, and the passkey ceremonies.
    let home = server.raw(
        "GET",
        "/",
        &[
            ("Host", "evil.example".to_string()),
            ("Accept", CHROME_ACCEPT.to_string()),
        ],
        "",
    );
    assert_eq!(home.status, 421, "{home:?}");
    assert!(home.body.contains("Host"), "the refusal says why: {home:?}");

    // A local process — no Origin, no Sec-Fetch-Site — is what the door was always for.
    let curl = server.raw("POST", "/iki/ledger/append", &[], "Filed by curl");
    assert_eq!(curl.status, 200, "{curl:?}");
}

/// ★ A caller who may read no ledger reads a sentence first (ledger #739): the front page's
/// notice is `web::Lacking`'s, signed-out sentence visible and free of capability IRIs, the
/// signed-in sentence and its exact grant hidden for the script to show. And a ledger page
/// refused outright — a typed 403 in plain text, with no page to carry a button — says the
/// sentence that fits the caller, signed out or signed in, then the grant (ledger #2021).
#[test]
fn a_caller_short_of_a_ledger_grant_reads_a_sentence_before_a_grant() {
    // An anonymous caller holding no ledger grant, so the front page has no ledger to show.
    let bare = Server::start_configured(ikigai_gonk::rules::DEFAULT_RULES, Vec::new());
    let home = bare.raw("GET", "/", &[("Accept", CHROME_ACCEPT.to_string())], "");
    let body = home.body.replace("&apos;", "'");
    let notice = &body[body
        .find("data-signin-notice")
        .unwrap_or_else(|| panic!("no sign-in notice: {home:?}"))..];
    let (seen, rest) = notice.split_once("</p>").expect("the signed-out paragraph");
    assert!(seen.contains("Sign in to read the ledgers."), "{seen}");
    assert!(!seen.contains("urn:cap:"), "no IRI is read first: {seen}");
    assert!(
        !body.contains("holds no grant"),
        "the old sentence is gone: {body}"
    );
    let (inside, _) = rest.split_once("</details>").expect("the grant footnote");
    assert!(
        inside.contains("class='signed-in' hidden='hidden'"),
        "{inside}"
    );
    assert!(
        inside.contains("Your passkey's grant doesn't include any ledger."),
        "{inside}"
    );
    assert!(
        inside.contains("<code>urn:cap:ledger:read:&lt;ledger&gt;</code>"),
        "{inside}"
    );

    // A ledger this browser's grant does not name: the typed refusal, which the door writes
    // as its minimal HTML error page to a browser (ikigai-web 0.1.63+, ledger #117: a `main`
    // landmark, an `h1` naming the status, the sentence escaped in one `p`; through 0.1.62 it
    // was the sentence as `text/plain`). (Past the page's floor, `urn:cap:ledger:read:*`, which
    // the default anonymous grant satisfies.)
    let server = Server::start();
    let refused = server.page("/l/acme", None);
    assert_eq!(refused.status, 403, "{refused:?}");
    assert!(
        refused.body.starts_with("<!DOCTYPE html>"),
        "a browser gets a page: {refused:?}"
    );
    let (_, paragraph) = refused
        .body
        .split_once("<p>")
        .expect("the sentence is the page's one paragraph");
    let paragraph = paragraph.split("</p>").next().expect("a closed paragraph");
    let escaped = |text: &str| ikigai_fn::html::html_text(text);
    assert!(
        // `denied: ` is `ikigai-web`'s prefix for a typed refusal, not gonk's word.
        paragraph.starts_with(&escaped("denied: Sign in to read the ledger \"acme\".")),
        "{refused:?}"
    );
    // ★ Signed out, it says where the sign-in is, and nothing about being signed in (ledger
    // #2021: one sentence covering both was "not an acceptable UX").
    assert!(
        paragraph.contains(&escaped(web::SIGN_IN_WHERE)),
        "{refused:?}"
    );
    assert!(!paragraph.contains("Signed in already"), "{refused:?}");
    assert!(!paragraph.contains("grant doesn't include"), "{refused:?}");
    assert!(
        paragraph
            .lines()
            .last()
            .is_some_and(|l| l.contains("urn:cap:ledger:read:acme")),
        "the grant comes LAST: {refused:?}"
    );

    // ★ Signed in, under a grant that does not reach the ledger: the other sentence, alone.
    // Signing in again cures nothing, so nothing offers it (ledger #2021).
    let (token, _) = sign_in(
        &server,
        "reader",
        &grants_for("default", Authority::Delete).unwrap(),
    );
    let lacking = server.page("/l/acme", Some(&token));
    assert_eq!(lacking.status, 403, "the status is unchanged: {lacking:?}");
    let (_, paragraph) = lacking
        .body
        .split_once("<p>")
        .expect("the sentence is the page's one paragraph");
    let paragraph = paragraph.split("</p>").next().expect("a closed paragraph");
    assert!(
        paragraph.starts_with(&escaped(
            "denied: Your passkey's grant doesn't include the ledger \"acme\"."
        )),
        "{lacking:?}"
    );
    assert!(!paragraph.contains("Sign in"), "{lacking:?}");
    assert!(
        paragraph
            .lines()
            .last()
            .is_some_and(|l| l.contains("urn:cap:ledger:read:acme")),
        "the grant comes LAST: {lacking:?}"
    );

    // No root configured is the operator's sentence, unchanged, on both pages that say it —
    // there is nothing to sign in FOR, so no notice offers to.
    for (path, sentence) in [
        (
            "/browse",
            "no browse root configured (`gonk.browse.root`), so there is nothing to browse",
        ),
        (
            "/queue",
            "no browse root configured (`gonk.browse.root`), so no review pass can run",
        ),
    ] {
        let page = server.page(path, None);
        assert_eq!(page.status, 200, "{path}: {page:?}");
        assert!(page.body.contains(sentence), "{path}: {page:?}");
        assert!(
            !page.body.contains("data-signin-notice"),
            "{path}: {page:?}"
        );
    }
}

#[test]
fn sparql_is_confined_to_one_ledger_graph() {
    let server = Server::start();
    file(&server, "Queryable title");
    let query =
        "PREFIX dcterms: <http://purl.org/dc/terms/> SELECT ?t WHERE { ?i dcterms:title ?t }";

    let json = server.raw(
        "GET",
        &format!("/sparql?query={}", encode(query)),
        &[("Accept", "application/sparql-results+json".to_string())],
        "",
    );
    assert_eq!(json.status, 200, "{json:?}");
    assert!(json.body.contains("Queryable title"), "{json:?}");

    let fragment = server.page(&format!("/sparql/results?query={}", encode(query)), None);
    assert_eq!(fragment.status, 200, "{fragment:?}");
    assert!(
        fragment.body.contains("<table>") && fragment.body.contains("Queryable title"),
        "{fragment:?}"
    );
    assert!(
        fragment
            .body
            .contains("1 row(s) from urn:iki:ledger:graph:default"),
        "{fragment:?}"
    );

    let from = "SELECT * FROM <urn:iki:ledger:graph:acme> WHERE { ?s ?p ?o }";
    let refused = server.page(&format!("/sparql?query={}", encode(from)), None);
    assert_eq!(refused.status, 200, "{refused:?}");
    assert!(refused.body.contains("FROM"), "{refused:?}");
    assert!(refused.body.contains("class='flash error'"), "{refused:?}");

    let other = server.page(
        &format!("/sparql?ledger=acme&query={}", encode(query)),
        None,
    );
    assert_eq!(other.status, 403, "no grant over acme's graph: {other:?}");
    let update = server.page(
        &format!("/sparql/results?query={}", encode("DROP ALL")),
        None,
    );
    assert!(
        update.body.contains("Updates are not accepted"),
        "{update:?}"
    );
}

/// A corpus in the shape `ikigai-ledger` writes: priorities set and unset, `repo:` labels,
/// a `security` label, comments, and a closed item with its reason. Enough for every sample
/// query on the SPARQL page to have something true to return. Returns the filed items as
/// `(iri, id)`, in filing order — so item N is `filed[N - 1]`.
fn seed(server: &Server) -> Vec<(String, String)> {
    let filed: Vec<(String, String)> = [
        (
            "Refuse a foreign Host\n\nThe edge hands an empty capability instead of refusing.",
            "1",
            "repo:ikigai-gonk,security",
        ),
        (
            "Drop the HTTP workarounds\n\nThe passkey path is settled; the pin can move.",
            "1",
            "repo:ikigai-gonk",
        ),
        (
            "No passkey list or revoke command\n\nA passkey cannot be named or removed.",
            "2",
            "repo:ikigai-gonk,security",
        ),
        (
            "Dependency floors never re-resolved at the floor\n\nA caret resolve says nothing.",
            "3",
            "repo:ikigai-core",
        ),
        (
            "Forms are hand-written in the stylesheet\n\nNot rendered from the manifold.",
            "",
            "repo:ikigai-core",
        ),
    ]
    .iter()
    .map(|&(content, priority, labels)| {
        let mut fields = vec![
            ("_ledger", "default"),
            ("_action", "append"),
            ("_then", "items"),
            ("content", content),
            ("labels", labels),
        ];
        if !priority.is_empty() {
            fields.push(("priority", priority));
        }
        let filed = server.form(&fields, None);
        assert_eq!(filed.status, 200, "{filed:?}");
        first_item(&filed.body)
    })
    .collect();

    for (iri, id) in filed.iter().take(2) {
        let commented = server.form(
            &[
                ("_ledger", "default"),
                ("_action", "comment"),
                ("_id", id),
                ("_then", "card"),
                ("item", iri),
                ("content", "Looked at it; still open."),
            ],
            None,
        );
        assert_eq!(commented.status, 200, "{commented:?}");
    }

    let (iri, id) = &filed[4];
    let closed = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "close"),
            ("_verb", "Sink"),
            ("_id", id),
            ("_then", "card"),
            ("item", iri),
            ("reason", "superseded"),
        ],
        None,
    );
    assert_eq!(closed.status, 200, "{closed:?}");
    filed
}

/// One more comment on one item, so a test can make a COUNT and an item number differ.
fn comment(server: &Server, item: &(String, String), text: &str) {
    let (iri, id) = item;
    let posted = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "comment"),
            ("_id", id),
            ("_then", "card"),
            ("item", iri),
            ("content", text),
        ],
        None,
    );
    assert_eq!(posted.status, 200, "{posted:?}");
}

/// ★ **The samples are RUN here, not merely rendered.** A sample query that errors is worse
/// than no sample query, and nothing else in this repo would notice: the page renders a store
/// refusal as HTML with a 200, so a broken sample looks exactly like a working one to any
/// test that only checks the status. Each one must come back with at least one row AND no
/// `view:error`.
#[test]
fn every_sample_query_returns_rows() {
    let server = Server::start();
    seed(&server);
    for (id, label, query) in ikigai_gonk::web::SAMPLES {
        let json = server.raw(
            "GET",
            &format!("/sparql?query={}", encode(query)),
            &[("Accept", "application/sparql-results+json".to_string())],
            "",
        );
        assert_eq!(json.status, 200, "{label}: {json:?}");
        let parsed: serde_json::Value =
            serde_json::from_str(&json.body).unwrap_or_else(|e| panic!("{label}: {e}: {json:?}"));
        let rows = parsed["results"]["bindings"]
            .as_array()
            .unwrap_or_else(|| panic!("{label}: no bindings: {json:?}"))
            .len();
        assert!(rows > 0, "{label} ({id}) returned no rows: {json:?}");
        println!("sample `{label}` ({id}): {rows} row(s)");

        // And through the page, where a refusal would be rendered rather than raised.
        let fragment = server.page(&format!("/sparql/results?query={}", encode(query)), None);
        assert_eq!(fragment.status, 200, "{label}: {fragment:?}");
        assert!(
            !fragment.body.contains("class='flash error'"),
            "{label}: the page rendered an error: {fragment:?}"
        );
        assert!(
            fragment.body.contains(&format!("{rows} row(s) from")),
            "{label}: the HTML face disagrees with the JSON one about the row count: \
             {fragment:?}"
        );
    }
}

#[test]
fn the_sparql_page_offers_the_samples_without_running_them() {
    let server = Server::start();
    seed(&server);
    let page = server.page("/sparql", None);
    assert_eq!(page.status, 200, "{page:?}");
    for (id, label, query) in ikigai_gonk::web::SAMPLES {
        assert!(
            page.body.contains(&format!("data-query='{id}'")),
            "no button for {label}: {page:?}"
        );
        assert!(page.body.contains(&format!(">{label}<")), "{page:?}");
        // The query text reaches the browser intact — newlines and all, which is why it
        // travels as element text and not as an attribute.
        let first_line = query.lines().next().unwrap();
        assert!(
            page.body.contains(&format!("id='{id}'")),
            "no text block for {label}: {page:?}"
        );
        assert!(
            page.body
                .contains(&first_line.replace('<', "&lt;").replace('>', "&gt;")),
            "{label}: the query text did not survive the render: {page:?}"
        );
    }
    assert!(
        page.body.contains("class='sample-text'"),
        "the query text blocks are rendered: {page:?}"
    );
    // The page says what `dcterms:created` actually means, because the ledger cannot answer
    // "the oldest p1" and a button labeled that way would be a lie.
    assert!(
        page.body.contains(
            &ikigai_gonk::web::CREATED_IS_FILING_TIME
                .replace('"', "&quot;")
                .replace('\'', "&apos;")
        ),
        "{page:?}"
    );
    // Nothing ran: the editor holds the default query and no results table is present.
    assert!(!page.body.contains("<table>"), "{page:?}");
    assert!(!page.body.contains("row(s) from"), "{page:?}");
}

/// ★ The cross-graph example is SHOWN and must never become loadable (#401).
///
/// The page sends one graph, so a multi-graph query pressed into the editor returns no rows —
/// which would present a real capability of `urn:iki:store:graph-select` as a broken feature.
/// The prose is what drifted here and prose is not testable; the MARKUP constraint is, so that
/// is what this pins: the example reaches the reader, and the only things a click can load are
/// the [`SAMPLES`](ikigai_gonk::web::SAMPLES) themselves.
#[test]
fn the_cross_graph_example_is_shown_and_never_loadable() {
    let server = Server::start();
    seed(&server);
    let page = server.page("/sparql", None);
    assert_eq!(page.status, 200, "{page:?}");

    // It is there, as its own block, and it says why it is not a button.
    assert!(page.body.contains("class='cross-graph'"), "{page:?}");
    assert!(page.body.contains("shown, not loadable"), "{page:?}");
    // The query survives the render — both graphs named, and the FILTER at the top level of
    // the WHERE, which is the difference between 39 rows and zero (see web::CROSS_GRAPH).
    for line in [
        "GRAPH <urn:iki:browse:graph:default> {",
        "GRAPH <urn:iki:ledger:graph:default> {",
        "FILTER(?label = CONCAT(\"repo:ikigai-\", ?repo))",
    ] {
        let escaped = line
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;");
        assert!(
            page.body.contains(&escaped),
            "the cross-graph example lost `{line}`: {page:?}"
        );
    }

    // ⚠ The pin that matters: nothing clickable was added. `web/gonk.js` loads a query by
    // looking a button's `data-query` up as an element id, so one `data-query` per sample and
    // no more is exactly "the example cannot be loaded into the editor".
    assert_eq!(
        page.body.matches("data-query='").count(),
        ikigai_gonk::web::SAMPLES.len(),
        "only the samples are loadable: {page:?}"
    );
}

#[test]
fn a_ledger_iri_reads_as_its_local_name_only_in_the_html_face() {
    let server = Server::start();
    seed(&server);
    let query = "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#> \
                 SELECT ?status ?item WHERE { ?item a ledger:Item ; ledger:status ?status } \
                 ORDER BY ?item LIMIT 1";

    let fragment = server.page(&format!("/sparql/results?query={}", encode(query)), None);
    assert_eq!(fragment.status, 200, "{fragment:?}");
    // ★ #241's answer for a cell that does NOT become a link: the shortening is a CURIE,
    // and the prefix it uses is bound once in the page as TEXT. The `title` is still there
    // for a pointer user, but it is no longer the only place the full IRI exists — which
    // was the whole complaint, since screen readers mostly do not announce it.
    assert!(
        fragment.body.contains(
            "<td class='uri' title='https://ikigai-rs.dev/ns/ledger#open'>ledger:open</td>"
        ),
        "a ledger IRI reads as a CURIE, with the full IRI on the cell: {fragment:?}"
    );
    assert!(
        fragment.body.contains(&format!(
            "<p class='result-meta legend'>{}</p>",
            "ledger: is short for https://ikigai-rs.dev/ns/ledger# — this table writes it that way."
        )),
        "the prefix is bound once, in text: {fragment:?}"
    );
    // And exactly once, however many rows shortened an IRI.
    assert_eq!(
        fragment.body.matches("result-meta legend").count(),
        1,
        "{fragment:?}"
    );
    // An item's own IRI is the identifier a person copies: never shortened — and now a
    // LINK, which is a better answer to #241 than a tooltip ever was.
    assert!(
        fragment
            .body
            .contains("<td class='uri'><a aria-label='Open urn:iki:ledger:default:item:"),
        "{fragment:?}"
    );
    assert!(
        fragment
            .body
            .contains("class='cell-link' data-action='link' href='/l/default/item/"),
        "{fragment:?}"
    );
    // A linked cell drops the tooltip rather than carrying both.
    assert!(
        !fragment.body.contains("title='urn:iki:ledger:"),
        "{fragment:?}"
    );

    // ★ The bytes the store returned are untouched: this is a DISPLAY change in one face.
    let json = server.raw(
        "GET",
        &format!("/sparql?query={}", encode(query)),
        &[("Accept", "application/sparql-results+json".to_string())],
        "",
    );
    assert_eq!(json.status, 200, "{json:?}");
    assert!(
        json.body.contains("https://ikigai-rs.dev/ns/ledger#open"),
        "the JSON face still carries the full IRI: {json:?}"
    );
}

/// ★★ **THE ACCEPTANCE TEST** — the `Items with comments` query, which is the one that was
/// on screen when this work was asked for. It renders `number` and `comments` side by side,
/// both as bare integers, and the whole difficulty of "any query" lives in that pair.
///
/// ⚠ The counterexample is made SHARP here on purpose: the counts are 3 and 2 while the
/// numbers are 1 and 2, and items 2 and 3 both EXIST. So a renderer that linked every
/// integer, or that linked an integer only when an item with that number exists, would send
/// "3 comments" to item #3. Neither would fail a gentler corpus; both fail this one.
#[test]
fn the_issues_with_comments_query_links_numbers_and_leaves_counts_alone() {
    let server = Server::start();
    let filed = seed(&server);
    // seed() leaves one comment each on items 1 and 2. Make the counts 3 and 2.
    comment(&server, &filed[0], "Second look.");
    comment(&server, &filed[0], "Third look.");
    comment(&server, &filed[1], "Second look.");

    let (_, _, query) = ikigai_gonk::web::SAMPLES
        .iter()
        .find(|(id, _, _)| *id == "sample-comments")
        .expect("the issues-with-comments sample");
    let fragment = server.page(&format!("/sparql/results?query={}", encode(query)), None);
    assert_eq!(fragment.status, 200, "{fragment:?}");

    // The item numbers are links.
    for number in [1, 2] {
        assert!(
            fragment
                .body
                .contains(&format!("href='/l/default/item/{number}'")),
            "item {number} is not linked: {fragment:?}"
        );
    }
    // ★ And the COUNT is not — even though item 3 exists and is reachable by its own number.
    assert!(
        !fragment.body.contains("href='/l/default/item/3'"),
        "a comment count of 3 was linked to item #3: {fragment:?}"
    );
    assert!(
        fragment.body.contains("<td class='literal'>3</td>"),
        "the count renders as plain text: {fragment:?}"
    );
    // The accessible name contains the visible text, so the link is not renamed out from
    // under a screen-reader user (WCAG 2.5.3).
    assert!(
        fragment
            .body
            .contains("<a aria-label='Open item 1 in default' class='cell-link' data-action='link' href='/l/default/item/1'>1</a>"),
        "{fragment:?}"
    );
    // Title stays plain text: an unmatched cell is exactly what it was.
    assert!(
        fragment
            .body
            .contains("<td class='literal'>Refuse a foreign Host</td>"),
        "{fragment:?}"
    );
}

/// ★ #315: a repo label is a control, and activating it LEAVES the current result set.
///
/// The `Count by repo` sample returns one row per repo and no item at all. Following the
/// `repo:ikigai-gonk` cell must answer with that repo's OPEN items — items the first query
/// never returned — because the point is to ask the ledger a new question rather than to
/// filter the rows already on screen. The closed one must not come back.
#[test]
fn a_repo_label_asks_the_ledger_the_next_question() {
    let server = Server::start();
    seed(&server);
    let (_, _, counts) = ikigai_gonk::web::SAMPLES
        .iter()
        .find(|(id, _, _)| *id == "sample-repos")
        .expect("the count-by-repo sample");
    let fragment = server.page(&format!("/sparql/results?query={}", encode(counts)), None);
    assert_eq!(fragment.status, 200, "{fragment:?}");
    assert!(
        fragment.body.contains("data-action='query'"),
        "a repo label is a query control: {fragment:?}"
    );
    assert!(
        fragment
            .body
            .contains("aria-label='Open items labeled repo:ikigai-gonk'"),
        "{fragment:?}"
    );

    // Follow it exactly as a browser would: the href, verbatim.
    let href = {
        let at = fragment
            .body
            .find("aria-label='Open items labeled repo:ikigai-gonk'")
            .expect("the repo cell");
        let rest = &fragment.body[at..];
        let start = rest.find("href='").expect("an href") + "href='".len();
        let end = rest[start..].find('\'').expect("the closing quote");
        rest[start..start + end].replace("&amp;", "&")
    };
    let followed = server.page(&href, None);
    assert_eq!(followed.status, 200, "{followed:?}");
    assert!(
        !followed.body.contains("class='flash error'"),
        "the query the rule built was refused: {followed:?}"
    );
    // The three OPEN ikigai-gonk items, and not the ikigai-core ones.
    assert!(
        followed.body.contains("Refuse a foreign Host"),
        "{followed:?}"
    );
    assert!(
        followed.body.contains("Drop the HTTP workarounds"),
        "{followed:?}"
    );
    assert!(followed.body.contains("No passkey list"), "{followed:?}");
    assert!(
        !followed.body.contains("Dependency floors"),
        "another repo's item came back: {followed:?}"
    );
    assert!(
        followed
            .body
            .contains("3 row(s) from urn:iki:ledger:graph:default"),
        "{followed:?}"
    );
}

/// ⚠ The label comes out of the store, and the store holds text other people wrote. A label
/// carrying a quote and a closing brace must not be able to change the SHAPE of the query it
/// runs — the whole value stays one string literal, so the query is well-formed and simply
/// matches only the item carrying that literal. New writes refuse this label, but older
/// stores may still hold it.
#[test]
fn a_label_that_looks_like_sparql_cannot_reshape_the_query_it_runs() {
    let server = Server::start();
    let hostile = r#"repo:x" } INSERT DATA { <urn:x:a> <urn:x:b> "pwned" } #"#;
    let filed = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "append"),
            ("_then", "items"),
            ("content", "A label that reads like a query\n\nbody"),
            ("labels", hostile),
        ],
        None,
    );
    assert_eq!(filed.status, 400, "{filed:?}");
    assert!(filed.body.contains("label may hold only"), "{filed:?}");

    // Seed a pre-0.21.0 label directly: query rendering must still treat stored text as data.
    let (iri, _) = file(&server, "A label that reads like a query\n\nbody");
    load(
        &server,
        "urn:iki:ledger:graph:default",
        &format!(
            "<{iri}> <https://ikigai-rs.dev/ns/ledger#label> {} .",
            serde_json::to_string(hostile).unwrap()
        ),
    );

    let query = "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>\n\
                 SELECT ?label WHERE { ?i a ledger:Item ; ledger:label ?label \
                 FILTER(STRSTARTS(?label, \"repo:\")) }";
    let fragment = server.page(&format!("/sparql/results?query={}", encode(query)), None);
    assert_eq!(fragment.status, 200, "{fragment:?}");
    assert!(
        fragment.body.contains("data-action='query'"),
        "{fragment:?}"
    );

    let href = {
        let start = fragment.body.find("href='").expect("an href") + "href='".len();
        let end = fragment.body[start..]
            .find('\'')
            .expect("the closing quote");
        fragment.body[start..start + end].replace("&amp;", "&")
    };
    let followed = server.page(&href, None);
    assert_eq!(followed.status, 200, "{followed:?}");
    // Well-formed, so no parse error — and matching nothing, because no item carries that
    // exact label... except the one that does, which is the point: it is DATA, not syntax.
    assert!(
        !followed.body.contains("class='flash error'"),
        "the escaped query did not parse: {followed:?}"
    );
    assert!(
        followed.body.contains("A label that reads like a query"),
        "the literal matched the item it names: {followed:?}"
    );
    // Nothing was written: the INSERT DATA inside the label is text.
    let count = server.raw(
        "GET",
        &format!(
            "/sparql?query={}",
            encode("SELECT (COUNT(*) AS ?n) WHERE { <urn:x:a> ?p ?o }")
        ),
        &[("Accept", "application/sparql-results+json".to_string())],
        "",
    );
    assert!(count.body.contains("\"value\":\"0\""), "{count:?}");
}

/// ★ The rule table is a RESOURCE: served, readable, and replaceable per deployment.
#[test]
fn the_render_rules_are_a_resource_a_deployment_can_replace() {
    let server = Server::start();
    let served = server.raw("GET", "/render-rules", &[], "");
    assert_eq!(served.status, 200, "{served:?}");
    assert!(
        served.body.contains("text/turtle"),
        "the table is served as Turtle: {served:?}"
    );
    assert!(
        served.body.contains("urn:iki:gonk:render:rule:item-number"),
        "{served:?}"
    );
    // What is served is what the renderer acted on, byte for byte.
    assert!(
        served.body.ends_with(ikigai_gonk::rules::DEFAULT_RULES),
        "{served:?}"
    );

    // A deployment whose queries spell the column differently writes its own table, and
    // gonk obeys THAT — no patch to this binary.
    let theirs = r#"@prefix render: <urn:iki:gonk:render#> .
<urn:x:rule:ticket> a render:Rule ;
    render:order 5 ;
    render:matchKind "literal" ;
    render:matchShape "integer" ;
    render:matchVar "ticket" ;
    render:link "/l/{ledger}/item/{value}" ;
    render:label "Open ticket {value}" .
"#;
    let server = Server::start_with_rules(theirs);
    seed(&server);
    let query = "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#> \
                 SELECT ?ticket ?number WHERE { ?i a ledger:Item ; ledger:number ?ticket \
                 BIND(?ticket AS ?number) } ORDER BY ?ticket LIMIT 1";
    let fragment = server.page(&format!("/sparql/results?query={}", encode(query)), None);
    assert_eq!(fragment.status, 200, "{fragment:?}");
    assert!(
        fragment.body.contains("aria-label='Open ticket 1'"),
        "their column links: {fragment:?}"
    );
    // And the shipped default is GONE, not merged: `number` is no longer special here.
    assert!(
        !fragment
            .body
            .contains("aria-label='Open item 1 in default'"),
        "the shipped table was merged rather than replaced: {fragment:?}"
    );
    assert!(
        server
            .raw("GET", "/render-rules", &[], "")
            .body
            .contains("urn:x:rule:ticket"),
        "the served table is the one in effect"
    );
}

/// A deployment can abbreviate its own namespace through the served rule resource.
#[test]
fn deployment_curie_rules_control_display_and_the_visible_legend() {
    let theirs = r#"@prefix render: <urn:iki:gonk:render#> .
<urn:x:curie> a render:Rule ; render:matchKind "uri" ;
    render:matchPrefix "https://example.test/vocab#" ; render:curie "example" .
<urn:x:link> a render:Rule ; render:matchKind "uri" ;
    render:matchPrefix "https://example.test/vocab#" ; render:link "/inspect?iri={value}" ;
    render:label "Inspect {value}" .
"#;
    let server = Server::start_with_rules(theirs);
    let query = "SELECT ?value WHERE { VALUES ?value { <https://example.test/vocab#open> <https://example.test/vocab#closed> <https://ikigai-rs.dev/ns/ledger#open> } }";
    let fragment = server.page(&format!("/sparql/results?query={}", encode(query)), None);
    assert_eq!(fragment.status, 200, "{fragment:?}");
    assert!(fragment.body.contains(">example:open</a>"), "{fragment:?}");
    assert!(
        fragment
            .body
            .contains("example:open — Inspect https://example.test/vocab#open"),
        "{fragment:?}"
    );
    assert_eq!(
        fragment
            .body
            .matches("example: is short for https://example.test/vocab#")
            .count(),
        1,
        "{fragment:?}"
    );
    assert!(
        !fragment.body.contains("ledger: is short for"),
        "{fragment:?}"
    );
    assert!(
        fragment
            .body
            .contains(">https://ikigai-rs.dev/ns/ledger#open</td>"),
        "{fragment:?}"
    );
}

#[test]
fn curie_legends_list_only_used_bindings_and_leave_machine_faces_unchanged() {
    let theirs = r#"@prefix render: <urn:iki:gonk:render#> .
<urn:r:1> a render:Rule ; render:matchKind "uri" ;
    render:matchPrefix "urn:custom:" ; render:curie "custom" .
<urn:r:2> a render:Rule ; render:matchKind "uri" ;
    render:matchPrefix "https://other.test/a?b&c=" ; render:curie "other" .
<urn:r:3> a render:Rule ; render:matchKind "uri" ;
    render:matchPrefix "urn:unused:" ; render:curie "unused" .
"#;
    let server = Server::start_with_rules(theirs);
    seed(&server);
    let query = "SELECT ?value WHERE { VALUES ?value { <urn:custom:open> <urn:custom:closed> <https://other.test/a?b&c=ok> \"urn:custom:literal\" <urn:custom:> <urn:custom:a/b> } }";
    for path in ["/sparql", "/sparql/results"] {
        let page = server.page(&format!("{path}?query={}", encode(query)), None);
        assert_eq!(page.status, 200, "{page:?}");
        assert_eq!(
            page.body.matches("result-meta legend").count(),
            2,
            "{page:?}"
        );
        for binding in [
            "custom: is short for urn:custom:",
            "other: is short for https://other.test/a?b&amp;c=",
        ] {
            assert_eq!(page.body.matches(binding).count(), 1, "{page:?}");
        }
        assert!(!page.body.contains("unused: is short for"), "{page:?}");
        assert!(
            page.body
                .contains("title='urn:custom:open'>custom:open</td>"),
            "{page:?}"
        );
        assert!(
            page.body
                .contains("class='literal'>urn:custom:literal</td>"),
            "{page:?}"
        );
        assert!(page.body.contains(">urn:custom:</td>"), "{page:?}");
        assert!(page.body.contains(">urn:custom:a/b</td>"), "{page:?}");
    }
    let machine = server.raw(
        "GET",
        &format!("/sparql?query={}", encode(query)),
        &[("Accept", "application/sparql-results+json".into())],
        "",
    );
    assert_eq!(machine.status, 200, "{machine:?}");
    assert!(machine.body.contains("urn:custom:open"), "{machine:?}");
    assert!(
        !machine.body.contains("\"value\":\"custom:open\""),
        "{machine:?}"
    );
    assert!(!machine.body.contains("is short for"), "{machine:?}");
    let empty = server.page(
        &format!(
            "/sparql/results?query={}",
            encode("SELECT ?value WHERE { VALUES ?value { <urn:unmatched:x> } }")
        ),
        None,
    );
    assert!(!empty.body.contains("result-meta legend"), "{empty:?}");

    let server = Server::start_with_rules("");
    let page = server.page(
        &format!(
            "/sparql/results?query={}",
            encode(
                "SELECT ?value WHERE { VALUES ?value { <https://ikigai-rs.dev/ns/ledger#open> } }"
            )
        ),
        None,
    );
    assert!(
        page.body
            .contains(">https://ikigai-rs.dev/ns/ledger#open</td>"),
        "{page:?}"
    );
    assert!(!page.body.contains("result-meta legend"), "{page:?}");
}

fn challenge(server: &Server, op: &str) -> String {
    let got = server.json(&format!("/auth/{op}"), "{}");
    assert_eq!(got.status, 200, "{got:?}");
    let v: serde_json::Value = serde_json::from_str(&got.body).unwrap();
    v["challenge"].as_str().unwrap().to_string()
}

#[test]
fn a_passkey_identity_adds_its_grant_and_only_its_grant() {
    let server = Server::start();
    let (_, id) = file(&server, "Delete me once signed in");
    let authenticator = Authenticator::new();
    let invite = identity::invite(
        &server.layout,
        "brian",
        &grants_for("default", Authority::Delete).unwrap(),
        false,
        30,
        identity::now_seconds(),
    )
    .unwrap();

    // A ceremony run at the wrong origin is refused, and does not burn the invite.
    let c = challenge(&server, "register-options");
    let wrong = server.json(
        "/auth/register",
        &authenticator.register_body(&c, &invite, "http://127.0.0.1:1060"),
    );
    assert_eq!(wrong.status, 400, "{wrong:?}");
    assert!(wrong.body.contains("localhost"), "{wrong:?}");

    let c = challenge(&server, "register-options");
    let enrolled = server.json(
        "/auth/register",
        &authenticator.register_body(&c, &invite, &server.origin()),
    );
    assert_eq!(enrolled.status, 200, "{enrolled:?}");
    // ★ One grant table: the passkey sits in the same clients.json the QUIC door reads, and
    // that file still parses as the QUIC door's enrollment.
    let clients = std::fs::read_to_string(server.layout.clients_json()).unwrap();
    assert!(
        clients.contains("\"passkeys\"")
            && clients.contains("\"grants\": [\n        \"brian\"\n      ]"),
        "{clients}"
    );
    quic::parse_enrolment(&clients).unwrap();
    let c = challenge(&server, "register-options");
    let reused = server.json(
        "/auth/register",
        &Authenticator {
            key: SigningKey::from_bytes(&[0x43u8; 32].into()).unwrap(),
            id: b"another".to_vec(),
        }
        .register_body(&c, &invite, &server.origin()),
    );
    assert_eq!(reused.status, 400, "an invite is single use: {reused:?}");

    let c = challenge(&server, "login-options");
    let login = server.json(
        "/auth/login",
        &authenticator.login_body(&c, &server.origin(), 1),
    );
    assert_eq!(login.status, 200, "{login:?}");
    let token = common::session_cookie(&login.head).expect("the token rides in the cookie");
    let replay = server.json(
        "/auth/login",
        &authenticator.login_body(&c, &server.origin(), 2),
    );
    assert_eq!(replay.status, 403, "a challenge answers once: {replay:?}");

    let who = server.json_as("/auth/session", &token);
    assert_eq!(who.status, 200, "{who:?}");
    assert!(who.body.contains("\"grant\":\"brian\""), "{who:?}");

    // Signed in: delete is offered and allowed; purge is neither.
    let item = server.page(&format!("/l/default/item/{id}"), Some(&token));
    assert!(item.body.contains("id='delete-title'"), "{item:?}");
    assert!(!item.body.contains("id='purge-title'"), "{item:?}");
    let deleted = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "item"),
            ("_verb", "Delete"),
            ("_id", &id),
            ("_then", "gone"),
            ("reason", "tested"),
        ],
        Some(&token),
    );
    assert_eq!(deleted.status, 200, "{deleted:?}");
    assert!(deleted.body.contains("deleted #1"), "{deleted:?}");
    assert!(deleted.body.contains("recoverable"), "{deleted:?}");
    let gone = server.page(&format!("/l/default/item/{id}"), Some(&token));
    assert_eq!(gone.status, 404, "{gone:?}");

    // A forged or ended session is no identity.
    let (_, other) = file(&server, "Still here");
    let forged = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "item"),
            ("_verb", "Delete"),
            ("_id", &other),
        ],
        Some("not-a-session"),
    );
    assert_eq!(forged.status, 403, "{forged:?}");
    server.json_as("/auth/logout", &token);
    let after = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "item"),
            ("_verb", "Delete"),
            ("_id", &other),
        ],
        Some(&token),
    );
    assert_eq!(after.status, 403, "{after:?}");
}

/// The CSS declaration in [`fn@a_result_column_is_never_narrower_than_its_own_word`]'s sights,
/// as it appears in the file.
const TABLE_CELL_RULE: &str = "th, td {";

/// ★ **#368, pinned as a rule about MIN-CONTENT and not about how a table looked once.**
///
/// `overflow-wrap: anywhere` on a result cell lowers the cell's *minimum* intrinsic width to a
/// single character — unlike `break-word`, which leaves min-content at the longest word — so
/// auto table layout was free to squeeze `number` into `nu/mb/er` and break `ledger:open` at
/// its colon. Nothing overflowed and no test could see it: the HTML was correct and the
/// browser was obeying the stylesheet.
///
/// Measured in Chrome before the change was written, on `SELECT ?item ?number ?priority
/// ?status ?title` against the live ledger: without the declaration the table's min-content is
/// 835px inside a 637px `.table-wrap`, the wrapper scrolls, and the document's own
/// `scrollWidth` stays at the viewport. So the long-IRI case the declaration was defending is
/// the case `.table-wrap` already exists to handle, and this test holds both halves together —
/// the declaration stays gone, and the wrapper that replaces it stays.
///
/// ⚠ The repair that suggests itself — scope `anywhere` to `td.uri`, "the class that holds
/// IRIs" — is wrong, and asserted against here: a shortened status CURIE wears that same
/// class, so it would go on breaking at its colon.
#[test]
fn a_result_column_is_never_narrower_than_its_own_word() {
    let css = include_str!("../web/gonk.css");
    let at = css.find(TABLE_CELL_RULE).expect("the result-cell rule");
    let rule = &css[at..at + css[at..].find('}').expect("an unterminated rule") + 1];
    assert!(
        !rule.contains("overflow-wrap"),
        "a result cell must set no overflow-wrap — `anywhere` collapses its min-content to one \
         character and `break-word` cannot fire in a table nothing caps: {rule}"
    );
    assert!(
        css.contains(".table-wrap { overflow-x: auto;"),
        "the wrapper that carries the long-IRI case instead must still scroll"
    );
    let th = css
        .find("\nth { background:")
        .map(|at| &css[at + 1..at + 1 + css[at + 1..].find('}').expect("unterminated") + 1])
        .expect("the th rule");
    assert!(
        th.contains("white-space: nowrap"),
        "a column header is a short label and must not wrap: {th}"
    );
    for line in css.lines() {
        let line = line.trim();
        if line.starts_with("td.uri") || line.starts_with(".uri") {
            assert!(
                !line.contains("overflow-wrap: anywhere"),
                "td.uri holds BOTH a full IRI and a shortened CURIE — break-anywhere there \
                 leaves the status column broken at its colon: {line}"
            );
        }
    }
}

/// ★ **#370: an active sample is a state a screen reader can read.**
///
/// The samples are mutually exclusive toggles, so the state is `aria-pressed` on the button
/// rather than a CSS class — a background tint alone says nothing to a reader that is not
/// looking at the page. The SERVER renders every one `false`, because a freshly served page
/// holds the default query and never a sample; only `web/gonk.js` ever writes `true`.
#[test]
fn a_sample_button_is_a_toggle_the_server_renders_unpressed() {
    let server = Server::start();
    seed(&server);
    let page = server.page("/sparql", None);
    assert_eq!(page.status, 200, "{page:?}");
    let unpressed = page.body.matches("aria-pressed='false'").count();
    assert_eq!(
        unpressed,
        ikigai_gonk::web::SAMPLES.len(),
        "every sample button carries an unpressed state: {page:?}"
    );
    assert!(
        !page.body.contains("aria-pressed='true'"),
        "a served page holds the default query, so no sample is active: {page:?}"
    );
    assert!(
        include_str!("../web/gonk.css").contains(".samples button[aria-pressed=\"true\"]"),
        "the stylesheet dresses the state the markup carries"
    );
}

/// ★ **The half of #370 that carries the design, and the only fence this repo can put around
/// it.** There is no JavaScript runtime in this test suite, so what is asserted is the WIRING
/// in `web/gonk.js`, not its effect: the editor's `input` event clears the pressed sample.
///
/// It is worth a source-shape test even so. Everything else about the feature is cosmetic and
/// self-evident on the screen; this is the part that is invisible when it breaks, and when it
/// breaks the page asserts something false — a badge claiming the editor holds a sample it no
/// longer holds. Verified for real in Chrome against a locally built binary before merging;
/// this keeps the listener from being quietly dropped afterwards.
#[test]
fn the_active_sample_is_cleared_by_typing_in_the_editor() {
    let js = include_str!("../web/gonk.js");
    let at = js
        .find("function wireSamples()")
        .expect("the sample wiring");
    let body = &js[at..];
    assert!(
        body.contains("box.addEventListener(\"input\""),
        "the pressed state must be cleared on `input` — not on blur, not on submit"
    );
    assert!(
        !body.contains("addEventListener(\"blur\"")
            && !body.contains("addEventListener(\"change\""),
        "`blur` and `change` are both too late: the claim is false from the first keystroke"
    );
    assert!(
        body.contains("aria-pressed"),
        "the state the stylesheet dresses is the state this function writes"
    );
}

/// Enroll [`Authenticator::new`] under `grant` holding `scopes`, sign it in, and return the
/// session token and the passkey's stable IRI — the `principal` the door stamps on a write.
fn sign_in(server: &Server, grant: &str, scopes: &[String]) -> (String, String) {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
    let authenticator = Authenticator::new();
    let invite = identity::invite(
        &server.layout,
        grant,
        scopes,
        false,
        30,
        identity::now_seconds(),
    )
    .unwrap();
    let c = challenge(server, "register-options");
    let enrolled = server.json(
        "/auth/register",
        &authenticator.register_body(&c, &invite, &server.origin()),
    );
    assert_eq!(enrolled.status, 200, "{enrolled:?}");
    let c = challenge(server, "login-options");
    let login = server.json(
        "/auth/login",
        &authenticator.login_body(&c, &server.origin(), 1),
    );
    assert_eq!(login.status, 200, "{login:?}");
    let token = common::session_cookie(&login.head).expect("the token rides in the cookie");
    // ★ What the door stamps: the passkey's PERSON (ledger #4305).
    let iri = identity::read_passkeys(&server.layout).unwrap()
        [&URL_SAFE_NO_PAD.encode(&authenticator.id)]
        .person
        .clone();
    (token, iri)
}

/// The item and its comments as the STORE holds them — the ledger's Turtle face over the
/// mechanical route, where a display label has no business appearing.
fn turtle(server: &Server, id: &str) -> String {
    let got = server.raw(
        "GET",
        &format!("/iki/ledger/item/{id}"),
        &[("Accept", "text/turtle".to_string())],
        "",
    );
    assert_eq!(got.status, 200, "{got:?}");
    got.body
}

/// A comment through the form, as the caller `cookie` names (or nobody).
fn comment_as(server: &Server, iri: &str, id: &str, text: &str, cookie: Option<&str>) -> Response {
    server.form(
        &[
            ("_ledger", "default"),
            ("_action", "comment"),
            ("_id", id),
            ("_then", "card"),
            ("item", iri),
            ("content", text),
        ],
        cookie,
    )
}

/// ★ Ledger #76: a write from a signed-in browser carries its author. The door already knew
/// who the session was (it minted the capability from that knowledge) and told nobody, so a
/// decision comment typed while signed in landed "(unattributed)". Now the transport stamps
/// the write with `principal` — the STABLE IRI of the passkey's person (ledger #4305) — the
/// ledger stamps it as committer and verified author (ledger #2836), and the face renders it as
/// the person's CURRENT label.
#[test]
fn a_signed_in_form_write_is_attributed_to_the_passkey_and_renders_its_label() {
    let server = Server::start();
    let (token, who) = sign_in(
        &server,
        "brian",
        &grants_for("default", Authority::Write).unwrap(),
    );
    assert!(who.starts_with(identity::PERSON_IRI_PREFIX), "{who}");
    let person = identity::person_id(&who).unwrap().to_string();

    let filed = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "append"),
            ("_then", "items"),
            ("content", "Attributed item"),
        ],
        Some(&token),
    );
    assert_eq!(filed.status, 200, "{filed:?}");
    let (iri, id) = first_item(&filed.body);
    let commented = comment_as(&server, &iri, &id, "Decided.", Some(&token));
    assert_eq!(commented.status, 200, "{commented:?}");

    // The store holds the IRI — the credential, never the label. A relabeled passkey keeps
    // its history, and two passkeys named alike stay distinct.
    let graph = turtle(&server, &id);
    assert!(
        graph.matches(&format!("<{who}>")).count() >= 2,
        "the item and its comment are both attributed to the person IRI: {graph}"
    );
    assert!(
        graph.contains("committer"),
        "stamped by the ledger: {graph}"
    );
    assert!(
        !graph.contains("software"),
        "the label is never written to the store: {graph}"
    );

    // The face translates: the item's `Filed … by` and the comment's meta line both show
    // the label, and the IRI appears nowhere on the page — for an anonymous reader too.
    let page = server.page(&format!("/l/default/item/{id}"), None);
    assert_eq!(page.status, 200, "{page:?}");
    assert!(page.body.contains("by software"), "{page:?}");
    assert!(
        page.body.contains("<p class='comment-meta'>")
            && page.body.matches("software").count() >= 2,
        "{page:?}"
    );
    assert!(
        !page.body.contains("urn:iki:gonk:passkey:")
            && !page.body.contains(identity::PERSON_IRI_PREFIX)
            && !page.body.contains("unattributed"),
        "{page:?}"
    );

    // ★ The CURRENT label: relabel the passkey in clients.json and the page follows on the
    // next request, with nothing rewritten in the store. (⚠ Not "Touch ID": the `#enrol`
    // panel's placeholder says that on every page, so a negative check on it is void.)
    let clients = server.layout.clients_json();
    let text = std::fs::read_to_string(&clients).unwrap();
    assert!(text.contains("\"label\": \"software\""), "{text}");
    std::fs::write(
        &clients,
        text.replace("\"label\": \"software\"", "\"label\": \"desk key\""),
    )
    .unwrap();
    let page = server.page(&format!("/l/default/item/{id}"), None);
    assert!(
        page.body.contains("by desk key") && !page.body.contains("software"),
        "{page:?}"
    );
    assert_eq!(
        turtle(&server, &id),
        graph,
        "a relabel touches the store not at all"
    );

    // A person whose last passkey is deleted is still named (ledger #4305) ...
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&clients).unwrap()).unwrap();
    let credential = doc["passkeys"]
        .as_object()
        .unwrap()
        .keys()
        .next()
        .unwrap()
        .clone();
    doc["passkeys"].as_object_mut().unwrap().remove(&credential);
    std::fs::write(&clients, doc.to_string()).unwrap();
    let page = server.page(&format!("/l/default/item/{id}"), None);
    assert!(page.body.contains("by desk key"), "{page:?}");
    // ... and a person since deleted still names its writes: the IRI's tail, never
    // "unattributed".
    doc["people"].as_object_mut().unwrap().remove(&person);
    std::fs::write(&clients, doc.to_string()).unwrap();
    let page = server.page(&format!("/l/default/item/{id}"), None);
    assert!(
        page.body.contains(&format!("by {person}")) && !page.body.contains("desk key"),
        "{page:?}"
    );
}

/// The other side of the same rule: nobody signed in means no author — exactly as before —
/// and a form field named `author` is refused whether or not anyone is signed in, because
/// the door names the author and a submitter may not.
#[test]
fn an_anonymous_form_write_has_no_author_and_a_form_may_not_name_one() {
    let server = Server::start();
    let (iri, id) = file(&server, "Anonymous item");
    let commented = comment_as(&server, &iri, &id, "Looked at it.", None);
    assert_eq!(commented.status, 200, "{commented:?}");
    let graph = turtle(&server, &id);
    assert!(
        !graph.contains("author"),
        "an anonymous loopback caller is nobody, and nobody is written: {graph}"
    );
    let page = server.page(&format!("/l/default/item/{id}"), None);
    assert!(page.body.contains("unattributed"), "{page:?}");

    let (token, _) = sign_in(
        &server,
        "brian",
        &grants_for("default", Authority::Write).unwrap(),
    );
    for cookie in [None, Some(token.as_str())] {
        let forged = server.form(
            &[
                ("_ledger", "default"),
                ("_action", "comment"),
                ("_id", &id),
                ("_then", "card"),
                ("item", &iri),
                ("content", "Forged."),
                ("author", "mallory"),
            ],
            cookie,
        );
        assert_eq!(
            forged.status,
            400,
            "signed in: {}: {forged:?}",
            cookie.is_some()
        );
        assert!(
            forged
                .body
                .contains("the door names the author; a form may not"),
            "{forged:?}"
        );
    }
    let graph = turtle(&server, &id);
    assert!(
        !graph.contains("Forged.") && !graph.contains("mallory"),
        "a refused form writes nothing: {graph}"
    );
}

/// The mechanical route (`POST /iki/ledger/append`, what `curl` and the cli's HTTP mount
/// use) attributes as the form does: the ledger reads the capability's principal, not the
/// `principal` argument, and stamps it as committer and verified author (ledger #2836).
#[test]
fn the_mechanical_door_is_attributed_to_the_capabilitys_principal() {
    let server = Server::start();
    let (token, who) = sign_in(
        &server,
        "brian",
        &grants_for("default", Authority::Write).unwrap(),
    );
    let appended = server.raw(
        "POST",
        "/iki/ledger/append",
        &[("Cookie", format!("{}={token}", identity::SESSION_COOKIE))],
        "Filed over http, signed in",
    );
    assert_eq!(appended.status, 200, "{appended:?}");
    let (_, id) = first_item(&appended.body);
    let graph = turtle(&server, &id);
    assert!(
        graph.contains(&format!("<{who}>")) && graph.contains("committer"),
        "stamped from the capability: {graph}"
    );
}

/// ★ **An HTTP `DELETE` on a ledger resource answers `200` with the ledger's text** (ledger
/// #1378). Through `ikigai-web` 0.1.56 the edge answered every successful Delete `204 No
/// Content` and dropped the body; from 0.1.57 (ikigai-cli PR 474) a Delete whose endpoint
/// answers with a representation is a `200` carrying it, and only an EMPTY answer is a `204`.
/// Every ledger Delete answers a sentence, so on the mechanical door (`DELETE /iki/ledger/…`,
/// what `curl` and the cli's HTTP mount use) each is now a `200`.
///
/// Three neighbors of that change are pinned beside it, because 0.1.57 moved them too:
///
/// - the REPEAT of a Delete that succeeded is still `204` (the edge's tombstone), and since
///   0.1.57 the tombstone keys on the query as well as the path;
/// - a Delete of something that never existed is a `404` carrying the LEDGER's own message,
///   where through 0.1.56 the edge answered a bare `not found`;
/// - the browser never sends a `DELETE`: its forms post to `/act` with `_verb=Delete`, a Sink
///   at the edge, so the UI's answers did not move (`a_passkey_identity_adds_its_grant_and_only_its_grant`
///   deletes that way and expects `200`, as it always did).
#[test]
fn an_http_delete_answers_with_the_ledgers_text() {
    let server = Server::start_configured(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants_for("default", Authority::Delete).unwrap(),
    );
    let (_, id) = file(&server, "Delete me over http");
    let deferred = server.raw("POST", &format!("/iki/ledger/defer?item={id}"), &[], "");
    assert_eq!(deferred.status, 200, "{deferred:?}");

    // A Delete that names its target by a query argument: the deferral comes off, and the
    // answer says so. (Not a label: a label's Delete takes the label as `content`, and the
    // edge forwards neither a DELETE's body nor a `content` query argument, so that Delete
    // is out of an HTTP `DELETE`'s reach in every release, 0.1.57 included. It is reached
    // through `/act`, which is how the browser removes a label.)
    let resumed = server.raw("DELETE", &format!("/iki/ledger/defer?item={id}"), &[], "");
    assert_eq!(resumed.status, 200, "{resumed:?}");
    assert!(
        resumed
            .head
            .to_ascii_lowercase()
            .contains("content-type: text/plain"),
        "{resumed:?}"
    );
    assert_eq!(resumed.body, "#1 resumed\n", "{resumed:?}");

    // The item itself: the ledger's receipt comes back, naming where the quads went.
    let deleted = server.raw("DELETE", &format!("/iki/ledger/item/{id}"), &[], "");
    assert_eq!(deleted.status, 200, "{deleted:?}");
    assert!(deleted.body.starts_with("deleted #1 "), "{deleted:?}");
    assert!(deleted.body.contains("recoverable"), "{deleted:?}");
    let gone = server.page(&format!("/l/default/item/{id}"), None);
    assert_eq!(gone.status, 404, "{gone:?}");

    // The same request again: the item is gone, and the edge's tombstone makes the retry
    // idempotent — an empty `204`, not the `404` a fresh request for it would get.
    let again = server.raw("DELETE", &format!("/iki/ledger/item/{id}"), &[], "");
    assert_eq!(again.status, 204, "{again:?}");
    assert_eq!(again.body, "", "{again:?}");

    // Never existed: a `404` that carries the ledger's own sentence, not the edge's.
    let never = server.raw("DELETE", "/iki/ledger/item/0000000000zzzzzz", &[], "");
    assert_eq!(never.status, 404, "{never:?}");
    assert_ne!(never.body.trim(), "not found", "{never:?}");
    assert!(never.body.contains("0000000000zzzzzz"), "{never:?}");
}

/// How long a client that sent `Expect: 100-continue` waits for the door's first word before
/// it sends its body anyway: curl's expect timeout (a JVM HTTP client waits 3 s). A door that
/// says nothing costs every such write at least this long.
const EXPECT_PROMPT: Duration = Duration::from_secs(1);

impl Server {
    /// Send `head` the way a client honoring `Expect: 100-continue` does: the head alone, then
    /// wait for the door's first answer before the body. Returns that first answer's head, how
    /// long it took to arrive, and the final response. After an interim `100` the body is sent
    /// and the final response is what follows; a door may instead answer its final status at
    /// once (RFC 9110 §10.1.1), and then the body is never sent.
    fn expecting(&self, head: &str, body: &str) -> (String, Duration, Response) {
        let mut stream = TcpStream::connect(self.addr).expect("connect");
        // Bounded so a silent door fails the test instead of hanging it: through `ikigai-web`
        // 0.1.59 the door waited for the body until its 30 s body deadline and answered `408`.
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let started = Instant::now();
        stream.write_all(head.as_bytes()).unwrap();
        let mut got = Vec::new();
        let mut chunk = [0u8; 1024];
        let end = loop {
            if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            match stream.read(&mut chunk) {
                Ok(0) => break got.len(),
                Ok(n) => got.extend_from_slice(&chunk[..n]),
                Err(e) => panic!(
                    "the door said nothing to a head asking `Expect: 100-continue` in {:?}: {e}",
                    started.elapsed()
                ),
            }
        };
        let waited = started.elapsed();
        let first = String::from_utf8_lossy(&got[..end]).into_owned();
        let mut rest = got[end..].to_vec();
        if first.starts_with("HTTP/1.1 100 ") {
            stream.write_all(body.as_bytes()).unwrap();
        } else {
            rest = got;
        }
        stream.read_to_end(&mut rest).unwrap();
        let response = String::from_utf8_lossy(&rest).into_owned();
        (first, waited, Response::parse(&response))
    }
}

/// ★ **A write that asks `Expect: 100-continue` is invited at once** (ledger #1408). A client
/// that sends the expectation holds its body back until the door's interim `100 Continue`.
/// Through `ikigai-web` 0.1.59 the door read the body without ever sending it, so every such
/// POST waited out the client's own expect timeout (curl's 1 s, a JVM HTTP client's 3 s), and a
/// client that never gives up waited the 30 s body deadline for a `408`. From 0.1.60
/// (ikigai-cli PR 482) `read_request` sends the `100` once the head has passed the checks made
/// on the head alone. This is gonk's own door — its routes, its `CapFn` and its admission —
/// with a mechanical append, the write `curl --data-binary` makes:
///
/// - the interim `100` arrives well inside [`EXPECT_PROMPT`], the body follows, and the item is
///   filed;
/// - a write the door refuses (a cross-site one) is answered promptly too, its `403` either
///   instead of the invitation or right after the body, never after a stall.
///
/// FLOOR TEST for `ikigai-web` 0.1.60: on 0.1.58 the first read times out with no answer at all.
#[test]
fn a_post_expecting_100_continue_is_invited_at_once() {
    let server = Server::start();
    let body = "Filed with an expectation";
    let head = format!(
        "POST /iki/ledger/append HTTP/1.1\r\nHost: localhost:{}\r\nContent-Type: text/plain\r\n\
         Expect: 100-continue\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        server.addr.port(),
        body.len()
    );
    let (first, waited, filed) = server.expecting(&head, body);
    assert_eq!(first, "HTTP/1.1 100 Continue\r\n\r\n", "{filed:?}");
    assert!(
        waited < EXPECT_PROMPT,
        "the invitation took {waited:?}, so a client waits out its own expect timeout"
    );
    assert_eq!(filed.status, 200, "{filed:?}");
    let (_, id) = first_item(&filed.body);
    let item = server.page(&format!("/l/default/item/{id}"), None);
    assert_eq!(item.status, 200, "{item:?}");
    assert!(
        item.body.contains(body),
        "the body reached the ledger: {item:?}"
    );

    let forged = "forged with an expectation";
    let head = format!(
        "POST /iki/ledger/append HTTP/1.1\r\nHost: localhost:{}\r\nContent-Type: text/plain\r\n\
         Sec-Fetch-Site: cross-site\r\nExpect: 100-continue\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n",
        server.addr.port(),
        forged.len()
    );
    let (first, waited, refused) = server.expecting(&head, forged);
    assert!(
        waited < EXPECT_PROMPT,
        "a refused write's first answer took {waited:?}: {first}"
    );
    assert_eq!(refused.status, 403, "{refused:?}");
}

/// A search term comes back into the page as the search box's `value` attribute, so a hostile term must
/// arrive ESCAPED, never as markup. The machine reviewer raised this as an XSS claim (finding 603f11e2, and
/// its kind on notes and error text) during findings sweep 2 (ledger #706); a probe showed the stylesheet's
/// serializer escapes it. This pins that, so a template change that stops escaping fails here.
#[test]
fn a_hostile_search_term_comes_back_escaped_not_as_markup() {
    let server = Server::start();
    file(&server, "Item one");
    let hostile = "x'\"><script>alert(1)</script>";
    let page = server.page(&format!("/l/default?text={}", encode(hostile)), None);
    assert!(
        !page.body.contains("<script>alert(1)</script>"),
        "the term must not reach the page as markup: {page:?}"
    );
    assert!(
        page.body.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
        "the term is echoed into the search box, escaped: {page:?}"
    );
}

/// Load `turtle` into `graph` as root, through the hub — a graph no door's caller may write.
fn load(server: &Server, graph: &str, turtle: &str) {
    let request = [
        ("content", turtle),
        ("format", "text/turtle"),
        ("graph", graph),
    ]
    .iter()
    .fold(
        ikigai_core::Request::new(
            ikigai_core::Verb::Sink,
            ikigai_core::Iri::parse("urn:iki:store:load").unwrap(),
        ),
        |request, (name, value)| {
            request.with_arg(
                *name,
                ikigai_core::ArgRef::Inline(value.as_bytes().to_vec()),
            )
        },
    );
    futures::executor::block_on(ikigai_core::Kernel::issue(
        &server.hub,
        request,
        &ikigai_core::Capability::root(),
    ))
    .unwrap_or_else(|e| panic!("loading {graph}: {e}"));
}

const TITLES: &str =
    "PREFIX dcterms: <http://purl.org/dc/terms/> SELECT ?t WHERE { ?s dcterms:title ?t }";

/// ★ **`/sparql` is the SPARQL 1.1 Protocol over `urn:sparql:*`** (ledger #836): asked for a
/// results type and naming no ledger, it reads the UNION of the graphs the caller may read —
/// the anonymous caller its ledger's, a signed-in passkey that plus what its grant names —
/// by GET and by both POST forms, and it refuses what it cannot honor rather than answering
/// a different question.
#[test]
fn the_sparql_protocol_reads_the_union_the_callers_grant_allows() {
    let server = Server::start();
    file(&server, "A ledger title");
    load(
        &server,
        "urn:iki:browse:graph:default",
        "<urn:iki:annotation:p1> <http://purl.org/dc/terms/title> \"A browse title\" .",
    );
    let json = || vec![("Accept", "application/sparql-results+json".to_string())];

    // Anonymous: the ledger's graph is all its grant reads.
    let anonymous = server.raw(
        "GET",
        &format!("/sparql?query={}", encode(TITLES)),
        &json(),
        "",
    );
    assert_eq!(anonymous.status, 200, "{anonymous:?}");
    assert!(anonymous.body.contains("A ledger title"), "{anonymous:?}");
    assert!(!anonymous.body.contains("A browse title"), "{anonymous:?}");

    // Signed in under a grant that adds the browse graph: the union is both.
    let (token, _) = sign_in(
        &server,
        "reader",
        &ikigai_gonk::grants::browse_graph_grants(Authority::Read).unwrap(),
    );
    let mut headers = json();
    headers.push(("Cookie", format!("{}={token}", identity::SESSION_COOKIE)));
    let signed = server.raw(
        "GET",
        &format!("/sparql?query={}", encode(TITLES)),
        &headers,
        "",
    );
    assert_eq!(signed.status, 200, "{signed:?}");
    assert!(signed.body.contains("A ledger title"), "{signed:?}");
    assert!(signed.body.contains("A browse title"), "{signed:?}");
    // …and `graph` narrows it, to a graph the grant names.
    let narrowed = server.raw(
        "GET",
        &format!(
            "/sparql?graph=urn:iki:browse:graph:default&query={}",
            encode(TITLES)
        ),
        &headers,
        "",
    );
    assert!(narrowed.body.contains("A browse title"), "{narrowed:?}");
    assert!(!narrowed.body.contains("A ledger title"), "{narrowed:?}");
    // Anonymously, naming the browse graph is a 403, not an empty answer.
    let refused = server.raw(
        "GET",
        &format!(
            "/sparql?graph=urn:iki:browse:graph:default&query={}",
            encode(TITLES)
        ),
        &json(),
        "",
    );
    assert_eq!(refused.status, 403, "{refused:?}");

    // POST, both protocol forms: the same answer as the GET.
    let mut sparql_query = json();
    sparql_query.push(("Content-Type", "application/sparql-query".to_string()));
    let posted = server.raw("POST", "/sparql", &sparql_query, TITLES);
    assert_eq!(posted.status, 200, "{posted:?}");
    assert_eq!(posted.body, anonymous.body);
    let mut form = json();
    form.push((
        "Content-Type",
        "application/x-www-form-urlencoded".to_string(),
    ));
    let formed = server.raw(
        "POST",
        "/sparql",
        &form,
        &format!("query={}", encode(TITLES)),
    );
    assert_eq!(formed.status, 200, "{formed:?}");
    assert_eq!(formed.body, anonymous.body);

    // What it cannot honor, it refuses.
    let mut plain = json();
    plain.push(("Content-Type", "text/plain".to_string()));
    assert_eq!(server.raw("POST", "/sparql", &plain, TITLES).status, 400);
    let dataset = server.raw(
        "GET",
        &format!(
            "/sparql?default-graph-uri=urn:iki:ledger:graph:default&query={}",
            encode(TITLES)
        ),
        &json(),
        "",
    );
    assert_eq!(dataset.status, 400, "{dataset:?}");
    assert!(dataset.body.contains("default-graph-uri"), "{dataset:?}");
    // A POST is a read: an update in the body is not a query, and nothing is written.
    let update = server.raw(
        "POST",
        "/sparql",
        &sparql_query,
        "INSERT DATA { <urn:x> <http://purl.org/dc/terms/title> \"injected\" }",
    );
    assert_eq!(update.status, 400, "{update:?}");
    let after = server.raw(
        "GET",
        &format!("/sparql?query={}", encode(TITLES)),
        &json(),
        "",
    );
    assert_eq!(after.body, anonymous.body);

    // The editor page still reads one ledger, and says so.
    let page = server.page(&format!("/sparql/results?query={}", encode(TITLES)), None);
    assert!(
        page.body
            .contains("1 row(s) from urn:iki:ledger:graph:default"),
        "{page:?}"
    );
}

/// Ledger [#989](http://localhost:1060/l/default/item/989): an item's and a comment's body
/// render their http(s) URLs and `ledger #N` references as links — and nothing else. The
/// trailing `)` and `.` of the sentence stay outside the link, a `javascript:` URL stays text,
/// and a `<` in the body stays escaped text (`render::linkify`).
#[test]
fn urls_and_ledger_references_in_bodies_are_links_and_nothing_else_is() {
    let server = Server::start();
    let body = "A link (see https://example.com/a(b)c). Then http://x.example/y?p=1&q=2. \
                Not javascript:alert(1), not <script>alert(2)</script>, and ledger #12, \
                but not ledger #12a.";
    let (iri, id) = file(&server, &format!("Links in the body\n\n{body}"));
    let commented = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "comment"),
            ("_id", &id),
            ("_then", "card"),
            ("item", &iri),
            ("content", "Comment: https://example.org/c."),
        ],
        None,
    );
    assert_eq!(commented.status, 200, "{commented:?}");
    let page = server.page(&format!("/l/default/item/{id}"), None);
    assert_eq!(page.status, 200, "{page:?}");
    let html = &page.body;
    assert!(
        html.contains("<a href='https://example.com/a(b)c'>https://example.com/a(b)c</a>). Then"),
        "a URL followed by `).`: {html}"
    );
    assert!(
        html.contains(
            "<a href='http://x.example/y?p=1&amp;q=2'>http://x.example/y?p=1&amp;q=2</a>. Not"
        ),
        "a URL followed by `.`, its `&` escaped once: {html}"
    );
    assert!(
        html.contains("Not javascript:alert(1),") && !html.contains("href='javascript"),
        "a javascript: URL stays text: {html}"
    );
    assert!(
        html.contains("&lt;script&gt;alert(2)&lt;/script&gt;") && !html.contains("<script>alert"),
        "a `<` stays escaped text: {html}"
    );
    assert!(
        html.contains("and <a href='/l/default/item/12'>ledger #12</a>, but not ledger #12a."),
        "`ledger #12` links to the item: {html}"
    );
    assert!(
        html.contains("Comment: <a href='https://example.org/c'>https://example.org/c</a>."),
        "a comment's body is linked too: {html}"
    );
}

/// Ledger [#3345](http://localhost:1062/l/default/item/3345): an item's body and a comment's
/// render as Markdown, as a layer entry's do (`render::item_markdown`): strikethrough, a table,
/// a task list and a code block become their elements, a raw HTML tag stays text, and every
/// link `linkify` makes survives inside the rendered markup (a URL, `ledger #N`, a qualified
/// `crew#3`, a GitHub reference). A body with no Markdown in it shows as written, as before.
#[test]
fn item_bodies_and_comments_render_as_markdown_with_their_links() {
    let mut grants = grants_for("default", Authority::Write).unwrap();
    grants.extend(grants_for("crew", Authority::Read).unwrap());
    let server = Server::start_with_ledgers(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants,
        Vec::new(),
        &["default", "crew"],
    );
    let body = "~~Superseded plan~~ see crew#3 and ledger #12.\n\
                \n\
                | Step | Where |\n\
                |---|---|\n\
                | one | https://example.com/a |\n\
                \n\
                - [x] done in o/r#7\n\
                - [ ] next, <b>bold?</b>\n\
                \n\
                ```\n\
                let x = 1 < 2; // ledger #13\n\
                ```";
    let (iri, id) = file(&server, &format!("Markdown body\n\n{body}"));
    let comment = |content: &str| {
        let commented = server.form(
            &[
                ("_ledger", "default"),
                ("_action", "comment"),
                ("_id", &id),
                ("_then", "card"),
                ("item", &iri),
                ("content", content),
            ],
            None,
        );
        assert_eq!(commented.status, 200, "{commented:?}");
    };
    comment("# Update\n\n~~crew #4~~ is <i>replaced</i> by https://example.org/c.");
    comment("A plain comment,\nwith two   lines and ledger #5.");
    for suffix in ["", "/card"] {
        let page = server.page(&format!("/l/default/item/{id}{suffix}"), None);
        assert_eq!(page.status, 200, "{page:?}");
        let html = &page.body;
        for (what, want) in [
            (
                "strikethrough, with its links",
                "<p><del>Superseded plan</del> see <a href='/l/crew/item/3'>crew#3</a> and \
                 <a href='/l/default/item/12'>ledger #12</a>.</p>",
            ),
            ("a table's head", "<th scope='col'>Step</th>"),
            (
                "a URL in a table cell",
                "<td><a href='https://example.com/a'>https://example.com/a</a></td>",
            ),
            (
                "a checked task",
                "<input aria-label='task' checked='checked'",
            ),
            (
                "a GitHub reference in a task",
                "<a href='https://github.com/o/r/issues/7'",
            ),
            (
                "a raw tag in a task, as text",
                "next, &lt;b&gt;bold?&lt;/b&gt;",
            ),
            (
                "a code block, unlinked",
                "<pre><code>let x = 1 &lt; 2; // ledger #13\n</code></pre>",
            ),
            ("the comment's heading, under Comments", "<h3>Update</h3>"),
            (
                "the comment's strikethrough and links",
                "<del><a href='/l/crew/item/4'>crew #4</a></del> is &lt;i&gt;replaced&lt;/i&gt; \
                 by <a href='https://example.org/c'>https://example.org/c</a>.",
            ),
            (
                "a plain comment, as written",
                "data-linkify='default;default,crew'>A plain comment,\nwith two   lines and \
                 <a href='/l/default/item/5'>ledger #5</a>.</div>",
            ),
        ] {
            assert!(html.contains(want), "{what}: want {want:?} in {html}");
        }
        assert_eq!(
            html.matches("class='body markdown as-written'").count(),
            2,
            "{html}"
        );
        // The edit form's textarea holds the text as written; the rendered page above it, none.
        let shown = html.split("id='act-title'").next().unwrap_or_default();
        for raw in ["<b>", "<i>", "~~", "| Step", "- [x]", "```", "# Update"] {
            assert!(
                !shown.contains(raw),
                "{raw:?} is not shown as written: {shown}"
            );
        }
    }
}

/// Ledger [#3344](http://localhost:1062/l/default/item/3344): an item's and a comment's body
/// link a QUALIFIED reference (`crew#3`, `crew #3`, `crew:#3`) to that ledger's item when this
/// gonk holds it and the viewer may read it, as a layer entry's do (`render::qualified_ref_at`).
/// A ledger it does not hold (`nosuch`) or the viewer may not read (`private`) stays text, and
/// the page's own `ledger #N` still links into the page's ledger.
#[test]
fn qualified_ledger_references_in_bodies_link_only_into_held_readable_ledgers() {
    let mut grants = grants_for("default", Authority::Write).unwrap();
    grants.extend(grants_for("crew", Authority::Read).unwrap());
    let server = Server::start_with_ledgers(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants,
        Vec::new(),
        &["default", "crew", "private"],
    );
    let body = "See crew#3, crew #3 and crew:#3; not private#4, nosuch#5 or a.example/crew#6; \
                and ledger #12.";
    let (iri, id) = file(&server, &format!("Qualified references\n\n{body}"));
    let commented = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "comment"),
            ("_id", &id),
            ("_then", "card"),
            ("item", &iri),
            ("content", "Comment: crew #7 and private #8."),
        ],
        None,
    );
    assert_eq!(commented.status, 200, "{commented:?}");
    for suffix in ["", "/card"] {
        let page = server.page(&format!("/l/default/item/{id}{suffix}"), None);
        assert_eq!(page.status, 200, "{page:?}");
        let html = &page.body;
        assert!(
            html.contains(
                "See <a href='/l/crew/item/3'>crew#3</a>, <a href='/l/crew/item/3'>crew #3</a> \
                 and <a href='/l/crew/item/3'>crew:#3</a>; not private#4, nosuch#5 or \
                 a.example/crew#6; and <a href='/l/default/item/12'>ledger #12</a>."
            ),
            "the body's references: {html}"
        );
        assert!(
            html.contains("Comment: <a href='/l/crew/item/7'>crew #7</a> and private #8."),
            "the comment's references: {html}"
        );
        assert!(!html.contains("/l/private/"), "{html}");
        assert!(!html.contains("/l/nosuch/"), "{html}");
    }
}

/// Ledger [#1376](http://localhost:1062/l/default/item/1376): the linker compared a body's
/// first eight BYTES at each word boundary, so `http:/` followed by a wide character, or any
/// word whose eighth byte fell inside one, panicked the render and the item's page failed for
/// every reader. Anyone who may write a body could do that to a page. Both bodies render now,
/// as written, and a URL beside a wide character still links.
#[test]
fn a_body_with_a_wide_character_after_a_partial_scheme_still_renders() {
    let server = Server::start();
    let body = "Broken scheme http:/€uro and prose like abcdefg€ or wxyz𝄞 here.";
    let (iri, id) = file(&server, &format!("Wide characters\n\n{body}"));
    let commented = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "comment"),
            ("_id", &id),
            ("_then", "card"),
            ("item", &iri),
            (
                "content",
                "Comment: https:/€ then https://a.example/é€ done.",
            ),
        ],
        None,
    );
    assert_eq!(commented.status, 200, "{commented:?}");
    let page = server.page(&format!("/l/default/item/{id}"), None);
    assert_eq!(page.status, 200, "{page:?}");
    let html = &page.body;
    assert!(
        html.contains(body),
        "the item body renders as written: {html}"
    );
    assert!(
        html.contains(
            "Comment: https:/€ then \
             <a href='https://a.example/é€'>https://a.example/é€</a> done."
        ),
        "the comment renders, and its whole URL links: {html}"
    );
}

/// gonk's default port moved from 1060 to 1062 on 2026-10-12. A stored link
/// to gonk at the OLD origin renders onto the server serving the page (a root-relative href,
/// which the browser resolves against this door's origin), in an item's body and a comment's;
/// a 1060 link that is not one of gonk's routes is left alone; and the STORE still holds
/// every body exactly as written (`render::rehome`).
#[test]
fn a_stored_link_to_gonk_at_port_1060_renders_onto_this_server() {
    let server = Server::start();
    let body = "Old links: [#739](http://localhost:1060/l/default/item/739) and \
                http://127.0.0.1:1060/browse/urn:repo:x:tree, but not \
                http://localhost:1060/other/service/page.";
    let (iri, id) = file(&server, &format!("Old port links\n\n{body}"));
    let commented = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "comment"),
            ("_id", &id),
            ("_then", "card"),
            ("item", &iri),
            (
                "content",
                "See http://localhost:1060/queue?state=published&group=file.",
            ),
        ],
        None,
    );
    assert_eq!(commented.status, 200, "{commented:?}");
    let page = server.page(&format!("/l/default/item/{id}"), None);
    assert_eq!(page.status, 200, "{page:?}");
    let html = &page.body;
    // The body has Markdown in it (ledger #3345), so `[#739](…)` is a Markdown link: its href
    // is rehomed and its text is the link's own, `#739`.
    for (href, text) in [
        ("/l/default/item/739", "#739"),
        (
            "/browse/urn:repo:x:tree",
            "http://127.0.0.1:1060/browse/urn:repo:x:tree",
        ),
        (
            "/queue?state=published&amp;group=file",
            "http://localhost:1060/queue?state=published&amp;group=file",
        ),
    ] {
        assert!(
            html.contains(&format!("<a href='{href}'>{text}</a>")),
            "{href}: {html}"
        );
    }
    assert!(
        html.contains(
            "<a href='http://localhost:1060/other/service/page'>\
             http://localhost:1060/other/service/page</a>."
        ),
        "a 1060 link that is not gonk's stays as written: {html}"
    );
    let stored = server.raw(
        "GET",
        &format!("/iki/ledger/item/{id}"),
        &[("Accept", "text/turtle".to_string())],
        "",
    );
    assert_eq!(stored.status, 200, "{stored:?}");
    assert!(
        stored
            .body
            .contains("[#739](http://localhost:1060/l/default/item/739)")
            && stored
                .body
                .contains("http://localhost:1060/queue?state=published&group=file"),
        "the store holds the bodies as written: {stored:?}"
    );
}

/// Ledger [#505](http://localhost:1062/l/default/item/505): the item page's "Close as" menu is
/// `urn:iki:ledger:close`'s own `reason` set, in the contract's order and nothing else — read
/// from the hub's contract, never a copy in the stylesheet.
#[test]
fn the_close_menu_is_the_ledger_contracts_reason_set_in_order() {
    let server = Server::start();
    let (_iri, id) = file(&server, "Close me some way");
    let item = server.page(&format!("/l/default/item/{id}"), None);
    assert_eq!(item.status, 200, "{item:?}");
    let at = item
        .body
        .find("id='close-reason'")
        .unwrap_or_else(|| panic!("a close menu: {item:?}"));
    let start = item.body[..at]
        .rfind("<select")
        .expect("the menu is a select");
    let end = start
        + item.body[start..]
            .find("</select>")
            .expect("the menu closes");
    let menu = &item.body[start..end];
    let offered: Vec<&str> = menu
        .split("<option")
        .skip(1)
        .map(|option| {
            let at = option.find("value='").expect("an option carries a value") + 7;
            &option[at..at + option[at..].find('\'').expect("the value closes")]
        })
        .collect();
    let declared: Vec<&str> = ikigai_ledger::vocabulary::CLOSE_REASONS
        .iter()
        .map(|(word, _)| *word)
        .collect();
    assert_eq!(offered, declared, "{menu}");
    for word in &declared {
        assert!(menu.contains(&format!(">{word}</option>")), "{menu}");
    }
}

/// Ledger [#666](http://localhost:1062/l/default/item/666): `#status` is cleared before a
/// request a person made, and NOT before the header badge's timed poll, which runs on every page
/// every few seconds and used to empty it before anyone had read it. Since ledger #2834 the clear
/// is ikigai-ui's shell script, which skips a request from inside `[data-ui-quiet]`.
///
/// There is no JavaScript runtime in this suite (see
/// `the_active_sample_is_cleared_by_typing_in_the_editor`), so what is pinned is the wiring.
#[test]
fn the_badge_poll_does_not_clear_the_flash() {
    let shell = shell_js();
    let at = shell
        .find("addEventListener(\"htmx:beforeRequest\"")
        .expect("the clearing listener");
    let body = &shell[at..at + shell[at..].find("\n  });").expect("the listener ends")];
    assert!(
        // ikigai-ui 0.5.1 (ledger #3810) also keeps its "Reconnecting…" while a retry is pending.
        body.contains(
            "if (!quiet(d.elt) && !(sessions.length && reconnectShown())) status(\"\", false);"
        ),
        "{body}"
    );
    assert!(shell.contains("elt.closest(\"[data-ui-quiet]\")"));
    assert!(
        !include_str!("../web/gonk.js").contains("htmx:beforeRequest"),
        "one clearing listener, so no second one clears on the poll"
    );
    assert!(
        include_str!("../web/gonk.xsl").contains("<span class=\"queue-badge\" data-ui-quiet=\"\""),
        "the badge is quiet in its markup"
    );
}

/// Ledger [#1718](http://localhost:1062/l/default/item/1718): a failed poll of the header's
/// Queue badge writes nothing into `#status`, as a failed poll of the Layers badge does not
/// (ledger #1705). During a gonk restart the badge's every-ten-seconds poll fails each time, and
/// each failure was an ALERT (`role="alert"`), so a screen reader was interrupted every ten
/// seconds for as long as gonk was down. The badge retries on its own; its next answer is the
/// news.
///
/// No JavaScript runtime here (see `the_badge_poll_does_not_clear_the_flash`): this pins the
/// wiring. The shell script's failure handler returns for a quiet element before it writes, both
/// failures go through it, and both badges are quiet in their markup.
#[test]
fn a_failed_badge_poll_is_not_an_alert() {
    let shell = shell_js();
    let at = shell.find("function fail(").expect("the failure handler");
    let fail = &shell[at..at + shell[at..].find("\n  }\n").expect("its end")];
    let skip = fail.find("if (quiet(elt)) return;").expect("{fail}");
    let write = fail.find("status(text, true)").expect("{fail}");
    assert!(skip < write, "{fail}");
    assert_eq!(shell.matches("fail(e.detail,").count(), 2, "{shell}");
    let xsl = include_str!("../web/gonk.xsl");
    for badge in ["queue-badge", "layers-badge"] {
        assert!(
            xsl.contains(&format!("<span class=\"{badge}\" data-ui-quiet=\"\"")),
            "{badge}"
        );
    }
}

/// `urn:iki:ui:shell.js`, as gonk serves it.
fn shell_js() -> &'static str {
    std::str::from_utf8(
        ikigai_ui::artifact("urn:iki:ui:shell.js")
            .expect("the shell script")
            .bytes,
    )
    .expect("the shell script is text")
}

/// Ledger [#446](http://localhost:1062/l/default/item/446): when the header leaves out a section
/// this server has because the caller's grant does not reach it, the header says so — one
/// generic sentence, never which section — and says nothing when nothing was left out.
#[test]
fn the_header_says_when_a_section_is_withheld_and_only_then() {
    let hidden = "Some sections are hidden";
    let rules = ikigai_gonk::rules::DEFAULT_RULES;

    // Everything this server has is in the header: nothing to say.
    let whole = Server::start();
    let page = whole.page("/", None);
    assert_eq!(page.status, 200, "{page:?}");
    assert!(!page.body.contains(hidden), "{page:?}");

    // A configured ledger the caller may not read.
    let no_ledger = Server::start_configured(rules, Vec::new());
    let page = no_ledger.page("/", None);
    assert!(
        page.body.contains(web::WITHHELD_SIGNED_OUT) && page.body.contains(web::WITHHELD_SIGNED_IN),
        "both halves are drawn, the script picks one: {page:?}"
    );
    assert!(
        page.body.contains("data-withheld-notice='true'"),
        "drawn as a notice web/gonk.js switches: {page:?}"
    );
    assert!(
        include_str!("../web/gonk.js").contains("[data-signin-notice], [data-withheld-notice]"),
        "the script switches it with the sign-in notices"
    );

    // Browse roots configured, none readable: Browse and the Queue are left out.
    let roots = Server::start_with_roots(
        rules,
        grants_for("default", Authority::Write).unwrap(),
        vec!["demo".to_string()],
    );
    let page = roots.page("/", None);
    assert!(!page.body.contains(">Browse</a>"), "{page:?}");
    assert!(page.body.contains(web::WITHHELD_SIGNED_OUT), "{page:?}");
    assert!(
        !page.body.contains("demo"),
        "the sentence never names what is hidden: {page:?}"
    );
}

/// ★ **Ledger #1604: the doctor says what it judged against, on ONE line a reader can parse.**
///
/// The page used to put its lifecycle, its checked time and its checks in a `<p class="meta">`,
/// and `.meta` is the item card's `<dl>` grid (`max-content 1fr`): every text run and `<code>`
/// in the paragraph became a grid cell, so "lifecycle" sat alone at the left, `kata-flight`
/// sat in monospace at the right, and "· checked … · orphaned, …" fell to a row of its own.
/// Nothing in it said what "lifecycle" or "kata-flight" meant, or what "checked" was.
///
/// Pinned here: one paragraph, in reading order, that names the lifecycle as a LINK to its
/// states (the ledger's own lifecycle, through its HTML page), marks the checked time as a
/// `<time>` and says
/// it is when the cached check last ran (decided in ledger #1567), and labels the checks.
/// The paragraph is not in a grid or flex container, so at any width it flows as a sentence.
/// A clean bill reads as a sentence about those checks, not a bare "No problems."
#[test]
fn the_doctor_says_what_it_judged_against_on_one_line() {
    let server = Server::start();
    let page = server.page("/l/default/doctor", None);
    assert_eq!(page.status, 200, "{page:?}");

    let at = page
        .body
        .find("doctor-scope")
        .unwrap_or_else(|| panic!("no doctor-scope paragraph: {page:?}"));
    let open = page.body[..at].rfind('<').expect("the paragraph's tag");
    assert!(
        page.body[open..].starts_with("<p "),
        "the scope is ONE paragraph: {page:?}"
    );
    let line = &page.body[open..open + page.body[open..].find("</p>").expect("closed") + 4];
    let text = {
        let mut out = String::new();
        let mut in_tag = false;
        for c in line.chars() {
            match c {
                '<' => in_tag = true,
                '>' => in_tag = false,
                c if !in_tag => out.push(c),
                _ => {}
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let checked = text
        .split(" · checked ")
        .nth(1)
        .and_then(|rest| rest.split(" (when").next())
        .unwrap_or_else(|| panic!("no checked time in: {text}"));
    assert!(
        checked.ends_with(" UTC") && checked.len() == "2026-10-15 15:56 UTC".len(),
        "the checked time reads as a time: {text}"
    );
    assert_eq!(
        text,
        format!(
            "Judged against the kata-flight lifecycle · checked {checked} (when this cached \
             check last ran) · checks: orphaned, abandoned, lease-expired, unknown-state, \
             two-states, awaiting-closed, awaiting-stale, question-stale, priority-duplicate"
        ),
        "{line}"
    );
    assert!(
        line.contains("<a href='/l/default/lifecycle'>kata-flight lifecycle</a>"),
        "the lifecycle is a link to its states: {line}"
    );
    assert!(
        line.contains("<time datetime='"),
        "the checked time is a <time> with its instant: {line}"
    );
    assert!(
        !line.contains("<code>"),
        "no monospace run to wrap on its own: {line}"
    );

    // The paragraph's class lays out as text: no grid, no flex.
    let css = include_str!("../web/gonk.css");
    for rule in css.split('}') {
        let Some((selectors, body)) = rule.split_once('{') else {
            continue;
        };
        if selectors
            .split(',')
            .any(|s| s.split_whitespace().last() == Some(".doctor-scope"))
        {
            assert!(
                !body.contains("display"),
                "the scope line is a paragraph of text, never a layout: {rule}"
            );
        }
    }

    assert!(
        page.body
            .contains("<p class='empty'>None of these checks found a problem.</p>"),
        "{page:?}"
    );
    assert!(!page.body.contains("No problems."), "{page:?}");

    // ★ The link goes somewhere a browser can read: the lifecycle's states, in order.
    let states = server.page("/l/default/lifecycle", None);
    assert_eq!(states.status, 200, "{states:?}");
    for state in [
        "filed",
        "queued",
        "reviewed",
        "resolving",
        "refining",
        "shipping",
    ] {
        assert!(states.body.contains(state), "{state}: {states:?}");
    }
}

/// A signed-in caller's editor keeps its query ledger selection, regardless of configuration
/// order or whether default is readable. The header links are not the current page (#1894).
#[test]
fn a_multi_ledger_passkey_selects_its_query_ledger_without_a_current_ledger_link() {
    for (readable, expected_default) in [
        (vec!["alpha", "default", "zeta"], "default"),
        (vec!["alpha", "zeta"], "zeta"),
    ] {
        let server = Server::start_with_ledgers(
            ikigai_gonk::rules::DEFAULT_RULES,
            Vec::new(),
            Vec::new(),
            &["zeta", "alpha", "default"],
        );
        let scopes = readable
            .into_iter()
            .flat_map(|name| grants_for(name, Authority::Read).unwrap())
            .collect::<Vec<_>>();
        let (token, _) = sign_in(&server, "multi-ledger", &scopes);
        for (path, expected) in [
            ("/sparql", expected_default),
            ("/sparql?ledger=alpha", "alpha"),
        ] {
            let page = server.page(path, Some(&token));
            assert_eq!(page.status, 200, "{page:?}");
            let body = page.body.replace('\'', "\"");
            let select = body
                .split("<select id=\"q-ledger\" name=\"ledger\">")
                .nth(1)
                .unwrap()
                .split("</select>")
                .next()
                .unwrap();
            assert!(
                select.contains(&format!("selected=\"selected\" value=\"{expected}\"")),
                "{path}: {select}"
            );
            assert_eq!(select.matches("selected=").count(), 1, "{select}");
            assert!(
                body.contains(&format!("Ledger: {expected}")),
                "{path}: header ledger"
            );
            let header = body.split("</header>").next().unwrap();
            assert_eq!(
                header.matches("aria-current").count(),
                1,
                "{path}: {header}"
            );
            assert!(
                header.contains("aria-current=\"page\" class=\"navlink\" href=\"/sparql\""),
                "{path}: {header}"
            );
            if expected_default != "default" {
                assert!(!select.contains("value=\"default\""), "{select}");
            }
        }
    }
}

#[test]
fn a_lifecycle_is_an_html_table_in_state_order() {
    let server = Server::start();
    let page = server.page("/l/default/lifecycle", None);
    assert_eq!(page.status, 200, "{page:?}");
    assert!(
        page.body
            .contains("<h1 id='lifecycle-title'>kata-flight lifecycle</h1>"),
        "{page:?}"
    );
    assert!(
        page.body.contains("<th scope='col'>In flight</th>"),
        "{page:?}"
    );
    assert!(page.body.contains("<th scope='col'>Drain</th>"), "{page:?}");
    assert!(page.body.contains("<th scope='col'>Items</th>"), "{page:?}");
    let mut previous = 0;
    for state in [
        "filed",
        "queued",
        "reviewed",
        "resolving",
        "refining",
        "shipping",
    ] {
        let at = page
            .body
            .find(&format!("<th scope='row'>{state}</th>"))
            .unwrap_or_else(|| panic!("{state}: {page:?}"));
        assert!(at > previous, "states stay in lifecycle order");
        previous = at;
    }
}

#[test]
fn lifecycle_counts_include_closed_and_implicit_filed_items_only_in_this_ledger() {
    let server = Server::start();
    load(
        &server,
        "urn:iki:ledger:graph:default",
        r#"
        @prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .
        <urn:test:one> a ledger:Item ; ledger:status ledger:open .
        <urn:test:two> a ledger:Item ; ledger:status ledger:closed .
        <urn:test:three> a ledger:Item ; ledger:state <urn:iki:ledger:lifecycle:kata-flight:filed> .
        <urn:test:four> a ledger:Item ; ledger:state <urn:iki:ledger:lifecycle:kata-flight:queued> .
        <urn:test:five> a ledger:Item ; ledger:state <urn:iki:ledger:lifecycle:kata-flight:resolving> .
        <urn:test:not-item> ledger:state <urn:iki:ledger:lifecycle:kata-flight:queued> .
    "#,
    );
    load(
        &server,
        "urn:iki:ledger:graph:other",
        r#"
        <urn:test:other> a <https://ikigai-rs.dev/ns/ledger#Item> .
    "#,
    );
    let page = server.page("/l/default/lifecycle", None);
    assert_eq!(page.status, 200, "{page:?}");
    for row in [
        "<th scope='row'>filed</th><td>No</td><td>triage</td><td>3</td>",
        "<th scope='row'>queued</th><td>No</td><td>review-gate</td><td>1</td>",
        "<th scope='row'>resolving</th><td>Yes</td><td>None (held by a claim)</td><td>1</td>",
        "<th scope='row'>shipping</th><td>Yes</td><td>None (held by a claim)</td><td>0</td>",
    ] {
        assert!(page.body.contains(row), "missing {row}: {page:?}");
    }
    assert!(
        page.head
            .to_ascii_lowercase()
            .contains("content-security-policy:"),
        "{page:?}"
    );
    assert!(
        page.body.contains("tabindex='0'"),
        "scrollable table is keyboard reachable"
    );
    let forbidden = server.page("/l/other/lifecycle", None);
    assert_eq!(forbidden.status, 403, "{forbidden:?}");
}

#[test]
fn a_lifecycle_page_uses_the_named_ledgers_definition_and_escapes_its_text() {
    let definition = r#"
        @prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .
        @prefix owl: <http://www.w3.org/2002/07/owl#> .
        @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
        <urn:iki:ledger:lifecycle:custom> a ledger:Lifecycle ; owl:versionInfo "1" ;
            rdfs:comment "A <script> & summary" ;
            ledger:hasState <urn:iki:ledger:lifecycle:custom:filed>, <urn:iki:ledger:lifecycle:custom:done> .
        <urn:iki:ledger:lifecycle:custom:filed> rdfs:label "filed" ; ledger:order 0 ;
            ledger:inFlight false ; ledger:drain "<script> & owner" .
        <urn:iki:ledger:lifecycle:custom:done> rdfs:label "done" ; ledger:order 1 ;
            ledger:inFlight false ; ledger:drain "archive" .
    "#;
    let lifecycles = ikigai_ledger::Lifecycles::new(vec![
        ikigai_ledger::Lifecycle::kata_flight(),
        ikigai_ledger::Lifecycle::parse(definition).unwrap(),
    ])
    .assign("tasks", "custom");
    let server = Server::start_with_lifecycles(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants_for("tasks", Authority::Read).unwrap(),
        Vec::new(),
        &["default", "tasks"],
        lifecycles,
    );
    let page = server.page("/l/tasks/lifecycle?theme=dark", None);
    assert_eq!(page.status, 200, "{page:?}");
    assert!(page.body.contains("custom lifecycle"), "{page:?}");
    assert!(
        page.body.contains("A &lt;script&gt; &amp; summary"),
        "{page:?}"
    );
    assert!(page.body.contains("data-theme='dark'"), "{page:?}");
    assert!(page.body.contains("<th scope='row'>done</th>"), "{page:?}");
    assert!(
        !page.body.contains("<th scope='row'>queued</th>"),
        "{page:?}"
    );
    assert!(page.body.contains("&lt;script&gt; &amp; owner"), "{page:?}");
    assert!(!page.body.contains("<script> & owner"), "{page:?}");
    assert!(page.body.contains("href='/l/tasks'"), "{page:?}");
    assert!(page.body.contains("href='/l/tasks/doctor'"), "{page:?}");
}

// A single-ledger context makes the visible ledger prefix redundant (ledger #3215).
#[test]
fn single_ledger_rows_use_bare_numbers_and_name_the_ledger_in_the_link() {
    let server = Server::start_with_ledgers(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants_for("crew", Authority::Write).unwrap(),
        Vec::new(),
        &["crew"],
    );
    assert_eq!(server.page("/l/default", None).status, 403);
    let filed = server.form(
        &[
            ("_ledger", "crew"),
            ("_action", "append"),
            ("_then", "items"),
            ("content", "A crew item"),
        ],
        None,
    );
    assert_eq!(filed.status, 200, "{filed:?}");
    let iri_start = filed.body.find("urn:iki:ledger:crew:item:").unwrap();
    let id: String = filed.body[iri_start + "urn:iki:ledger:crew:item:".len()..]
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    let href = format!("/l/crew/item/{id}");
    for path in ["/l/crew", "/l/crew/items"] {
        let page = server.page(path, None);
        assert_eq!(page.status, 200, "{page:?}");
        assert!(
            page.body.contains("<span class='num'>#1</span>"),
            "{page:?}"
        );
        assert!(
            page.body
                .contains("A crew item<span class='sr-only'> (in crew)</span>"),
            "{page:?}"
        );
        assert!(
            page.body.contains(&format!("class='title' href='{href}'")),
            "{page:?}"
        );
        assert!(
            !page.body.contains("<span class='num'>crew#1</span>"),
            "{page:?}"
        );
    }
    let card = server.page(&href, None);
    assert_eq!(card.status, 200, "{card:?}");
    assert!(
        card.body.contains("<span class='num'>#1</span>"),
        "{card:?}"
    );
    for media in ["text/turtle", "application/json"] {
        let data = server.raw(
            "GET",
            &format!("/iki/ledger/crew/item/{id}"),
            &[("Accept", media.to_string())],
            "",
        );
        assert_eq!(data.status, 200, "{data:?}");
        assert!(
            data.body
                .contains(&format!("urn:iki:ledger:crew:item:{id}")),
            "{data:?}"
        );
        assert!(!data.body.contains("sr-only"), "{data:?}");
        assert!(!data.body.contains("urn:iki:gonk:view:"), "{data:?}");
    }
}

/// Ledger #3195: a row shows the hub's own facts as badges, each with its words: the lifecycle
/// state (an in-flight one said so, from the lifecycle document), the claim's holder with an
/// expired lease marked, awaiting with whom it awaits, and deferred as before. None of them is
/// a label, so a label spelled like one adds no badge.
#[test]
fn a_row_shows_its_state_claim_awaiting_and_deferred_as_badges() {
    let server = Server::start();
    let mut last = String::new();
    for title in ["In flight", "Held long ago", "Handed back", "Plain"] {
        let filed = server.form(
            &[
                ("_ledger", "default"),
                ("_action", "append"),
                ("_then", "items"),
                ("content", title),
            ],
            None,
        );
        assert_eq!(filed.status, 200, "{filed:?}");
        last = filed.body;
    }
    let prefix = "urn:iki:ledger:default:item:";
    let mut items: Vec<String> = last
        .match_indices(prefix)
        .map(|(at, _)| {
            let id: String = last[at + prefix.len()..]
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect();
            format!("{prefix}{id}")
        })
        .collect();
    items.sort();
    items.dedup();
    assert_eq!(items.len(), 4, "{items:?}");
    let iri_of = |title: &str| -> String {
        let turtle = items
            .iter()
            .find(|iri| {
                let id = iri.rsplit_once(":item:").unwrap().1;
                turtle(&server, id).contains(title)
            })
            .unwrap_or_else(|| panic!("no item titled {title}"));
        turtle.clone()
    };
    let (flying, held, waiting) = (
        iri_of("In flight"),
        iri_of("Held long ago"),
        iri_of("Handed back"),
    );
    load(
        &server,
        "urn:iki:ledger:graph:default",
        &format!(
            r#"
            @prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .
            @prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
            <{flying}> ledger:state <urn:iki:ledger:lifecycle:kata-flight:resolving> ;
                ledger:claimedBy "w1" ; ledger:claimKind ledger:machine ;
                ledger:lease "1h" ; ledger:leaseExpires "2999-01-01T00:00:00.000Z"^^xsd:dateTime ;
                ledger:label "lifecycle:shipping" .
            <{held}> ledger:state <urn:iki:ledger:lifecycle:kata-flight:queued> ;
                ledger:claimedBy "w2" ; ledger:claimKind ledger:machine ;
                ledger:lease "30m" ; ledger:leaseExpires "2001-01-01T00:00:00.000Z"^^xsd:dateTime ;
                ledger:deferred true .
            <{waiting}> ledger:awaiting <urn:iki:ledger:awaiting:dispatcher> .
            "#
        ),
    );
    for path in ["/l/default", "/l/default?theme=dark"] {
        let page = server.page(path, None);
        assert_eq!(page.status, 200, "{page:?}");
        for badge in [
            "<span class='badge state in-flight'>state: resolving · in flight</span>",
            "<span class='badge state'>state: queued</span>",
            "<span class='badge state'>state: filed</span>",
            "<span class='badge claimed'>claimed by w1</span>",
            "<span class='badge claimed expired'>claimed by w2 · lease expired</span>",
            "<span class='badge awaiting'>awaiting dispatcher</span>",
            "<span class='badge deferred'>deferred</span>",
        ] {
            assert!(page.body.contains(badge), "missing {badge}: {page:?}");
        }
        assert!(
            !page.body.contains("state: shipping"),
            "a label is never the state: {page:?}"
        );
        assert_eq!(
            page.body.matches("class='badge awaiting'").count(),
            1,
            "{page:?}"
        );
    }
    let id = flying.rsplit_once(":item:").unwrap().1;
    let card = server.page(&format!("/l/default/item/{id}"), None);
    assert_eq!(card.status, 200, "{card:?}");
    assert!(
        card.body
            .contains("<span class='badge state in-flight'>state: resolving · in flight</span>"),
        "{card:?}"
    );
}

/// Ledger #3197: the record's outgoing members are live listing rows, not identifiers.
#[test]
fn outgoing_links_are_live_rows_with_state_rollups() {
    let server = Server::start();
    let (record, id) = file(&server, "Flight plan");
    let (member, member_id) = file(&server, "A live member");
    load(
        &server,
        "urn:iki:ledger:graph:default",
        &format!("<{record}> <https://ikigai-rs.dev/ns/ledger#related> <{member}> ."),
    );
    let page = server.page(&format!("/l/default/item/{id}"), None);
    assert_eq!(page.status, 200, "{page:?}");
    let links = page
        .body
        .split("id='links-title'")
        .nth(1)
        .expect("Links panel");
    let links = links.split("</section>").next().unwrap();
    assert!(
        links.contains("A live member"),
        "linked title absent: {links}"
    );
    assert!(
        links.contains("class='row open'"),
        "not a ledger row: {links}"
    );
    assert!(links.contains("filed: 1"), "no state rollup: {links}");
    assert!(
        links.contains(&format!("/l/default/item/{member_id}")),
        "{links}"
    );
}

/// Fixture writes bypass the viewer's grant; page reads below must still use it.
fn linked_fixture(server: &Server, ledger: &str, title: &str) -> (String, String) {
    let request = ikigai_core::Request::new(
        ikigai_core::Verb::Sink,
        ikigai_core::Iri::parse(format!("urn:iki:ledger:{ledger}:append")).unwrap(),
    )
    .with_arg(
        "content",
        ikigai_core::ArgRef::Inline(title.as_bytes().to_vec()),
    );
    let answer = futures::executor::block_on(ikigai_core::Kernel::issue(
        &server.hub,
        request,
        &ikigai_core::Capability::root(),
    ))
    .unwrap();
    let text = String::from_utf8(answer.bytes).unwrap();
    let prefix = format!("urn:iki:ledger:{ledger}:item:");
    let rest = text.split(&prefix).nth(1).unwrap();
    let id: String = rest
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    (format!("{prefix}{id}"), id)
}

fn links_panel(html: &str) -> &str {
    html.split("id='links-title'")
        .nth(1)
        .expect("Links panel")
        .split("</section>")
        .next()
        .unwrap()
}

#[test]
fn item_label_chips_link_to_each_rows_ledger() {
    let mut grants = grants_for("default", Authority::Write).unwrap();
    grants.extend(grants_for("crew", Authority::Read).unwrap());
    let server = Server::start_with_ledgers(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants,
        Vec::new(),
        &["default", "crew"],
    );
    let (record, id) = linked_fixture(&server, "default", "Label card");
    let (local, _) = linked_fixture(&server, "default", "Local row");
    let (other, _) = linked_fixture(&server, "crew", "Cross-ledger row");
    load(
        &server,
        "urn:iki:ledger:graph:default",
        &format!(
            r#"@prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .
        <{record}> ledger:label "card:&<" ; ledger:related <{local}>, <{other}> .
        <{local}> ledger:label "local label" ."#
        ),
    );
    load(
        &server,
        "urn:iki:ledger:graph:crew",
        &format!(
            r#"@prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .
        <{other}> ledger:label "cross:&<" ; ledger:related <{record}> ."#
        ),
    );
    link_fixture(&server, "crew", &other, &record, "blocks");
    for suffix in ["", "/card"] {
        let page = server.page(&format!("/l/default/item/{id}{suffix}"), None);
        assert_eq!(page.status, 200, "{page:?}");
        let card = page.body.split("id='links-title'").next().unwrap();
        let outgoing = links_panel(&page.body);
        let inbound = page
            .body
            .split("id='inbound-title'")
            .nth(1)
            .expect("inbound panel");
        for (html, ledger, term, encoded) in [
            (card, "default", "card:&amp;&lt;", "card%3A%26%3C"),
            (outgoing, "default", "local label", "local%20label"),
            (outgoing, "crew", "cross:&amp;&lt;", "cross%3A%26%3C"),
            (inbound, "crew", "cross:&amp;&lt;", "cross%3A%26%3C"),
        ] {
            assert!(
                html.contains(&format!("href='/l/{ledger}?labels={encoded}'")),
                "{html}"
            );
            assert!(html.contains(&format!("label </span>{term}<span class='sr-only'>: show items in ledger {ledger} with this label")), "{html}");
            assert!(!html.contains("class='note'>Exclude "), "{html}");
        }
    }
}

#[test]
fn outgoing_links_respect_the_viewers_grant_and_partition_by_relation_and_ledger() {
    let mut grants = grants_for("default", Authority::Write).unwrap();
    grants.extend(grants_for("crew", Authority::Read).unwrap());
    grants.extend(ikigai_gonk::grants::link_in_grants("crew").unwrap());
    let server = Server::start_with_ledgers(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants,
        Vec::new(),
        &["default", "crew", "private"],
    );
    let (record, id) = linked_fixture(&server, "default", "Record <plan>");
    let (member, _) = linked_fixture(&server, "crew", "Crew <member> & partner");
    let (secret, _) = linked_fixture(&server, "private", "Never disclose this title");
    let missing = "urn:iki:ledger:crew:item:01missing";
    load(&server, "urn:iki:ledger:graph:default", &format!(
        "@prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .\n\
         <{record}> ledger:related <{member}>, <{secret}>, <{missing}> ; ledger:parent <{record}> ; ledger:about <urn:external:record> ."
    ));
    // A real edge carries the ledger's link node and mirror, so unlink exercises the
    // same representation a browser-created link uses (raw triples are read fixtures).
    let linked = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "link"),
            ("_id", &id),
            ("_then", "card"),
            ("item", &record),
            ("type", "blocks"),
            ("content", &member),
        ],
        None,
    );
    assert_eq!(linked.status, 200, "{linked:?}");
    for suffix in ["", "/card"] {
        let page = server.page(&format!("/l/default/item/{id}{suffix}"), None);
        assert_eq!(page.status, 200, "{page:?}");
        assert_eq!(
            page.body.matches("<h1").count(),
            1,
            "self-link must not become another card"
        );
        let links = links_panel(&page.body);
        assert_eq!(
            links.matches("Crew &lt;member&gt; &amp; partner").count(),
            4,
            "one title and one unlink name per relation: {links}"
        );
        assert!(
            links.contains("blocks · crew") && links.contains("related · crew"),
            "{links}"
        );
        assert!(links.contains("parent · default"), "{links}");
        assert!(!page.body.contains("Never disclose this title"), "{page:?}");
        for target in [&secret, missing, "urn:external:record"] {
            assert!(
                links.contains(&format!("<code class='iri'>{target}</code>")),
                "bare unavailable IRI: {links}"
            );
        }
        assert!(!links.contains("href='/l/private/item/"), "{links}");
        assert!(
            !links.contains("name='_action' type='hidden' value='close'"),
            "linked rows must return to their source card"
        );
        assert!(
            links.contains(&format!("name='_id' type='hidden' value='{id}'")),
            "unlink addresses the source: {links}"
        );
    }
    // Unlink as a browser does: the response is the refreshed record, not the member.
    let unlinked = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "link"),
            ("_verb", "Delete"),
            ("_id", &id),
            ("_then", "card"),
            ("item", &record),
            ("type", "blocks"),
            ("content", &member),
        ],
        None,
    );
    assert_eq!(unlinked.status, 200, "{unlinked:?}");
    let links = links_panel(&unlinked.body);
    assert!(
        !links.contains("blocks · crew") && links.contains("related · crew"),
        "{links}"
    );
}

#[test]
fn outgoing_links_refresh_badges_rollups_and_landing_order_without_following_another_hop() {
    let server = Server::start();
    let (record, id) = linked_fixture(&server, "default", "Live plan");
    let (first, first_id) = linked_fixture(&server, "default", "First member");
    let (second, _) = linked_fixture(&server, "default", "Second member");
    let (grandchild, _) = linked_fixture(&server, "default", "Never follow another hop");
    load(&server, "urn:iki:ledger:graph:default", &format!(
        "@prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .\n\
         <{record}> ledger:related <{first}>, <{second}> .\n\
         <{first}> ledger:related <{grandchild}> ; ledger:state <urn:iki:ledger:lifecycle:kata-flight:resolving> ; ledger:claimedBy \"worker\" ; ledger:deferred true ."
    ));
    let page = server.page(&format!("/l/default/item/{id}"), None);
    let links = links_panel(&page.body);
    // No blocks links and no priorities: the ledger's landing order is number order (#3226).
    assert!(
        links.find("First member") < links.find("Second member"),
        "landing order: {links}"
    );
    assert!(links.contains("filed: 1; resolving: 1"), "{links}");
    assert!(
        links.contains("claimed by worker") && links.contains(">deferred</span>"),
        "{links}"
    );
    assert!(!links.contains("Never follow another hop"), "{links}");
    let closed = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "close"),
            ("_id", &first_id),
            ("_then", "card"),
            ("item", &first),
            ("reason", "done"),
        ],
        None,
    );
    assert_eq!(closed.status, 200, "{closed:?}");
    let page = server.page(&format!("/l/default/item/{id}/card"), None);
    let links = links_panel(&page.body);
    assert!(
        links.contains("class='row closed'"),
        "closed members stay in the plan: {links}"
    );
    assert!(links.contains("closed · done"), "{links}");
    let edited = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "item"),
            ("_id", &first_id),
            ("_then", "card"),
            ("content", "Renamed member"),
            ("priority", "1"),
        ],
        None,
    );
    assert_eq!(edited.status, 200, "{edited:?}");
    let page = server.page(&format!("/l/default/item/{id}"), None);
    let links = links_panel(&page.body);
    assert!(
        links.contains("Renamed member") && links.contains(">p1</span>"),
        "{links}"
    );
    assert!(
        !links.contains("First member"),
        "the target read must not be stale: {links}"
    );
}

#[test]
fn outgoing_links_keep_all_rows_across_render_chunks() {
    let server = Server::start();
    let (record, id) = linked_fixture(&server, "default", "A larger flight plan");
    let mut targets = Vec::new();
    for n in 0..12 {
        targets.push(linked_fixture(&server, "default", &format!("Plan member {n:02}")).0);
    }
    let edges = targets
        .iter()
        .map(|target| format!("<{target}>"))
        .collect::<Vec<_>>()
        .join(", ");
    load(
        &server,
        "urn:iki:ledger:graph:default",
        &format!("<{record}> <https://ikigai-rs.dev/ns/ledger#related> {edges} ."),
    );
    let page = server.page(&format!("/l/default/item/{id}/card"), None);
    assert_eq!(page.status, 200, "{page:?}");
    let links = links_panel(&page.body);
    assert_eq!(links.matches("class='row open'").count(), 12, "{links}");
    assert!(links.contains("12 linked items. filed: 12."), "{links}");
    assert!(
        !links.contains("gonk-slot"),
        "every chunk is spliced: {links}"
    );
    let mut order: Vec<_> = (0..12)
        .map(|n| (links.find(&format!("Plan member {n:02}")).unwrap(), n))
        .collect();
    order.sort();
    // No blocks links and no priorities: the ledger's landing order is number order (#3226),
    // the reverse of the listing's newest first, kept across the chunk boundary.
    assert_eq!(
        order.into_iter().map(|(_, n)| n).collect::<Vec<_>>(),
        (0..12).collect::<Vec<_>>(),
        "the landing order across chunks"
    );
}

#[test]
fn outgoing_link_rows_do_not_render_the_members_body() {
    let server = Server::start();
    let (record, id) = linked_fixture(&server, "default", "Plan for a large record");
    // The body alone fits the renderer's byte limit, but enriching a full card duplicates
    // it into view:content. A listing row needs neither copy.
    let content = format!("A member with a large body\n\n{}", "x".repeat(600_000));
    let (member, _) = linked_fixture(&server, "default", &content);
    load(
        &server,
        "urn:iki:ledger:graph:default",
        &format!("<{record}> <https://ikigai-rs.dev/ns/ledger#related> <{member}> ."),
    );
    let page = server.page(&format!("/l/default/item/{id}/card"), None);
    assert_eq!(page.status, 200, "{page:?}");
    assert!(links_panel(&page.body).contains("A member with a large body"));
    assert!(
        page.body.len() < 20_000,
        "the row does not carry a member body"
    );
}

/// Ledger #3226: a relation group reads in the ledger's `sort=landing` order, so a blocker
/// comes before what it blocks. The chain below differs from both the old modified-descending
/// order (C, B, A) and number order (A, B, C).
#[test]
fn a_blocks_chain_inside_a_related_group_renders_in_landing_order() {
    let server = Server::start();
    let (a, _) = file(&server, "Alpha lands first");
    let (b, _) = file(&server, "Bravo lands last");
    let (c, _) = file(&server, "Charlie lands second");
    let (record, id) = file(&server, "Flight plan");
    load(
        &server,
        "urn:iki:ledger:graph:default",
        &format!(
            "@prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .\n\
             <{record}> ledger:related <{a}>, <{b}>, <{c}> .\n\
             <{a}> ledger:blocks <{c}> .\n\
             <{c}> ledger:blocks <{b}> ."
        ),
    );
    for suffix in ["", "/card"] {
        let page = server.page(&format!("/l/default/item/{id}{suffix}"), None);
        assert_eq!(page.status, 200, "{page:?}");
        let links = links_panel(&page.body);
        let related = links
            .split("<h3>related · default</h3>")
            .nth(1)
            .expect("the related group");
        let at = |title: &str| {
            related
                .find(title)
                .unwrap_or_else(|| panic!("{title} absent: {related}"))
        };
        assert!(
            at("Alpha lands first") < at("Charlie lands second")
                && at("Charlie lands second") < at("Bravo lands last"),
            "not in landing order: {related}"
        );
        assert!(links.contains("in landing order"), "{links}");
        assert!(!links.contains("most recently updated first"), "{links}");
    }
}

/// Ledger #3226: a cycle in the blocks graph is the ledger's refusal, said in the panel; the
/// page and its rows still render.
#[test]
fn a_blocks_cycle_answers_the_ledgers_refusal_in_the_panel() {
    let server = Server::start();
    let (a, _) = file(&server, "Around one way");
    let (b, _) = file(&server, "Around the other");
    let (record, id) = file(&server, "Circular plan");
    load(
        &server,
        "urn:iki:ledger:graph:default",
        &format!(
            "@prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .\n\
             <{record}> ledger:related <{a}>, <{b}> .\n\
             <{a}> ledger:blocks <{b}> .\n\
             <{b}> ledger:blocks <{a}> ."
        ),
    );
    for suffix in ["", "/card"] {
        let page = server.page(&format!("/l/default/item/{id}{suffix}"), None);
        assert_eq!(page.status, 200, "{page:?}");
        let links = links_panel(&page.body);
        assert!(
            links.contains("Around one way") && links.contains("Around the other"),
            "the rows still render: {links}"
        );
        assert!(
            links.contains("landing order cannot be computed because the matching readable blocks graph has a cycle"),
            "the ledger's refusal is not in the panel: {links}"
        );
        assert!(!links.contains("in landing order"), "{links}");
    }
}

/// `title` appended to `ledger` with `labels` under the ROOT capability, as no door may for a
/// ledger the test's viewer cannot write; answers the item's id.
fn append_as_root(server: &Server, ledger: &str, title: &str, labels: &str) -> String {
    let answer = futures::executor::block_on(ikigai_core::Kernel::issue(
        &server.hub,
        ikigai_core::Request::new(
            ikigai_core::Verb::Sink,
            ikigai_core::Iri::parse(format!("urn:iki:ledger:{ledger}:append")).unwrap(),
        )
        .with_arg(
            "content",
            ikigai_core::ArgRef::Inline(title.as_bytes().to_vec()),
        )
        .with_arg(
            "labels",
            ikigai_core::ArgRef::Inline(labels.as_bytes().to_vec()),
        ),
        &ikigai_core::Capability::root(),
    ))
    .unwrap_or_else(|e| panic!("appending to {ledger}: {e}"));
    let text = String::from_utf8_lossy(&answer.bytes).into_owned();
    let prefix = format!("urn:iki:ledger:{ledger}:item:");
    let at = text.find(&prefix).unwrap_or_else(|| panic!("{text}"));
    text[at + prefix.len()..]
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect()
}

/// The rows' titles on a listing page, in page order.
fn row_titles(body: &str) -> Vec<String> {
    body.split("class='title' href='")
        .skip(1)
        .map(|row| {
            let start = row.find('>').unwrap() + 1;
            row[start..].split('<').next().unwrap().to_string()
        })
        .collect()
}

/// Ledger #3216: the ledger page and fragment carry `ledgers=` to the ledger's own union
/// (ikigai-ledger 0.20), read under the viewer's capability: a ledger the viewer cannot read
/// is left out (and said so), each row says `ledger#N` and links into its own ledger, the
/// count is the ledger's count of the same union, and every link the page builds (paging,
/// status, search, label filters, the facet) keeps the union, as does a form's re-render.
#[test]
fn a_ledger_page_lists_the_union_of_ledgers_the_viewer_may_read() {
    let mut grants = grants_for("default", Authority::Write).unwrap();
    grants.extend(grants_for("crew", Authority::Write).unwrap());
    // Half a grant is no grant: the ledger read without the graph read.
    grants.push("urn:cap:ledger:read:ghost".to_string());
    let server = Server::start_with_ledgers(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants,
        Vec::new(),
        &["default", "crew", "private", "ghost"],
    );
    append_as_root(&server, "default", "Default team one", "team");
    append_as_root(&server, "crew", "Crew team one", "team,shared");
    append_as_root(&server, "default", "Default other", "other");
    let crew_two = append_as_root(&server, "crew", "Crew team two", "team");
    append_as_root(&server, "private", "Private team secret", "team,secret");
    append_as_root(&server, "ghost", "Ghost team secret", "team,secret");
    let union = "ledgers=default,crew,private,ghost";
    let union_link = "ledgers=default%2Ccrew%2Cprivate%2Cghost";
    let readable = [
        "Crew team two",
        "Default other",
        "Crew team one",
        "Default team one",
    ];

    // The ledger's own count of the union, under the same viewer: the page must agree.
    let count = |filter: &str| -> u64 {
        let response = server.raw(
            "GET",
            &format!("/iki/ledger/count?as=application%2Fjson&{union}&{filter}"),
            &[("Accept", "application/json".into())],
            "",
        );
        assert_eq!(response.status, 200, "{response:?}");
        let doc: serde_json::Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(doc["ledgers"], serde_json::json!(["crew", "default"]));
        doc["total"].as_u64().unwrap()
    };
    assert_eq!(count("status=open"), 4);

    for path in ["/l/default", "/l/default/items"] {
        let page = server.page(&format!("{path}?{union}"), None);
        assert_eq!(page.status, 200, "{page:?}");
        let mut titles = row_titles(&page.body);
        titles.sort();
        let mut want: Vec<String> = readable.iter().map(|t| t.to_string()).collect();
        want.sort();
        assert_eq!(titles, want, "{page:?}");
        assert!(!page.body.contains("secret"), "{page:?}");
        assert!(page.body.contains("4 open items"), "{page:?}");
        assert!(
            page.body.contains(
                "Items from 2 ledgers: crew, default. Left out, because this grant cannot \
                 read them: private, ghost."
            ),
            "{page:?}"
        );
        // A default row's action is named with its ledger too.
        assert!(
            page.body.contains("aria-label='Close default#1 with"),
            "{page:?}"
        );
        // Rows from several ledgers say which: `ledger#N`, the default ledger's too.
        for number in ["crew#1", "crew#2", "default#1", "default#2"] {
            assert!(
                page.body
                    .contains(&format!("<span class='num'>{number}</span>")),
                "{number}: {page:?}"
            );
        }
        assert!(
            !page.body.contains("<span class='num'>#1</span>"),
            "{page:?}"
        );
        assert!(
            page.body
                .contains(&format!("class='title' href='/l/crew/item/{crew_two}'")),
            "{page:?}"
        );
        assert!(
            page.body
                .contains("Crew team two<span class='sr-only'> (in crew)</span>"),
            "{page:?}"
        );
        // Status tabs, the search form and the facet keep the union.
        for status in ["open", "closed", "all"] {
            assert!(
                page.body.contains(&format!(
                    "href='/l/default?status={status}&amp;{union_link}&amp;limit=50'"
                )),
                "{status}: {page:?}"
            );
        }
        assert!(
            page.body
                .contains("name='ledgers' type='hidden' value='default,crew,private,ghost'"),
            "{page:?}"
        );
        assert!(
            page.body.contains(&format!(
                "/l/default/facet?status=open&amp;limit=50&amp;{union_link}"
            )),
            "{page:?}"
        );
        // A row's label links keep it too.
        assert!(
            page.body.contains(&format!(
                "href='/l/default?status=open&amp;limit=50&amp;labels=shared&amp;{union_link}'"
            )),
            "{page:?}"
        );
        // One ledger's chart is not the union's, so a union page draws none.
        assert!(!page.body.contains("class='chart"), "{page:?}");
    }
    assert_eq!(
        server.page("/l/default?status=all", None).status,
        200,
        "the single-ledger page is unchanged"
    );

    // Filters run in the ledger over the whole union, and the count agrees.
    for (filter, titles) in [
        (
            "labels=team",
            vec!["Crew team one", "Crew team two", "Default team one"],
        ),
        (
            "labels=team&without=shared",
            vec!["Crew team two", "Default team one"],
        ),
        ("text=crew", vec!["Crew team one", "Crew team two"]),
        ("labels=secret", vec![]),
    ] {
        let page = server.page(&format!("/l/default?{union}&{filter}"), None);
        assert_eq!(page.status, 200, "{page:?}");
        let mut got = row_titles(&page.body);
        got.sort();
        assert_eq!(got, titles, "{filter}: {page:?}");
        assert_eq!(count(filter), titles.len() as u64, "{filter}");
        if !titles.is_empty() {
            assert!(
                page.body.contains(&format!("{} open items", titles.len())),
                "{filter}: {page:?}"
            );
        }
        // The facet counts the same union, never the left-out ledgers.
        let facet = server.page(&format!("/l/default/facet?{union}&{filter}"), None);
        assert_eq!(facet.status, 200, "{facet:?}");
        if titles.is_empty() {
            assert!(
                facet.body.contains("No labels or priorities match."),
                "{facet:?}"
            );
        } else {
            assert!(
                facet.body.contains(&facet_row("unset", titles.len())),
                "{filter}: {facet:?}"
            );
            assert!(!facet.body.contains("secret"), "{facet:?}");
            assert!(facet.body.contains(union_link), "{facet:?}");
        }
    }
    // With no chart the label-filter note says nothing of one, and keeps its words apart.
    let filtered = server.page(&format!("/l/default?{union}&labels=team"), None);
    assert!(
        filtered
            .body
            .contains("<p>Label filters in force. <a href="),
        "{filtered:?}"
    );
    let facet = server.page(&format!("/l/default/facet?{union}"), None);
    assert!(facet.body.contains(&facet_row("team", 3)), "{facet:?}");
    assert!(facet.body.contains(&facet_row("shared", 1)), "{facet:?}");

    // Paging walks the union a row at a time: every readable row once, and the links keep it.
    let mut seen = Vec::new();
    for offset in 0..4 {
        let page = server.page(&format!("/l/default?{union}&limit=1&offset={offset}"), None);
        assert_eq!(page.status, 200, "{page:?}");
        let rows = row_titles(&page.body);
        assert_eq!(rows.len(), 1, "{offset}: {page:?}");
        seen.extend(rows);
        // "Show N more" (the same start, more rows) keeps the union.
        let more = format!(
            "class='more' href='/l/default?status=open&amp;limit={}{}&amp;{union_link}'",
            4 - offset,
            if offset > 0 {
                format!("&amp;offset={offset}")
            } else {
                String::new()
            }
        );
        assert_eq!(page.body.contains(&more), offset < 3, "{more}: {page:?}");
    }
    seen.sort();
    let mut want: Vec<String> = readable.iter().map(|t| t.to_string()).collect();
    want.sort();
    assert_eq!(seen, want);
    assert_eq!(
        server
            .page(&format!("/l/default?{union}&limit=1&offset=4"), None)
            .status,
        400,
        "an offset past the union's total is refused"
    );

    // A row's close names its own ledger and re-renders the union page it was on.
    let closed = server.form(
        &[
            ("_ledger", "crew"),
            ("_listLedger", "default"),
            ("_ledgers", "default,crew,private,ghost"),
            ("_action", "close"),
            ("_then", "items"),
            ("item", &format!("urn:iki:ledger:crew:item:{crew_two}")),
        ],
        None,
    );
    assert_eq!(closed.status, 200, "{closed:?}");
    assert!(closed.body.contains("3 open items"), "{closed:?}");
    assert!(
        closed.body.contains("Items from 2 ledgers: crew, default."),
        "{closed:?}"
    );
    assert!(
        closed.body.contains("<h1>Ledgers crew, default</h1>"),
        "{closed:?}"
    );
    assert!(
        closed
            .body
            .contains("name='_listLedger' type='hidden' value='default'"),
        "{closed:?}"
    );
    let closed_page = server.page(&format!("/l/default?{union}&status=closed"), None);
    assert_eq!(row_titles(&closed_page.body), vec!["Crew team two"]);
    assert_eq!(count("status=closed"), 1);

    // Nothing the viewer can read: an empty page that says so, never another ledger's rows.
    let none = server.page("/l/default?ledgers=private,ghost", None);
    assert_eq!(none.status, 200, "{none:?}");
    assert!(none.body.contains("No items match."), "{none:?}");
    assert!(
        none.body
            .contains("None of the ledgers asked for can be read with this grant."),
        "{none:?}"
    );
    assert!(!none.body.contains("secret"), "{none:?}");
    // The page is still its own ledger's: a union never opens a ledger page the viewer cannot
    // read, and a name the ledger refuses is refused.
    for path in [
        "/l/private?ledgers=default",
        "/l/private/items?ledgers=default,crew",
        "/l/private/facet?ledgers=default",
    ] {
        assert_eq!(server.page(path, None).status, 403, "{path}");
    }
    assert_eq!(
        server
            .page("/l/default?ledgers=default,Not%20A%20Name", None)
            .status,
        400
    );
}

/// A link written as the ledger writes one, under the root capability: a link across
/// ledgers also writes its mirror into the target's graph (ikigai-ledger #2829).
fn link_fixture(server: &Server, ledger: &str, subject: &str, target: &str, kind: &str) {
    let request = [("item", subject), ("content", target), ("type", kind)]
        .iter()
        .fold(
            ikigai_core::Request::new(
                ikigai_core::Verb::Sink,
                ikigai_core::Iri::parse(format!("urn:iki:ledger:{ledger}:link")).unwrap(),
            ),
            |request, (name, value)| {
                request.with_arg(
                    *name,
                    ikigai_core::ArgRef::Inline(value.as_bytes().to_vec()),
                )
            },
        );
    futures::executor::block_on(ikigai_core::Kernel::issue(
        &server.hub,
        request,
        &ikigai_core::Capability::root(),
    ))
    .unwrap_or_else(|e| panic!("linking {subject} {kind} {target}: {e}"));
}

fn close_fixture(server: &Server, ledger: &str, item: &str) {
    let request = ikigai_core::Request::new(
        ikigai_core::Verb::Sink,
        ikigai_core::Iri::parse(format!("urn:iki:ledger:{ledger}:close")).unwrap(),
    )
    .with_arg(
        "item",
        ikigai_core::ArgRef::Inline(item.as_bytes().to_vec()),
    );
    futures::executor::block_on(ikigai_core::Kernel::issue(
        &server.hub,
        request,
        &ikigai_core::Capability::root(),
    ))
    .unwrap_or_else(|e| panic!("closing {item}: {e}"));
}

/// The listing row whose title is `title`, from its `<li` to its `</li>`.
fn row_of<'a>(html: &'a str, title: &str) -> &'a str {
    let at = html
        .find(&format!(">{title}<"))
        .unwrap_or_else(|| panic!("no row titled {title}: {html}"));
    let start = html[..at].rfind("<li").expect("a row's start");
    let end = at + html[at..].find("</li>").expect("a row's end");
    &html[start..end]
}

fn number_of(server: &Server, ledger: &str, iri: &str) -> String {
    let id = iri.rsplit_once(":item:").unwrap().1;
    let request = ikigai_core::Request::new(
        ikigai_core::Verb::Source,
        ikigai_core::Iri::parse(format!("urn:iki:ledger:{ledger}:item:{id}")).unwrap(),
    )
    .with_arg(
        "as",
        ikigai_core::ArgRef::Inline(b"application/json".to_vec()),
    );
    let answer = futures::executor::block_on(ikigai_core::Kernel::issue(
        &server.hub,
        request,
        &ikigai_core::Capability::root(),
    ))
    .unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&answer.bytes).unwrap();
    doc["item"]["number"].to_string()
}

/// Ledger #3217: a row knows what it blocks, not what blocks it. The page reads the reverse
/// from the ledger's own graph, so a blocked row names its open blocker, and a row whose only
/// blocker is closed, or that nothing blocks, shows no blocked badge at all.
#[test]
fn a_blocked_row_names_its_open_blocker_and_an_unblocked_row_shows_nothing() {
    let server = Server::start();
    let (blocker, _) = linked_fixture(&server, "default", "The open blocker");
    let (blocked, blocked_id) = linked_fixture(&server, "default", "Waits on the blocker");
    let (done, _) = linked_fixture(&server, "default", "A finished blocker");
    let (released, _) = linked_fixture(&server, "default", "Released by a close");
    linked_fixture(&server, "default", "Nothing blocks this");
    link_fixture(&server, "default", &blocker, &blocked, "blocks");
    link_fixture(&server, "default", &done, &released, "blocks");
    close_fixture(&server, "default", &done);
    let number = number_of(&server, "default", &blocker);

    let page = server.page("/l/default", None);
    assert_eq!(page.status, 200, "{page:?}");
    let row = row_of(&page.body, "Waits on the blocker");
    assert!(
        row.contains(&format!(
            "<span class='badge blocked'>blocked by #{number}</span>"
        )),
        "the blocked row names its blocker: {row}"
    );
    for title in [
        "Nothing blocks this",
        "Released by a close",
        "The open blocker",
    ] {
        let row = row_of(&page.body, title);
        assert!(!row.contains("blocked"), "{title} is not blocked: {row}");
    }
    // The item's own badges say the same.
    let card = server.page(&format!("/l/default/item/{blocked_id}"), None);
    assert!(
        card.body.contains(&format!(
            "<span class='badge blocked'>blocked by #{number}</span>"
        )),
        "{card:?}"
    );
}

/// Ledger #3217: an item page lists what links TO it, in any ledger, through the mirrors,
/// grouped by relation and ledger and read under the viewer's own capability: a linker the
/// viewer cannot read is its IRI and nothing more.
#[test]
fn an_item_page_lists_inbound_links_across_ledgers_and_an_unreadable_linker_as_its_iri() {
    let mut grants = grants_for("default", Authority::Write).unwrap();
    grants.extend(grants_for("crew", Authority::Read).unwrap());
    let server = Server::start_with_ledgers(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants,
        Vec::new(),
        &["default", "crew", "private"],
    );
    let (target, id) = linked_fixture(&server, "default", "The linked-to item");
    let (here, _) = linked_fixture(&server, "default", "A blocker in this ledger");
    let (seealso, _) = linked_fixture(&server, "default", "Related in this ledger");
    let (crew, crew_id) = linked_fixture(&server, "crew", "A crew blocker");
    let (secret, _) = linked_fixture(&server, "private", "Never disclose this title");
    link_fixture(&server, "default", &here, &target, "blocks");
    link_fixture(&server, "default", &seealso, &target, "related");
    link_fixture(&server, "crew", &crew, &target, "blocks");
    link_fixture(&server, "private", &secret, &target, "blocks");

    for suffix in ["", "/card"] {
        let page = server.page(&format!("/l/default/item/{id}{suffix}"), None);
        assert_eq!(page.status, 200, "{page:?}");
        assert!(!page.body.contains("Never disclose this title"), "{page:?}");
        let inbound = page
            .body
            .split("id='inbound-title'")
            .nth(1)
            .unwrap_or_else(|| panic!("no inbound panel: {page:?}"))
            .split("</section>")
            .next()
            .unwrap();
        let group = |heading: &str| {
            inbound
                .split(&format!("<h3>{heading}</h3>"))
                .nth(1)
                .unwrap_or_else(|| panic!("no group {heading}: {inbound}"))
                .split("</div>")
                .next()
                .unwrap()
        };
        assert!(
            group("blocks this · default").contains("A blocker in this ledger"),
            "{inbound}"
        );
        assert!(
            group("related to this · default").contains("Related in this ledger"),
            "{inbound}"
        );
        let crew_group = group("blocks this · crew");
        assert!(crew_group.contains("A crew blocker"), "{inbound}");
        assert!(
            crew_group.contains(&format!("/l/crew/item/{crew_id}")),
            "{inbound}"
        );
        assert!(
            inbound.contains(&format!("<code class='iri'>{secret}</code>")),
            "the unreadable linker is its IRI: {inbound}"
        );
        assert!(!inbound.contains("href='/l/private/"), "{inbound}");
        // The page's own badge names every open blocker, the unreadable one by its IRI.
        let badge = page
            .body
            .split("<span class='badge blocked'>")
            .nth(1)
            .unwrap_or_else(|| panic!("no blocked badge: {page:?}"))
            .split("</span>")
            .next()
            .unwrap();
        assert!(
            badge.contains(&format!("#{}", number_of(&server, "default", &here)))
                && badge.contains(&format!("crew {crew_id}"))
                && badge.contains(&secret),
            "{badge}"
        );
    }
    // An item nothing links to has no inbound panel.
    let page = server.page(
        &format!("/l/default/item/{}", here.rsplit_once(":item:").unwrap().1),
        None,
    );
    assert!(!page.body.contains("inbound-title"), "{page:?}");
}

#[test]
fn an_unknown_project_is_refused_instead_of_silently_listing_the_base_ledger() {
    let server = Server::start();
    let response = server.page("/l/default?projects=missing", None);
    assert_eq!(response.status, 400, "{response:?}");
}

fn project_server() -> Server {
    let mut grants = grants_for("default", Authority::Write).unwrap();
    grants.extend(grants_for("crew", Authority::Write).unwrap());
    grants.extend(grants_for("extra", Authority::Read).unwrap());
    // A ledger token without its graph token must not admit a member.
    grants.push("urn:cap:ledger:read:ghost".into());
    let projects = ikigai_gonk::projects::Projects::parse(&[
        "work crew,private,ghost".into(),
        "overlap crew,default".into(),
        "hidden private".into(),
        "empty".into(),
    ])
    .unwrap();
    Server::start_with_projects(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants,
        Vec::new(),
        &["default", "crew", "extra", "private", "ghost"],
        Default::default(),
        projects,
    )
}

#[test]
fn projects_select_a_capability_scoped_union_and_keep_names_in_every_control() {
    let server = project_server();
    append_as_root(&server, "default", "Base team", "team");
    let crew = append_as_root(&server, "crew", "Crew team", "team,shared");
    append_as_root(&server, "crew", "Crew excluded", "team,skip");
    append_as_root(&server, "extra", "Extra team", "team");
    append_as_root(&server, "private", "Private secret", "team,secret");
    append_as_root(&server, "ghost", "Ghost secret", "team,secret");
    let query = "projects=work,overlap&ledgers=extra,crew&labels=team&without=skip&text=team";
    let page = server.page(&format!("/l/default?{query}&limit=1"), None);
    assert_eq!(page.status, 200, "{page:?}");
    assert!(page.body.contains("3 open items"), "{page:?}");
    assert!(page.body.contains("Projects: work,overlap."), "{page:?}");
    assert!(!page.body.contains("Private secret"));
    assert!(!page.body.contains("Ghost secret"));
    assert!(!page.body.contains("Crew excluded"));
    assert!(
        page.body
            .contains("name='projects' type='hidden' value='work,overlap'"),
        "{page:?}"
    );
    assert!(
        page.body
            .contains("name='ledgers' type='hidden' value='extra,crew'"),
        "{page:?}"
    );
    assert!(
        page.body
            .contains("name='_projects' type='hidden' value='work,overlap'"),
        "{page:?}"
    );
    assert!(
        page.body
            .contains("name='_ledgers' type='hidden' value='extra,crew'"),
        "{page:?}"
    );
    // No link freezes the expanded set into ledgers=; it keeps both original terms.
    assert!(
        page.body
            .contains("ledgers=extra%2Ccrew&amp;projects=work%2Coverlap"),
        "{page:?}"
    );
    let mut seen = Vec::new();
    for offset in 0..3 {
        let page = server.page(
            &format!("/l/default/items?{query}&limit=1&offset={offset}"),
            None,
        );
        assert_eq!(page.status, 200, "{page:?}");
        seen.extend(row_titles(&page.body));
    }
    seen.sort();
    assert_eq!(seen, ["Base team", "Crew team", "Extra team"]);
    let facet = server.page(&format!("/l/default/facet?{query}"), None);
    assert_eq!(facet.status, 200, "{facet:?}");
    assert!(facet.body.contains(&facet_row("team", 3)), "{facet:?}");
    assert!(!facet.body.contains("secret"));
    assert!(facet.body.contains("projects=work%2Coverlap"));
    // Close from a member ledger, then render the same named selection on its base page.
    let closed = server.form(
        &[
            ("_ledger", "crew"),
            ("_listLedger", "default"),
            ("_projects", "work,overlap"),
            ("_ledgers", "extra,crew"),
            ("_labels", "team"),
            ("_without", "skip"),
            ("_action", "close"),
            ("_then", "items"),
            ("item", &format!("urn:iki:ledger:crew:item:{crew}")),
        ],
        None,
    );
    assert_eq!(closed.status, 200, "{closed:?}");
    assert!(closed.body.contains("2 open items"), "{closed:?}");
    assert!(
        closed.body.contains("projects=work%2Coverlap"),
        "{closed:?}"
    );
    let closed = server.page("/l/default?projects=work&status=closed", None);
    assert_eq!(row_titles(&closed.body), ["Crew team"]);
    // projects= replaces the base selection; ledgers= is additive.
    let only = server.page("/l/default?projects=work", None);
    assert_eq!(row_titles(&only.body), ["Crew excluded"]);
    for path in [
        "/l/default?projects=empty",
        "/l/default/items?projects=hidden",
    ] {
        let empty = server.page(path, None);
        assert_eq!(empty.status, 200, "{empty:?}");
        assert!(row_titles(&empty.body).is_empty());
        assert!(empty.body.contains("No items match."), "{empty:?}");
    }
    let empty = server.page("/l/default/facet?projects=empty", None);
    assert_eq!(empty.status, 200, "{empty:?}");
    assert!(empty.body.contains("No labels or priorities match."));
    for path in [
        "/l/default/items?projects=missing",
        "/l/default/facet?projects=missing",
    ] {
        assert_eq!(server.page(path, None).status, 400);
    }
    assert_eq!(server.page("/l/private?projects=overlap", None).status, 403);
}

#[test]
fn the_picker_groups_only_readable_members_and_links_to_each_project() {
    let server = project_server();
    let page = server.page("/l/default", None);
    assert_eq!(page.status, 200, "{page:?}");
    assert!(page.body.contains("Project: work</a>"), "{page:?}");
    assert!(
        page.body.contains("href='/l/crew?projects=work'"),
        "{page:?}"
    );
    assert!(page.body.contains("href='/l/default?projects=overlap'"));
    assert!(!page.body.contains("Project: hidden"));
    assert!(!page.body.contains("Project: empty"));
    assert!(!page.body.contains("data-ledger-name='private'"));
    assert!(!page.body.contains("data-ledger-name='ghost'"));
    assert_eq!(page.body.matches("data-ledger-name='crew'").count(), 2);
    assert_eq!(page.body.matches("data-ledger-name='default'").count(), 1);
    assert_eq!(page.body.matches("data-ledger-name='extra'").count(), 1);
}

#[test]
fn project_membership_is_resolved_again_when_the_config_changes() {
    let dir = tempfile::tempdir_in(".").unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "gonk.project = \"work crew\"\n").unwrap();
    let projects = ikigai_gonk::projects::Projects::default().with_config(path.clone());
    let mut grants = grants_for("default", Authority::Read).unwrap();
    grants.extend(grants_for("crew", Authority::Read).unwrap());
    let server = Server::start_with_projects(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants,
        Vec::new(),
        &["default"],
        Default::default(),
        projects,
    );
    append_as_root(&server, "default", "Base live", "base");
    append_as_root(&server, "crew", "Crew live", "crew");
    let url = "/l/default?projects=work";
    let first = server.page(url, None);
    assert_eq!(row_titles(&first.body), ["Crew live"]);
    std::fs::write(&path, "gonk.project = \"work crew,default\"\n").unwrap();
    let next = server.page(url, None);
    let mut titles = row_titles(&next.body);
    titles.sort();
    assert_eq!(titles, ["Base live", "Crew live"]);
    let facet = server.page("/l/default/facet?projects=work", None);
    assert!(facet.body.contains(&facet_row("base", 1)), "{facet:?}");
    assert!(facet.body.contains(&facet_row("crew", 1)), "{facet:?}");
    assert!(next.body.contains("href='/l/default?projects=work'"));
    std::fs::write(&path, "gonk.project = \"work default\"\n").unwrap();
    assert_eq!(row_titles(&server.page(url, None).body), ["Base live"]);
    // An invalid edit refuses the selection rather than using stale or base membership.
    std::fs::write(&path, "gonk.project = \"work ../private\"\n").unwrap();
    assert_eq!(server.page(url, None).status, 400);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(server.page(url, None).status, 400);
}

#[test]
fn display_rule_table_is_a_readable_resource() {
    let server = Server::start();
    let response = server.raw(
        "GET",
        "/display-rules",
        &[("Accept", "text/turtle".into())],
        "",
    );
    assert_eq!(response.status, 200, "{}", response.body);
    assert!(response.body.contains("urn:iki:gonk:display#"));
}

const DISPLAY_RULES_3196: &str = r#"
@prefix d: <urn:iki:gonk:display#> .
<urn:iki:gonk:display-rule:label:repo> a d:Rule; d:prefix "repo:"; d:badge "outline"; d:order 1; d:counts false; d:group true .
<urn:iki:gonk:display-rule:label:urgent> a d:Rule; d:label "urgent"; d:badge "strong"; d:order -5 .
<urn:iki:gonk:display-rule:ledger:default> a d:Rule; d:ledger "default"; d:badge "strong"; d:order 2 .
<urn:iki:gonk:display-rule:state:filed> a d:Rule; d:state "filed"; d:badge "outline"; d:order 3 .
<urn:iki:gonk:display-rule:level:task> a d:Rule; d:level "urn:example:Task"; d:badge "strong"; d:order 4 .
"#;
fn display_server_3196() -> Server {
    Server::start_with_display(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants_for("default", Authority::Write).unwrap(),
        Vec::new(),
        &["default", "private"],
        Default::default(),
        Default::default(),
        ikigai_gonk::display::Rules::parse(DISPLAY_RULES_3196).unwrap(),
    )
}
#[test]
fn display_rules_style_and_order_chips_but_hide_only_label_counts() {
    let server = display_server_3196();
    let id = append_as_root(&server, "default", "Visible member", "repo:one,urgent");
    let page = server.page("/l/default?limit=1", None);
    assert_eq!(page.status, 200, "{}", page.body);
    let row = page.body.split("<ol class='items'>").nth(1).unwrap();
    assert!(row.contains("badge label display-strong"), "{row}");
    assert!(row.contains("badge label display-outline"), "{row}");
    assert!(row.contains("badge ledger display-strong"), "{row}");
    assert!(row.contains("badge state display-outline"), "{row}");
    assert!(
        row.find(">urgent</a>").unwrap() < row.find(">repo:one</a>").unwrap(),
        "{row}"
    );
    let card = server.page(&format!("/l/default/item/{id}"), None);
    assert_eq!(card.status, 200, "{}", card.body);
    assert!(card.body.contains("badge label display-outline"));
    let facet = server.page("/l/default/facet?page=true", None);
    assert_eq!(facet.status, 200, "{}", facet.body);
    assert!(facet.body.contains(&facet_row("urgent", 1)));
    assert!(!facet.body.contains(&facet_row("repo:one", 1)));
    let resource = server.raw(
        "GET",
        "/display-rules",
        &[("Accept", "text/turtle".into())],
        "",
    );
    assert_eq!(resource.body, DISPLAY_RULES_3196);
}
#[test]
fn display_groups_count_all_members_and_move_to_closed_without_leaking_other_ledgers() {
    let server = display_server_3196();
    let first = append_as_root(&server, "default", "First group member", "repo:one");
    let second = append_as_root(&server, "default", "Second group member", "repo:one");
    append_as_root(&server, "private", "Private title", "repo:secret");
    let before = server.page("/l/default?limit=1&text=First", None);
    assert_eq!(before.status, 200, "{}", before.body);
    assert!(
        before.body.contains("2 items; 0 closed; filed: 2"),
        "{}",
        before.body
    );
    assert!(!before.body.contains("repo:secret"));
    let group = server.page("/l/default/group/label/cmVwbzpvbmU", None);
    assert_eq!(group.status, 200, "{}", group.body);
    assert_eq!(row_titles(&group.body).len(), 2);
    for id in [first, second] {
        let result = server.form(
            &[
                ("_action", "close"),
                ("_then", "items"),
                ("_ledger", "default"),
                ("item", &format!("urn:iki:ledger:default:item:{id}")),
            ],
            None,
        );
        assert_eq!(result.status, 200, "{}", result.body);
    }
    let after = server.page("/l/default?status=all", None);
    assert_eq!(after.status, 200, "{}", after.body);
    assert!(after.body.contains("2 items; 2 closed;"), "{}", after.body);
    assert!(
        after.body.find("Closed groups</h3>").unwrap()
            < after.body.find("repo:one (default)</a>").unwrap(),
        "{}",
        after.body
    );
    let reopened = server.form(
        &[
            ("_action", "reopen"),
            ("_then", "items"),
            ("_ledger", "default"),
            ("item", "1"),
        ],
        None,
    );
    assert_eq!(reopened.status, 200, "{}", reopened.body);
    assert!(
        reopened.body.contains("2 items; 1 closed;"),
        "{}",
        reopened.body
    );
    assert!(
        reopened.body.find("repo:one (default)</a>").unwrap()
            < reopened.body.find("Closed groups</h3>").unwrap()
    );
    let union = server.page("/l/default?ledgers=default,private", None);
    assert_eq!(union.status, 200, "{}", union.body);
    assert!(!union.body.contains("repo:secret"));
    let denied = server.page("/l/private/group/label/cmVwbzpzZWNyZXQ", None);
    assert_ne!(denied.status, 200);
    assert!(!denied.body.contains("Private title"));
}

#[test]
fn display_group_labels_are_data_in_paths_queries_and_markup() {
    use ikigai_core::{ArgRef, Capability, Iri, Request, Verb};
    let server = display_server_3196();
    let id = append_as_root(&server, "default", "Literal group member", "urgent");
    let label = "repo:a/b, c\" <x>?#é";
    let turtle = format!("<urn:iki:ledger:default:item:{id}> <https://ikigai-rs.dev/ns/ledger#label> {} ; a <urn:example:Task> .", ikigai_ledger::sparql::literal(label));
    futures::executor::block_on(
        server.hub.issue(
            Request::new(Verb::Sink, Iri::parse("urn:iki:store:load").unwrap())
                .with_arg("content", ArgRef::Inline(turtle.into_bytes()))
                .with_arg("format", ArgRef::Inline(b"text/turtle".to_vec()))
                .with_arg(
                    "graph",
                    ArgRef::Inline(b"urn:iki:ledger:graph:default".to_vec()),
                ),
            &Capability::root(),
        ),
    )
    .unwrap();
    let path = format!(
        "/l/default/group/label/{}",
        ikigai_gonk::display::group_key(label)
    );
    let group = server.page(&path, None);
    assert_eq!(group.status, 200, "{}", group.body);
    assert_eq!(row_titles(&group.body), ["Literal group member"]);
    assert!(!group.body.contains("<x>"));
    assert!(
        group.body.contains("badge level display-strong"),
        "{}",
        group.body
    );
}

/// A facet fragment's label rows and priority rows, as [`html_facets`] reads them.
type HtmlFacets = (Vec<(String, u64)>, Vec<(Option<u64>, u64)>);

/// The `(kind, term, count)` rows of a facet fragment as the HTML shows them: labels under
/// their heading, then priorities under theirs, each in the page's order, with a priority's
/// `pN` read back as `N` and `unset` as none.
fn html_facets(body: &str) -> HtmlFacets {
    fn rows(part: &str) -> Vec<(String, u64)> {
        part.split("<span class='facet-term'>")
            .skip(1)
            .map(|row| {
                let (term, rest) = row
                    .split_once("</span> <span class='facet-count'>(")
                    .unwrap();
                let count = rest.split(')').next().unwrap().parse().unwrap();
                let term = term
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&quot;", "\"")
                    .replace("&#39;", "'")
                    .replace("&amp;", "&");
                (term, count)
            })
            .collect()
    }
    let (labels, priorities) = body.split_once("<h3>Priorities</h3>").unwrap_or((body, ""));
    let priorities = rows(priorities)
        .into_iter()
        .map(|(term, count)| {
            let priority = match term.as_str() {
                "unset" => None,
                p => Some(p.strip_prefix('p').unwrap().parse().unwrap()),
            };
            (priority, count)
        })
        .collect();
    (rows(labels), priorities)
}

/// Ledger #3782: the facet fragment's JSON face carries exactly the counts its HTML shows,
/// under every filter the HTML honors and over a `ledgers=` union, and reveals nothing from
/// a ledger the viewer cannot read. A browser still gets HTML.
#[test]
fn the_facet_json_face_carries_the_counts_the_html_shows() {
    let mut grants = grants_for("default", Authority::Read).unwrap();
    grants.extend(grants_for("crew", Authority::Read).unwrap());
    let server = Server::start_with_ledgers(
        ikigai_gonk::rules::DEFAULT_RULES,
        grants,
        Vec::new(),
        &["default", "crew", "private"],
    );
    let ttl = r#"@prefix l: <https://ikigai-rs.dev/ns/ledger#> .
        @prefix d: <http://purl.org/dc/terms/> .
        <urn:facet-json:NAME:1> a l:Item; l:number 1; d:title "NAME team one"; l:status l:open;
          l:label "team", "shared", "c++ & café <x>"; l:priority 1 .
        <urn:facet-json:NAME:2> a l:Item; l:number 2; d:title "NAME team two"; l:status l:open;
          l:label "team"; l:priority 0 .
        <urn:facet-json:NAME:3> a l:Item; l:number 3; d:title "NAME unset"; l:status l:open;
          l:label "other" .
        <urn:facet-json:NAME:4> a l:Item; l:number 4; d:title "NAME closed"; l:status l:closed;
          l:label "team", "done"; l:priority 2 ."#;
    for name in ["default", "crew"] {
        load(
            &server,
            &format!("urn:iki:ledger:graph:{name}"),
            &ttl.replace("NAME", name),
        );
    }
    load(
        &server,
        "urn:iki:ledger:graph:private",
        &ttl.replace("NAME", "private")
            .replace("\"shared\"", "\"secret\""),
    );
    let json = |query: &str| -> serde_json::Value {
        let response = server.raw(
            "GET",
            &format!("/l/default/facet?{query}"),
            &[("Accept", "application/json".to_string())],
            "",
        );
        assert_eq!(response.status, 200, "{query}: {response:?}");
        assert!(
            response
                .head
                .to_ascii_lowercase()
                .contains("content-type: application/json"),
            "{query}: {response:?}"
        );
        serde_json::from_str(&response.body).unwrap_or_else(|e| panic!("{e}: {response:?}"))
    };
    let union = "ledgers=default,crew,private";
    let mut nonempty = 0;
    for scope in ["", union] {
        for filter in [
            "",
            "labels=team",
            "labels=team,shared",
            "labels=team&without=shared",
            "text=TEAM",
            "priority=1",
            "priority=0,none",
            "status=closed",
            "status=all&labels=team",
            "labels=missing",
        ] {
            let query = [scope, filter]
                .iter()
                .filter(|q| !q.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join("&");
            let html = server.page(&format!("/l/default/facet?{query}"), None);
            assert_eq!(html.status, 200, "{query}: {html:?}");
            let (labels, priorities) = html_facets(&html.body);
            let doc = json(&query);
            let keys: Vec<&str> = doc
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            let mut sorted = keys.clone();
            sorted.sort();
            assert_eq!(
                sorted,
                ["labels", "ledger", "ledgers", "priorities", "schema"],
                "{query}: {doc}"
            );
            assert_eq!(doc["schema"], 1, "{query}");
            assert_eq!(doc["ledger"], "default", "{query}");
            if scope.is_empty() {
                assert_eq!(doc["ledgers"], serde_json::Value::Null, "{query}");
            } else {
                assert_eq!(doc["ledgers"], serde_json::json!(["crew", "default"]));
            }
            let json_labels: Vec<(String, u64)> = doc["labels"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| {
                    assert_eq!(row.as_object().unwrap().len(), 2, "{row}");
                    (
                        row["label"].as_str().unwrap().to_string(),
                        row["count"].as_u64().unwrap(),
                    )
                })
                .collect();
            let json_priorities: Vec<(Option<u64>, u64)> = doc["priorities"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| {
                    assert_eq!(row.as_object().unwrap().len(), 2, "{row}");
                    (row["priority"].as_u64(), row["count"].as_u64().unwrap())
                })
                .collect();
            assert_eq!(json_labels, labels, "{query}: {html:?}");
            assert_eq!(json_priorities, priorities, "{query}: {html:?}");
            if !labels.is_empty() {
                nonempty += 1;
            }
            // What the viewer cannot read is in neither face.
            assert!(!html.body.contains("secret"), "{query}: {html:?}");
            assert!(!doc.to_string().contains("secret"), "{query}: {doc}");
        }
    }
    assert!(nonempty >= 16, "the filters must mostly match something");
    // The union counts the two readable ledgers and nothing from the third.
    let doc = json(&format!("{union}&labels=team"));
    assert_eq!(
        doc["labels"],
        serde_json::json!([
            {"label": "c++ & café <x>", "count": 2},
            {"label": "shared", "count": 2},
            {"label": "team", "count": 4},
        ])
    );
    assert_eq!(
        doc["priorities"],
        serde_json::json!([{"priority": 0, "count": 2}, {"priority": 1, "count": 2}])
    );
    let single = json("priority=none");
    assert_eq!(
        single["priorities"],
        serde_json::json!([{"priority": null, "count": 1}])
    );
    // The fields are in the documented order.
    let raw = server.raw(
        "GET",
        "/l/default/facet?as=application/json",
        &[("Accept", CHROME_ACCEPT.to_string())],
        "",
    );
    assert_eq!(raw.status, 200, "{raw:?}");
    let at = |field: &str| raw.body.find(&format!("\"{field}\":")).unwrap();
    assert!(
        at("schema") < at("ledger")
            && at("ledger") < at("ledgers")
            && at("ledgers") < at("labels")
            && at("labels") < at("priorities"),
        "{raw:?}"
    );
    // `?as=` beats a browser's Accept; a browser alone gets the unchanged HTML.
    assert!(
        raw.head
            .to_ascii_lowercase()
            .contains("content-type: application/json"),
        "{raw:?}"
    );
    let browser = server.page("/l/default/facet", None);
    assert!(
        browser
            .head
            .to_ascii_lowercase()
            .contains("content-type: text/html"),
        "{browser:?}"
    );
    assert!(browser.body.contains("id='listing-facet'"), "{browser:?}");
    // A ledger the viewer cannot read is refused in either face.
    for accept in ["application/json", CHROME_ACCEPT] {
        let refused = server.raw(
            "GET",
            "/l/private/facet?ledgers=default",
            &[("Accept", accept.to_string())],
            "",
        );
        assert_eq!(refused.status, 403, "{refused:?}");
        assert!(!refused.body.contains("secret"), "{refused:?}");
    }
    assert_eq!(
        server
            .raw(
                "GET",
                "/l/default/facet?as=text/plain",
                &[("Accept", CHROME_ACCEPT.to_string())],
                "",
            )
            .status,
        406
    );
}

/// Cookies ignore the port, so a page on another localhost port (ledger #880) can set a
/// second `gonk_session` cookie with a longer `Path` (`document.cookie = "gonk_session=<a
/// token of its own>; Path=/l"`). The browser then sends it FIRST, ahead of the HttpOnly one
/// gonk set, and gonk never sets a second. The request used to run as whichever session came
/// first; with two `gonk_session` cookies it is now signed in as nobody.
#[test]
fn two_session_cookies_sign_the_request_in_as_nobody() {
    let server = Server::start();
    let scopes = grants_for("default", Authority::Write).unwrap();
    let (mine, _) = sign_in(&server, "brian", &scopes);
    let other = Authenticator::named("other");
    let invite = identity::invite(
        &server.layout,
        "other",
        &scopes,
        false,
        30,
        identity::now_seconds(),
    )
    .unwrap();
    let c = challenge(&server, "register-options");
    let enrolled = server.json(
        "/auth/register",
        &other.register_body_labeled(&c, &invite, &server.origin(), "other"),
    );
    assert_eq!(enrolled.status, 200, "{enrolled:?}");
    let c = challenge(&server, "login-options");
    let login = server.json("/auth/login", &other.login_body(&c, &server.origin(), 1));
    assert_eq!(login.status, 200, "{login:?}");
    let theirs = common::session_cookie(&login.head).expect("the token rides in the cookie");

    let session = |cookie: String| {
        server.raw(
            "GET",
            "/auth/session",
            &[
                ("Cookie", cookie),
                ("Sec-Fetch-Site", "same-origin".to_string()),
            ],
            "",
        )
    };
    let name = identity::SESSION_COOKIE;
    let got = session(format!("{name}={theirs}; {name}={mine}"));
    assert_eq!(got.status, 200, "{got:?}");
    assert!(
        !got.body.contains("\"other\""),
        "the browser is signed in as the passkey another port's page chose: {}",
        got.body
    );
    assert_eq!(got.body.trim(), "{}", "signed in as nobody: {}", got.body);
    // Either order, and with an unrelated cookie between them.
    let got = session(format!("{name}={mine}; theme=dark; {name}={theirs}"));
    assert_eq!(got.body.trim(), "{}", "{}", got.body);
    // One cookie still signs in, beside unrelated ones.
    let got = session(format!("theme=dark; {name}={mine}"));
    assert!(got.body.contains("\"writeSeconds\""), "{}", got.body);
}

/// The passkey resource answers only for the session the request's cookie names, whatever
/// route reached it. Through `/auth/{op}` the door hands it that session's key (ledger #4363);
/// a request that reaches it another way (`/iki/gonk/passkey/session`) carries only the
/// person, and used to be answered from, and refresh, the person's NEWEST session: here the
/// phone's, when the laptop asked. It is now answered as nobody.
#[test]
fn the_passkey_resource_never_answers_for_another_session_of_the_person() {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use base64::Engine;
    let server = Server::start();
    let scopes = grants_for("default", Authority::Write).unwrap();
    let laptop = Authenticator::named("laptop");
    let phone = Authenticator::named("phone");
    let invite = identity::invite(
        &server.layout,
        "brian",
        &scopes,
        false,
        30,
        identity::now_seconds(),
    )
    .unwrap();
    let c = challenge(&server, "register-options");
    let enrolled = server.json(
        "/auth/register",
        &laptop.register_body_labeled(&c, &invite, &server.origin(), "laptop"),
    );
    assert_eq!(enrolled.status, 200, "{enrolled:?}");
    let person = identity::read_passkeys(&server.layout).unwrap()
        [&URL_SAFE_NO_PAD.encode(&laptop.id)]
        .person
        .clone();
    let (code, _, _) =
        identity::invite_person(&server.layout, &person, 30, identity::now_seconds()).unwrap();
    let c = challenge(&server, "register-options");
    let enrolled = server.json(
        "/auth/register",
        &phone.register_body_labeled(&c, &code, &server.origin(), "phone"),
    );
    assert_eq!(enrolled.status, 200, "{enrolled:?}");
    let login = |auth: &Authenticator| {
        let c = challenge(&server, "login-options");
        let login = server.json("/auth/login", &auth.login_body(&c, &server.origin(), 1));
        assert_eq!(login.status, 200, "{login:?}");
        common::session_cookie(&login.head).expect("the token rides in the cookie")
    };
    let at_laptop = login(&laptop);
    std::thread::sleep(Duration::from_millis(1100));
    let _at_phone = login(&phone);

    let get = |path: &str| {
        server.raw(
            "GET",
            path,
            &[
                (
                    "Cookie",
                    format!("{}={at_laptop}", identity::SESSION_COOKIE),
                ),
                ("Sec-Fetch-Site", "same-origin".to_string()),
            ],
            "",
        )
    };
    let own = get("/auth/session");
    assert_eq!(own.status, 200, "{own:?}");
    assert!(own.body.contains("\"laptop\""), "{}", own.body);
    let other_route = get("/iki/gonk/passkey/session");
    assert!(
        !other_route.body.contains("\"phone\""),
        "the laptop's request was answered for the phone's session: {other_route:?}"
    );
    assert_eq!(other_route.status, 200, "{other_route:?}");
    assert_eq!(
        other_route.body.trim(),
        "{}",
        "answered as signed in as nobody: {other_route:?}"
    );

    // A sign-out by that route ends nothing, and says which route does.
    let ended = server.raw(
        "POST",
        "/iki/gonk/passkey/logout-all",
        &[
            ("Accept", "application/json".to_string()),
            ("Content-Type", "application/json".to_string()),
            ("Origin", server.origin()),
            ("Sec-Fetch-Site", "same-origin".to_string()),
            (
                "Cookie",
                format!("{}={at_laptop}", identity::SESSION_COOKIE),
            ),
        ],
        "",
    );
    assert_eq!(ended.status, 404, "{ended:?}");
    assert!(ended.body.contains("POST /auth/logout-all"), "{ended:?}");
    assert!(
        !ended.body.contains("for that token"),
        "no token was sent: {ended:?}"
    );
    let own = get("/auth/session");
    assert!(
        own.body.contains("\"laptop\""),
        "still signed in: {}",
        own.body
    );
}

/// Issue `verb` on `iri` with `args` at the hub, under the root capability: what a worker and its
/// dispatcher would send, seeded where no browser door may write.
fn as_root(server: &Server, verb: ikigai_core::Verb, iri: &str, args: &[(&str, &str)]) -> String {
    let mut request = ikigai_core::Request::new(verb, ikigai_core::Iri::parse(iri).unwrap());
    for (name, value) in args {
        request = request.with_arg(
            *name,
            ikigai_core::ArgRef::Inline(value.as_bytes().to_vec()),
        );
    }
    let answer = futures::executor::block_on(ikigai_core::Kernel::issue(
        &server.hub,
        request,
        &ikigai_core::Capability::root(),
    ))
    .unwrap_or_else(|e| panic!("{iri}: {e}"));
    String::from_utf8(answer.bytes).unwrap()
}

/// Claim item `id`, hand it back, and record `summary` on that hand-back.
fn handed_back_with(server: &Server, id: &str, summary: &str) {
    use ikigai_core::Verb;
    as_root(
        server,
        Verb::Sink,
        "urn:iki:ledger:claim",
        &[("item", id), ("content", "w1"), ("lease", "1h")],
    );
    as_root(
        server,
        Verb::Sink,
        "urn:iki:ledger:comment",
        &[("item", id), ("content", "done"), ("handback", "true")],
    );
    as_root(
        server,
        Verb::Sink,
        &format!("urn:iki:ledger:default:item:{id}:sessions"),
        &[("content", summary)],
    );
}

/// The Agent sessions panel of an item page, or `None` when it has none.
fn sessions_panel(html: &str) -> Option<&str> {
    let panel = html.split("id='sessions-title'").nth(1)?;
    Some(&panel[..panel.find("</section>").expect("a closed section")])
}

/// ★ Ledger #3024: an item page lists the item's agent sessions, raw, newest first, as the
/// ledger's `item:{id}:sessions` face holds them, in a captioned table with column and row
/// headers. A field the harness did not report reads "not reported", never 0; nothing is
/// totaled or priced; an item with no summary has no panel; and a viewer whose grant does not
/// reach the session graph reads the ledger's refusal as a sentence, not a table.
#[test]
fn an_item_page_lists_its_agent_sessions_raw_and_newest_first() {
    let server = Server::start();
    let (_, id) = file(&server, "Worked by two agents");
    let (_, untouched) = file(&server, "Never worked");
    handed_back_with(
        &server,
        &id,
        r#"{"session": "older-run", "machineName": "lawnboy", "harness": "claude",
            "model": "claude-opus-5-5", "exitStatus": 0, "wallClockMs": 1830000,
            "turns": 41, "toolCalls": 118, "inputTokens": 5120, "cachedInputTokens": 880000,
            "cacheCreationTokens": 64000, "outputTokens": 21000}"#,
    );
    std::thread::sleep(Duration::from_millis(20));
    handed_back_with(
        &server,
        &id,
        r#"{"session": "newer-run", "machineName": "dogcow", "harness": "codex",
            "model": "gpt-x", "exitStatus": 1, "wallClockMs": 850}"#,
    );

    for suffix in ["", "/card"] {
        let page = server.page(&format!("/l/default/item/{id}{suffix}"), None);
        assert_eq!(page.status, 200, "{page:?}");
        let panel = sessions_panel(&page.body).unwrap_or_else(|| panic!("no panel: {page:?}"));
        assert!(panel.contains(">Agent sessions</h2>"), "{panel}");
        assert!(panel.contains("2 sessions, newest first"), "{panel}");
        assert!(
            panel.contains("tabindex='0'"),
            "a scrolling table is a stop: {panel}"
        );
        assert!(
            panel.contains(
                "<caption id='sessions-table-title'>Agent sessions on this item, one row each, newest first</caption>"
            ),
            "{panel}"
        );
        for column in [
            "Session",
            "Recorded",
            "Machine",
            "Harness",
            "Model",
            "Exit status",
            "Wall-clock time",
            "Turns",
            "Input tokens",
            "Cached input tokens",
            "Cache creation tokens",
            "Output tokens",
        ] {
            assert!(
                panel.contains(&format!("<th scope='col'>{column}</th>")),
                "{column}: {panel}"
            );
        }
        let newer = panel
            .find("<th scope='row'><code>newer-run</code></th>")
            .unwrap_or_else(|| panic!("no newer row: {panel}"));
        let older = panel
            .find("<th scope='row'><code>older-run</code></th>")
            .unwrap_or_else(|| panic!("no older row: {panel}"));
        assert!(newer < older, "newest first: {panel}");
        let (newer_row, older_row) = (&panel[newer..older], &panel[older..]);
        for said in [
            "lawnboy",
            "claude",
            "claude-opus-5-5",
            "30 min 30 s",
            "41",
            "5,120",
            "880,000",
            "64,000",
            "21,000",
        ] {
            assert!(
                older_row.contains(&format!(">{said}</td>")),
                "{said}: {older_row}"
            );
        }
        assert!(older_row.contains("<time datetime='"), "{older_row}");
        for said in ["dogcow", "codex", "gpt-x", "850 ms"] {
            assert!(
                newer_row.contains(&format!(">{said}</td>")),
                "{said}: {newer_row}"
            );
        }
        // Turns and the four token counts were not reported: words, never a zero.
        assert_eq!(
            newer_row.matches(">not reported</td>").count(),
            5,
            "{newer_row}"
        );
        assert!(!newer_row.contains(">0</td>"), "{newer_row}");
        // Raw: no totals, no prices.
        for absent in ["Total", "total", "$", "cost", "Cost", "price"] {
            assert!(!panel.contains(absent), "{absent}: {panel}");
        }
    }

    // An item with no summary has no panel at all.
    let page = server.page(&format!("/l/default/item/{untouched}"), None);
    assert_eq!(page.status, 200, "{page:?}");
    assert!(sessions_panel(&page.body).is_none(), "{page:?}");

    // A grant from before the session graph (ledger #3661) reads the item, and the ledger's
    // refusal of its sessions as a sentence, with no table.
    let narrow = Server::start_configured(
        ikigai_gonk::rules::DEFAULT_RULES,
        vec![
            "urn:cap:ledger:read:default".to_string(),
            "urn:cap:store:read:graph:urn:iki:ledger:graph:default".to_string(),
        ],
    );
    let (_, id) = first_item(&as_root(
        &narrow,
        ikigai_core::Verb::Sink,
        "urn:iki:ledger:default:append",
        &[("content", "Worked once")],
    ));
    handed_back_with(
        &narrow,
        &id,
        r#"{"session": "a-run", "machineName": "m", "harness": "claude",
            "model": "claude-opus-5-5", "exitStatus": 0, "wallClockMs": 1000}"#,
    );
    let page = narrow.page(&format!("/l/default/item/{id}"), None);
    assert_eq!(page.status, 200, "{page:?}");
    let panel = sessions_panel(&page.body).unwrap_or_else(|| panic!("no panel: {page:?}"));
    assert!(
        panel.contains("agent sessions: this capability does not hold `urn:cap:store:read:graph:urn:iki:ledger:graph:default:session`"),
        "{panel}"
    );
    assert!(!panel.contains("<table"), "{panel}");
    assert!(!panel.contains("a-run"), "{panel}");
}

// ------------------------------------------------------------------ ledger #5488

/// The value of the first hidden field named `name` in `html`, or `None`.
fn hidden_value(html: &str, name: &str) -> Option<String> {
    let mark = format!("name='{name}' type='hidden' value='");
    let at = html.find(&mark)? + mark.len();
    Some(html[at..].chars().take_while(|c| *c != '\'').collect())
}

/// The form in `html` whose `_action` hidden field is `action` (the first such form).
fn form_for<'a>(html: &'a str, action: &str) -> &'a str {
    let mark = format!("name='_action' type='hidden' value='{action}'");
    let at = html
        .find(&mark)
        .unwrap_or_else(|| panic!("no {action} form in: {html}"));
    let start = html[..at]
        .rfind("<form")
        .expect("a form opens before its field");
    let end = at + html[at..].find("</form>").expect("the form closes");
    &html[start..end]
}

/// The two digests an item's page sends back, from the page as drawn.
fn page_digests(html: &str) -> (String, String) {
    let close = form_for(html, "close");
    (
        hidden_value(close, "if_digest").expect("close sends if_digest"),
        hidden_value(close, "if_claim_digest").expect("close sends if_claim_digest"),
    )
}

fn close_with(server: &Server, iri: &str, id: &str, digests: &(String, String)) -> Response {
    server.form(
        &[
            ("_ledger", "default"),
            ("_action", "close"),
            ("_verb", "Sink"),
            ("_id", id),
            ("_then", "card"),
            ("item", iri),
            ("reason", "wontfix"),
            ("if_digest", &digests.0),
            ("if_claim_digest", &digests.1),
        ],
        None,
    )
}

fn claim_for(server: &Server, iri: &str, id: &str, holder: &str) {
    let claimed = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "claim"),
            ("_verb", "Sink"),
            ("_id", id),
            ("_then", "card"),
            ("item", iri),
            ("content", holder),
        ],
        None,
    );
    assert_eq!(claimed.status, 200, "{claimed:?}");
}

fn edit_with(server: &Server, id: &str, content: &str, digest: Option<&str>) -> Response {
    let mut fields = vec![
        ("_ledger", "default"),
        ("_action", "item"),
        ("_id", id),
        ("_then", "card"),
        ("content", content),
        ("priority", "3"),
    ];
    if let Some(digest) = digest {
        fields.push(("if_digest", digest));
    }
    server.form(&fields, None)
}

/// What a refused form's page must carry: the sentence, announced and focused, and, when the
/// action is still on offer, the form drawn back.
fn assert_refused(body: &str, says: &[&str], drawn_back: bool) {
    assert!(body.starts_with("<article class='item-page' "), "{body}");
    let at = body
        .find("id='write-refused'")
        .unwrap_or_else(|| panic!("no refusal sentence: {body}"));
    let tag = &body[body[..at].rfind('<').unwrap()..at + body[at..].find('>').unwrap()];
    assert!(
        tag.contains("role='alert'") && tag.contains("tabindex='-1'") && tag.contains("autofocus"),
        "the sentence is announced and takes focus: {tag}"
    );
    assert!(
        body.contains("Not done: "),
        "said in words, not color: {body}"
    );
    for words in says {
        assert!(body.contains(words), "says {words:?}: {body}");
    }
    assert_eq!(body.contains("data-refused='true'"), drawn_back, "{body}");
}

/// ★ Ledger #5488, deliverable 1: every form that replaces something sends what the page
/// showed. Edit (title, body and priority) and close send the item's `ledger:digest`; close
/// also its `ledger:claimDigest`; reopen sends the digest. Comment and label replace nothing
/// and send neither. The values are the Turtle face's own, as the page was drawn.
#[test]
fn guarded_forms_send_the_digests_the_page_was_drawn_from_5488() {
    let server = Server::start();
    let (iri, id) = file(&server, "Guard me\n\nThe body.");
    let page = server.page(&format!("/l/default/item/{id}"), None);
    assert_eq!(page.status, 200, "{page:?}");
    let ttl = turtle(&server, &id);
    let (digest, claim) = page_digests(&page.body);
    assert!(
        digest.starts_with("sha256:") && claim.starts_with("sha256:"),
        "{page:?}"
    );
    assert!(
        ttl.contains(&digest),
        "the page's digest is the ledger's: {ttl}"
    );
    assert!(
        ttl.contains(&claim),
        "the page's claim digest is the ledger's: {ttl}"
    );
    let edit = form_for(&page.body, "item");
    assert_eq!(
        hidden_value(edit, "if_digest").as_deref(),
        Some(digest.as_str())
    );
    assert!(hidden_value(edit, "if_claim_digest").is_none(), "{edit}");
    for unguarded in ["comment", "label", "claim", "defer"] {
        let form = form_for(&page.body, unguarded);
        assert!(
            !form.contains("if_digest") && !form.contains("if_claim_digest"),
            "{unguarded} replaces nothing, so sends no digest: {form}"
        );
    }
    let closed = close_with(&server, &iri, &id, &(digest, claim));
    assert_eq!(closed.status, 200, "{closed:?}");
    assert!(closed.body.contains("closed · wontfix"), "{closed:?}");
    let reopen = form_for(&closed.body, "reopen");
    let now = turtle(&server, &id);
    let reopen_digest = hidden_value(reopen, "if_digest").expect("reopen sends if_digest");
    assert!(now.contains(&reopen_digest), "{reopen}");
    assert!(
        hidden_value(reopen, "if_claim_digest").is_none(),
        "{reopen}"
    );
    let reopened = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "reopen"),
            ("_verb", "Sink"),
            ("_id", &id),
            ("_then", "card"),
            ("item", &iri),
            ("if_digest", &reopen_digest),
        ],
        None,
    );
    assert_eq!(reopened.status, 200, "{reopened:?}");
    assert!(reopened.body.contains(">Close<"), "{reopened:?}");
}

/// ★ Ledger #5488, deliverables 2 and 3: a claim that lands between drawing the page and
/// pressing Close refuses the close. The page says who claimed it and that nothing was
/// closed, keeps the reason chosen, shows the item as it is now, and offers one deliberate
/// step naming what it will do, carrying the new digests. A second change before that step
/// is refused again; with nothing in between, it closes.
#[test]
fn a_claim_in_between_refuses_the_close_and_going_ahead_is_one_step_5488() {
    let server = Server::start();
    let (iri, id) = file(&server, "Close me");
    let page = server.page(&format!("/l/default/item/{id}"), None);
    let shown = page_digests(&page.body);
    claim_for(&server, &iri, &id, "lawnboy-claude");

    let refused = close_with(&server, &iri, &id, &shown);
    assert_eq!(refused.status, 200, "{refused:?}");
    assert_refused(
        &refused.body,
        &[
            "lawnboy-claude claimed this just now. Nothing was closed.",
            "Close anyway and end lawnboy-claude",
            "aria-describedby='write-refused'",
        ],
        true,
    );
    assert!(
        !refused.body.contains("closed · wontfix"),
        "nothing was closed: {refused:?}"
    );
    let close = form_for(&refused.body, "close");
    assert!(
        close.contains("selected") && close.contains(">wontfix<"),
        "the reason chosen is kept: {close}"
    );
    let fresh = page_digests(&refused.body);
    assert_ne!(fresh.1, shown.1, "the form carries the new claim digest");
    assert!(turtle(&server, &id).contains(&fresh.1));

    // A second change before going ahead: refused again, by the same rules.
    let released = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "claim"),
            ("_verb", "Delete"),
            ("_id", &id),
            ("_then", "card"),
            ("item", &iri),
        ],
        None,
    );
    assert_eq!(released.status, 200, "{released:?}");
    let again = close_with(&server, &iri, &id, &fresh);
    assert_refused(
        &again.body,
        &[
            "lawnboy-claude&apos;s claim was released just now. Nothing was closed.",
            ">Close anyway<",
        ],
        true,
    );
    assert!(!again.body.contains("closed · wontfix"), "{again:?}");

    // Going ahead with what the refusal showed closes it, ending the claim.
    let ahead = close_with(&server, &iri, &id, &page_digests(&again.body));
    assert_eq!(ahead.status, 200, "{ahead:?}");
    assert!(ahead.body.contains("closed · wontfix"), "{ahead:?}");
    assert!(!ahead.body.contains("write-refused"), "{ahead:?}");
}

/// ★ Ledger #5488: an edit that lands in between refuses a save from the older page. The text
/// and priority its person typed come back in the form, the card shows the newer text, and
/// "Save over the newer text" goes ahead.
#[test]
fn an_edit_in_between_refuses_the_save_and_keeps_the_text_5488() {
    let server = Server::start();
    let (_, id) = file(&server, "Edit me\n\nFirst body.");
    let page = server.page(&format!("/l/default/item/{id}"), None);
    let shown = hidden_value(form_for(&page.body, "item"), "if_digest").unwrap();
    let theirs = edit_with(&server, &id, "Edit me\n\nTheir newer body.", None);
    assert_eq!(
        theirs.status, 200,
        "an unguarded write from an older page is accepted: {theirs:?}"
    );

    let mine = "Edit me\n\nMy careful <rewrite> & more.";
    let refused = edit_with(&server, &id, mine, Some(&shown));
    assert_eq!(refused.status, 200, "{refused:?}");
    assert_refused(
        &refused.body,
        &[
            "changed this just now. Nothing was saved.",
            "Save over the newer text",
        ],
        true,
    );
    assert!(
        refused.body.contains("Their newer body."),
        "the card shows the item as it is now: {refused:?}"
    );
    assert!(
        refused
            .body
            .contains("My careful &lt;rewrite&gt; &amp; more."),
        "what was typed is kept: {refused:?}"
    );
    let edit = form_for(&refused.body, "item");
    assert!(
        edit.contains("<option selected='selected' value='3'>"),
        "the priority chosen is kept: {edit}"
    );
    assert!(
        refused.body.contains("<details id='item-edit' open"),
        "{refused:?}"
    );

    let fresh = hidden_value(edit, "if_digest").unwrap();
    let saved = edit_with(&server, &id, mine, Some(&fresh));
    assert_eq!(saved.status, 200, "{saved:?}");
    assert!(!saved.body.contains("write-refused"), "{saved:?}");
    assert!(turtle(&server, &id).contains("My careful <rewrite> & more."));
}

/// ★ Ledger #5488: a close, and a hand-back, that land in between each refuse a close sent
/// from the older page, each said in its own words.
#[test]
fn a_close_or_a_hand_back_in_between_refuses_the_close_5488() {
    let server = Server::start();
    let (iri, id) = file(&server, "Closed twice");
    let page = server.page(&format!("/l/default/item/{id}"), None);
    let shown = page_digests(&page.body);
    let first = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "close"),
            ("_id", &id),
            ("_then", "card"),
            ("item", &iri),
            ("reason", "done"),
        ],
        None,
    );
    assert_eq!(first.status, 200, "{first:?}");
    let refused = close_with(&server, &iri, &id, &shown);
    assert_refused(
        &refused.body,
        &["closed this just now. Nothing was closed."],
        false,
    );
    assert!(
        refused.body.contains("closed · done"),
        "shown as it is now: {refused:?}"
    );
    assert!(refused.body.contains(">Reopen<"), "{refused:?}");

    let (iri, id) = file(&server, "Handed back");
    claim_for(&server, &iri, &id, "lawnboy-claude");
    let page = server.page(&format!("/l/default/item/{id}"), None);
    let shown = page_digests(&page.body);
    let handed = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "comment"),
            ("_id", &id),
            ("_then", "card"),
            ("item", &iri),
            ("content", "Done, see the PR."),
            ("handback", "true"),
        ],
        None,
    );
    assert_eq!(handed.status, 200, "{handed:?}");
    let refused = close_with(&server, &iri, &id, &shown);
    assert_refused(
        &refused.body,
        &[
            "lawnboy-claude handed this back just now. Nothing was closed.",
            ">Close anyway<",
        ],
        true,
    );
    let ahead = close_with(&server, &iri, &id, &page_digests(&refused.body));
    assert!(ahead.body.contains("closed · wontfix"), "{ahead:?}");
}

/// ★ Ledger #5488, the same rules on a listing's row: its Close sends the row's digests as the
/// listing drew it. A claim in between refuses it; the listing comes back saying who claimed it
/// and that nothing was closed, as an alert, with the row as it is now carrying the new digests
/// under a button that names the claim it will end.
#[test]
fn a_listing_rows_close_is_refused_after_a_claim_in_between_5488() {
    let server = Server::start();
    let (iri, id) = file(&server, "Row close");
    let listing = server.page("/l/default", None);
    let row = form_for(&listing.body, "close");
    let shown = (
        hidden_value(row, "if_digest").expect("a row's close sends if_digest"),
        hidden_value(row, "if_claim_digest").expect("a row's close sends if_claim_digest"),
    );
    assert!(turtle(&server, &id).contains(&shown.0), "{row}");
    claim_for(&server, &iri, &id, "lawnboy-claude");
    let refused = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "close"),
            ("_then", "items"),
            ("_status", "open"),
            ("item", &iri),
            ("if_digest", &shown.0),
            ("if_claim_digest", &shown.1),
        ],
        None,
    );
    assert_eq!(refused.status, 200, "{refused:?}");
    assert!(
        refused
            .body
            .contains("</strong>lawnboy-claude claimed #1 just now. Nothing was closed."),
        "{refused:?}"
    );
    let at = refused.body.find("id='write-refused'").unwrap();
    let tag = &refused.body[refused.body[..at].rfind('<').unwrap()..];
    let tag = &tag[..tag.find('>').unwrap()];
    assert!(
        tag.contains("role='alert'") && tag.contains("tabindex='-1'"),
        "the sentence is announced and can take the focus: {tag}"
    );
    assert!(
        refused.body.contains("Row close"),
        "the row is still listed: {refused:?}"
    );
    let row = form_for(&refused.body, "close");
    assert!(
        row.contains("Close anyway and end lawnboy-claude&apos;s claim"),
        "the row's button names the claim it ends: {row}"
    );
    let fresh = (
        hidden_value(row, "if_digest").unwrap(),
        hidden_value(row, "if_claim_digest").unwrap(),
    );
    assert_ne!(fresh.1, shown.1);
    let closed = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "close"),
            ("_then", "items"),
            ("_status", "open"),
            ("item", &iri),
            ("if_digest", &fresh.0),
            ("if_claim_digest", &fresh.1),
        ],
        None,
    );
    assert_eq!(closed.status, 200, "{closed:?}");
    assert!(closed.body.contains("No items match."), "{closed:?}");
}

/// ★ Ledger #5488: Reopen sends what the page showed too. An edit to the closed item in between
/// refuses it, says so, and offers "Reopen anyway" with the new digest.
#[test]
fn an_edit_in_between_refuses_the_reopen_5488() {
    let server = Server::start();
    let (iri, id) = file(&server, "Reopen me\n\nAs filed.");
    let closed = server.form(
        &[
            ("_ledger", "default"),
            ("_action", "close"),
            ("_id", &id),
            ("_then", "card"),
            ("item", &iri),
        ],
        None,
    );
    let shown = hidden_value(form_for(&closed.body, "reopen"), "if_digest").unwrap();
    let theirs = edit_with(&server, &id, "Reopen me\n\nEdited while closed.", None);
    assert_eq!(theirs.status, 200, "{theirs:?}");
    let reopen = |digest: &str| {
        server.form(
            &[
                ("_ledger", "default"),
                ("_action", "reopen"),
                ("_id", &id),
                ("_then", "card"),
                ("item", &iri),
                ("if_digest", digest),
            ],
            None,
        )
    };
    let refused = reopen(&shown);
    assert_eq!(refused.status, 200, "{refused:?}");
    assert_refused(
        &refused.body,
        &[
            "changed this just now. Nothing was reopened.",
            ">Reopen anyway<",
        ],
        true,
    );
    let fresh = hidden_value(form_for(&refused.body, "reopen"), "if_digest").unwrap();
    let ahead = reopen(&fresh);
    assert!(ahead.body.contains(">Close<"), "{ahead:?}");
    assert!(!ahead.body.contains("write-refused"), "{ahead:?}");
}
