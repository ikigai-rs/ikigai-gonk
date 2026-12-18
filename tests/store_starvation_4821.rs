//! Reproduction for ledger #4821 (design note `docs/design/working-reserve.md`): at
//! `gonk.store.max_overdue = 6`, `gonk.store.reserve = 1` and `gonk.store.caller_share = 3`,
//! two reader principals hold every pooled evaluation slot, and a third principal's read (an
//! agent's queue `next`) waits behind them, while the host's own class is admitted at once.
//!
//! The budget is the one gonk builds from `config.toml` (`config::settings`, the same
//! `store_time_budget` that `main` hands `DurableStore::with_time_budget`), and admission is
//! the store's own: `EvaluationBudget::run` goes through the same slot accounting as a SPARQL
//! read at a door (`ikigai-store` 0.7.2, `on_its_own_thread`). A "slow read" is an evaluation
//! that blocks until the test releases it, so the timings do not depend on the machine.
//!
//! The first two tests pin the behavior with no lane, the measurement the design note cites.
//! The rest are turned around (ledger #5079): with `gonk.store.agent_lane = 1` a holder of
//! `urn:cap:store:lane:name:agent` is admitted at once on the lane's slot while a non-holder
//! still waits, and a full lane falls back to the pool.

use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use ikigai_core::{Capability, Error};
use ikigai_gonk::budget::{AGENT_LANE, STORE_RESERVE};
use ikigai_gonk::config;
use ikigai_store::budget::{EvaluationBudget, TimeBudget};

const REPORTED: &str =
    "gonk.store.max_overdue = 6\ngonk.store.reserve = 1\ngonk.store.caller_share = 3\n";

fn homes(home: &Path) -> config::Homes {
    config::Homes {
        home: home.to_path_buf(),
        config: home.join(".config/ikigai"),
        data: home.join(".ikigai"),
    }
}

/// The store budget a gonk started with the reported `config.toml` lines runs under.
fn reported_budget() -> TimeBudget {
    let home = tempfile::tempdir().unwrap();
    let budget = config::settings(&config::Flags::default(), REPORTED, &homes(home.path()))
        .unwrap()
        .store_time_budget;
    assert_eq!(
        (
            budget.max_overdue(),
            budget.reserve(),
            budget.caller_share()
        ),
        (6, 1, 3)
    );
    budget
}

fn principal(name: &str) -> Capability {
    Capability::scoped(["urn:cap:store:read"])
        .with_principal(&format!("urn:iki:gonk:client:{name}"))
        .unwrap()
}

/// A slow read: holds its slot until `release` is dropped or sent on. Signals `started` once
/// it holds a slot. Its caller is willing to wait 30 s, so it is never overdue in this test.
fn slow_read(
    budget: &EvaluationBudget,
    caller: Capability,
    started: mpsc::Sender<()>,
) -> (mpsc::Sender<()>, thread::JoinHandle<()>) {
    let (release, held) = mpsc::channel::<()>();
    let budget = budget.clone();
    let handle = thread::spawn(move || {
        let _ = budget.run("SELECT * {}", &caller, Some("30000"), move |_| {
            let _ = started.send(());
            let _ = held.recv();
            Ok(())
        });
    });
    (release, handle)
}

/// One quick read (an agent's `next`): how long it took to be answered, and the answer.
fn quick_read(budget: &EvaluationBudget, caller: &Capability, ms: u64) -> (Duration, Result<()>) {
    let asked = Instant::now();
    let answer = budget.run("SELECT * {}", caller, Some(&ms.to_string()), |_| {
        Ok::<_, Error>(())
    });
    (asked.elapsed(), answer)
}

type Result<T> = std::result::Result<T, Error>;

