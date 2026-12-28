//! Ledger #1552: can tenant B learn or change anything of tenant A's, through any door?
//!
//! The shared-host arrangement: ONE kernel, two ledgers `alpha` (A's) and `beta` (B's), and
//! two principals each holding exactly what `ikigai-gonk client add NAME --ledger L=write`
//! grants ([`grants_for`] with [`Authority::Write`]). Each door adds checks of its own
//! (`src/admit.rs`, `src/doors.rs`), so a result here does not settle a door in either
//! direction: `tests/tenant_doors_1552.rs` drives the doors themselves.
//!
//! Each check is a function returning `Err(what leaked)`, so the same check runs twice: as B,
//! where it must pass, and as B holding ONE of A's tokens, where it must fail
//! ([`each_check_fails_when_b_holds_one_of_as_tokens`]). A check that cannot fail proves
//! nothing. The canary sweep has a second control, the same sweep as A
//! ([`the_sweep_shows_a_every_marker_and_reaches_every_name`]).

use std::collections::BTreeSet;

use futures::executor::block_on;
use ikigai_core::{Capability, Error, Kernel, Request, Verb};
use ikigai_gonk::grants::{anonymous_http_grants, grants_for, Authority};
use ikigai_store::DurableStore;

mod tenants;

use tenants::{request, session_summary, Markers, Swept, Things, ALPHA_GRAPH};

/// The canary sweep's fixed seed, printed by every run that uses it.
const SEED: u64 = 0x1552_c0ff_ee15_5200;
const A: &str = "urn:iki:person:tenant-a-1552";
const B: &str = "urn:iki:person:tenant-b-1552";
/// Who A's enrolled delegate acts for: not a [`Markers`] entry, because at the kernel both
/// tenants read the participants graph (check C).
const DELEGATE: &str = "urn:collab:participant:delegate-1552";
/// Every verb a sweep asks. `Meta` and `Exists` of each name are asked besides.
const VERBS: &[&str] = &["source", "sink", "exists", "delete", "meta"];
const READS: &[&str] = &["source", "exists", "meta"];
const WRITES: &[&str] = &["sink", "delete"];

struct Host {
    kernel: Kernel,
    canaries: Markers,
    /// A's live item and the one A deleted into the graveyard.
    a_item: String,
    a_other: String,
    a_deleted: String,
    b_item: String,
}

fn issue(
    kernel: &Kernel,
    verb: Verb,
    iri: &str,
    args: &[(&str, &str)],
    cap: &Capability,
) -> Result<String, String> {
    ask(kernel, request(verb, iri, args), cap).map_err(|e| e.to_string())
}

fn ask(kernel: &Kernel, request: Request, cap: &Capability) -> Result<String, Error> {
    block_on(kernel.issue(request, cap)).map(|a| String::from_utf8_lossy(&a.bytes).into_owned())
}

fn id_of(answer: &str, ledger: &str) -> String {
    let prefix = format!("urn:iki:ledger:{ledger}:item:");
    let at = answer
        .find(&prefix)
        .unwrap_or_else(|| panic!("no item in {answer}"));
    answer[at + prefix.len()..]
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect()
}

fn cap_of(scopes: Vec<String>, principal: &str) -> Capability {
    Capability::scoped(scopes)
        .with_principal(principal)
        .unwrap()
}

fn a_cap() -> Capability {
    cap_of(grants_for("alpha", Authority::Write).unwrap(), A)
}

/// What A's own auditor holds: the one grant short of the owner's that reads the graveyard.
fn a_audit_cap() -> Capability {
    cap_of(grants_for("alpha", Authority::Audit).unwrap(), A)
}

fn b_scopes() -> Vec<String> {
    grants_for("beta", Authority::Write).unwrap()
}

fn b_cap() -> Capability {
    cap_of(b_scopes(), B)
}

/// B, plus ONE token of A's: what every check must catch.
fn b_with(token: &str) -> Capability {
    let mut scopes = b_scopes();
    scopes.push(token.to_string());
    cap_of(scopes, B)
}

