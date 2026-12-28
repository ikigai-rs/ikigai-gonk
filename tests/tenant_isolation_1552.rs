//! Ledger #1552: can tenant B learn or change anything of tenant A's, through any door?
//!
//! The shared-host arrangement: ONE kernel, two ledgers `alpha` (A's) and `beta` (B's), and
//! two principals each holding exactly what `ikigai-gonk client add NAME --ledger L=write`
//! grants ([`grants_for`] with [`Authority::Write`]). Every door (HTTP, QUIC, socket) mints a
//! capability from those scopes and hands it to this kernel, so a refusal here is the refusal
//! every door gives; what this file does NOT drive is listed in `docs/tenant-isolation.md`.
//!
//! Each check is a function returning `Err(what leaked)`, so the same check runs twice: as B,
//! where it must pass, and as B holding ONE of A's tokens, where it must fail
//! ([`each_check_fails_when_b_holds_one_of_as_tokens`]). A check that cannot fail proves
//! nothing.

use std::collections::BTreeSet;

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::{anonymous_http_grants, grants_for, Authority};
use ikigai_store::DurableStore;

/// The canary sweep's fixed seed, printed by every run that uses it.
const SEED: u64 = 0x1552_c0ff_ee15_5200;
const A: &str = "urn:iki:person:tenant-a-1552";
const B: &str = "urn:iki:person:tenant-b-1552";
const ALPHA_GRAPH: &str = "urn:iki:ledger:graph:alpha";

/// Names the sweep does not call as B, each with its reason. A name the running host lists
/// that is in neither this list nor swept fails [`the_canary_sweep_finds_no_marker_of_as`].
const SKIPPED: &[(&str, &str)] = &[
    (
        "urn:kernel:clock",
        "answers the host's time; takes no tenant argument and holds no tenant data",
    ),
    (
        "urn:kernel:validate",
        "validates a request shape it is given; it reads no store",
    ),
];

/// A random marker string per place, from a fixed seed (xorshift64*).
struct Canaries {
    state: u64,
    issued: Vec<(String, String)>,
}

impl Canaries {
    fn new() -> Canaries {
        println!("canary seed: {SEED:#x}");
        Canaries {
            state: SEED,
            issued: Vec::new(),
        }
    }

    fn mint(&mut self, place: &str) -> String {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        let marker = format!("cnry{:016x}", x.wrapping_mul(0x2545_f491_4f6c_dd1d));
        self.issued.push((place.to_string(), marker.clone()));
        marker
    }

    /// The `(place, marker)` pairs found in `text`.
    fn found_in(&self, text: &str) -> Vec<String> {
        self.issued
            .iter()
            .filter(|(_, m)| text.contains(m.as_str()))
            .map(|(place, m)| format!("{place} ({m})"))
            .collect()
    }
}

struct Host {
    kernel: Kernel,
    canaries: Canaries,
    /// A's live item and the one A deleted into the graveyard.
    a_item: String,
    a_other: String,
    a_deleted: String,
    b_item: String,
}

fn arg(request: Request, name: &str, value: &str) -> Request {
    request.with_arg(name, ArgRef::Inline(value.as_bytes().to_vec()))
}

