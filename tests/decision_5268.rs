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
        Server::over(DurableStore::in_memory().unwrap(), configured, label)
    }

    fn over(store: DurableStore, configured: &[&str], label: Option<&str>) -> Server {
        let config = tempfile::tempdir().unwrap();
        let layout = quic::Layout::in_config_home(config.path());
        let hub = Arc::new(compose(store));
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

    /// A SPARQL update of `ledger`'s graph, as root: a hand edit no ledger Sink made.
    fn update(&self, ledger: &str, body: &str) {
        let graph = Ledger::parse(ledger).unwrap().graph();
        let update = format!(
            "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>\n\
             PREFIX dcterms: <http://purl.org/dc/terms/>\n\
             WITH <{graph}> {body}"
        );
        futures::executor::block_on(Kernel::issue(
            &self.hub,
            request(
                Verb::Sink,
                "urn:iki:store:graph-update",
                &[("graph", graph.as_str()), ("content", &update)],
            ),
            &Capability::root(),
        ))
        .unwrap_or_else(|e| panic!("update {ledger}: {e}"));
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
        .with_principal("urn:test:reader")
        .unwrap()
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
    let start = page.find("id=\"decision\"").expect(&page);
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

fn decision_section(page: &str) -> &str {
    let start = page.find("id=\"decision\"").expect(page);
    &page[start..page.find("</main>").unwrap()]
}

/// A real refusal, from the kernel: the page reads only ledgers the header lists, which already
/// requires both of a ledger's read grants, so through the page a store refusal cannot be
/// produced from a grant. The class is checked on the kernel's own refusal of the same read the
/// page makes, and the page's handling of a refused part in `src/decision.rs`'s unit tests
/// (`a_failed_part_is_named_and_the_others_still_list_their_rows`).
#[test]
fn a_refused_read_is_classed_as_refused_with_its_own_sentence() {
    let server = three_ledgers();
    let bee = Ledger::parse("bee").unwrap();
    // Holds `read:bee` but not its graph's store read token.
    let cap = Capability::scoped([bee.cap_read()]);
    for (iri, args) in [
        (
            format!("{}items", bee.prefix()),
            vec![("labels", "needs-person"), ("as", "application/json")],
        ),
        (
            format!("{}items", bee.prefix()),
            vec![("awaiting", "dispatcher"), ("as", "application/json")],
        ),
    ] {
        let error = futures::executor::block_on(Kernel::issue(
            &server.hub,
            request(Verb::Source, &iri, &args),
            &cap,
        ))
        .expect_err("refused");
        assert_eq!(
            ikigai_gonk::decision::Failure::of(&error),
            ikigai_gonk::decision::Failure::Refused,
            "{iri}: {error}"
        );
    }
    assert_eq!(
        ikigai_gonk::decision::Failure::Refused.sentence(),
        "the store refused the read: your grant does not reach it"
    );
}

/// A real time-budget refusal, from the store's own clock: a base of zero runs out before any
/// read answers, for every caller but root, who seeds. Every part fails; nothing says "Nothing
/// waits", and none of the store's own words reach the page.
#[test]
fn a_read_over_its_time_budget_says_so_and_claims_no_all_clear() {
    use ikigai_store::budget::TimeBudget;
    let store = DurableStore::in_memory()
        .unwrap()
        .with_time_budget(TimeBudget::new(std::time::Duration::ZERO).with_max_overdue(64));
    let server = Server::over(store, &["a", "bee"], None);
    server.file("a", "Something", &[]);
    let page = server.page(&reader());
    let section = decision_section(&page);
    assert!(!section.contains("Nothing waits"), "{section}");
    assert!(
        section.contains(
            "Nothing could be read, so this page cannot say whether anything waits for you."
        ),
        "{section}"
    );
    assert!(
        section.contains(">a</a> was not read: the read took longer than your time budget"),
        "{section}"
    );
    for internal in ["ran past", "SPARQL", "ledger #964", "timeout:"] {
        assert!(!section.contains(internal), "{internal}: {section}");
    }
}

/// A real cycle in `a`'s `blocks` links. Hand-backs are listed by `items awaiting=dispatcher`
/// (ledger #5270), which ranks nothing, so a cycle no longer keeps them off the page: the
/// labeled item and the hand-back are both listed and the part is read in full.
#[test]
fn a_blocks_cycle_no_longer_hides_the_hand_backs() {
    let server = Server::start(&["a"], None);
    server.file("a", "Labeled and listed", &[("labels", "needs-person")]);
    server.file("a", "Second, handed back", &[]);
    server.act(
        "a",
        "link",
        &[("item", "1"), ("type", "blocks"), ("content", "2")],
    );
    server.update(
        "a",
        "INSERT { ?b ledger:blocks ?a } WHERE { ?a ledger:blocks ?b }",
    );
    server.hand_back("a", "2");
    let page = server.page(&reader());
    let section = decision_section(&page);
    assert!(section.contains("Labeled and listed"), "{section}");
    assert!(section.contains("Second, handed back"), "{section}");
    assert!(!section.contains("cycle"), "{section}");
    let data = server.data(&reader());
    assert_eq!(data["parts"][0]["outcome"], "read", "{}", data["parts"]);
}

/// Step 1's case it could not count (ledger #5270): an item that is claimed AND blocked counts
/// toward its blocker, so the blocker ranks above a row of a better priority that blocks nothing.
/// The count is the ledger's `blocking` on the row.
#[test]
fn a_claimed_item_that_is_also_blocked_counts_toward_its_blocker() {
    let server = Server::start(&["a"], None);
    let label = ("labels", "needs-person");
    server.file("a", "Blocks claimed work", &[label, ("priority", "4")]);
    server.file(
        "a",
        "Priority zero, blocks nothing",
        &[label, ("priority", "0")],
    );
    server.file("a", "Claimed and blocked", &[]);
    server.act(
        "a",
        "link",
        &[("item", "1"), ("type", "blocks"), ("content", "3")],
    );
    server.act(
        "a",
        "claim",
        &[
            ("item", "3"),
            ("content", "worker-pseudonym-7"),
            ("lease", "PT30M"),
        ],
    );
    let data = server.data(&reader());
    let rows = data["rows"].as_array().unwrap();
    assert_eq!(rows[0]["number"], 1, "{data}");
    assert_eq!(rows[0]["blocks"], 1, "{data}");
    assert_eq!(rows[1]["blocks"], 0, "{data}");
    let page = server.page(&reader());
    let (first, second) = (
        page.find("Blocks claimed work").expect(&page),
        page.find("Priority zero, blocks nothing").expect(&page),
    );
    assert!(first < second, "{page}");
    assert!(
        page.contains("First because it blocks 1 open item."),
        "{page}"
    );
}

/// `items` answers at most 500 at once: 501 labeled items are all listed, and every part read.
#[test]
fn more_labeled_items_than_one_page_are_all_listed() {
    let server = Server::start(&["a"], None);
    for n in 1..=501 {
        server.file(
            "a",
            &format!("Labeled number {n}."),
            &[("labels", "needs-person")],
        );
    }
    let data = server.data(&reader());
    assert_eq!(data["rows"].as_array().unwrap().len(), 501);
    assert_eq!(data["parts"][0]["outcome"], "read", "{}", data["parts"]);
    let page = server.page(&reader());
    assert!(page.contains("501 things wait for you."), "{page}");
    assert!(page.contains("Labeled number 1."), "the oldest is listed");
}

/// A labeled item whose title triple a hand edit removed: whatever the ledger makes of it, the
/// page does not say that nothing waits.
#[test]
fn a_labeled_item_with_its_title_removed_gives_no_all_clear() {
    let server = Server::start(&["a"], None);
    server.file("a", "Losing its title", &[("labels", "needs-person")]);
    server.update(
        "a",
        "DELETE { ?item dcterms:title ?t } WHERE { ?item dcterms:title ?t }",
    );
    let page = server.page(&reader());
    let section = decision_section(&page);
    assert!(!section.contains("Nothing waits"), "{section}");
    let data = server.data(&reader());
    assert!(
        data["rows"].as_array().unwrap().len() == 1 || data["parts"][0]["outcome"] != "read",
        "{data}"
    );
}

/// A hand-back without `ledger:awaitingAt` is ranked by its filing date: a later comment moves
/// neither its place nor its key, and the page claims no wait for it.
#[test]
fn a_hand_back_without_its_date_keeps_its_place_and_key_after_a_comment() {
    let server = Server::start(&["a"], None);
    server.file("a", "Filed first, date lost", &[]);
    server.file("a", "Filed second", &[]);
    server.hand_back("a", "2");
    server.hand_back("a", "1");
    server.update(
        "a",
        "DELETE { ?item ledger:awaitingAt ?at } WHERE { ?item ledger:number 1 ; ledger:awaitingAt ?at }",
    );
    let rows = |data: &Value| -> Vec<(String, String)> {
        data["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["key"].as_str().unwrap().to_string(),
                    r["since_is"].as_str().unwrap().to_string(),
                )
            })
            .collect()
    };
    let before = rows(&server.data(&reader()));
    assert_eq!(before.len(), 2, "{before:?}");
    assert_eq!(before[0].1, "filed-handback-unrecorded", "{before:?}");
    // From a worker, who holds no close grant: a comment that leaves the hand-back standing.
    let worker = Capability::scoped(grants_for("a", Authority::Worker).unwrap());
    futures::executor::block_on(Kernel::issue(
        &server.hub,
        request(
            Verb::Sink,
            &format!("{}comment", Ledger::parse("a").unwrap().prefix()),
            &[("item", "1"), ("content", "A later word on it.")],
        ),
        &worker,
    ))
    .expect("a worker's comment");
    let data = server.data(&reader());
    assert_eq!(rows(&data), before, "{data}");
    let page = server.page(&reader());
    assert!(
        page.contains("handed back, date not recorded; filed <time"),
        "{page}"
    );
}

/// Signed out, the all-clear says it covers only the ledgers a signed-out reader may read; a
/// reader who may read no ledger is told so, and never that nothing waits.
#[test]
fn signed_out_and_no_ledger_sentences() {
    let server = Server::start(&["a"], None);
    let signed_out = Capability::scoped(grants_for("a", Authority::Read).unwrap());
    let page = server.page(&signed_out);
    assert!(
        page.contains(
            "Nothing waits for your decision among the ledgers you may read signed out. Sign in \
             to see yours."
        ),
        "{page}"
    );
    let nobody = Capability::scoped(Vec::<String>::new());
    let page = server.page(&nobody);
    let section = decision_section(&page);
    assert!(
        section.contains("There is no ledger you may read signed out."),
        "{section}"
    );
    for wrong in ["Nothing waits", "0 ledgers"] {
        assert!(!section.contains(wrong), "{wrong}: {section}");
    }
    let data = server.data(&nobody);
    assert_eq!(data["summary"], ikigai_gonk::decision::NO_LEDGER_SIGNED_OUT);
}