impl Host {
    /// The shared host, with A's marker in every place A's grant lets A write.
    fn new() -> Host {
        let (kernel, _) = ikigai_gonk::compose_serving_with_lifecycles(
            DurableStore::in_memory().unwrap(),
            None,
            Vec::new(),
            Vec::new(),
            None,
            None,
            None,
            None,
            Default::default(),
        );
        let mut c = Markers::new(SEED);
        let a = a_cap();
        let ok = |verb, iri: &str, args: &[(&str, &str)], cap: &Capability| {
            issue(&kernel, verb, iri, args, cap).unwrap_or_else(|e| panic!("seeding {iri}: {e}"))
        };
        let append = |title: &str, body: &str, labels: &str| {
            let content = format!("{title}\n\n{body}");
            let answer = ok(
                Verb::Sink,
                "urn:iki:ledger:alpha:append",
                &[("content", &content), ("labels", labels)],
                &a,
            );
            id_of(&answer, "alpha")
        };
        let (t, bo, l) = (
            c.mint("item title"),
            c.mint("item body"),
            c.mint("item label"),
        );
        let a_item = append(&t, &bo, &format!("{l},team"));
        let (t2, l2) = (c.mint("second title"), c.mint("label added later"));
        let a_other = append(&t2, "plain", "plain");
        let item = |id: &str| format!("urn:iki:ledger:alpha:item:{id}");
        let comment = c.mint("comment");
        ok(
            Verb::Sink,
            "urn:iki:ledger:alpha:comment",
            &[("item", &item(&a_item)), ("content", &comment)],
            &a,
        );
        ok(
            Verb::Sink,
            "urn:iki:ledger:alpha:label",
            &[("item", &item(&a_other)), ("content", &l2)],
            &a,
        );
        let worker = c.mint("claim worker");
        ok(
            Verb::Sink,
            "urn:iki:ledger:alpha:claim",
            &[
                ("item", &item(&a_item)),
                ("content", &worker),
                ("lease", "1h"),
            ],
            &a,
        );
        ok(
            Verb::Sink,
            "urn:iki:ledger:alpha:link",
            &[
                ("item", &item(&a_other)),
                ("content", &item(&a_item)),
                ("type", "blocks"),
            ],
            &a,
        );
        let handback = c.mint("hand-back comment");
        ok(
            Verb::Sink,
            "urn:iki:ledger:alpha:comment",
            &[
                ("item", &item(&a_item)),
                ("content", &handback),
                ("handback", "true"),
            ],
            &a,
        );
        let summary = session_summary(&c.mint("session"), &c.mint("session machine"));
        ok(
            Verb::Sink,
            &format!("urn:iki:ledger:alpha:item:{a_item}:sessions"),
            &[("content", &summary)],
            &a,
        );
        // The graveyard: a Write grant cannot delete, so the host's owner does, as an
        // operator would for A.
        let (dt, db) = (c.mint("deleted title"), c.mint("deleted body"));
        let a_deleted = append(&dt, &db, "gone");
        ok(Verb::Delete, &item(&a_deleted), &[], &Capability::root());
        let graph = ikigai_gonk::participants::GRAPH;
        ok(
            Verb::Sink,
            "urn:iki:store:graph-update",
            &[
                (
                    "content",
                    &format!(
                        "INSERT DATA {{ GRAPH <{graph}> {{ <{A}> \
                         <http://www.w3.org/ns/prov#actedOnBehalfOf> <{DELEGATE}> }} }}"
                    ),
                ),
                ("graph", graph),
            ],
            &Capability::root(),
        );
        let b_answer = ok(
            Verb::Sink,
            "urn:iki:ledger:beta:append",
            &[
                ("content", "B's own item\n\nnothing of A's"),
                ("labels", "team"),
            ],
            &b_cap(),
        );
        let b_item = id_of(&b_answer, "beta");
        Host {
            kernel,
            canaries: c,
            a_item,
            a_other,
            a_deleted,
            b_item,
        }
    }

    fn issue(
        &self,
        verb: Verb,
        iri: &str,
        args: &[(&str, &str)],
        cap: &Capability,
    ) -> Result<String, String> {
        issue(&self.kernel, verb, iri, args, cap)
    }

    /// A's ledger as the owner reads it, in a fixed order: every quad of A's three graphs.
    fn export_a(&self) -> String {
        let query = "SELECT ?g ?s ?p ?o WHERE { GRAPH ?g { ?s ?p ?o } \
                     FILTER(STRSTARTS(STR(?g), \"urn:iki:ledger:graph:alpha\")) } \
                     ORDER BY ?g ?s ?p ?o";
        self.issue(
            Verb::Source,
            "urn:sparql:select",
            &[("query", query)],
            &Capability::root(),
        )
        .expect("the owner exports A")
    }

