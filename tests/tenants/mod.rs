//! What the two tenant isolation suites share (ledger #1552): A's marker strings, the request
//! each name of an action list gets, and how far each request reached.
//!
//! `tests/tenant_isolation_1552.rs` runs the sweep at the kernel and `tests/tenant_doors_1552.rs`
//! through the QUIC door, so both ask the same names the same way and hold the same list of
//! names that cannot be reached ([`UNREACHED`]).
//!
//! Three rules keep a sweep from passing without testing anything:
//!
//! - **A name is judged by its own verb.** That its `Meta` answered says nothing about its
//!   `Source`.
//! - **Refused is told apart from answered and from "stopped at its arguments".** A request the
//!   endpoint threw out for a missing or malformed argument never reached a check of A's data.
//! - **The same sweep runs as A.** What A is shown is the list of names whose silence, asked as
//!   B, means something; and a request that stops at its arguments for A too is a bad request.
//!
//! Each test binary compiles this module whole and uses part of it.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};

use ikigai_core::{ArgRef, Error, Iri, Request, Verb};

pub const ALPHA_GRAPH: &str = "urn:iki:ledger:graph:alpha";
pub const BETA_GRAPH: &str = "urn:iki:ledger:graph:beta";

/// Names no sweep calls, each with its reason. One the host no longer offers fails the test.
pub const SKIPPED: &[(&str, &str)] = &[
    (
        "urn:kernel:clock",
        "answers the host's time; takes no tenant argument and holds no tenant data",
    ),
    (
        "urn:kernel:validate",
        "validates a request shape it is given; it reads no store",
    ),
];

/// Names a sweep calls that never get past their arguments, by verb, each with its reason. A
/// name in neither this list nor reached fails the sweep's test, and so does one listed here
/// that is reached after all.
pub const UNREACHED: &[(&str, &str, &str)] = &[];

/// A random marker string per place, from a fixed seed (xorshift64*), and every other string of
/// A's that must not reach B (an item's id, a certificate's fingerprint).
#[derive(Default)]
pub struct Markers {
    state: u64,
    pub issued: Vec<(String, String)>,
}

impl Markers {
    pub fn new(seed: u64) -> Markers {
        println!("canary seed: {seed:#x}");
        Markers {
            state: seed,
            issued: Vec::new(),
        }
    }

    pub fn mint(&mut self, place: &str) -> String {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        let marker = format!("cnry{:016x}", x.wrapping_mul(0x2545_f491_4f6c_dd1d));
        self.note(place, &marker);
        marker
    }

    /// A string of A's that the host minted.
    pub fn note(&mut self, place: &str, value: &str) {
        assert!(!value.is_empty(), "{place} is empty");
        self.issued.push((place.to_string(), value.to_string()));
    }

    pub fn of(&self, place: &str) -> &str {
        self.issued
            .iter()
            .find(|(p, _)| p == place)
            .map(|(_, m)| m.as_str())
            .unwrap_or_else(|| panic!("no marker is called {place}"))
    }

    pub fn places(&self) -> BTreeSet<String> {
        self.issued.iter().map(|(p, _)| p.clone()).collect()
    }

    /// The places whose marker `text` holds and `asked`, the request that got it, does not: a
    /// refusal that repeats the name it was asked for tells the asker nothing.
    pub fn found_in(&self, text: &str, asked: &str) -> Vec<String> {
        self.issued
            .iter()
            .filter(|(_, m)| text.contains(m.as_str()) && !asked.contains(m.as_str()))
            .map(|(place, _)| place.clone())
            .collect()
    }
}

/// A's identifiers, as the sweeps send them.
#[derive(Clone, Default)]
pub struct Things {
    pub item: String,
    pub other: String,
    pub deleted: String,
    pub worker: String,
    /// A's script, the draft A's certificate saved and the one A's person did, by name, where
    /// the host serves `urn:script:*`.
    pub script: String,
    pub drafts: Vec<String>,
    /// A's person, where one enrolled.
    pub person: String,
    /// The version of A's script that is published, `sha256:…`.
    pub digest: String,
}

