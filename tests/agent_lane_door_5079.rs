//! The agent lane end to end (ledger #5079, design note `docs/design/working-reserve.md`): a
//! grant in `grants.json` that names `urn:cap:store:lane:name:agent`, a client enrolled under
//! it, and a read through gonk's real QUIC door, to the store's admission.
//!
//! The store is cap 3, host reserve 1, `gonk.store.agent_lane = 1`: the callers' pool is ONE
//! slot. A reader holds it with a read only the clock stops ([`slow::rows`]), issued on the hub
//! under a ledger read grant of its own. Then, through the QUIC door:
//!
//! - the client whose grant names the token is answered at once, on the lane's slot;
//! - the client whose grant is the same read without the token waits its whole budget and is
//!   refused, and the refusal it gets names gonk's keys, not the store's Rust setters;
//! - with the lane's slot held by another holder and the pool free, a holder falls back to the
//!   pool and is answered at once.
//!
//! Everything is in process on loopback over scratch homes; nothing touches a live service.

use std::net::SocketAddr;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Error, Iri, Kernel, Request, Verb};
use ikigai_gonk::budget::AGENT_LANE;
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::{compose, config, doors, quic};
use ikigai_resolve::Resolver;
use ikigai_store::DurableStore;

mod slow;

const GRAPH: &str = "urn:iki:ledger:graph:default";

/// The `config.toml` these tests serve under, read by gonk's own config reader.
const CONFIG: &str =
    "gonk.store.max_overdue = 3\ngonk.store.reserve = 1\ngonk.store.agent_lane = 1\n";

/// A hub over an in-memory store under [`CONFIG`]'s limits, holding one item so the default
/// ledger's graph exists.
fn hub() -> Arc<Kernel> {
    let home = tempfile::tempdir().unwrap();
    let homes = config::Homes {
        home: home.path().to_path_buf(),
        config: home.path().join(".config/ikigai"),
        data: home.path().join(".ikigai"),
    };
    let budget = config::settings(&config::Flags::default(), CONFIG, &homes)
        .unwrap()
        .store_time_budget;
    assert_eq!(
        (budget.max_overdue(), budget.reserve(), budget.lane()),
        (3, 1, 1)
    );
    let store = DurableStore::in_memory().unwrap().with_time_budget(budget);
    let hub = Arc::new(compose(store));
    block_on(Kernel::issue(
        &hub,
        Request::new(Verb::Sink, Iri::parse("urn:iki:ledger:append").unwrap())
            .with_arg("content", ArgRef::Inline(b"seed".to_vec())),
        &Capability::root(),
    ))
    .expect("a seed item");
    hub
}

/// A direct read of the ledger's graph: `query` within `budget_ms`.
fn select(query: &str, budget_ms: u64) -> Request {
    Request::new(
        Verb::Source,
        Iri::parse("urn:iki:store:graph-select").unwrap(),
    )
    .with_arg("graph", ArgRef::Inline(GRAPH.as_bytes().to_vec()))
    .with_arg("query", ArgRef::Inline(query.as_bytes().to_vec()))
    .with_arg("budget", ArgRef::Inline(budget_ms.to_string().into_bytes()))
}

/// A quick read, distinct per `n` so no cache answers it in place of the store.
fn quick(n: u32) -> Request {
    select(&format!("SELECT*{{?s ?p ?o}}LIMIT {n}"), 800)
}

/// Hold one slot for about `hold` under `caller`: a read only the clock stops, issued on the
/// hub (no door) on another thread. Returns once it has had a moment to be admitted.
fn hold_a_slot(hub: &Arc<Kernel>, caller: Capability, hold: Duration) -> thread::JoinHandle<()> {
    let hub = Arc::clone(hub);
    let held = thread::spawn(move || {
        let read = select(&slow::rows(), hold.as_millis() as u64);
        // Refused at its budget: the hold is the point, not the answer.
        let _ = block_on(Kernel::issue(&hub, read, &caller));
    });
    thread::sleep(Duration::from_millis(300));
    held
}

/// A reader holding no token, named, with the ledger's read grant.
fn reader(name: &str, extra: &[&str]) -> Capability {
    Capability::scoped(
        grants_for("default", Authority::Read)
            .unwrap()
            .into_iter()
            .chain(extra.iter().map(|s| s.to_string())),
    )
    .with_principal(&format!("urn:iki:gonk:client:{name}"))
    .unwrap()
}

/// gonk's QUIC door over `hub`, as `main` builds it, with two clients enrolled through
/// `grants.json`: `agent` (the ledger's read grant plus the lane's token) and `plain` (the same
/// read without it). Returns the two connected clients.
struct Door {
    agent: ikigai_quic::QuicResolver,
    plain: ikigai_quic::QuicResolver,
    _home: tempfile::TempDir,
}

