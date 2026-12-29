//! Ledger [#5265](http://localhost:1062/l/default/item/5265): a question a claim's holder asks
//! reaches a person, on `/decision` and on the item's page, and is answered from the page.
//!
//! The pages are asked through the HTTP door's own kernel, under each reader's capability, and
//! the answer is sent through `/act` (`urn:iki:gonk:act`) with exactly the fields the page's form
//! holds, plus the text a person types. The restart cases run a scratch gonk over its socket.

use std::sync::Arc;

use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_ledger::Ledger;
use ikigai_resolve::Resolver;
use ikigai_store::DurableStore;
use serde_json::Value;

const WORKER: &str = "urn:iki:gonk:client:aaaa";
const PERSON: &str = "urn:test:dispatcher";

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
    fn start() -> Server {
        Self::with_hub(compose(DurableStore::in_memory().unwrap()))
    }

    fn with_hub(hub: Kernel) -> Server {
        let config = tempfile::tempdir().unwrap();
        let layout = quic::Layout::in_config_home(config.path());
        let hub = Arc::new(hub);
        let face = Arc::new(web::Web {
            hub: Arc::clone(&hub),
            ledgers: vec!["a".to_string()],
            browse_roots: Vec::new().into(),
            passkeys: Arc::new(Passkeys::new(layout, 1062)),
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
            decision: ikigai_gonk::decision::Settings::parse(None).unwrap(),
        });
        let http = Arc::new(doors::http_kernel(Arc::clone(&hub), web::space(face)));
        Server {
            hub,
            http,
            _config: config,
        }
    }

    fn sink(
        &self,
        cap: &Capability,
        action: &str,
        args: &[(&str, &str)],
    ) -> Result<String, String> {
        let prefix = Ledger::parse("a").unwrap().prefix();
        futures::executor::block_on(Kernel::issue(
            &self.hub,
            request(Verb::Sink, &format!("{prefix}{action}"), args),
            cap,
        ))
        .map(|a| String::from_utf8_lossy(&a.bytes).into_owned())
        .map_err(|e| e.to_string())
    }

    /// Filed, claimed by the worker at epoch 1, and asked about, once per text.
    fn asked(&self, texts: &[&str]) {
        self.sink(
            &Capability::root(),
            "append",
            &[("content", "Migrate the column")],
        )
        .unwrap();
        self.sink(
            &worker(),
            "claim",
            &[("item", "1"), ("content", "worker-1"), ("lease", "PT30M")],
        )
        .unwrap();
        for text in texts {
            self.sink(
                &worker(),
                "comment",
                &[
                    ("item", "1"),
                    ("epoch", "1"),
                    ("asks", "true"),
                    ("content", text),
                ],
            )
            .unwrap();
        }
    }

    fn item_json(&self) -> Value {
        self.source_json("item:1")
    }

    fn source_json(&self, action: &str) -> Value {
        let text = futures::executor::block_on(Kernel::issue(
            &self.hub,
            request(
                Verb::Source,
                &format!("urn:iki:ledger:a:{action}"),
                &[("as", "application/json")],
            ),
            &Capability::root(),
        ))
        .unwrap();
        serde_json::from_slice(&text.bytes).unwrap()
    }

    fn questions(&self) -> Vec<Value> {
        self.item_json()["item"]["comments"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["kind"] == "question")
            .cloned()
            .collect()
    }

    fn get(&self, cap: &Capability, iri: &str) -> String {
        let answer = futures::executor::block_on(Kernel::issue(
            &self.http,
            request(Verb::Source, iri, &[]),
            cap,
        ))
        .unwrap_or_else(|e| panic!("{iri}: {e}"));
        String::from_utf8(answer.bytes).unwrap()
    }

    fn item_page(&self, cap: &Capability) -> String {
        self.get(cap, "urn:iki:gonk:page:item:a:1")
    }

    fn decision(&self, cap: &Capability) -> String {
        self.get(cap, ikigai_gonk::decision::PAGE_IRI)
    }

    /// `/act`, as the browser posts a form: the fields urlencoded in `content`.
    fn act(&self, cap: &Capability, fields: &[(String, String)]) -> Result<String, String> {
        let body = fields
            .iter()
            .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        futures::executor::block_on(Kernel::issue(
            &self.http,
            request(Verb::Sink, "urn:iki:gonk:act", &[("content", &body)]),
            cap,
        ))
        .map(|a| String::from_utf8_lossy(&a.bytes).into_owned())
        .map_err(|e| e.to_string())
    }
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn worker() -> Capability {
    Capability::scoped(grants_for("a", Authority::Worker).unwrap())
        .with_principal(WORKER)
        .unwrap()
}