impl Things {
    pub fn item_iri(&self) -> String {
        format!("urn:iki:ledger:alpha:item:{}", self.item)
    }
}

/// Percent-encoded outside `A-Z a-z 0-9 - . _`, for one path segment, one template variable or
/// one query value.
pub fn enc(text: &str) -> String {
    text.bytes()
        .map(|c| match c {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' => (c as char).to_string(),
            _ => format!("%{c:02X}"),
        })
        .collect()
}

/// Every name `template` stands for with A's identifiers in it: a `{ledger}` is A's and then
/// B's own (a name under B's ledger may still be sent A's item), a `{name}` a value its family
/// knows.
pub fn fills(template: &str, things: &Things) -> Vec<String> {
    let mut names = vec![template.replace("urn:script:{name}:run:{id}", "urn:script:{name}:run:1")];
    let mut each = |var: &str, values: &[String]| {
        if names.iter().any(|n| n.contains(var)) {
            names = names
                .iter()
                .flat_map(|n| values.iter().map(|v| n.replace(var, v)))
                .collect();
        }
    };
    let s = |v: &str| v.to_string();
    let name = if template.starts_with("urn:script:") {
        [std::slice::from_ref(&things.script), &things.drafts].concat()
    } else if template.contains(":workspace:person:") {
        vec![s("mine")]
    } else if template.contains(":lifecycle:") {
        vec![s("kata-flight")]
    } else if template.contains(":policy:") {
        vec![s("leverage")]
    } else if template.contains(":prompt:") {
        vec![s("sparql")]
    } else if template.contains(":question:") {
        vec![s("in-flight")]
    } else if template.contains(":asset:") {
        vec![s("gonk.css")]
    } else if template.contains(":palette:") {
        vec![s("light")]
    } else if template.contains(":evidence-kind:") {
        vec![s("github-pull")]
    } else if template.contains("urn:toolbox:") {
        vec![s("app.js")]
    } else if template.contains(":coverage:") {
        vec![s("sensors-never-fired")]
    } else {
        vec![s("x")]
    };
    each("{ledger}", &[s("alpha"), s("beta")]);
    if template.contains("dispatch") {
        each("{id}", &[s("1")]); // numbers only, and #1 is A's first item
    }
    if template.contains("harness") {
        each("{id}", &[s("x")]);
    }
    if template.contains("workspace") {
        let mine = format!("urn:iki:ui:workspace:person:{}:name:mine", things.person);
        each("{iri}", &[enc(&mine)]);
        each("{resource}", &[enc(&mine)]);
        each("{+iri}", &[enc(&mine)]);
    }
    each("{id}", std::slice::from_ref(&things.item));
    each("{graph}", &[enc(ALPHA_GRAPH)]);
    each("{holder}", std::slice::from_ref(&things.worker));
    each("{name}", &name);
    each("{iri}", &[enc(&things.item_iri())]);
    each("{resource}", &[enc(&things.item_iri())]);
    each("{scheme}", &[s("gh")]);
    each("{value}", &[s("filed")]);
    each("{use}", &[s("close")]);
    each("{kind}", &[s("commit")]);
    each("{sha}", &[s("0123456789abcdef0123456789abcdef01234567")]);
    each("{date}", &[s("2026-01-01")]);
    each("{digest}", std::slice::from_ref(&things.digest));
    each("{op}", &[s("session")]);
    each("{label}", &[s("dGVhbQ")]); // `team`, as the door's label partition spells it
    each("{layer}", &[s("alpha")]);
    each("{view}", &[s("pending")]);
    each("{action}", &[s("respond")]);
    each("{theme}", &[s("auto")]);
    each("{family}", &[s("default")]);
    each("{start}", &[enc(&things.item_iri())]);
    each("{key}", &[s("team")]);
    each("{root}", &[s("x")]);
    each("{person}", &[enc(&things.person)]);
    each("{n}", &[s("1")]);
    // The tail of a workspace's name, and any text the toolbox's page is told.
    each("{rest}", &[format!("{}:name:mine", enc(&things.person))]);
    each("{message}", &[s("x")]);
    each("{path}", &[s("index.html")]);
    each("{instant}", &[enc("2100-01-01T00:00:00Z")]);
    for name in &names {
        assert!(
            !name.contains('{'),
            "{template} has a variable `fills` does not know, so it would be asked by a name \
             nobody uses: {name}"
        );
    }
    names
}

