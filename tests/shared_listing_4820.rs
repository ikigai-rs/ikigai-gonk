//! Ledger #4820 (design spike, no behavior change): what N readers under ONE grant cost the hub
//! per write to a ledger, when the principal is part of the cache key and when it is not.
//!
//! This only measures. It pins today's behavior so the note in
//! `docs/design/shared-answers-by-scope.md` stays true: run it with `--nocapture` for the
//! figures the note quotes. Counts are asserted; milliseconds are only printed, because a
//! timing is not a test. The ledger and person names are neutral samples.

mod common;

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use common::{Authenticator, ProofKey};
use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, TraceEvent, Tracer, Verb};
use ikigai_gonk::grants::{grants_for, grants_for_all, Authority};
use ikigai_gonk::identity::{self, Passkeys, Purpose};
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_ledger::Ledger;
use ikigai_store::DurableStore;
use p256::ecdsa::{signature::Signer, Signature};

#[derive(Default)]
struct Collect(Mutex<Vec<TraceEvent>>);

impl Tracer for Collect {
    fn record(&self, event: TraceEvent) {
        self.0.lock().unwrap().push(event);
    }
}

fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).expect("a test IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

struct Hub {
    hub: Arc<Kernel>,
    http: Arc<Kernel>,
    _config: tempfile::TempDir,
}

fn start(ledger: &str) -> Hub {
    let config = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(config.path());
    let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
    let passkeys = Arc::new(Passkeys::new(layout, 0));
    let face = Arc::new(web::Web {
        hub: Arc::clone(&hub),
        ledgers: vec![ledger.to_string()],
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
        decision: Default::default(),
    });
    let http = Arc::new(doors::http_kernel(Arc::clone(&hub), web::space(face)));
    Hub {
        hub,
        http,
        _config: config,
    }
}

impl Hub {
    fn write(&self, ledger: &str, n: usize) {
        let prefix = Ledger::parse(ledger).unwrap().prefix();
        futures::executor::block_on(Kernel::issue(
            &self.hub,
            request(
                Verb::Sink,
                &format!("{prefix}append"),
                &[("content", &format!("sample item {n}"))],
            ),
            &Capability::root(),
        ))
        .unwrap();
    }

    /// One reader's load of `/l/{ledger}`: (store queries run, hub evaluations computed rather
    /// than served, wall milliseconds of the whole load, page render included, body).
    fn load(&self, ledger: &str, reader: &Capability) -> (usize, usize, f64, Vec<u8>) {
        let trace = Arc::new(Collect::default());
        self.hub.set_tracer(trace.clone());
        let began = std::time::Instant::now();
        let page = request(
            Verb::Source,
            &format!("urn:iki:gonk:page:ledger:{ledger}"),
            &[],
        );
        let html = futures::executor::block_on(self.http.issue_traced(
            page,
            reader,
            Arc::new(Collect::default()),
        ))
        .expect("the listing renders");
        let took = began.elapsed().as_secs_f64() * 1000.0;
        self.hub.clear_tracer();
        let events = std::mem::take(&mut *trace.0.lock().unwrap());
        let queries = events
            .iter()
            .filter(|e| e.target.starts_with("urn:iki:store:") && !e.cache_hit)
            .count();
        let computed: Vec<&TraceEvent> = events.iter().filter(|e| !e.cache_hit).collect();
        (queries, computed.len(), took, html.bytes.to_vec())
    }
}

/// `readers` capabilities holding the same scopes; each names a different person when `named`.
fn readers(ledger: &str, readers: usize, named: bool) -> Vec<Capability> {
    let scopes = grants_for_all(&[ledger.to_string()], Authority::Read).unwrap();
    (0..readers)
        .map(|n| {
            let base = Capability::scoped(scopes.clone());
            if named {
                base.with_principal(&format!("urn:iki:person:sample-{n}"))
                    .unwrap()
            } else {
                base
            }
        })
        .collect()
}

/// Per write: every reader polls the listing once after it. Returns the mean per write of
/// (store queries, evaluations computed, load milliseconds) over `rounds` writes.
fn per_write(n: usize, named: bool, rounds: usize) -> (f64, f64, f64) {
    let ledger = "default";
    let hub = start(ledger);
    for k in 0..20 {
        hub.write(ledger, k);
    }
    let who = readers(ledger, n, named);
    for reader in &who {
        hub.load(ledger, reader);
    }
    let (mut q, mut c, mut ms) = (0, 0, 0.0);
    for round in 0..rounds {
        hub.write(ledger, 100 + round);
        for reader in &who {
            let (queries, computed, took, _) = hub.load(ledger, reader);
            q += queries;
            c += computed;
            ms += took;
        }
    }
    let r = rounds as f64;
    (q as f64 / r, c as f64 / r, ms / r)
}

#[test]
fn what_n_readers_under_one_grant_cost_per_write() {
    let rounds = 10;
    println!("| N | key | store queries / write | evaluations computed / write | load ms / write (wall, whole page) |");
    let (q1, ..) = per_write(1, true, rounds);
    assert!(q1 >= 1.0, "a write must cost the one reader a recompute");
    for n in [1, 2, 5, 10] {
        let (q, c, ms) = per_write(n, true, rounds);
        println!("| {n} | principal in key (today) | {q:.1} | {c:.1} | {ms:.2} |");
        // Today the cost is linear in readers: each person's key is its own.
        assert_eq!(q, q1 * n as f64, "N={n}");
        let (qs, cs, mss) = per_write(n, false, rounds);
        println!("| {n} | scopes only (readers name nobody) | {qs:.1} | {cs:.1} | {mss:.2} |");
        // With no principal in the capability the same readers share one computation.
        assert_eq!(qs, q1, "N={n}: one computation however many readers");
    }
}

#[test]
fn two_people_on_one_grant_get_the_same_listing_bytes() {
    // The premise of sharing: for the ledger listing the bytes do not name the reader. (The
    // note lists what does; this is the one the claim is about.)
    let hub = start("default");
    for k in 0..5 {
        hub.write("default", k);
    }
    let who = readers("default", 2, true);
    let a = hub.load("default", &who[0]).3;
    let b = hub.load("default", &who[1]).3;
    assert_eq!(String::from_utf8_lossy(&a), String::from_utf8_lossy(&b));
}

// ---- Rework (review of PR 492): what option A would and would not share TODAY. These pin the
// premises section 1 and 2 of the note rest on; none of them changes a key.

/// The scope-set fingerprint option A would key by: the capability's scopes without core's
/// principal scope (`urn:cap:principal:`, `ikigai_core::capability::PRINCIPAL_SCOPE_PREFIX`).
fn without_principal(capability: &Capability) -> BTreeSet<String> {
    capability
        .scopes()
        .expect("a door capability is scoped, never root")
        .iter()
        .filter(|scope| !scope.starts_with("urn:cap:principal:"))
        .cloned()
        .collect()
}

struct Door {
    _home: tempfile::TempDir,
    layout: quic::Layout,
    rp: Arc<Passkeys>,
    door: doors::HttpDoor,
}

fn door() -> Door {
    let home = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(home.path());
    let rp = Arc::new(Passkeys::new(layout.clone(), 1062));
    let door = doors::HttpDoor {
        anonymous: grants_for("default", Authority::Read).unwrap(),
        public: Vec::new(),
        bind: "127.0.0.1:1062".parse().unwrap(),
        passkeys: Some(Arc::clone(&rp)),
        anonymous_sparql_budget_ms: ikigai_gonk::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS,
        public_origin: None,
        workspaces: None,
    };
    Door {
        _home: home,
        layout,
        rp,
        door,
    }
}

/// One person invited on `default` at `authority`, enrolled and signed in: (person, cookie).
fn person(d: &Door, name: &str, authority: Authority) -> (String, String) {
    let auth = Authenticator::named(name);
    let scopes = grants_for("default", authority).unwrap();
    let now = identity::now_seconds();
    let code = identity::invite(&d.layout, name, &scopes, false, 30, now).unwrap();
    let challenge = d.rp.challenge(Purpose::Register, now).unwrap();
    let enrolled =
        d.rp.register(
            auth.register_body_labeled(&challenge, &code, d.rp.origin(), &auth.label())
                .as_bytes(),
            now,
        )
        .expect("enrolls");
    let challenge = d.rp.challenge(Purpose::Login, now).unwrap();
    let token =
        d.rp.login(
            ProofKey::new()
                .bind(&auth.login_body(&challenge, d.rp.origin(), 1))
                .as_bytes(),
            now,
        )
        .expect("signs in")
        .0;
    (enrolled.person, token)
}

/// The capability `http_cap` computes for a loopback `GET /l/default` with `token`'s cookie,
/// signed as the page's script signs (`signed`) or the cookie alone, as a navigation is.
fn cap(d: &Door, token: &str, signed: bool) -> Capability {
    let mut headers = vec![
        ("host".to_string(), "localhost:1062".to_string()),
        (
            "cookie".to_string(),
            format!("{}={token}", identity::SESSION_COOKIE),
        ),
    ];
    if signed {
        let now = identity::now_seconds();
        let nonce = d.rp.proof_nonce(now).unwrap();
        let message = identity::proof_message("GET", "/l/default", now, &nonce);
        let signature: Signature = ProofKey::new().key.sign(message.as_bytes());
        headers.push((
            identity::PROOF_HEADER.to_string(),
            format!(
                "{now}.{nonce}.{}",
                URL_SAFE_NO_PAD.encode(signature.to_bytes())
            ),
        ));
    }
    let request = ikigai_web::HttpRequest {
        method: "GET".into(),
        path: "/l/default".into(),
        raw_target: "/l/default".into(),
        query: Vec::new(),
        headers,
        body: Vec::new(),
        peer: Some("127.0.0.1".parse::<IpAddr>().unwrap()),
    };
    doors::http_cap(d.door.clone())(&request)
}

#[test]
fn two_writers_on_one_grant_never_hold_equal_scope_sets_even_without_the_principal() {
    // Review point 2: `grants::workspace_grants` gives every signed-in WRITER their own
    // `urn:cap:ui:workspace:{read,write}:person:{id}`; a cookie-only request keeps per-person
    // UNPROVEN markers for them instead. Either way, dropping the principal scope alone
    // (option A as first written) leaves two writers on one grant in two keys.
    let d = door();
    let (alice, at_alice) = person(&d, "alice", Authority::Write);
    let (bob, at_bob) = person(&d, "bob", Authority::Write);
    for signed in [true, false] {
        let a = without_principal(&cap(&d, &at_alice, signed));
        let b = without_principal(&cap(&d, &at_bob, signed));
        assert_ne!(a, b, "signed={signed}: writers' scope sets differ");
        let differ: Vec<&String> = a.symmetric_difference(&b).collect();
        assert!(
            differ
                .iter()
                .all(|s| s.contains(&format!("person:{alice}")) || s.contains(&format!("person:{bob}"))),
            "signed={signed}: only the per-person workspace scopes (or their markers) differ: {differ:?}"
        );
    }
}

#[test]
fn two_read_only_people_on_one_grant_hold_equal_scope_sets_without_the_principal() {
    // The case option A as first written does save: read-only invites get no workspace grant
    // (writers only, 2026-12-05; nobody here has saved, ledger #4768), so with the principal
    // scope left out their sets are equal; with it in, as today, their capabilities differ.
    let d = door();
    let (_, at_carol) = person(&d, "carol", Authority::Read);
    let (_, at_dave) = person(&d, "dave", Authority::Read);
    for signed in [true, false] {
        let c = cap(&d, &at_carol, signed);
        let e = cap(&d, &at_dave, signed);
        assert_ne!(
            c.scopes(),
            e.scopes(),
            "signed={signed}: today the principal splits them"
        );
        assert_eq!(
            without_principal(&c),
            without_principal(&e),
            "signed={signed}"
        );
    }
}

#[test]
fn the_quic_principal_argument_splits_the_request_identity() {
    // Review point 1: `ikigai-quic` 0.7.0 stamps the caller as the inline argument `principal`
    // on every request, and core's `Request::id` hashes every argument, so two QUIC clients on
    // one grant ask two different requests even with the principal scope out of the key.
    // `Forward::request` removes the argument only for the socket (`naming_nobody`) and
    // `urn:plan:eval`.
    let listing = |who: &str| {
        request(
            Verb::Source,
            "urn:iki:ledger:default:items",
            &[(ikigai_gonk::admit::PRINCIPAL_ARG, who)],
        )
    };
    let a = listing("urn:iki:host:gonk:client:aa");
    let b = listing("urn:iki:host:gonk:client:bb");
    assert_ne!(
        a.id(),
        b.id(),
        "the stamped argument is part of the identity"
    );
    assert_eq!(
        a.fingerprint_without(ikigai_gonk::admit::PRINCIPAL_ARG),
        b.fingerprint_without(ikigai_gonk::admit::PRINCIPAL_ARG),
        "left out, the two are one request"
    );
}