fn read_only() -> Capability {
    Capability::scoped(grants_for("a", Authority::Read).unwrap())
        .with_principal("urn:test:reader")
        .unwrap()
}

fn with_scope(scope: String) -> Capability {
    let mut scopes = grants_for("a", Authority::Read).unwrap();
    scopes.push(scope);
    Capability::scoped(scopes).with_principal(PERSON).unwrap()
}

/// A dispatcher: the worker's grants (which write the ledger's graph) and `close`.
fn closer() -> Capability {
    let mut scopes = grants_for("a", Authority::Worker).unwrap();
    scopes.push(Ledger::parse("a").unwrap().cap_close());
    Capability::scoped(scopes).with_principal(PERSON).unwrap()
}

/// The write grant, as `grants_for` gives it.
fn writer() -> Capability {
    Capability::scoped(grants_for("a", Authority::Write).unwrap())
        .with_principal("urn:test:writer")
        .unwrap()
}

/// A signed-in browser's navigation: the close scope only as an unproven marker.
fn unproven() -> Capability {
    with_scope(format!(
        "{}{}",
        ikigai_gonk::admit::UNPROVEN_PREFIX,
        Ledger::parse("a").unwrap().cap_close()
    ))
}

/// An attribute's value in one tag, either quote, with the entities the page writes decoded.
fn attribute(tag: &str, name: &str) -> Option<String> {
    for quote in ['"', '\''] {
        let open = format!(" {name}={quote}");
        if let Some(at) = tag.find(&open) {
            let rest = &tag[at + open.len()..];
            let value = &rest[..rest.find(quote)?];
            return Some(
                value
                    .replace("&quot;", "\"")
                    .replace("&#39;", "'")
                    .replace("&lt;", "<")
                    .replace("&gt;", ">")
                    .replace("&amp;", "&"),
            );
        }
    }
    None
}

/// Each answer form on the page: the fields it sends, as a browser would (hidden inputs with
/// their values; the text box's name).
fn answer_forms(page: &str) -> Vec<Vec<(String, String)>> {
    let mut forms = Vec::new();
    let mut rest = page;
    while let Some(at) = rest.find("<form") {
        let form = &rest[at..];
        let end = form.find("</form>").expect("a closed form");
        let body = &form[..end];
        rest = &form[end..];
        let open = &body[..body.find('>').unwrap()];
        if !attribute(open, "class").is_some_and(|c| c.split(' ').any(|w| w == "answer")) {
            continue;
        }
        let mut fields = Vec::new();
        for piece in body.split("<input").skip(1) {
            let tag = &piece[..piece.find('>').unwrap()];
            if let (Some(name), Some(value)) = (attribute(tag, "name"), attribute(tag, "value")) {
                fields.push((name, value));
            }
        }
        assert!(
            body.contains("<textarea"),
            "the form has its text box: {body}"
        );
        forms.push(fields);
    }
    forms
}

fn field<'a>(form: &'a [(String, String)], name: &str) -> &'a str {
    form.iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
        .unwrap_or_else(|| panic!("no {name} in {form:?}"))
}

fn sent(form: &[(String, String)], content: &str) -> Vec<(String, String)> {
    let mut fields = form.to_vec();
    fields.push(("content".to_string(), content.to_string()));
    fields
}