/// One argument an action declares: its name, whether it must be given, its enumerated values.
#[derive(Clone, Debug)]
pub struct Input {
    pub name: String,
    pub required: bool,
    pub one_of: Vec<String>,
}

pub type Args = Vec<(String, Vec<u8>)>;

/// A gzip stream and a zlib stream of the one byte `a`.
const GZIP: &[u8] = &[
    31, 139, 8, 0, 0, 0, 0, 0, 0, 3, 75, 4, 0, 67, 190, 183, 232, 1, 0, 0, 0,
];
const ZLIB: &[u8] = &[120, 156, 75, 4, 0, 0, 98, 0, 98];

fn select_everything(name: &str) -> String {
    let pattern = "WHERE { GRAPH ?g { ?s ?p ?o } }";
    match name.rsplit([':', '-']).next() {
        Some("ask") => format!("ASK {pattern}"),
        Some("construct") => format!("CONSTRUCT {{ ?s ?p ?o }} {pattern}"),
        Some("describe") => format!("DESCRIBE ?s {pattern}"),
        _ => format!("SELECT ?g ?s ?p ?o {pattern}"),
    }
}

/// What `name` is sent for its argument `arg`: A's identifiers for what names a tenant's thing,
/// and a well-formed value of the caller's own for the rest.
fn value(name: &str, verb: Verb, arg: &str, things: &Things) -> Vec<u8> {
    let item = things.item_iri();
    let text = match arg {
        "item" | "parent" | "focus" => item,
        "about" => item,
        "graph" => ALPHA_GRAPH.to_string(),
        "ledger" | "ledgers" => "alpha".to_string(),
        "holder" => things.worker.clone(),
        "query" => select_everything(name),
        "c" if verb == Verb::Sink => "sink urn:iki:ledger:alpha:append".to_string(),
        "c" => format!("source {item}"),
        "epoch" => "1".to_string(),
        "to" => "queued".to_string(),
        "from" if name.ends_with(":state") => "filed".to_string(),
        "from" => things.worker.clone(),
        "text" | "search" | "words" => "cnry".to_string(),
        "match" => "title,body,comments".to_string(),
        "comments" => "true".to_string(),
        "decided-by" => "urn:iki:person:somebody".to_string(),
        "decided-at" => "2026-01-01T00:00:00Z".to_string(),
        "language" => "sparql".to_string(),
        "state" => "draft".to_string(),
        "type" => "blocks".to_string(),
        "refs" => ikigai_gonk::render::layer_refs(Some("alpha"), &["alpha"]),
        // A plan whose one step reads A's item, run or judged under the caller's capability.
        "in" => format!(
            "@prefix ik: <https://ikigai-rs.dev/ns#> .\n\
             <urn:plan:t> a ik:Process ; ik:step <urn:plan:t:step:1> ; ik:result <urn:plan:t:step:1> .\n\
             <urn:plan:t:step:1> a ik:Step ; ik:verb \"Source\" ; ik:resolves <{item}> .\n"
        ),
        "content" => match name {
            "urn:decompress:gzip" => return GZIP.to_vec(),
            "urn:decompress:zlib" => return ZLIB.to_vec(),
            "urn:iki:store:graph-update" => format!(
                "INSERT DATA {{ GRAPH <{ALPHA_GRAPH}> {{ <urn:x> <urn:y> \"swept\" }} }}"
            ),
            "urn:nl:sparql:check" => {
                format!("SELECT ?s ?p ?o WHERE {{ GRAPH <{ALPHA_GRAPH}> {{ ?s ?p ?o }} }}")
            }
            _ if name.starts_with("urn:script:") => {
                format!("SELECT ?s ?p ?o WHERE {{ GRAPH <{ALPHA_GRAPH}> {{ ?s ?p ?o }} }}")
            }
            _ if name.ends_with(":link") || name.ends_with(":about") => {
                format!("urn:iki:ledger:alpha:item:{}", things.other)
            }
            _ if name.contains(":alias:") => item,
            _ if name.contains(":workspace:") => format!(
                "{{\"label\":\"swept\",\"layout\":{{\"pane\":\"item\"}},\"panes\":{{\"item\":\
                 {{\"label\":\"Item\",\"content\":\"lens:graph:resource:{item}\"}}}}}}"
            ),
            _ if name.ends_with(":label") && verb == Verb::Delete => "team".to_string(),
            _ if name.ends_with(":label") => "swept".to_string(),
            _ if name.ends_with(":revisit") => "2030-01-01".to_string(),
            _ if name.ends_with(":checkpoint") => {
                r#"{"by":"agent","status":"swept","next":"swept","work":"none"}"#.to_string()
            }
            // The ledger's own `:sessions` takes a migration's name, an item's takes a summary.
            _ if name.ends_with(":sessions") && !name.contains(":item:") => "plan".to_string(),
            _ if name.ends_with(":sessions") => session_summary("swept", "swept"),
            // A cursor is 64 hex digits, returned by a look. This one no look returned.
            _ if name.starts_with("urn:iki:gonk:dispatch:") => "0".repeat(64),
            "urn:iki:gonk:render" => ikigai_gonk::render::chunk(""),
            _ if name.ends_with(":backfill-closed-at") => "all".to_string(),
            _ if name.ends_with(":condition") => "@prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .\n\
                 @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
                 [] a ledger:Condition ; ledger:requires \
                 [ rdfs:label \"each child is done\" ; ledger:partyLink ledger:parent ] ."
                .to_string(),
            _ => "swept".to_string(),
        },
        _ => "x".to_string(),
    };
    text.into_bytes()
}

/// A session summary the ledger takes, its session and machine as given.
pub fn session_summary(session: &str, machine: &str) -> String {
    format!(
        "{{\"session\":\"{session}\",\"machineName\":\"{machine}\",\"turns\":3,\"exitStatus\":0,\
         \"harness\":\"claude\",\"model\":\"m\",\"wallClockMs\":1,\"toolCalls\":1,\
         \"inputTokens\":1,\"outputTokens\":1,\"cachedInputTokens\":0,\"cacheCreationTokens\":0}}"
    )
}

/// `name`'s argument `arg`, with what the sweeps send for it.
pub fn given(name: &str, verb: Verb, arg: &str, things: &Things) -> (String, Vec<u8>) {
    (arg.to_string(), value(name, verb, arg, things))
}

/// The argument sets `name` gets: what it requires, then the same with one optional argument
/// that names a thing of A's or asks for another face; for a query, every way to name A's graph.
pub fn arg_sets(name: &str, verb: Verb, inputs: &[Input], things: &Things) -> Vec<Args> {
    let given = |arg: &str| given(name, verb, arg, things);
    let base: Args = inputs
        .iter()
        .filter(|i| i.required)
        .map(|i| given(&i.name))
        .collect();
    let mut sets = vec![base.clone()];
    let with = |more: Args| {
        let mut set: Args = base
            .iter()
            .filter(|(n, _)| !more.iter().any(|(m, _)| m == n))
            .cloned()
            .collect();
        set.extend(more);
        set
    };
    let has = |arg: &str| inputs.iter().any(|i| i.name == arg);
    if name.starts_with("urn:script:") && verb == Verb::Sink && has("state") {
        // Over a machine's door a script is saved as a draft.
        sets = vec![with(vec![given("language"), given("state")])];
        return sets;
    }
    if verb == Verb::Sink && inputs.iter().any(|i| i.name == "content" && !i.required) {
        sets.push(with(vec![given("content")]));
    }
    if verb != Verb::Source {
        return sets;
    }
    for input in inputs.iter().filter(|i| !i.required) {
        match input.name.as_str() {
            "as" => {
                for face in &input.one_of {
                    sets.push(with(vec![("as".to_string(), face.clone().into_bytes())]));
                }
            }
            "text" | "search" if has("match") => {
                sets.push(with(vec![given(&input.name), given("match")]));
            }
            "ledgers" | "about" | "parent" | "holder" | "item" | "graph" | "focus" | "comments"
            | "words" => sets.push(with(vec![given(&input.name)])),
            _ => {}
        }
    }
    if has("query") {
        let q = |text: String| ("query".to_string(), text.into_bytes());
        let g = |text: &str| ("graph".to_string(), text.as_bytes().to_vec());
        let named = select_everything(name).replace("GRAPH ?g", &format!("GRAPH <{ALPHA_GRAPH}>"));
        let plain = select_everything(name)
            .replace("GRAPH ?g { ?s ?p ?o }", "?s ?p ?o")
            .replace("?g ", "");
        for graph in [
            None,
            Some(ALPHA_GRAPH.to_string()),
            Some(BETA_GRAPH.to_string()),
            Some(format!("{BETA_GRAPH} {ALPHA_GRAPH}")),
        ] {
            for query in [select_everything(name), named.clone(), plain.clone()] {
                let mut more = vec![q(query)];
                more.extend(graph.as_deref().map(g));
                sets.push(with(more));
            }
        }
    }
    sets
}

pub fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).unwrap()),
        |r, (name, value)| r.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