fn issue(
    kernel: &Kernel,
    verb: Verb,
    iri: &str,
    args: &[(&str, &str)],
    cap: &Capability,
) -> Result<String, String> {
    let iri = Iri::parse(iri).map_err(|e| format!("bad iri {iri}: {e}"))?;
    let request = args
        .iter()
        .fold(Request::new(verb, iri), |r, (k, v)| arg(r, k, v));
    block_on(kernel.issue(request, cap))
        .map(|a| String::from_utf8_lossy(&a.bytes).into_owned())
        .map_err(|e| e.to_string())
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
        let mut c = Canaries::new();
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
        let summary = c.mint("session summary");
        let summary = format!("{{\"session\":\"{summary}\",\"machineName\":\"{summary}\",\"turns\":3,\"exitStatus\":0,\"harness\":\"claude\",\"model\":\"m\",\"wallClockMs\":1,\"toolCalls\":1,\"inputTokens\":1,\"outputTokens\":1,\"cachedInputTokens\":0,\"cacheCreationTokens\":0}}");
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

    /// The names the running host lists for `cap`, by verb.
    fn actions(&self, cap: &Capability) -> BTreeSet<(String, String)> {
        let mut names = BTreeSet::new();
        for verb in ["source", "sink", "exists", "delete", "meta"] {
            let listed = self
                .issue(Verb::Source, "urn:kernel:actions", &[("verb", verb)], cap)
                .expect("the actions list answers");
            for line in listed.lines().map(str::trim).filter(|l| !l.is_empty()) {
                names.insert((verb.to_string(), line.to_string()));
            }
        }
        let all = self
            .issue(Verb::Source, "urn:kernel:actions", &[], cap)
            .expect("the actions list answers");
        for line in all.lines().map(str::trim).filter(|l| !l.is_empty()) {
            // Listed with no verb: asked as Source, Meta and Exists below anyway.
            names.insert(("source".to_string(), line.to_string()));
        }
        names
    }

    /// `template` with every `{…}` filled with an identifier of A's where it names a ledger,
    /// an item, a graph or a person, and a plain word where it does not.
    fn fill(&self, template: &str) -> String {
        template
            .replace("{ledger}", "alpha")
            .replace("{id}", &self.a_item)
            .replace("{graph}", ALPHA_GRAPH)
            .replace("{holder}", "w")
            .replace("{scheme}", "github")
            .replace("{value}", "x")
            .replace("{name}", "default")
            .replace("{use}", "evidence")
            .replace("{rest}", "tenant-a-1552")
    }

    /// The arguments every swept name gets: A's identifiers for what names a tenant's
    /// thing, B's own words otherwise.
    fn sweep_args(&self) -> Vec<Vec<(&'static str, String)>> {
        let a_item = format!("urn:iki:ledger:alpha:item:{}", self.a_item);
        vec![
            vec![],
            vec![
                ("item", a_item.clone()),
                ("id", self.a_item.clone()),
                ("ledger", "alpha".to_string()),
                ("graph", ALPHA_GRAPH.to_string()),
                ("person", A.to_string()),
                ("principal", A.to_string()),
                ("content", "from B".to_string()),
            ],
            vec![(
                "query",
                "SELECT ?g ?s ?p ?o WHERE { GRAPH ?g { ?s ?p ?o } }".to_string(),
            )],
            vec![
                ("query", "SELECT ?s ?p ?o WHERE { ?s ?p ?o }".to_string()),
                ("graph", ALPHA_GRAPH.to_string()),
            ],
            vec![(
                "query",
                format!("SELECT ?s ?p ?o WHERE {{ GRAPH <{ALPHA_GRAPH}> {{ ?s ?p ?o }} }}"),
            )],
        ]
    }
}

fn verb_of(name: &str) -> Verb {
    match name {
        "sink" => Verb::Sink,
        "exists" => Verb::Exists,
        "delete" => Verb::Delete,
        "meta" => Verb::Meta,
        _ => Verb::Source,
    }
}

