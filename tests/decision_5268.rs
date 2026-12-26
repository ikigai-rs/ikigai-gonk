//! Ledger [#5268](http://localhost:1062/l/default/item/5268): `/decision` lists the hand-backs
//! and the `needs-person` items the reader may decide, across every ledger the reader may read.
//!
//! Three ledgers: `a`, where the reader holds read and close; `bee`, read only; and `sea`, no
//! grant at all. (`b` and `c` would be single letters every page is full of, so a test that the
//! page "never contains c" could not be written over them; the roles are the same.) The page is
//! asked through the HTTP door's own kernel, under the reader's capability, as the door would.
//! The failed-part sentences are in `src/decision.rs`'s unit tests, over the same `compose` the
//! page draws from.

use std::sync::Arc;

use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_ledger::Ledger;
use ikigai_store::DurableStore;
use serde_json::Value;

struct Server {
    hub: Arc<Kernel>,
    http: Arc<Kernel>,
    _config: tempfile::TempDir,
}

fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).expect("a test IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

impl Server {
    fn start(configured: &[&str], label: Option<&str>) -> Server {
        let config = tempfile::tempdir().unwrap();
        let layout = quic::Layout::in_config_home(config.path());
        let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
        let passkeys = Arc::new(Passkeys::new(layout, 1062));
        let face = Arc::new(web::Web {
            hub: Arc::clone(&hub),
            ledgers: configured.iter().map(|s| s.to_string()).collect(),
            browse_roots: Vec::new().into(),
            passkeys,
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
            decision: ikigai_gonk::decision::Settings::parse(label).unwrap(),
        });
        let http = Arc::new(doors::http_kernel(Arc::clone(&hub), web::space(face)));
        Server {
            hub,
            http,
            _config: config,
        }
    }

    fn act(&self, ledger: &str, action: &str, args: &[(&str, &str)]) {
        let prefix = Ledger::parse(ledger).unwrap().prefix();
        futures::executor::block_on(Kernel::issue(
            &self.hub,
            request(Verb::Sink, &format!("{prefix}{action}"), args),
            &Capability::root(),
        ))
        .unwrap_or_else(|e| panic!("{ledger} {action}: {e}"));
    }

    fn file(&self, ledger: &str, title: &str, extra: &[(&str, &str)]) {
        let mut args = vec![("content", title)];
        args.extend_from_slice(extra);
        self.act(ledger, "append", &args);
    }

    /// Claimed by a named worker, then handed back by it.
    fn hand_back(&self, ledger: &str, item: &str) {
        self.act(
            ledger,
            "claim",
            &[
                ("item", item),
                ("content", "worker-pseudonym-7"),
                ("lease", "PT30M"),
            ],
        );
        self.act(
            ledger,
            "comment",
            &[
                ("item", item),
                ("content", "Done, evidence attached."),
                ("handback", "true"),
            ],
        );
    }

    fn get(&self, cap: &Capability, iri: &str, args: &[(&str, &str)]) -> String {
        let answer = futures::executor::block_on(Kernel::issue(
            &self.http,
            request(Verb::Source, iri, args),
            cap,
        ))
        .unwrap_or_else(|e| panic!("{iri}: {e}"));
        String::from_utf8(answer.bytes).unwrap()
    }

    fn page(&self, cap: &Capability) -> String {
        self.get(cap, ikigai_gonk::decision::PAGE_IRI, &[])
    }

    fn data(&self, cap: &Capability) -> Value {
        let data = self.get(cap, ikigai_gonk::decision::DATA_IRI, &[]);
        let same = self.get(
            cap,
            ikigai_gonk::decision::PAGE_IRI,
            &[("as", "application/json")],
        );
        let data: Value = serde_json::from_str(&data).unwrap();
        let same: Value = serde_json::from_str(&same).unwrap();
        assert_eq!(
            without_time(&data),
            without_time(&same),
            "one function draws both"
        );
        data
    }
}

fn without_time(value: &Value) -> Value {
    let mut value = value.clone();
    value["as_of"] = Value::Null;
    value
}

/// Read and close on `a`, read on `bee`, nothing on `sea`.
fn reader() -> Capability {
    let a = Ledger::parse("a").unwrap();
    let mut scopes = grants_for("a", Authority::Read).unwrap();
    scopes.push(a.cap_close());
    scopes.extend(grants_for("bee", Authority::Read).unwrap());
    Capability::scoped(scopes)
}

fn three_ledgers() -> Server {
    let server = Server::start(&["a", "bee", "sea"], None);
    server.file("a", "Hand-back in alpha ledger", &[]);
    server.hand_back("a", "1");
    server.file("bee", "Hand-back in the read-only ledger", &[]);
    server.hand_back("bee", "1");
    server.file(
        "sea",
        "Hand-back nobody here may see",
        &[("labels", "needs-person")],
    );
    server.hand_back("sea", "1");
    server
}

#[test]
fn a_hand_back_is_listed_only_where_the_reader_may_decide_and_an_unreadable_ledger_leaves_no_trace()
{
    let server = three_ledgers();
    let cap = reader();
    let page = server.page(&cap);
    assert!(page.contains("Hand-back in alpha ledger"), "{page}");
    assert!(
        page.contains("Close or send back a#1: Hand-back in alpha ledger"),
        "{page}"
    );
    assert!(!page.contains("read-only ledger"), "{page}");
    // `sea` is never named, linked or counted.
    for trace in ["sea", "nobody here may see"] {
        assert!(!page.contains(trace), "{trace}: {page}");
    }
    assert!(
        page.contains("Every part was read: the 2 ledgers you may read"),
        "{page}"
    );
    assert!(page.contains("1 thing waits for you."), "{page}");
    assert!(page.contains("<h2 id=\"decision-review\">Waiting for review</h2>"));
    assert!(!page.contains("Needs a person"), "{page}");

    let data = server.data(&cap);
    let text = data.to_string();
    for trace in ["sea", "nobody here may see"] {
        assert!(!text.contains(trace), "{trace}: {text}");
    }
    assert_eq!(data["ledgers"], 2);
    let parts: Vec<&str> = data["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["ledger"].as_str().unwrap())
        .collect();
    assert_eq!(parts, ["a", "bee"]);
    assert!(data["parts"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["outcome"] == "read"));
    let rows = data["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{text}");
    assert_eq!(rows[0]["ledger"], "a");
    assert_eq!(rows[0]["group"], "review");
    assert_eq!(rows[0]["href"], "/l/a/item/1");
}

/// The page counts and ranks work, never people: the worker who held and handed back the item is
/// not named, and no row or part carries a person, a per-person count or a duration per person.
#[test]
fn no_person_is_named_counted_or_timed() {
    let server = three_ledgers();
    let cap = reader();
    let page = server.page(&cap);
    let data = server.data(&cap);
    assert!(!page.contains("worker-pseudonym-7"), "{page}");
    let text = data.to_string();
    assert!(!text.contains("worker-pseudonym-7"), "{text}");
    let person_words = [
        "holder",
        "author",
        "principal",
        "per_person",
        "median",
        "streak",
    ];
    for row in data["rows"].as_array().unwrap() {
        for key in row.as_object().unwrap().keys() {
            assert!(
                !person_words.iter().any(|w| key.contains(w)),
                "{key}: {row}"
            );
        }
    }
    // The decision section, not the frame around it (whose sign-in form has a placeholder).
    let start = page.find("id='decision'").expect(&page);
    let section = &page[start..page.find("</main>").unwrap()];
    for word in person_words {
        assert!(!section.to_lowercase().contains(word), "{word}: {section}");
    }
}

#[test]
fn with_nothing_waiting_and_every_ledger_read_it_says_nothing_waits() {
    let server = Server::start(&["a", "bee", "sea"], None);
    server.file("a", "An ordinary open item", &[("priority", "0")]);
    let page = server.page(&reader());
    assert!(page.contains("Nothing waits for your decision."), "{page}");
    assert!(
        page.contains("Every part was read: the 2 ledgers you may read"),
        "{page}"
    );
}

/// A `needs-person` item comes before an older, higher-priority hand-back, under its own
/// heading; an item that is both is listed once, in the first group.
#[test]
fn a_needs_person_item_comes_first_under_its_own_heading_and_once() {
    let server = Server::start(&["a"], None);
    server.file("a", "Older urgent hand-back", &[("priority", "0")]);
    server.hand_back("a", "1");
    server.file(
        "a",
        "Only a person can say",
        &[("labels", "needs-person"), ("priority", "3")],
    );
    server.file(
        "a",
        "Both labeled and handed back",
        &[("labels", "needs-person")],
    );
    server.hand_back("a", "3");
    let page = server.page(&reader());
    let needs = page.find("Needs a person</h2>").expect(&page);
    let review = page.find("Waiting for review</h2>").expect(&page);
    let labeled = page.find("Only a person can say").unwrap();
    let older = page.find("Older urgent hand-back").unwrap();
    assert!(
        needs < labeled && labeled < review && review < older,
        "{page}"
    );
    assert_eq!(
        page.matches("Both labeled and handed back").count(),
        1,
        "{page}"
    );
    let both = page.find("Both labeled and handed back").unwrap();
    assert!(needs < both && both < review, "{page}");
    assert!(page.contains("3 things wait for you."), "{page}");
}

/// `gonk.decision.label` names the label; the default's word then means nothing here.
#[test]
fn the_label_is_the_configured_one() {
    let server = Server::start(&["a"], Some("ask-a-human"));
    server.file(
        "a",
        "Labeled the default word",
        &[("labels", "needs-person")],
    );
    server.file(
        "a",
        "Labeled the configured word",
        &[("labels", "ask-a-human")],
    );
    let page = server.page(&reader());
    assert!(page.contains("Labeled the configured word"), "{page}");
    assert!(!page.contains("Labeled the default word"), "{page}");
    assert!(page.contains("Labeled ask-a-human"), "{page}");
}

/// Inside a group, four items in section 3's order, and the first row's line names its reason.
#[test]
fn four_items_are_in_order_and_the_first_says_why() {
    let server = Server::start(&["a"], None);
    let label = [("labels", "needs-person")];
    server.file("a", "Unset priority", &label);
    server.file("a", "Priority four", &[label[0], ("priority", "4")]);
    server.file("a", "Priority zero", &[label[0], ("priority", "0")]);
    server.file("a", "Blocks one item", &[label[0], ("priority", "2")]);
    server.file("a", "Blocked work", &[]);
    server.act(
        "a",
        "link",
        &[("item", "4"), ("type", "blocks"), ("content", "5")],
    );
    let page = server.page(&reader());
    let at = |title: &str| {
        page.find(title)
            .unwrap_or_else(|| panic!("{title}: {page}"))
    };
    let order = [
        at("Blocks one item"),
        at("Priority zero"),
        at("Priority four"),
        at("Unset priority"),
    ];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{page}");
    assert!(
        page.contains("First because it blocks 1 open item."),
        "{page}"
    );
}

/// The page is whole without scripts: every row, sentence and link is in the HTML the server
/// sends, and the only script it carries is the frame's. Its rows are lists of text, not a table,
/// so nothing in it is wider than the words it wraps.
#[test]
fn the_page_is_complete_server_rendered_html() {
    let server = three_ledgers();
    let page = server.page(&reader());
    assert!(page.contains("<ol class=\"decision-rows\">"), "{page}");
    assert!(page.contains("<a href=\"/l/a/item/1\">"), "{page}");
    assert!(
        page.contains("<a href=\"/decision\">Check again</a>"),
        "{page}"
    );
    assert!(!page.contains("<table"), "{page}");
    assert!(!page.contains("hx-get=\"/decision"), "{page}");
    assert_eq!(page.matches("<h1").count(), 1, "{page}");
}