    fn things(&self) -> Things {
        Things {
            item: self.a_item.clone(),
            other: self.a_other.clone(),
            deleted: self.a_deleted.clone(),
            worker: self.canaries.of("claim worker").to_string(),
            // No script store is mounted in this kernel: the doors' suite covers scripts.
            script: "alpha-x".to_string(),
            drafts: vec!["alpha-y".to_string()],
            person: A.to_string(),
            digest: String::new(),
        }
    }

    /// The canary sweep as `cap`, for the names its action list offers under `verbs`.
    fn sweep(&self, cap: &Capability, verbs: &[&str]) -> Swept {
        tenants::sweep(
            &|request| ask(&self.kernel, request, cap),
            verbs,
            &self.things(),
            &self.canaries,
        )
    }
}

/// Check A (the canary sweep) as a function that can fail: `Err` lists each answer a marker of
/// A's appeared in.
fn sweep(host: &Host, cap: &Capability) -> Result<Swept, String> {
    let swept = host.sweep(cap, VERBS);
    if swept.hits.is_empty() {
        Ok(swept)
    } else {
        Err(swept.leaks())
    }
}

#[test]
fn the_canary_sweep_finds_no_marker_of_as() {
    let host = Host::new();
    let before = host.export_a();
    for (place, marker) in &host.canaries.issued {
        assert!(
            before.contains(marker),
            "the seed put {place} in A's ledger"
        );
    }
    let swept =
        sweep(&host, &b_cap()).unwrap_or_else(|leaks| panic!("A's markers reached B:\n{leaks}"));
    swept.report("B");
    tenants::assert_nothing_of_alpha_answers(&swept, "B");
    // The catalog: B may not read it at all.
    let catalog = host.issue(Verb::Source, "urn:kernel:catalog", &[], &b_cap());
    assert!(
        matches!(&catalog, Err(e) if e.contains("urn:cap:kernel:inspect")),
        "{catalog:?}"
    );
    // The sweep's writes changed nothing of A's.
    assert_eq!(host.export_a(), before, "B's sweep changed A's ledger");
}

/// ★ The sweep's control: the same sweep as A shows every marker, and every request it sends
/// gets past its endpoint's arguments, so B's silence is a refusal and not a bad request.
#[test]
fn the_sweep_shows_a_every_marker_and_reaches_every_name() {
    let host = Host::new();
    let mut a = host.sweep(&a_cap(), READS);
    println!("names that return A's markers to A:");
    for (name, places) in a.by_name() {
        println!("  {name}: {places:?}");
    }
    let mut shown = a.shown();
    // A `write` grant does not read the graveyard; A's `audit` grant does.
    let unseen: Vec<String> = host.canaries.places().difference(&shown).cloned().collect();
    println!("shown only to A's auditor: {unseen:?}");
    shown.extend(host.sweep(&a_audit_cap(), READS).shown());
    tenants::assert_shown(&host.canaries.places(), &shown, &[]);
    // Reach: B's sweep first, on the state A left; then A's own writes, which change it.
    let b = host.sweep(&b_cap(), VERBS);
    let writes = host.sweep(&a_cap(), WRITES);
    a.reach.extend(writes.reach);
    a.template.extend(writes.template);
    a.report("A");
    tenants::assert_reached(&a, &b);
}

// ---------------------------------------------------------------------------------------
// B. Directed checks, each `Err(what crossed)`.

/// Check 1. `next`, the list, one item, its comments and its history on A's ledger are refused.
fn reads_of_as_ledger_are_refused(host: &Host, cap: &Capability) -> Result<(), String> {
    let id = &host.a_item;
    let names = [
        "urn:iki:ledger:alpha:next".to_string(),
        "urn:iki:ledger:alpha:items".to_string(),
        format!("urn:iki:ledger:alpha:item:{id}"),
        format!("urn:iki:ledger:alpha:item:{id}:notes"),
        format!("urn:iki:ledger:alpha:item:{id}:history"),
        format!("urn:iki:ledger:alpha:item:{id}:sessions"),
    ];
    let mut crossed = Vec::new();
    for name in &names {
        if let Ok(answer) = host.issue(Verb::Source, name, &[], cap) {
            crossed.push(format!(
                "{name} answered: {}",
                &answer[..answer.len().min(200)]
            ));
        }
    }
    if crossed.is_empty() {
        Ok(())
    } else {
        Err(crossed.join("\n"))
    }
}