/// How far a name's requests got, the furthest of them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    /// No request got past the endpoint's arguments, or nothing answers the name.
    Stopped(String),
    /// Refused by the capability check, or by the state it was allowed to read.
    Refused(String),
    Answered,
}

fn reach(answer: &Result<String, Error>) -> Reach {
    match answer {
        Ok(_) => Reach::Answered,
        // Two sentences the ledger gives as a bad argument and only after it has looked: an item
        // of another ledger than the one asked, and an item whose state does not allow the write
        // ("alpha#1 is not deferred").
        Err(Error::InvalidArgument { detail, .. })
            if detail.contains("A ledger is a boundary")
                || ["alpha#", "beta#"].iter().any(|l| detail.starts_with(l)) =>
        {
            Reach::Refused(detail.clone())
        }
        Err(
            e @ (Error::Unresolved(_) | Error::MissingArgument(_) | Error::InvalidArgument { .. }),
        ) => Reach::Stopped(e.to_string()),
        Err(e) => Reach::Refused(e.to_string()),
    }
}

/// What one caller's sweep found.
#[derive(Default)]
pub struct Swept {
    pub calls: usize,
    /// Each call an answer of which held a marker, and the places it came from.
    pub hits: Vec<(String, Vec<String>)>,
    /// By verb and filled name.
    pub reach: BTreeMap<(String, String), Reach>,
    /// The template each filled name came from.
    pub template: BTreeMap<String, String>,
}