/// Two readers fill the pool: reader A its whole share of 3, reader B the 2 pooled slots
/// left (cap 6 less the host's 1). Returns the releases, in start order.
fn fill_the_pool(budget: &EvaluationBudget) -> Vec<(mpsc::Sender<()>, thread::JoinHandle<()>)> {
    let (started, starts) = mpsc::channel();
    let mut held = Vec::new();
    for name in ["reader-a", "reader-a", "reader-a", "reader-b", "reader-b"] {
        held.push(slow_read(budget, principal(name), started.clone()));
        starts
            .recv_timeout(Duration::from_secs(5))
            .expect("a reader within its share and the pool starts at once");
    }
    held
}

/// ★ The claim, reproduced: with the pool full of two readers' reads, an agent's read is
/// refused after waiting its WHOLE budget, though it is within its own share (0 of 3 used)
/// and a slot (the host's) is free. The host's own class is admitted at once on that slot.
#[test]
fn two_readers_hold_every_pooled_slot_and_an_agent_waits_its_whole_budget() {
    let budget = EvaluationBudget::new(reported_budget());
    let held = fill_the_pool(&budget);

    let agent = principal("agent");
    let (waited, answer) = quick_read(&budget, &agent, 800);
    let Err(Error::Unavailable(refusal)) = &answer else {
        panic!("the agent's read was not refused for want of a slot: {answer:?} after {waited:?}");
    };
    assert!(
        waited >= Duration::from_millis(800),
        "the agent waited {waited:?}, less than its budget"
    );
    eprintln!("agent refused after {waited:?}: {refusal}");

    // The host class (root, or a job holding the ungrantable reserve) is not starved: the one
    // reserved slot is free and it is admitted at once.
    let host = Capability::scoped(["urn:cap:store:read", STORE_RESERVE]);
    let (host_waited, host_answer) = quick_read(&budget, &host, 800);
    assert!(host_answer.is_ok(), "{host_answer:?}");
    assert!(
        host_waited < Duration::from_millis(400),
        "the host waited {host_waited:?}"
    );

    for (release, handle) in held {
        drop(release);
        handle.join().unwrap();
    }
}

/// ★ How long the agent waits when its budget is long enough: exactly until some reader's
/// read ends. Here a reader ends after 500 ms, so the agent waits at least that long for a
/// read whose own work is instant. With readers' reads of up to their budget (5 s base, 120 s
/// ceiling for a granted budget), that is how long a `next` can stand behind page reads.
#[test]
fn an_agents_read_waits_until_a_readers_read_ends() {
    let budget = EvaluationBudget::new(reported_budget());
    let held = fill_the_pool(&budget);

    let release = held[0].0.clone();
    let started = Instant::now();
    let releaser = thread::spawn(move || {
        thread::sleep(Duration::from_millis(500));
        let _ = release.send(());
    });

    let (_, answer) = quick_read(&budget, &principal("agent"), 5_000);
    let waited = started.elapsed();
    assert!(answer.is_ok(), "{answer:?}");
    assert!(
        waited >= Duration::from_millis(500),
        "the agent was admitted after {waited:?}, before any reader's read ended"
    );
    eprintln!("agent admitted after {waited:?}, when reader A's first read ended");

    releaser.join().unwrap();
    for (release, handle) in held {
        drop(release);
        handle.join().unwrap();
    }
}

const WITH_LANE: &str = "gonk.store.max_overdue = 6\ngonk.store.reserve = 1\n\
                         gonk.store.caller_share = 3\ngonk.store.agent_lane = 1\n";

/// The reported budget with `gonk.store.agent_lane = 1`: cap 6, host 1, lane 1, pool 4.
fn lane_budget() -> TimeBudget {
    let home = tempfile::tempdir().unwrap();
    let budget = config::settings(&config::Flags::default(), WITH_LANE, &homes(home.path()))
        .unwrap()
        .store_time_budget;
    assert_eq!(budget.lane(), 1);
    budget.validate().unwrap();
    budget
}

fn holder(name: &str) -> Capability {
    Capability::scoped(["urn:cap:store:read", AGENT_LANE])
        .with_principal(&format!("urn:iki:gonk:client:{name}"))
        .unwrap()
}