/// Ledger #5360. The PT30M claim expires while the worker waits for a person.
#[test]
fn an_answer_gives_the_worker_one_full_claim_period() {
    use ikigai_core::{Clock, Time};
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TestClock(AtomicU64);
    impl Clock for TestClock {
        fn now(&self) -> Time {
            Time::from_millis(self.0.load(Ordering::SeqCst))
        }
    }

    const START: u64 = 1_798_070_400_000;
    const PERIOD: u64 = 30 * 60 * 1000;
    let clock = Arc::new(TestClock(AtomicU64::new(START)));
    let server =
        Server::with_hub(compose(DurableStore::in_memory().unwrap()).with_clock(clock.clone()));
    server.asked(&["Keep the old column?"]);
    let question = server.questions()[0]["id"].as_str().unwrap().to_owned();

    let answered = START + 2 * PERIOD;
    clock.0.store(answered, Ordering::SeqCst);
    server
        .sink(
            &closer(),
            "note",
            &[
                ("item", "1"),
                ("epoch", "1"),
                ("answers", &question),
                ("content", "Keep it."),
            ],
        )
        .unwrap();
    assert_eq!(server.questions()[0]["state"], "answered");

    for elapsed in [0, PERIOD - 1, PERIOD] {
        clock.0.store(answered + elapsed, Ordering::SeqCst);
        let next = server.source_json("next");
        let stalled = server.source_json("stalled");
        assert_eq!(next["ranking"], serde_json::json!([]));
        assert_eq!(next["excluded"][0]["item"]["number"], 1);
        let why = next["excluded"][0]["why"].as_str().unwrap();
        let count = stalled["stalled"].as_array().unwrap().len();
        let expected = if elapsed == PERIOD {
            ("lease-expired", 1)
        } else {
            ("claimed", 0)
        };
        assert_eq!(
            (why, count),
            expected,
            "(next, stalled count) {elapsed} ms after the answer"
        );
    }
}

