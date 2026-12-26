//! What a ledger's revision token costs today (ledger #4822, a design spike): `/l/{L}/rev`
//! on ledgers of 100, 1,000, 5,000 and 10,000 items in a PERSISTENT store, warm (no write
//! since the last poll) and cold (the first poll after one write), and `/rev/ledgers` over 20
//! ledgers, warm and after one write to one of them.
//!
//! Run by hand: `cargo bench --bench ledger_rev > ledger_rev.csv` (see `benches/README.md`).
//! `GONK_REV_SIZES=100,1000` and `GONK_REV_INDEX_ITEMS=200` narrow the matrix; `GONK_REV_ROUNDS`
//! sets how many write-then-poll rounds each cold row takes (default 7). Nothing here changes
//! the token or any write: it reads the endpoints the pages poll, as a reader, through the
//! HTTP door kernel over the hub, as `tests/page_rev_4682.rs` does.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
        Request::new(verb, Iri::parse(iri).expect("a bench IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

struct Served {
    runtime: tokio::runtime::Runtime,
    hub: Arc<Kernel>,
    http: Kernel,
    reader: Capability,
    _store: tempfile::TempDir,
    _config: tempfile::TempDir,
}

impl Served {
    /// A persistent store in a temporary directory, `ledgers` configured, each holding
    /// `items` items filed through the hub.
    fn new(ledgers: &[String], items: usize) -> Served {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let store = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let hub = Arc::new(compose(
            DurableStore::open(store.path()).expect("a persistent store opens"),
        ));
        let face = Arc::new(web::Web {
            hub: Arc::clone(&hub),
            ledgers: ledgers.to_vec(),
            browse_roots: Vec::new().into(),
            passkeys: Arc::new(Passkeys::new(
                quic::Layout::in_config_home(config.path()),
                1,
            )),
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
        let http = doors::http_kernel(Arc::clone(&hub), web::space(face));
        let reader = Capability::scoped(grants_for_all(ledgers, Authority::Read).unwrap());
        let served = Served {
            runtime,
            hub,
            http,
            reader,
            _store: store,
            _config: config,
        };
        for ledger in ledgers {
            for n in 0..items {
                served.append(ledger, &format!("item {n}"));
            }
        }
        served
    }

    fn append(&self, ledger: &str, content: &str) {
        let prefix = Ledger::parse(ledger).unwrap().prefix().to_string();
        self.runtime
            .block_on(self.hub.issue(
                request(
                    Verb::Sink,
                    &format!("{prefix}append"),
                    &[("content", content)],
                ),
                &Capability::root(),
            ))
            .expect("a write through the hub");
    }

    /// One poll of `iri` as the reader: how long, how many store requests, and the token.
    fn poll(&self, iri: &str) -> (Duration, usize, String) {
        let trace = Arc::new(Collect::default());
        self.hub.set_tracer(trace.clone());
        let start = Instant::now();
        let answer = self
            .runtime
            .block_on(
                self.http
                    .issue(request(Verb::Source, iri, &[]), &self.reader),
            )
            .expect("the token answers a reader");
        let took = start.elapsed();
        self.hub.clear_tracer();
        let store = trace
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.target.starts_with("urn:iki:store:"))
            .count();
        let html = String::from_utf8(answer.bytes).unwrap();
        let at = html.find("data-rev=\"").expect("a data-rev") + "data-rev=\"".len();
        let end = at + html[at..].find('"').unwrap();
        (took, store, html[at..end].to_string())
    }
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

fn max(v: &[Duration]) -> Duration {
    v.iter().copied().max().unwrap_or_default()
}

fn ms(d: Duration) -> String {
    format!("{:.3}", d.as_secs_f64() * 1e3)
}

fn env_list(name: &str, default: &[usize]) -> Vec<usize> {
    std::env::var(name)
        .ok()
        .map(|s| s.split(',').filter_map(|n| n.trim().parse().ok()).collect())
        .unwrap_or_else(|| default.to_vec())
}

/// Warm polls and cold (write, then poll) rounds of `iri`, printed as two CSV rows.
fn measure(served: &Served, iri: &str, label: &str, items: usize, write_to: &str, rounds: usize) {
    served.poll(iri);
    let mut warm = Vec::new();
    let mut warm_store = 0;
    for _ in 0..50 {
        let (took, store, _) = served.poll(iri);
        warm.push(took);
        warm_store = warm_store.max(store);
    }
    let mut cold = Vec::new();
    let mut cold_store = 0;
    for round in 0..rounds {
        let (_, _, before) = served.poll(iri);
        // A stamp the clock can tell apart from the last one.
        std::thread::sleep(Duration::from_millis(2));
        served.append(write_to, &format!("bench write {round}"));
        let (took, store, after) = served.poll(iri);
        assert_ne!(before, after, "{label}: a write must move the token");
        cold.push(took);
        cold_store = cold_store.max(store);
    }
    let wm = median(warm.clone());
    let wx = max(&warm);
    let cm = median(cold.clone());
    let cx = max(&cold);
    println!(
        "{label},{items},warm,{},{},{},{warm_store}",
        warm.len(),
        ms(wm),
        ms(wx)
    );
    println!(
        "{label},{items},cold_after_one_write,{},{},{},{cold_store}",
        cold.len(),
        ms(cm),
        ms(cx)
    );
}

fn main() {
    let sizes = env_list("GONK_REV_SIZES", &[100, 1_000, 5_000, 10_000]);
    let index_items = env_list("GONK_REV_INDEX_ITEMS", &[200])[0];
    let rounds = env_list("GONK_REV_ROUNDS", &[7])[0];
    println!("endpoint,items_per_ledger,state,samples,median_ms,max_ms,max_store_requests");

    for &items in &sizes {
        let ledgers = vec!["bench".to_string()];
        let fill = Instant::now();
        let served = Served::new(&ledgers, items);
        eprintln!("filled {items} items in {:?}", fill.elapsed());
        measure(
            &served,
            "urn:iki:gonk:fragment:rev:ledger:bench",
            "/l/{L}/rev",
            items,
            "bench",
            rounds,
        );
    }

    // `/rev/ledgers` over 20 ledgers: warm, and after one write to ONE of them.
    let ledgers: Vec<String> = (0..20).map(|n| format!("l{n:02}")).collect();
    let fill = Instant::now();
    let served = Served::new(&ledgers, index_items);
    eprintln!("filled 20 x {index_items} items in {:?}", fill.elapsed());
    measure(
        &served,
        "urn:iki:gonk:fragment:rev:ledgers",
        "/rev/ledgers (20 ledgers)",
        index_items,
        "l00",
        rounds,
    );
    // And `/l/{L}/rev` of an IDLE ledger after a write to ANOTHER: is the miss per ledger or
    // per store?
    served.poll("urn:iki:gonk:fragment:rev:ledger:l05");
    let mut other = Vec::new();
    let mut other_store = 0;
    for round in 0..rounds {
        served.append("l00", &format!("other write {round}"));
        let (took, store, _) = served.poll("urn:iki:gonk:fragment:rev:ledger:l05");
        other.push(took);
        other_store = other_store.max(store);
    }
    println!(
        "/l/{{idle L}}/rev after a write to another ledger,{index_items},cold_after_one_write,{},{},{},{other_store}",
        other.len(),
        ms(median(other.clone())),
        ms(max(&other))
    );
}
