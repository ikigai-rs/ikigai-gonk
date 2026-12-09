//! Ledger #4820 (design spike, no behavior change): what N readers under ONE grant cost the hub
//! per write to a ledger, when the principal is part of the cache key and when it is not.
//!
//! This only measures. It pins today's behavior so the note in
//! `docs/design/shared-answers-by-scope.md` stays true: run it with `--nocapture` for the
//! figures the note quotes. Counts are asserted; milliseconds are only printed, because a
//! timing is not a test. The ledger and person names are neutral samples.

use std::sync::{Arc, Mutex};

use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, TraceEvent, Tracer, Verb};
use ikigai_gonk::grants::{grants_for_all, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_ledger::Ledger;
use ikigai_store::DurableStore;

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