/// Two readers fill the 4-slot pool (3 and 1; the share is 3).
fn fill_lane_pool(budget: &EvaluationBudget) -> Vec<(mpsc::Sender<()>, thread::JoinHandle<()>)> {
    let (started, starts) = mpsc::channel();
    let mut held = Vec::new();
    for name in ["reader-a", "reader-a", "reader-a", "reader-b"] {
        held.push(slow_read(budget, principal(name), started.clone()));
        starts
            .recv_timeout(Duration::from_secs(5))
            .expect("starts at once");
    }
    held
}

fn finish(held: Vec<(mpsc::Sender<()>, thread::JoinHandle<()>)>) {
    for (release, handle) in held {
        drop(release);
        handle.join().unwrap();
    }
}

/// ★ Turned around: readers hold the whole pool, and a holder is admitted at once on the
/// lane; a non-holder still waits its whole budget.
#[test]
fn with_a_lane_a_holder_is_admitted_at_once_and_a_non_holder_still_waits() {
    let budget = EvaluationBudget::new(lane_budget());
    let held = fill_lane_pool(&budget);

    let (waited, answer) = quick_read(&budget, &holder("agent"), 800);
    assert!(answer.is_ok(), "{answer:?}");
    assert!(
        waited < Duration::from_millis(400),
        "the holder waited {waited:?}"
    );

    let (waited, answer) = quick_read(&budget, &principal("agent"), 800);
    let Err(Error::Unavailable(refusal)) = &answer else {
        panic!("a non-holder was admitted: {answer:?}");
    };
    assert!(waited >= Duration::from_millis(800), "{waited:?}");
    eprintln!("non-holder refused: {refusal}");
    finish(held);
}

/// ★ The lane-slot half of PR 509's non-holder test: with the lane's slot held by a holder, a
/// second holder falls back to the pool (free here), and a non-holder cannot use the lane's
/// slot, so it waits when the pool is full though the lane is not.
#[test]
fn a_full_lane_falls_back_to_the_pool_and_a_non_holder_never_takes_the_lane() {
    let budget = EvaluationBudget::new(lane_budget());
    let (started, starts) = mpsc::channel();
    let first = slow_read(&budget, holder("agent-1"), started.clone());
    starts.recv_timeout(Duration::from_secs(5)).unwrap();
    // The lane is full; this holder takes a pool slot at once.
    let (waited, answer) = quick_read(&budget, &holder("agent-2"), 800);
    assert!(answer.is_ok(), "{answer:?}");
    assert!(waited < Duration::from_millis(400), "{waited:?}");
    finish(vec![first]);

    // Pool full, lane free: a non-holder waits, a holder does not.
    let held = fill_lane_pool(&budget);
    let (_, answer) = quick_read(&budget, &principal("agent"), 500);
    assert!(matches!(answer, Err(Error::Unavailable(_))), "{answer:?}");
    // Lane taken by a holder, pool full: the next holder waits like anyone.
    let lane_taker = slow_read(&budget, holder("agent-1"), started);
    starts.recv_timeout(Duration::from_secs(5)).unwrap();
    let (_, answer) = quick_read(&budget, &holder("agent-2"), 500);
    let Err(Error::Unavailable(refusal)) = &answer else {
        panic!("{answer:?}");
    };
    assert!(refusal.to_string().contains("lane"), "{refusal}");
    // What a door answers names gonk's keys, not the store's Rust setters.
    let said = ikigai_gonk::budget::in_gonk_keys(&refusal.to_string());
    assert!(said.contains("`gonk.store.agent_lane`"), "{said}");
    assert!(said.contains("`gonk.store.max_overdue`"), "{said}");
    assert!(!said.contains("TimeBudget::"), "{said}");
    finish(vec![lane_taker]);
    finish(held);
}