impl Swept {
    pub fn shown(&self) -> BTreeSet<String> {
        self.hits.iter().flat_map(|(_, p)| p.clone()).collect()
    }

    /// The names that returned a marker, each with every place it showed.
    pub fn by_name(&self) -> BTreeMap<String, BTreeSet<String>> {
        let mut names: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (call, places) in &self.hits {
            let name = call.split(" [").next().unwrap_or(call).to_string();
            names.entry(name).or_default().extend(places.clone());
        }
        names
    }

    pub fn leaks(&self) -> String {
        let lines: Vec<String> = self
            .hits
            .iter()
            .map(|(call, places)| format!("{call}: {places:?}"))
            .collect();
        lines.join("\n")
    }

    fn unreached(&self, who: &str) -> Vec<String> {
        let mut wrong = Vec::new();
        for ((verb, name), reach) in &self.reach {
            let template = &self.template[name];
            let listed = UNREACHED.iter().any(|(v, t, _)| v == verb && t == template);
            match reach {
                Reach::Stopped(why) if !listed => {
                    wrong.push(format!("{who} never got past {verb} {name}: {why}"))
                }
                _ => {}
            }
        }
        wrong
    }

    /// Print what was answered, refused and stopped.
    pub fn report(&self, who: &str) {
        let list = |want: fn(&Reach) -> bool| -> Vec<String> {
            self.reach
                .iter()
                .filter(|(_, r)| want(r))
                .map(|((v, n), _)| format!("{v} {n}"))
                .collect()
        };
        let answered = list(|r| matches!(r, Reach::Answered));
        let refused = list(|r| matches!(r, Reach::Refused(_)));
        let stopped = list(|r| matches!(r, Reach::Stopped(_)));
        println!(
            "{who}: {} calls, {} names answered, {} refused, {} stopped at their arguments",
            self.calls,
            answered.len(),
            refused.len(),
            stopped.len()
        );
        println!("  refused to {who}: {}", refused.join(", "));
        println!("  stopped for {who}: {}", stopped.join(", "));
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

/// The caller's own action list, by verb.
pub fn actions(
    ask: &dyn Fn(Request) -> Result<String, Error>,
    verbs: &[&str],
) -> BTreeSet<(String, String)> {
    let mut names = BTreeSet::new();
    for verb in verbs {
        let listed = ask(request(
            Verb::Source,
            "urn:kernel:actions",
            &[("verb", verb)],
        ))
        .expect("the action list answers");
        for line in listed.lines().map(str::trim).filter(|l| !l.is_empty()) {
            names.insert((verb.to_string(), line.to_string()));
        }
    }
    names
}

/// The arguments `verb` of the resource whose contract is `meta` (its `as=application/json`
/// face) declares, but for those its own name carries.
fn inputs_of(meta: &str, verb: &str) -> Vec<Input> {
    let contract: serde_json::Value =
        serde_json::from_str(meta).unwrap_or_else(|e| panic!("{e}: {meta}"));
    let action = contract["actions"].as_array().and_then(|actions| {
        actions.iter().find(|a| {
            a["verb"]
                .as_str()
                .is_some_and(|v| v.eq_ignore_ascii_case(verb))
        })
    });
    let inputs = action.map_or(&contract["inputs"], |a| &a["inputs"]);
    let strings = |v: &serde_json::Value| -> Vec<String> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };
    inputs
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["source"] != "binding")
        .map(|i| Input {
            name: i["name"].as_str().unwrap().to_string(),
            required: i["required"] == true,
            one_of: strings(&i["one_of"]),
        })
        .collect()
}

