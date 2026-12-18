//! The config home's evaluation slots reach the store behind the running server.
use ikigai_core::{Iri, Request, Verb};
use ikigai_resolve::Resolver;
use ikigai_store::budget::TimeBudget;
use serde_json::json;

mod scratch_gonk;

#[test]
fn configured_slots_reach_the_served_store() {
    let defaults = TimeBudget::default();
    for (config, expected) in [
        ("", defaults),
        ("gonk.store.max_overdue = 1\n", defaults.with_max_overdue(1)),
        ("gonk.store.max_overdue = 8\n", defaults.with_max_overdue(8)),
        ("gonk.store.reserve = 0\n", defaults.with_reserve(0)),
        (
            "gonk.store.caller_share = 1\n",
            defaults.with_caller_share(1),
        ),
        (
            "gonk.store.max_overdue = 8\ngonk.store.agent_lane = 2\n",
            defaults.with_max_overdue(8).with_lane(2).unwrap(),
        ),
        (
            "gonk.store.max_overdue = 8\ngonk.store.reserve = 2\ngonk.store.caller_share = 6\n",
            defaults
                .with_max_overdue(8)
                .with_reserve(2)
                .with_caller_share(6),
        ),
    ] {
        let gonk = scratch_gonk::Gonk::start(config);
        let client = ikigai_ipc::connect(&gonk.socket).unwrap();
        let request = Request::new(
            Verb::Source,
            Iri::parse(ikigai_gonk::system::STORE).unwrap(),
        );
        let (answer, _) = client.issue(request).unwrap();
        let readout: serde_json::Value = serde_json::from_slice(&answer.bytes).unwrap();
        assert_eq!(
            readout["evaluation_slots"],
            json!({
                "max_overdue": expected.max_overdue(),
                "reserve": expected.reserve(),
                "caller_share": expected.caller_share(),
                "agent_lane": expected.lane(),
            }),
            "{config}: {readout}"
        );
    }
}

#[test]
fn startup_refuses_slot_values_the_store_would_clamp() {
    for (config, key, value, effect) in [
        (
            "gonk.store.max_overdue = 0\n",
            "max_overdue",
            0,
            "at least one evaluation slot",
        ),
        (
            "gonk.store.max_overdue = 8\ngonk.store.reserve = 8\n",
            "reserve",
            8,
            "leave at least one slot for callers",
        ),
        (
            "gonk.store.max_overdue = 8\ngonk.store.reserve = 2\ngonk.store.caller_share = 7\n",
            "caller_share",
            7,
            "callers have 6 slots",
        ),
        (
            "gonk.store.max_overdue = 8\ngonk.store.reserve = 2\ngonk.store.agent_lane = 6\n",
            "agent_lane",
            6,
            "the lane may be at most 5",
        ),
        // Ledger #5079 review: the share is checked against the pool the lane leaves, so a
        // share that fit before the lane is refused, never cut to fit.
        (
            "gonk.store.max_overdue = 8\ngonk.store.reserve = 1\ngonk.store.agent_lane = 3\n\
             gonk.store.caller_share = 6\n",
            "caller_share",
            6,
            "callers have 4 slots in total after the host reserve and the 3 of gonk.store.agent_lane",
        ),
        (
            "gonk.store.caller_share = 0\n",
            "caller_share",
            0,
            "must allow at least one slot",
        ),
    ] {
        let Err(error) = scratch_gonk::Gonk::try_start(config) else {
            panic!("startup accepted {config}");
        };
        assert!(
            error.contains(&format!("gonk.store.{key} = `{value}`")),
            "{error}"
        );
        assert!(error.contains(effect), "{error}");
    }
}

#[test]
fn startup_still_refuses_unknown_store_keys() {
    let Err(error) = scratch_gonk::Gonk::try_start("gonk.store.caller_shares = 1\n") else {
        panic!("startup accepted a misspelled key");
    };
    assert!(
        error.contains("unknown config key(s): gonk.store.caller_shares"),
        "{error}"
    );
}