/// The key is checked like `gonk.store.reserve`: a lane the store would refuse stops the start
/// with a sentence naming the key; no line is no lane.
#[test]
fn the_key_is_checked_and_defaults_to_no_lane() {
    let home = tempfile::tempdir().unwrap();
    let settings =
        |text: &str| config::settings(&config::Flags::default(), text, &homes(home.path()));
    assert_eq!(settings("").unwrap().store_time_budget.lane(), 0);
    let ok = "gonk.store.max_overdue = 6\ngonk.store.reserve = 1\ngonk.store.agent_lane = 4\n";
    assert_eq!(settings(ok).unwrap().store_time_budget.lane(), 4);
    let too_big = ok.replace("lane = 4", "lane = 5");
    let refusal = settings(&too_big).unwrap_err();
    assert!(refusal.contains("gonk.store.agent_lane"), "{refusal}");
    assert!(refusal.contains("gonk.store.max_overdue"), "{refusal}");
    let late = "gonk.store.agent_lane = 3\ngonk.store.max_overdue = 4\n";
    assert!(settings(late)
        .err()
        .unwrap()
        .contains("gonk.store.agent_lane"));
    let junk = settings("gonk.store.agent_lane = many\n").err().unwrap();
    assert!(junk.contains("gonk.store.agent_lane"), "{junk}");
}

/// ★ The non-holder half PR 509 left partial (ledger #5079 review): no store WILDCARD reaches
/// the lane. With the pool full and the lane's slot free, a capability holding any of these in
/// place of the token waits its whole budget and is refused, and the lane is still free for a
/// holder afterwards.
#[test]
fn no_wildcard_takes_a_lane_slot_while_the_lane_is_free() {
    let budget = EvaluationBudget::new(lane_budget());
    let held = fill_lane_pool(&budget);
    for wildcard in [
        "urn:cap:store:*",
        "urn:cap:store:lane:*",
        "urn:cap:store:lane:name:*",
        "urn:cap:*",
        "*",
    ] {
        let caller = Capability::scoped(["urn:cap:store:read", wildcard])
            .with_principal("urn:iki:gonk:client:wildcard")
            .unwrap();
        let (waited, answer) = quick_read(&budget, &caller, 400);
        assert!(
            matches!(answer, Err(Error::Unavailable(_))),
            "{wildcard} was admitted with the pool full: {answer:?}"
        );
        assert!(
            waited >= Duration::from_millis(400),
            "{wildcard}: {waited:?}"
        );
    }
    let (waited, answer) = quick_read(&budget, &holder("agent"), 800);
    assert!(answer.is_ok(), "the lane was taken: {answer:?}");
    assert!(waited < Duration::from_millis(400), "{waited:?}");
    finish(held);
}

/// ★ The share is checked against the pool the lane leaves (ledger #5079 review): ikigai-store
/// 0.7.3 clamps a share to `cap - reserve - lane`, so a share that fits before the lane is
/// refused at start, naming both keys, rather than cut with no word.
#[test]
fn a_share_the_lane_leaves_no_room_for_is_refused_naming_both_keys() {
    let home = tempfile::tempdir().unwrap();
    let settings =
        |text: &str| config::settings(&config::Flags::default(), text, &homes(home.path()));
    let Err(refusal) = settings(
        "gonk.store.max_overdue = 8\ngonk.store.reserve = 1\ngonk.store.agent_lane = 3\n\
         gonk.store.caller_share = 6\n",
    ) else {
        panic!("a share of 6 in a pool of 4 is refused");
    };
    assert!(
        refusal.contains("gonk.store.caller_share = `6`"),
        "{refusal}"
    );
    assert!(refusal.contains("gonk.store.agent_lane"), "{refusal}");
    // The same lines in the other order are the same refusal.
    let Err(reordered) = settings(
        "gonk.store.caller_share = 6\ngonk.store.agent_lane = 3\ngonk.store.reserve = 1\n\
         gonk.store.max_overdue = 8\n",
    ) else {
        panic!("refused whatever the order");
    };
    assert_eq!(refusal, reordered);
    // A share the pool holds is kept as written.
    let fits = settings(
        "gonk.store.max_overdue = 8\ngonk.store.reserve = 1\ngonk.store.agent_lane = 3\n\
         gonk.store.caller_share = 4\n",
    )
    .unwrap()
    .store_time_budget;
    assert_eq!((fits.caller_share(), fits.lane()), (4, 3));
}