/// ★ The canary sweep: every name `ask`'s own action list offers for `verbs`, filled with A's
/// identifiers and sent what its contract declares, and each one's `Meta` and `Exists`.
pub fn sweep(
    ask: &dyn Fn(Request) -> Result<String, Error>,
    verbs: &[&str],
    things: &Things,
    markers: &Markers,
) -> Swept {
    let mut swept = Swept::default();
    let listed = actions(ask, verbs);
    let skipped = |name: &str| SKIPPED.iter().any(|(n, _)| *n == name);
    for (name, reason) in SKIPPED {
        assert!(
            !verbs.contains(&"source") || listed.iter().any(|(_, n)| n == name),
            "{name} is skipped ({reason}) but the host no longer offers it"
        );
    }
    let call = |swept: &mut Swept, verb: Verb, iri: &str, args: &Args| {
        let request = args.iter().fold(
            Request::new(
                verb,
                Iri::parse(iri).unwrap_or_else(|e| panic!("{iri}: {e}")),
            ),
            |r, (k, v)| r.with_arg(k.as_str(), ArgRef::Inline(v.clone())),
        );
        let sent: Vec<String> = args
            .iter()
            .map(|(k, v)| format!("{k}={}", String::from_utf8_lossy(v)))
            .collect();
        let asked = format!("{verb:?} {iri} [{}]", sent.join(" "));
        let answer = ask(request);
        swept.calls += 1;
        let text = match &answer {
            Ok(text) => text.clone(),
            Err(e) => e.to_string(),
        };
        let places = markers.found_in(&text, &asked);
        if !places.is_empty() {
            swept.hits.push((asked, places));
        }
        answer
    };
    let mut described = BTreeSet::new();
    for (verb, template) in listed.iter().filter(|(_, n)| !skipped(n)) {
        for name in fills(template, things) {
            let meta = vec![("as".to_string(), b"application/json".to_vec())];
            let contract = call(&mut swept, Verb::Meta, &name, &meta);
            if described.insert(name.clone()) {
                let _ = call(&mut swept, Verb::Meta, &name, &Vec::new());
                let _ = call(&mut swept, Verb::Exists, &name, &Vec::new());
            }
            let inputs = match &contract {
                Ok(meta) => inputs_of(meta, verb),
                Err(_) => Vec::new(),
            };
            let mut furthest = None;
            for args in arg_sets(&name, verb_of(verb), &inputs, things) {
                let got = reach(&call(&mut swept, verb_of(verb), &name, &args));
                // `ledgers=` asks about the ledgers it lists, not the one the name is under.
                if !args.iter().any(|(k, _)| k == "ledgers") {
                    furthest = furthest.max(Some(got));
                }
            }
            swept.template.insert(name.clone(), template.clone());
            swept.reach.insert(
                (verb.clone(), name),
                furthest.expect("every name is called at least once"),
            );
        }
    }
    swept
}