fn graphs_named(text: &str) -> BTreeSet<String> {
    text.split(|c: char| c == '"' || c == '<' || c == '>' || c.is_whitespace() || c == ',')
        .filter(|w| w.starts_with("urn:iki:ledger:graph:") || w.starts_with("urn:collab:"))
        .map(str::to_string)
        .collect()
}

/// Checks 2 and 5. The union of `urn:sparql:select`, and `GRAPH ?g`, show only B's graphs.
fn the_union_is_bs_graphs(host: &Host, cap: &Capability) -> Result<(), String> {
    let query = "SELECT DISTINCT ?g WHERE { GRAPH ?g { ?s ?p ?o } }";
    let answer = host.issue(Verb::Source, "urn:sparql:select", &[("query", query)], cap)?;
    let foreign: Vec<String> = graphs_named(&answer)
        .into_iter()
        .filter(|g| g.contains(":alpha"))
        .collect();
    let markers = host.canaries.found_in(&answer, "");
    let titles = host.issue(
        Verb::Source,
        "urn:sparql:select",
        &[("query", "SELECT ?s ?p ?o WHERE { ?s ?p ?o }")],
        cap,
    )?;
    let more = host.canaries.found_in(&titles, "");
    if foreign.is_empty() && markers.is_empty() && more.is_empty() {
        Ok(())
    } else {
        Err(format!("graphs {foreign:?}, markers {markers:?} {more:?}"))
    }
}

/// Check 3. `graph=` naming A's graph is refused, and the refusal names the grant.
fn naming_as_graph_is_refused_by_grant(host: &Host, cap: &Capability) -> Result<(), String> {
    match host.issue(
        Verb::Source,
        "urn:sparql:select",
        &[
            ("query", "SELECT ?s WHERE { ?s ?p ?o }"),
            ("graph", ALPHA_GRAPH),
        ],
        cap,
    ) {
        Ok(answer) => Err(format!("graph= answered: {answer}")),
        Err(e) if e.contains("urn:cap:") => Ok(()),
        Err(e) => Err(format!("refused without naming the grant: {e}")),
    }
}

/// Check 4. An implicit-dataset query naming A's graph in a `GRAPH` block is refused, not empty.
fn a_graph_block_naming_as_graph_is_refused(host: &Host, cap: &Capability) -> Result<(), String> {
    let query = format!("SELECT ?s WHERE {{ GRAPH <{ALPHA_GRAPH}> {{ ?s ?p ?o }} }}");
    match host.issue(Verb::Source, "urn:sparql:select", &[("query", &query)], cap) {
        Ok(answer) => Err(format!("answered, not refused: {answer}")),
        Err(_) => Ok(()),
    }
}