fn quic_door(hub: &Arc<Kernel>) -> Door {
    let home = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(home.path());
    let (server, _) = quic::server_identity(&layout).unwrap();
    let read = grants_for("default", Authority::Read).unwrap();
    let mut lane = read.clone();
    lane.push(AGENT_LANE.to_string());
    let mut bundles = Vec::new();
    for (name, scopes) in [("agent", &lane), ("plain", &read)] {
        let bundle = quic::add_client(&layout, name, None, false).unwrap();
        quic::enrol(&layout, name, &bundle.fingerprint, scopes, false).unwrap();
        bundles.push(bundle);
    }
    let on_file = quic::read_grants(&layout.grants_json()).unwrap();
    assert!(
        on_file["agent"].iter().any(|s| s == AGENT_LANE),
        "{on_file:?}"
    );
    assert!(
        !on_file["plain"].iter().any(|s| s == AGENT_LANE),
        "{on_file:?}"
    );
    let trusted: Vec<String> = quic::trusted_client_certs(&layout)
        .unwrap()
        .into_iter()
        .map(|(_, pem)| pem)
        .collect();
    let door = doors::quic_kernel_with(Arc::clone(hub), None, layout.clone());
    let minter = quic::minter(layout.clone());
    let udp = ikigai_quic::bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr: SocketAddr = udp.local_addr().unwrap();
    let server_identity = ikigai_quic::Identity {
        cert_pem: server.cert_pem.clone(),
        key_pem: server.key_pem,
    };
    thread::spawn(move || {
        ikigai_quic::serve_bounded_on(
            door,
            udp,
            &server_identity,
            &trusted,
            minter,
            ikigai_quic::DEFAULT_IDLE_TIMEOUT,
            None,
        )
    });
    let mut clients = bundles.into_iter().map(|bundle| {
        let identity = ikigai_quic::Identity {
            cert_pem: std::fs::read_to_string(bundle.dir.join("client.crt")).unwrap(),
            key_pem: std::fs::read_to_string(bundle.dir.join("client.key")).unwrap(),
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(client) = ikigai_quic::connect(addr, &identity, &server.cert_pem) {
                break client;
            }
            assert!(
                Instant::now() < deadline,
                "the QUIC door never became ready"
            );
            thread::sleep(Duration::from_millis(50));
        }
    });
    let agent = clients.next().unwrap();
    let plain = clients.next().unwrap();
    Door {
        agent,
        plain,
        _home: home,
    }
}

/// One read through a client: how long it took, and the answer.
fn timed(client: &ikigai_quic::QuicResolver, request: Request) -> (Duration, Result<(), Error>) {
    let asked = Instant::now();
    let answer = client.issue(request).map(|_| ());
    (asked.elapsed(), answer)
}

/// ★ A grant naming the token, read through the QUIC door, takes the lane's slot while a
/// reader holds the whole pool; the same grant without it waits its budget and is refused, in
/// gonk's keys.
#[test]
fn a_grant_naming_the_lane_is_admitted_through_the_quic_door_and_one_without_it_waits() {
    let hub = hub();
    let door = quic_door(&hub);
    // Warm both connections on a free store, so the timings below are admission only.
    door.agent.issue(quick(1)).expect("the agent reads");
    door.plain.issue(quick(2)).expect("the plain client reads");

    let held = hold_a_slot(&hub, reader("reader", &[]), Duration::from_secs(5));

    let (waited, answer) = timed(&door.agent, quick(3));
    assert!(answer.is_ok(), "the lane holder was refused: {answer:?}");
    assert!(
        waited < Duration::from_millis(500),
        "the lane holder waited {waited:?}"
    );

    let (waited, answer) = timed(&door.plain, quick(4));
    let Err(refusal) = answer else {
        panic!("a client without the token was admitted with the pool full");
    };
    assert!(waited >= Duration::from_millis(700), "{waited:?}");
    let said = refusal.to_string();
    assert!(said.contains("agent lane"), "{said}");
    assert!(said.contains("`gonk.store.agent_lane`"), "{said}");
    assert!(said.contains("`gonk.store.max_overdue`"), "{said}");
    assert!(!said.contains("TimeBudget::"), "{said}");
    held.join().unwrap();
}

/// ★ A full lane falls back to the pool: another holder has the lane's one slot, the pool is
/// free, and the QUIC door's lane holder is answered at once from the pool.
#[test]
fn through_the_quic_door_a_full_lane_falls_back_to_the_pool() {
    let hub = hub();
    let door = quic_door(&hub);
    door.agent.issue(quick(1)).expect("the agent reads");

    let held = hold_a_slot(
        &hub,
        reader("other-agent", &[AGENT_LANE]),
        Duration::from_secs(5),
    );
    let (waited, answer) = timed(&door.agent, quick(2));
    assert!(answer.is_ok(), "the pool was free: {answer:?}");
    assert!(waited < Duration::from_millis(500), "{waited:?}");

    // And with the lane AND the pool full, the next holder waits like anyone.
    let pool = hold_a_slot(&hub, reader("reader", &[]), Duration::from_secs(4));
    let (waited, answer) = timed(&door.agent, quick(3));
    assert!(
        answer.is_err(),
        "admitted with lane and pool full: {answer:?}"
    );
    assert!(waited >= Duration::from_millis(700), "{waited:?}");
    held.join().unwrap();
    pool.join().unwrap();
}
