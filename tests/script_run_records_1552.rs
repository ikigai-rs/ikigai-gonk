//! Ledger #1552: gonk links ikigai-script 0.7.3, where a run record
//! (`urn:script:{name}:run:{id}`) shows its result and the capability it ran under only to a
//! caller whose own grants cover every grant the run held.
//!
//! On 0.7.2 the first test is red: a caller with a grant on the script, and none on the ledger
//! it reads, was shown the ledger's item titles in the record.

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Error, Iri, Kernel, Representation, Request, Verb};
use ikigai_gonk::compose_with;
use ikigai_gonk::grants::{grants_for, script_grants, Authority, ScriptAuthority};
use ikigai_gonk::script::Scripts;
use ikigai_store::DurableStore;

/// An item's title: what only a reader of the ledger may see.
const TITLE: &str = "SECRET-MARKER-1552";

const QUERY: &str = "\
PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>
SELECT ?title
FROM <urn:iki:ledger:graph:default>
WHERE { ?item a ledger:Item ; dcterms:title ?title . }
";

const FACES: [&str; 3] = ["text/plain", "application/json", "text/turtle"];

fn issue(
    kernel: &Kernel,
    capability: &Capability,
    verb: Verb,
    iri: &str,
    args: &[(&str, &str)],
) -> Result<Representation, Error> {
    let request = args.iter().fold(
        Request::new(verb, Iri::parse(iri).expect("a test IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    );
    block_on(kernel.issue(request, capability))
}

fn text(repr: &Representation) -> String {
    String::from_utf8_lossy(&repr.bytes).into_owned()
}

/// A person holding `authority` on the script `titles`, and what `ledger` gives.
fn person(id: &str, authority: ScriptAuthority, ledger: Option<Authority>) -> Capability {
    let mut scopes = script_grants("titles", authority).expect("script grants");
    if let Some(ledger) = ledger {
        scopes.extend(grants_for("default", ledger).expect("ledger grants"));
    }
    Capability::scoped(scopes)
        .with_principal(&format!("urn:iki:gonk:passkey:{id}"))
        .expect("a principal")
}

/// A hub with one item, the script published, and one run of it by its publisher; the run's name.
fn ran() -> (std::sync::Arc<Kernel>, Capability, String) {
    let scripts = Scripts::in_memory();
    let hub = std::sync::Arc::new(compose_with(
        DurableStore::in_memory().expect("an in-memory store"),
        None,
        Vec::new(),
        Vec::new(),
        None,
        Some(&scripts),
        None,
    ));
    scripts.attach(&hub);
    issue(
        &hub,
        &Capability::root(),
        Verb::Sink,
        "urn:iki:ledger:append",
        &[("content", TITLE)],
    )
    .expect("append");
    let publisher = person("UFVC", ScriptAuthority::Publish, Some(Authority::Write));
    issue(
        &hub,
        &publisher,
        Verb::Sink,
        "urn:script:titles",
        &[("language", "sparql"), ("content", QUERY)],
    )
    .expect("the publisher publishes the query");
    let run = issue(&hub, &publisher, Verb::Sink, "urn:script:titles:runs", &[])
        .expect("the publisher runs it");
    let run = text(&run).trim().to_string();
    (hub, publisher, run)
}

#[test]
fn a_script_grant_alone_does_not_show_what_a_run_read() {
    let (hub, publisher, run) = ran();
    // The control: the record holds the title, and the person who ran it is shown it.
    let own = issue(
        &hub,
        &publisher,
        Verb::Source,
        &run,
        &[("as", "text/plain")],
    )
    .expect("the publisher reads their own run");
    assert!(text(&own).contains(TITLE), "{}", text(&own));

    for authority in [ScriptAuthority::Read, ScriptAuthority::Run] {
        let other = person("T1RI", authority, None);
        for face in FACES {
            let shown = issue(&hub, &other, Verb::Source, &run, &[("as", face)])
                .unwrap_or_else(|e| panic!("{face}: a script's grant shows that it ran: {e}"));
            let shown = text(&shown);
            assert!(!shown.contains(TITLE), "{face} shows the title: {shown}");
            assert!(
                !shown.contains("urn:cap:store:"),
                "{face} shows the run's grants: {shown}"
            );
            assert!(
                shown.to_lowercase().contains("withheld") || shown.contains("shown only to"),
                "{face} does not say that anything is withheld: {shown}"
            );
        }
    }
}

#[test]
fn a_caller_who_holds_what_the_run_held_is_shown_its_result() {
    let (hub, _publisher, run) = ran();
    let teammate = person("VEVB", ScriptAuthority::Publish, Some(Authority::Write));
    // Turtle says that it ran, never the result, whoever asks.
    for face in ["text/plain", "application/json"] {
        let shown = issue(&hub, &teammate, Verb::Source, &run, &[("as", face)])
            .unwrap_or_else(|e| panic!("{face}: {e}"));
        assert!(text(&shown).contains(TITLE), "{face}: {}", text(&shown));
    }
}