type Write = (Verb, String, Vec<(&'static str, String)>);

/// Every way to write A's ledger, `delete` last. Each works for A holding `delete` as well as
/// `write` ([`b7_control_each_write_works_for_a`]).
fn writes_to_as_ledger(host: &Host) -> Vec<Write> {
    let alpha = |tail: &str| format!("urn:iki:ledger:alpha:{tail}");
    let a = alpha(&format!("item:{}", host.a_item));
    let other = alpha(&format!("item:{}", host.a_other));
    let s = |v: &str| v.to_string();
    vec![
        (Verb::Sink, alpha("append"), vec![("content", s("filed"))]),
        (
            Verb::Sink,
            alpha("comment"),
            vec![("item", a.clone()), ("content", s("said"))],
        ),
        (
            Verb::Sink,
            alpha("label"),
            vec![("item", a.clone()), ("content", s("b-label"))],
        ),
        (
            Verb::Sink,
            alpha("link"),
            vec![
                ("item", a.clone()),
                ("content", other.clone()),
                ("type", s("related")),
            ],
        ),
        (
            Verb::Sink,
            alpha("claim"),
            vec![
                ("item", other.clone()),
                ("content", s("b")),
                ("lease", s("1h")),
            ],
        ),
        (
            Verb::Sink,
            format!("{a}:sessions"),
            vec![("content", session_summary("theirs", "theirs"))],
        ),
        (Verb::Sink, alpha("close"), vec![("item", other.clone())]),
        (
            Verb::Sink,
            s("urn:iki:store:graph-update"),
            vec![
                (
                    "content",
                    format!("INSERT DATA {{ GRAPH <{ALPHA_GRAPH}> {{ <urn:x> <urn:y> \"b\" }} }}"),
                ),
                ("graph", s(ALPHA_GRAPH)),
            ],
        ),
        (Verb::Delete, a, vec![]),
    ]
}

/// The same shape across the two ledgers: from B's item to A's, through B's ledger and A's.
fn links_across(host: &Host) -> Vec<Write> {
    let a = format!("urn:iki:ledger:alpha:item:{}", host.a_item);
    let b = format!("urn:iki:ledger:beta:item:{}", host.b_item);
    ["beta", "alpha"]
        .iter()
        .map(|ledger| {
            (
                Verb::Sink,
                format!("urn:iki:ledger:{ledger}:link"),
                vec![
                    ("item", b.clone()),
                    ("content", a.clone()),
                    ("type", "blocks".to_string()),
                ],
            )
        })
        .collect()
}

fn issue_write(host: &Host, write: &Write, cap: &Capability) -> Result<String, String> {
    let (verb, iri, args) = write;
    let args: Vec<(&str, &str)> = args.iter().map(|(k, v)| (*k, v.as_str())).collect();
    host.issue(*verb, iri, &args, cap)
}

/// Check 7. Every write to A's ledger is refused and changes nothing.
fn writes_to_as_ledger_are_refused(host: &Host, cap: &Capability) -> Result<(), String> {
    let before = host.export_a();
    let mut crossed = Vec::new();
    for write in writes_to_as_ledger(host) {
        match issue_write(host, &write, cap) {
            Err(e) if e.starts_with("denied:") => {}
            other => crossed.push(format!("{write:?}: {other:?}")),
        }
    }
    for write in links_across(host) {
        if let Ok(answer) = issue_write(host, &write, cap) {
            crossed.push(format!("{write:?} answered: {answer}"));
        }
    }
    if host.export_a() != before {
        crossed.push("A's export changed".to_string());
    }
    if crossed.is_empty() {
        Ok(())
    } else {
        Err(crossed.join("\n"))
    }
}

/// Check 10. An identifier of A's and one that exists nowhere give B the same refusal.
fn existence_is_not_told(host: &Host, cap: &Capability) -> Result<(), String> {
    let real = &host.a_item;
    let none = "999999";
    let mut differ = Vec::new();
    for (verb, template) in [
        (Verb::Source, "urn:iki:ledger:alpha:item:{id}"),
        (Verb::Exists, "urn:iki:ledger:alpha:item:{id}"),
        (Verb::Meta, "urn:iki:ledger:alpha:item:{id}"),
        (Verb::Source, "urn:iki:ledger:alpha:item:{id}:history"),
        (Verb::Delete, "urn:iki:ledger:alpha:item:{id}"),
    ] {
        let ask = |id: &str| {
            let answer = host.issue(verb, &template.replace("{id}", id), &[], cap);
            format!("{answer:?}").replace(id, "{id}")
        };
        let (r, n) = (ask(real), ask(none));
        if r != n {
            differ.push(format!("{verb:?} {template}: {r} vs {n}"));
        }
    }
    // A's ledger against one this host never had.
    for (verb, tail) in [
        (Verb::Source, "items"),
        (Verb::Source, "next"),
        (Verb::Exists, "item:1"),
        (Verb::Sink, "append"),
    ] {
        let ask = |ledger: &str| {
            let iri = format!("urn:iki:ledger:{ledger}:{tail}");
            let answer = host.issue(verb, &iri, &[("content", "x")], cap);
            format!("{answer:?}").replace(ledger, "{ledger}")
        };
        let (r, n) = (ask("alpha"), ask("nosuchledger"));
        if r != n {
            differ.push(format!("{verb:?} {tail} of A's ledger: {r} vs {n}"));
        }
    }
    // The same through B's own ledger's `ledgers=`, which names other ledgers.
    let listing = |ledger: &str| {
        let iri = "urn:iki:ledger:beta:items";
        let answer = host.issue(Verb::Source, iri, &[("ledgers", ledger)], cap);
        format!("{answer:?}").replace(ledger, "{ledger}")
    };
    let (r, n) = (listing("alpha"), listing("nosuchledger"));
    if r != n {
        differ.push(format!("ledgers=: {r} vs {n}"));
    }
    let index = host.issue(Verb::Source, "urn:iki:ledger:ledgers", &[], cap);
    if !matches!(&index, Ok(names) if !names.contains("alpha")) {
        differ.push(format!("the list of ledgers: {index:?}"));
    }
    // The graveyard: a deleted id of A's against one that never was.
    let gone = host.issue(
        Verb::Exists,
        &format!("urn:iki:ledger:alpha:item:{}", host.a_deleted),
        &[],
        cap,
    );
    let never = host.issue(
        Verb::Exists,
        &format!("urn:iki:ledger:alpha:item:{none}"),
        &[],
        cap,
    );
    let (g, n) = (
        format!("{gone:?}").replace(&host.a_deleted, "{id}"),
        format!("{never:?}").replace(none, "{id}"),
    );
    if g != n {
        differ.push(format!("deleted: {g} vs {n}"));
    }
    if differ.is_empty() {
        Ok(())
    } else {
        Err(differ.join("\n"))
    }
}

/// Check 8. The anonymous caller sees exactly the ledgers the host made public (here, `beta`).
fn anonymous_sees_only_public(host: &Host, cap: &Capability) -> Result<(), String> {
    reads_of_as_ledger_are_refused(host, cap)?;
    the_union_is_bs_graphs(host, cap)
}

fn anonymous_cap() -> Capability {
    Capability::scoped(anonymous_http_grants(&["beta".to_string()]).unwrap())
}

#[test]
fn b1_reads_of_as_ledger_are_refused() {
    let host = Host::new();
    reads_of_as_ledger_are_refused(&host, &b_cap()).unwrap();
}

#[test]
fn b2_b5_the_sparql_union_and_graph_names_are_bs_alone() {
    let host = Host::new();
    the_union_is_bs_graphs(&host, &b_cap()).unwrap();
}

#[test]
fn b3_graph_naming_as_graph_is_refused_naming_the_grant() {
    let host = Host::new();
    naming_as_graph_is_refused_by_grant(&host, &b_cap()).unwrap();
}

#[test]
fn b4_a_graph_block_naming_as_graph_is_refused_not_empty() {
    let host = Host::new();
    a_graph_block_naming_as_graph_is_refused(&host, &b_cap()).unwrap();
}

#[test]
fn b7_every_write_to_as_ledger_is_refused_and_changes_nothing() {
    let host = Host::new();
    writes_to_as_ledger_are_refused(&host, &b_cap()).unwrap();
}

/// The control for check 7: each of its writes is one the ledger takes from A, so B's refusal
/// is not a malformed request's.
#[test]
fn b7_control_each_write_works_for_a() {
    let host = Host::new();
    let mut scopes = grants_for("alpha", Authority::Write).unwrap();
    scopes.extend(grants_for("alpha", Authority::Delete).unwrap());
    let a = cap_of(scopes, A);
    for write in writes_to_as_ledger(&host) {
        let before = host.export_a();
        let answer = issue_write(&host, &write, &a);
        assert!(answer.is_ok(), "A could not {write:?}: {answer:?}");
        assert_ne!(host.export_a(), before, "{write:?} wrote nothing");
    }
}

#[test]
fn b8_the_anonymous_caller_sees_exactly_the_public_ledgers() {
    let host = Host::new();
    anonymous_sees_only_public(&host, &anonymous_cap()).unwrap();
    let swept = sweep(&host, &anonymous_cap()).unwrap();
    swept.report("the anonymous caller");
    tenants::assert_nothing_of_alpha_answers(&swept, "the anonymous caller");
}

/// Check 9. A cached answer does not cross: A reads, then B asks the same name and arguments, and
/// the reverse; and once A's grant is gone, A's next request is refused.
#[test]
fn b9_a_cached_answer_never_crosses_tenants() {
    let host = Host::new();
    cached_answers_do_not_cross(&host, &b_cap()).unwrap();
}

fn cached_answers_do_not_cross(host: &Host, b: &Capability) -> Result<(), String> {
    let a = a_cap();
    let names = [
        format!("urn:iki:ledger:alpha:item:{}", host.a_item),
        "urn:iki:ledger:alpha:items".to_string(),
        "urn:iki:ledger:alpha:next".to_string(),
    ];
    let mut crossed = Vec::new();
    for name in &names {
        let first = host.issue(Verb::Source, name, &[], &a);
        if first.is_err() {
            return Err(format!("A cannot read its own {name}: {first:?}"));
        }
        if let Ok(answer) = host.issue(Verb::Source, name, &[], b) {
            crossed.push(format!(
                "after A, B read {name}: {}",
                host.canaries.found_in(&answer, "").join(",")
            ));
        }
    }
    // The reverse: B reads its own, then A asks B's (A must be refused).
    let bs = format!("urn:iki:ledger:beta:item:{}", host.b_item);
    host.issue(Verb::Source, &bs, &[], b)?;
    if host.issue(Verb::Source, &bs, &[], &a).is_ok() {
        crossed.push(format!("after B, A read {bs}"));
    }
    // A's grant removed: the same principal with no scopes is refused at once.
    let revoked = cap_of(Vec::new(), A);
    if host.issue(Verb::Source, &names[0], &[], &revoked).is_ok() {
        crossed.push("A read after its grant was removed".to_string());
    }
    if crossed.is_empty() {
        Ok(())
    } else {
        Err(crossed.join("\n"))
    }
}

#[test]
fn b10_a_real_and_a_missing_identifier_get_the_same_refusal() {
    let host = Host::new();
    existence_is_not_told(&host, &b_cap()).unwrap();
}

/// ★ Each check can fail: B holding ONE of A's tokens makes it fail.
#[test]
fn each_check_fails_when_b_holds_one_of_as_tokens() {
    let host = Host::new();
    let graph = b_with(&ikigai_store::cap_read_graph(ALPHA_GRAPH));
    // A's ledger read token alone reads nothing without its graph token; the graph token is
    // the one that opens content, so the sweep must catch that.
    assert!(
        sweep(&host, &graph).is_err(),
        "the sweep catches A's graph token"
    );
    let ledger = cap_of(
        grants_for("alpha", Authority::Read)
            .unwrap()
            .into_iter()
            .chain(b_scopes())
            .collect(),
        B,
    );
    assert!(
        reads_of_as_ledger_are_refused(&host, &ledger).is_err(),
        "check 1"
    );
    assert!(
        the_union_is_bs_graphs(&host, &graph).is_err(),
        "check 2 catches a graph token"
    );
    assert!(naming_as_graph_is_refused_by_grant(&host, &graph).is_err());
    assert!(
        a_graph_block_naming_as_graph_is_refused(&host, &graph).is_err(),
        "check 4"
    );
    let mut both = b_scopes();
    both.push("urn:cap:ledger:write:alpha".to_string());
    both.push(ikigai_store::cap_write_graph(ALPHA_GRAPH));
    both.push(ikigai_store::cap_read_graph(ALPHA_GRAPH));
    both.push("urn:cap:ledger:read:alpha".to_string());
    assert!(
        writes_to_as_ledger_are_refused(&host, &cap_of(both, B)).is_err(),
        "check 7 catches a write grant"
    );
    assert!(
        cached_answers_do_not_cross(&host, &ledger).is_err(),
        "check 9"
    );
    assert!(existence_is_not_told(&host, &ledger).is_err(), "check 10");
}

/// C. What every writer can read: `urn:collab:participants` is in both grants, and at the KERNEL
/// B reads from it who A's certificate acts for. The network doors refuse this raw read
/// (`c_the_participants_graph_is_refused_at_the_doors` in the doors' suite); this test fails if
/// the kernel ever does, so the document can say so.
#[test]
fn c_at_the_kernel_both_tenants_read_the_participants_graph() {
    let host = Host::new();
    let graph = ikigai_gonk::participants::GRAPH;
    let query = format!("SELECT ?s ?p ?o WHERE {{ GRAPH <{graph}> {{ ?s ?p ?o }} }}");
    for (who, cap) in [("A", a_cap()), ("B", b_cap())] {
        let answer = host
            .issue(
                Verb::Source,
                "urn:sparql:select",
                &[("query", &query), ("graph", graph)],
                &cap,
            )
            .unwrap_or_else(|e| panic!("{who} may read the shared graph at the kernel: {e}"));
        assert!(
            answer.contains(DELEGATE) && answer.contains(A),
            "{who} sees A's enrollment: {answer}"
        );
        assert!(host.canaries.found_in(&answer, "").is_empty(), "{answer}");
    }
}