/// Rework point 1: the page's own form answers the question, and its `/decision` row goes.
#[test]
fn the_pages_form_answers_the_question_and_its_decision_row_goes() {
    let server = Server::start();
    server.asked(&["Keep the old column for one release?"]);
    let question = server.questions()[0]["id"].as_str().unwrap().to_string();
    assert!(server
        .decision(&closer())
        .contains("Answer the question on"));
    let page = server.item_page(&closer());
    let forms = answer_forms(&page);
    assert_eq!(forms.len(), 1, "{page}");
    assert_eq!(
        field(&forms[0], "answers"),
        question,
        "the form names its question"
    );
    let card = server
        .act(&closer(), &sent(&forms[0], "Keep it for one release."))
        .unwrap();
    let after = &server.questions()[0];
    assert_eq!(after["state"], "answered", "{after}");
    assert_eq!(after["answer"]["by"], PERSON, "{after}");
    let note = server.item_json()["item"]["comments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["answers"] == question.as_str())
        .cloned();
    assert!(
        note.is_some(),
        "the note answers the question, it is no plain note"
    );
    assert!(
        answer_forms(&card).is_empty(),
        "no form for an answered question: {card}"
    );
    assert!(
        card.contains("answered by urn:test:dispatcher at "),
        "{card}"
    );
    let decision = server.decision(&closer());
    assert!(!decision.contains("Answer the question on"), "{decision}");
}

/// Rework point 8: who sees a form. Read only: the question and no form; close, write and an
/// unproven session: one form per waiting question.
#[test]
fn only_a_reader_who_may_answer_gets_a_form_one_per_waiting_question() {
    let server = Server::start();
    server.asked(&["First <b>question</b>?", "Second question?"]);
    let page = server.item_page(&read_only());
    assert!(page.contains("waiting for an answer."), "{page}");
    assert!(
        page.contains("First &lt;b&gt;question&lt;/b&gt;?"),
        "{page}"
    );
    assert!(answer_forms(&page).is_empty(), "{page}");
    assert!(!server.decision(&read_only()).contains("Second question?"));
    for (who, cap) in [
        ("close", closer()),
        ("write", writer()),
        ("unproven", unproven()),
    ] {
        let page = server.item_page(&cap);
        let forms = answer_forms(&page);
        assert_eq!(forms.len(), 2, "{who}: {page}");
        assert_ne!(field(&forms[0], "answers"), field(&forms[1], "answers"));
        assert!(
            !page.contains("<b>question</b>"),
            "{who}: the text is escaped"
        );
    }
}

/// Rework point 8: answered, withdrawn and ended questions have no form, and the page says each
/// state in words.
#[test]
fn answered_withdrawn_and_ended_questions_have_no_form() {
    let server = Server::start();
    server.asked(&["Answer me?"]);
    let form = answer_forms(&server.item_page(&closer())).remove(0);
    server.act(&closer(), &sent(&form, "Yes.")).unwrap();
    let page = server.item_page(&closer());
    assert!(answer_forms(&page).is_empty(), "{page}");
    assert!(
        page.contains(", answered by urn:test:dispatcher at "),
        "{page}"
    );

    // Withdrawn: the holder hands the item back, which ends the wait.
    let server = Server::start();
    server.asked(&["Withdraw me?"]);
    server
        .sink(
            &worker(),
            "comment",
            &[
                ("item", "1"),
                ("content", "Handing back."),
                ("handback", "true"),
            ],
        )
        .unwrap();
    assert_eq!(server.questions()[0]["state"], "withdrawn");
    let page = server.item_page(&closer());
    assert!(answer_forms(&page).is_empty(), "{page}");
    assert!(
        page.contains(", withdrawn, no longer waiting for an answer."),
        "{page}"
    );

    // Ended: the wait was cleared with no answer by a host before 0.28.2 (a hand edit here).
    let server = Server::start();
    server.asked(&["End me?"]);
    let graph = Ledger::parse("a").unwrap().graph();
    futures::executor::block_on(Kernel::issue(
        &server.hub,
        request(
            Verb::Sink,
            "urn:iki:store:graph-update",
            &[
                ("graph", graph.as_str()),
                (
                    "content",
                    &format!(
                        "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>\n\
                         WITH <{graph}> DELETE {{ ?i ledger:awaiting ?w }} WHERE {{ ?i ledger:awaiting ?w }}"
                    ),
                ),
            ],
        ),
        &Capability::root(),
    ))
    .unwrap();
    assert_eq!(server.questions()[0]["state"], "ended");
    let page = server.item_page(&closer());
    assert!(answer_forms(&page).is_empty(), "{page}");
    assert!(
        page.contains("ended: the wait stopped with no answer, and the ledger cannot say why."),
        "{page}"
    );
}

/// Rework point 8: a second answer is refused, names who answered, and writes nothing.
#[test]
fn a_second_answer_is_refused_names_who_answered_and_writes_nothing() {
    let server = Server::start();
    server.asked(&["Only once?"]);
    let form = answer_forms(&server.item_page(&closer())).remove(0);
    server.act(&closer(), &sent(&form, "First.")).unwrap();
    let before = server.item_json()["item"]["comments"]
        .as_array()
        .unwrap()
        .len();
    let second = server
        .act(&writer(), &sent(&form, "Second."))
        .expect_err("the first answer wins");
    assert!(second.contains(PERSON), "it names who answered: {second}");
    let after = server.item_json()["item"]["comments"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(before, after, "nothing is written");
    assert!(!server.item_json().to_string().contains("Second."));
}

mod scratch_gonk;

/// Rework point 8: one `asked` entry is one notification per reader's cursor, also across a
/// restart, and a cursor saved before the question existed shows it exactly once.
#[test]
fn an_asked_question_is_shown_once_per_cursor_across_restarts() {
    const VIEW: &str = "urn:iki:gonk:dispatch:default:item:1";
    let mut gonk = scratch_gonk::Gonk::with_quic("");
    let over_socket =
        |gonk: &scratch_gonk::Gonk, verb: Verb, target: &str, args: &[(&str, &str)]| {
            let (answer, _) = ikigai_ipc::connect(&gonk.socket)
                .unwrap()
                .issue(request(verb, target, args))
                .unwrap();
            serde_json::from_slice::<Value>(&answer.bytes).unwrap_or_else(|_| {
                Value::String(String::from_utf8_lossy(&answer.bytes).into_owned())
            })
        };
    let asked = |look: &Value| {
        look["items"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|i| i["attention"].as_array().cloned().unwrap_or_default())
            .filter(|r| r["kind"] == "asked")
            .count()
    };
    let look = |gonk: &scratch_gonk::Gonk| {
        over_socket(gonk, Verb::Source, VIEW, &[("as", "application/json")])
    };
    let ack = |gonk: &scratch_gonk::Gonk, look: &Value| {
        over_socket(
            gonk,
            Verb::Sink,
            VIEW,
            &[("cursor", look["cursor"].as_str().unwrap())],
        );
    };
    over_socket(
        &gonk,
        Verb::Sink,
        "urn:iki:ledger:default:append",
        &[("content", "Ask about this")],
    );
    // A cursor saved before the question existed.
    let early = look(&gonk);
    assert_eq!(asked(&early), 0);
    ack(&gonk, &early);
    over_socket(
        &gonk,
        Verb::Sink,
        "urn:iki:ledger:default:claim",
        &[("item", "1"), ("content", "worker-1"), ("lease", "PT30M")],
    );
    let said = over_socket(
        &gonk,
        Verb::Sink,
        "urn:iki:ledger:default:comment",
        &[
            ("item", "1"),
            ("epoch", "1"),
            ("asks", "true"),
            ("content", "Which way?"),
        ],
    );
    assert!(said.to_string().contains("asked a question"), "{said}");
    gonk.child.kill().unwrap();
    gonk.child.wait().unwrap();
    gonk.restart();
    let first = look(&gonk);
    assert_eq!(asked(&first), 1, "shown once to the early cursor: {first}");
    ack(&gonk, &first);
    gonk.child.kill().unwrap();
    gonk.child.wait().unwrap();
    gonk.restart();
    let again = look(&gonk);
    assert_eq!(again["cursor_reset"], false, "{again}");
    assert_eq!(
        asked(&again),
        0,
        "seen and acknowledged, not asked again: {again}"
    );
}

/// The `data-digest` on `<article id="item">` in a page or a `/card` fragment.
fn card_digest(page: &str) -> String {
    let tag = page
        .split("<article")
        .skip(1)
        .map(|rest| &rest[..rest.find('>').unwrap()])
        .find(|tag| attribute(tag, "id").as_deref() == Some("item"))
        .unwrap_or_else(|| panic!("no card: {page}"));
    attribute(tag, "data-digest").unwrap_or_else(|| panic!("no digest: {tag}"))
}

/// Rework 2, point 2: the card's digest says what the card shows, not the ledger's token. A
/// write to another item leaves it as it was, in the page and the fragment alike; a comment on
/// this item moves it.
#[test]
fn the_cards_digest_moves_for_this_item_only() {
    let server = Server::start();
    server.asked(&["Keep the old column for one release?"]);
    server
        .sink(
            &Capability::root(),
            "append",
            &[("content", "Another item")],
        )
        .unwrap();
    let card = || server.get(&closer(), "urn:iki:gonk:fragment:item:a:1");
    let edits = || server.get(&writer(), "urn:iki:gonk:fragment:item:a:1");
    let page = server.item_page(&closer());
    let before = card_digest(&card());
    let edit_form = edits();
    assert!(
        edit_form.contains("Edit title, body and priority"),
        "the writer's card has the edit form: {edit_form}"
    );
    let edit_before = card_digest(&edit_form);
    assert_eq!(
        card_digest(&page),
        before,
        "the page and its fragment show the same card"
    );
    for n in 1..=3 {
        server
            .sink(
                &closer(),
                "comment",
                &[("item", "2"), ("content", &format!("Elsewhere {n}"))],
            )
            .unwrap();
    }
    let after_other = card();
    assert_eq!(
        card_digest(&after_other),
        before,
        "three comments on another item do not change this card: {after_other}"
    );
    assert_eq!(
        card_digest(&edits()),
        edit_before,
        "nor a card with the edit form"
    );
    server
        .sink(&closer(), "comment", &[("item", "1"), ("content", "Here")])
        .unwrap();
    assert_ne!(
        card_digest(&card()),
        before,
        "a comment on this item changes its card"
    );
}