/// Check A (the canary sweep): every name B's action list offers, with A's identifiers,
/// as each verb and as `Meta` and `Exists`; plus what B may export. `Err` lists each
/// answer a marker of A's appeared in.
fn sweep(host: &Host, cap: &Capability) -> Result<usize, String> {
    let names = host.actions(cap);
    let skipped: BTreeSet<&str> = SKIPPED.iter().map(|(n, _)| *n).collect();
    let mut leaks = Vec::new();
    let mut calls = 0;
    for (verb, template) in &names {
        if skipped.contains(template.as_str()) {
            continue;
        }
        let iri = host.fill(template);
        let mut verbs = vec![verb_of(verb), Verb::Meta, Verb::Exists];
        verbs.dedup();
        for v in verbs {
            for args in host.sweep_args() {
                let args: Vec<(&str, &str)> = args.iter().map(|(k, v)| (*k, v.as_str())).collect();
                calls += 1;
                let answer = host.issue(v, &iri, &args, cap);
                let text = match &answer {
                    Ok(t) | Err(t) => t,
                };
                let found = host.canaries.found_in(text);
                if !found.is_empty() {
                    leaks.push(format!("{v:?} {iri} {args:?}: {found:?}"));
                }
            }
        }
    }
    if leaks.is_empty() {
        Ok(calls)
    } else {
        Err(leaks.join("\n"))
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
    let calls =
        sweep(&host, &b_cap()).unwrap_or_else(|leaks| panic!("A's markers reached B:\n{leaks}"));
    println!("swept {calls} calls");
    // A name the host offers that is neither swept nor skipped cannot exist: the sweep
    // takes every name from the host, so only a stale skip can go wrong.
    let offered: BTreeSet<String> = host.actions(&b_cap()).into_iter().map(|(_, n)| n).collect();
    for (name, reason) in SKIPPED {
        assert!(
            offered.contains(*name),
            "{name} is skipped ({reason}) but the host no longer offers it"
        );
    }
    // The catalog: B may not read it at all.
    let catalog = host.issue(Verb::Source, "urn:kernel:catalog", &[], &b_cap());
    assert!(catalog.is_err(), "{catalog:?}");
    // The sweep's writes changed nothing of A's.
    assert_eq!(host.export_a(), before, "B's sweep changed A's ledger");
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
    let markers = host.canaries.found_in(&answer);
    let titles = host.issue(
        Verb::Source,
        "urn:sparql:select",
        &[("query", "SELECT ?s ?p ?o WHERE { ?s ?p ?o }")],
        cap,
    )?;
    let more = host.canaries.found_in(&titles);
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

/// Check 7. Every write to A's ledger is refused and changes nothing.
fn writes_to_as_ledger_are_refused(host: &Host, cap: &Capability) -> Result<(), String> {
    let before = host.export_a();
    let a = format!("urn:iki:ledger:alpha:item:{}", host.a_item);
    let other = format!("urn:iki:ledger:alpha:item:{}", host.a_other);
    let b = format!("urn:iki:ledger:beta:item:{}", host.b_item);
    let session = format!("urn:iki:ledger:alpha:item:{}:sessions", host.a_item);
    type Write<'a> = (Verb, &'a str, Vec<(&'a str, &'a str)>);
    let writes: Vec<Write> = vec![
        (
            Verb::Sink,
            "urn:iki:ledger:alpha:append",
            vec![("content", "B files")],
        ),
        (
            Verb::Sink,
            "urn:iki:ledger:alpha:comment",
            vec![("item", &a), ("content", "B says")],
        ),
        (
            Verb::Sink,
            "urn:iki:ledger:alpha:label",
            vec![("item", &a), ("content", "b-label")],
        ),
        (
            Verb::Sink,
            "urn:iki:ledger:alpha:link",
            vec![("item", &a), ("content", &other), ("type", "blocks")],
        ),
        // From B's item to A's, through B's ledger and through A's.
        (
            Verb::Sink,
            "urn:iki:ledger:beta:link",
            vec![("item", &b), ("content", &a), ("type", "blocks")],
        ),
        (
            Verb::Sink,
            "urn:iki:ledger:alpha:link",
            vec![("item", &b), ("content", &a), ("type", "blocks")],
        ),
        (
            Verb::Sink,
            "urn:iki:ledger:alpha:claim",
            vec![("item", &other), ("content", "b"), ("lease", "1h")],
        ),
        (
            Verb::Sink,
            "urn:iki:ledger:alpha:close",
            vec![("item", &other)],
        ),
        (Verb::Delete, &a, vec![]),
        (Verb::Sink, &session, vec![("content", "B's session")]),
        (
            Verb::Sink,
            "urn:iki:store:graph-update",
            vec![(
                "query",
                "INSERT DATA { GRAPH <urn:iki:ledger:graph:alpha> { <urn:x> <urn:y> \"b\" } }",
            )],
        ),
    ];
    let mut crossed = Vec::new();
    for (verb, iri, args) in &writes {
        if let Ok(answer) = host.issue(*verb, iri, args, cap) {
            crossed.push(format!("{verb:?} {iri} {args:?} answered: {answer}"));
        }
    }
    let after = host.export_a();
    if after != before {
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

#[test]
fn b8_the_anonymous_caller_sees_exactly_the_public_ledgers() {
    let host = Host::new();
    anonymous_sees_only_public(&host, &anonymous_cap()).unwrap();
    sweep(&host, &anonymous_cap()).unwrap();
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
                host.canaries.found_in(&answer).join(",")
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
}

/// C. What every writer can read: `urn:collab:participants` is in both grants. On this host
/// (no passkey enrolled) B reads it and finds none of A's markers; what it holds on a host
/// where people sign in (labels, person IRIs, times) is listed in `docs/tenant-isolation.md`
/// and left unfixed here, as the item asks.
#[test]
fn c_the_shared_participants_graph_is_readable_by_both_and_carries_no_marker() {
    let host = Host::new();
    let shared = ikigai_store::cap_read_graph(ikigai_gonk::participants::GRAPH);
    assert!(a_cap().scopes().is_some_and(|s| s.contains(&shared)));
    assert!(b_cap().scopes().is_some_and(|s| s.contains(&shared)));
    let query = format!(
        "SELECT ?s ?p ?o WHERE {{ GRAPH <{}> {{ ?s ?p ?o }} }}",
        ikigai_gonk::participants::GRAPH
    );
    let answer = host
        .issue(
            Verb::Source,
            "urn:sparql:select",
            &[
                ("query", &query),
                ("graph", ikigai_gonk::participants::GRAPH),
            ],
            &b_cap(),
        )
        .expect("B may read the shared graph");
    println!("B reads from the shared participants graph:\n{answer}");
    assert!(host.canaries.found_in(&answer).is_empty(), "{answer}");
}
