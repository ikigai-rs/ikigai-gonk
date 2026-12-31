//! Ledger [#5488](http://localhost:1062/l/default/item/5488): what a refused page write SAYS is
//! true. The guarded forms and the plain refusals are in `tests/web.rs`; these are the changes in
//! between that a claim digest or an item digest reports without saying which they were.
//!
//! The page and `/act` are asked through the HTTP door's own kernel, under the caller's
//! capability, with exactly the fields the drawn form holds.

use std::sync::Arc;

use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_ledger::Ledger;
use ikigai_store::DurableStore;

const ANN: &str = "urn:test:ann";
const BEN: &str = "urn:test:ben";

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

/// Everything a page offers on the ledger `a`, as `who`.
fn person(who: &str) -> Capability {
    Capability::scoped(grants_for("a", Authority::Write).unwrap())
        .with_principal(who)
        .unwrap()
}

impl Server {
    fn start() -> Server {
        let config = tempfile::tempdir().unwrap();
        let layout = quic::Layout::in_config_home(config.path());
        let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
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

    /// One write to the ledger itself, as `who`: what somebody else did in between.
    fn write(&self, who: &str, verb: Verb, action: &str, args: &[(&str, &str)]) {
        let prefix = Ledger::parse("a").unwrap().prefix();
        futures::executor::block_on(Kernel::issue(
            &self.hub,
            request(verb, &format!("{prefix}{action}"), args),
            &person(who),
        ))
        .unwrap_or_else(|e| panic!("{action} {args:?}: {e}"));
    }

    fn page(&self, cap: &Capability) -> String {
        let answer = futures::executor::block_on(Kernel::issue(
            &self.http,
            request(Verb::Source, "urn:iki:gonk:page:item:a:1", &[]),
            cap,
        ))
        .unwrap();
        String::from_utf8(answer.bytes).unwrap()
    }

    /// `/act` as Ann's browser posts the form in `page` whose `_action` is `action`, with
    /// `typed` over its own fields.
    fn send(&self, page: &str, action: &str, typed: &[(&str, &str)]) -> String {
        self.try_send(page, action, typed)
            .unwrap_or_else(|e| panic!("{action}: {e}"))
    }

    fn try_send(&self, page: &str, action: &str, typed: &[(&str, &str)]) -> Result<String, String> {
        let mut fields = form_fields(page, action);
        fields.extend(typed.iter().map(|(n, v)| (n.to_string(), v.to_string())));
        let body = fields
            .iter()
            .map(|(k, v)| format!("{}={}", encode(k), encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        futures::executor::block_on(Kernel::issue(
            &self.http,
            request(Verb::Sink, "urn:iki:gonk:act", &[("content", &body)]),
            &person(ANN),
        ))
        .map(|a| String::from_utf8_lossy(&a.bytes).into_owned())
        .map_err(|e| e.to_string())
    }
}

fn encode(text: &str) -> String {
    text.bytes().map(|b| format!("%{b:02X}")).collect()
}

/// The hidden fields of the first form in `page` whose `_action` is `action`.
fn form_fields(page: &str, action: &str) -> Vec<(String, String)> {
    let mark = format!("name='_action' type='hidden' value='{action}'");
    let at = page
        .find(&mark)
        .unwrap_or_else(|| panic!("no {action} form"));
    let start = page[..at].rfind("<form").unwrap();
    let form = &page[start..at + page[at..].find("</form>").unwrap()];
    let value = |tag: &str, name: &str| {
        let open = format!("{name}='");
        let from = tag.find(&open)? + open.len();
        Some(tag[from..from + tag[from..].find('\'')?].to_string())
    };
    form.split("<input")
        .skip(1)
        .filter_map(|piece| {
            let tag = &piece[..piece.find('>')?];
            Some((value(tag, "name")?, value(tag, "value")?))
        })
        .collect()
}

/// The refusal's sentence as the page holds it, or the whole page when there is none.
fn refusal(page: &str) -> String {
    let Some(at) = page.find("id='write-refused'") else {
        return format!("NO REFUSAL: {page}");
    };
    let rest = &page[at..];
    let rest = &rest[rest.find("</strong>").unwrap() + "</strong>".len()..];
    rest[..rest.find("</p>").unwrap()]
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .trim()
        .to_string()
}

fn filed(server: &Server) {
    server.write(
        ANN,
        Verb::Sink,
        "append",
        &[("content", "The title\n\nThe body.")],
    );
}

fn claimed(server: &Server) {
    filed(server);
    server.write(
        BEN,
        Verb::Sink,
        "claim",
        &[("item", "1"), ("content", "worker-1"), ("lease", "PT30M")],
    );
}

/// What moves nothing a guarded form sends: a renewal, a comment, a label, a link.
#[test]
fn a_renewal_a_comment_and_a_label_in_between_refuse_nothing() {
    let server = Server::start();
    claimed(&server);
    let page = server.page(&person(ANN));
    server.write(
        BEN,
        Verb::Sink,
        "claim",
        &[
            ("item", "1"),
            ("content", "worker-1"),
            ("renew", "true"),
            ("lease", "PT45M"),
        ],
    );
    server.write(
        BEN,
        Verb::Sink,
        "comment",
        &[("item", "1"), ("content", "Still going.")],
    );
    server.write(
        BEN,
        Verb::Sink,
        "label",
        &[("item", "1"), ("content", "ui")],
    );
    server.write(BEN, Verb::Sink, "defer", &[("item", "1")]);
    let saved = server.send(&page, "item", &[("content", "The title\n\nBetter.")]);
    assert!(!saved.contains("write-refused"), "{}", refusal(&saved));
    let page = server.page(&person(ANN));
    let done = server.send(&page, "close", &[]);
    assert!(done.contains("closed · done"), "{}", refusal(&done));
}

/// Closing a claimed item ends its claim, so both digests move. What happened is the close.
#[test]
fn a_claimed_item_closed_in_between_says_closed_not_released() {
    let server = Server::start();
    claimed(&server);
    let page = server.page(&person(ANN));
    server.write(BEN, Verb::Sink, "close", &[("item", "1")]);
    let said = refusal(&server.send(&page, "close", &[]));
    assert_eq!(
        said,
        "urn:test:ben closed this just now. Nothing was closed."
    );
}

/// A question from the worker the page already showed as the holder is not a new claim.
#[test]
fn a_question_asked_in_between_is_not_said_as_a_claim() {
    let server = Server::start();
    claimed(&server);
    let page = server.page(&person(ANN));
    server.write(
        BEN,
        Verb::Sink,
        "comment",
        &[
            ("item", "1"),
            ("epoch", "1"),
            ("asks", "true"),
            ("content", "Which one?"),
        ],
    );
    let said = refusal(&server.send(&page, "close", &[]));
    assert_eq!(
        said,
        "worker-1 asked a question about this just now. Nothing was closed."
    );
}

/// A comment that answers a hand-back clears the wait and leaves the holder: no new claim.
#[test]
fn a_hand_back_answered_in_between_is_not_said_as_a_claim() {
    let server = Server::start();
    claimed(&server);
    server.write(
        BEN,
        Verb::Sink,
        "comment",
        &[("item", "1"), ("handback", "true"), ("content", "Done.")],
    );
    let page = server.page(&person(ANN));
    server.write(
        BEN,
        Verb::Sink,
        "comment",
        &[("item", "1"), ("content", "Not yet: see the review.")],
    );
    let said = refusal(&server.send(&page, "close", &[]));
    assert_eq!(
        said,
        "worker-1's hand-back was answered just now. Nothing was closed."
    );
}

/// A claim and an edit in between: the person is about to close work they have not read, so both
/// are said.
#[test]
fn a_claim_and_an_edit_in_between_are_both_said() {
    let server = Server::start();
    filed(&server);
    let page = server.page(&person(ANN));
    server.write(
        BEN,
        Verb::Sink,
        "item:1",
        &[("content", "The title\n\nAnother scope.")],
    );
    server.write(
        BEN,
        Verb::Sink,
        "claim",
        &[("item", "1"), ("content", "worker-1")],
    );
    let said = refusal(&server.send(&page, "close", &[]));
    assert_eq!(
        said,
        "worker-1 claimed this just now. urn:test:ben also changed its text or priority just \
         now. Nothing was closed."
    );
}

/// An item closed long before the page was drawn, then edited: the edit is what changed.
#[test]
fn an_edit_of_a_closed_item_in_between_is_said_as_an_edit() {
    let server = Server::start();
    filed(&server);
    server.write(ANN, Verb::Sink, "close", &[("item", "1")]);
    let page = server.page(&person(ANN));
    server.write(
        BEN,
        Verb::Sink,
        "item:1",
        &[("content", "The title\n\nTheirs.")],
    );
    let said = refusal(&server.send(&page, "item", &[("content", "The title\n\nMine.")]));
    assert_eq!(
        said,
        "urn:test:ben changed this just now. Nothing was saved."
    );
}

/// The second of two clicks on Save finds its own text saved: that is not a refusal, and
/// "Nothing was saved" would be false.
#[test]
fn the_same_save_sent_twice_is_not_refused() {
    let server = Server::start();
    filed(&server);
    let page = server.page(&person(ANN));
    let typed = [
        ("content", "The title\r\n\r\nMine, on\r\ntwo lines."),
        ("priority", "1"),
    ];
    server.send(&page, "item", &typed);
    let again = server.send(&page, "item", &typed);
    assert!(!again.contains("write-refused"), "{}", refusal(&again));
    assert!(again.contains("already saved"), "{again}");
}

/// The same for Close: a second click on it.
#[test]
fn the_same_close_sent_twice_says_who_closed_it() {
    let server = Server::start();
    filed(&server);
    let page = server.page(&person(ANN));
    server.send(&page, "close", &[]);
    let said = refusal(&server.send(&page, "close", &[]));
    assert_eq!(
        said,
        "urn:test:ann closed this just now. Nothing was closed."
    );
}

/// What was typed comes back whole and escaped: markup, and a body of 21,000 characters.
#[test]
fn a_refused_save_keeps_markup_and_a_large_body() {
    let server = Server::start();
    filed(&server);
    let large = "x<&>\"' ".repeat(3_000);
    for (name, typed) in [
        ("markup", "T\n\n</textarea><script>alert(1)</script>"),
        ("large", large.as_str()),
    ] {
        let page = server.page(&person(ANN));
        server.write(
            BEN,
            Verb::Sink,
            "item:1",
            &[("content", &format!("The title\n\nTheirs, {name}."))],
        );
        let refused = server
            .try_send(&page, "item", &[("content", typed)])
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(refused.contains("write-refused"), "{name}: {refused}");
        assert!(!refused.contains("<script>alert"), "{name}");
        let at = refused.find("id='edit-content'").unwrap();
        let text = &refused[at..];
        let text = &text[text.find('>').unwrap() + 1..text.find("</textarea>").unwrap()];
        let text = text
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&#39;", "'")
            .replace("&amp;", "&");
        assert!(
            text.contains(typed.trim_start_matches("T\n\n").trim()),
            "{name}: {} characters came back of {}",
            text.chars().count(),
            typed.chars().count()
        );
    }
}

/// A signed-in browser's page load holds its write scopes only as unproven markers: the forms it
/// is offered carry the digests all the same.
#[test]
fn an_unproven_session_is_drawn_guarded_forms() {
    let server = Server::start();
    claimed(&server);
    let mut scopes = grants_for("a", Authority::Read).unwrap();
    for scope in grants_for("a", Authority::Write).unwrap() {
        scopes.push(format!("{}{scope}", ikigai_gonk::admit::UNPROVEN_PREFIX));
    }
    let page = server.page(&Capability::scoped(scopes).with_principal(ANN).unwrap());
    for action in ["close", "item"] {
        let fields = form_fields(&page, action);
        assert!(
            fields
                .iter()
                .any(|(n, v)| n == "if_digest" && v.starts_with("sha256:")),
            "{action}: {fields:?}"
        );
    }
}

/// Close and edit drawn on a page, both digests as shown, and a question waiting: closing ends
/// the claim, and the button says so.
#[test]
fn going_ahead_over_a_question_names_the_claim_it_ends() {
    let server = Server::start();
    claimed(&server);
    let page = server.page(&person(ANN));
    server.write(
        BEN,
        Verb::Sink,
        "comment",
        &[
            ("item", "1"),
            ("epoch", "1"),
            ("asks", "true"),
            ("content", "Which one?"),
        ],
    );
    let refused = server.send(&page, "close", &[]);
    assert!(
        refused.contains("Close anyway and end worker-1"),
        "{refused}"
    );
}

/// An answered question leaves the holder too: said as the answer it is.
#[test]
fn a_question_answered_in_between_is_not_said_as_a_claim() {
    let server = Server::start();
    claimed(&server);
    server.write(
        BEN,
        Verb::Sink,
        "comment",
        &[
            ("item", "1"),
            ("epoch", "1"),
            ("asks", "true"),
            ("content", "Which one?"),
        ],
    );
    let page = server.page(&person(ANN));
    server.send(&page, "note", &[("content", "The first.")]);
    let said = refusal(&server.send(&page, "close", &[]));
    assert_eq!(
        said,
        "worker-1's question was answered just now. Nothing was closed."
    );
}