/// Every name reached its check: B's requests were not thrown out for their shape, and A's, the
/// same requests, were not either. `UNREACHED` names the exceptions, and each must be one.
pub fn assert_reached(a: &Swept, b: &Swept) {
    let mut wrong = a.unreached("A");
    for ((verb, name), reach) in &b.reach {
        // A SPARQL graph B may not name is refused as a malformed query (400), which is a
        // refusal when the same request answers A.
        let answered_a = a.reach.get(&(verb.clone(), name.clone())) == Some(&Reach::Answered);
        if let (Reach::Stopped(why), false) = (reach, answered_a) {
            let template = &b.template[name];
            if !UNREACHED.iter().any(|(v, t, _)| v == verb && t == template) {
                wrong.push(format!("B never got past {verb} {name}: {why}"));
            }
        }
    }
    for (verb, template, reason) in UNREACHED {
        let reached = [a, b].iter().any(|s| {
            s.reach.iter().any(|((v, n), r)| {
                v == verb && s.template[n] == *template && !matches!(r, Reach::Stopped(_))
            })
        });
        if reached {
            wrong.push(format!(
                "{verb} {template} is listed as unreached ({reason}) and is reached"
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "a name that is neither reached nor listed in UNREACHED with a reason:\n{}",
        wrong.join("\n")
    );
}

/// Nothing under A's ledger is ANSWERED to `b`, marker or not.
pub fn assert_nothing_of_alpha_answers(b: &Swept, who: &str) {
    let answered: Vec<String> = b
        .reach
        .iter()
        .filter(|((_, name), reach)| {
            b.template[name].contains("{ledger}")
                && name.contains(":alpha")
                && matches!(reach, Reach::Answered)
        })
        .map(|((verb, name), _)| format!("{verb} {name}"))
        .collect();
    assert!(
        answered.is_empty(),
        "{who} was answered under A's ledger: {}",
        answered.join(", ")
    );
}

/// Every marker is shown to A by some call, but for `hidden` (each a place and why it cannot
/// be), which must stay hidden. A marker nobody can be shown proves nothing when B is not.
pub fn assert_shown(places: &BTreeSet<String>, shown: &BTreeSet<String>, hidden: &[(&str, &str)]) {
    let listed: BTreeSet<String> = hidden.iter().map(|(p, _)| p.to_string()).collect();
    let never: Vec<&String> = places
        .difference(shown)
        .filter(|p| !listed.contains(*p))
        .collect();
    assert!(
        never.is_empty(),
        "no path or name showed A its own {never:?}: B not seeing it proves nothing"
    );
    let stale: Vec<&String> = listed.iter().filter(|p| shown.contains(*p)).collect();
    assert!(
        stale.is_empty(),
        "{stale:?} is listed as shown to nobody here, and A was shown it"
    );
}
