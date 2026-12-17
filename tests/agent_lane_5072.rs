//! The agent lane's token, `urn:cap:store:lane:name:agent` (ledger #5072, design note
//! `docs/design/working-reserve.md`, option A), and the fence gonk keeps around it.
//!
//! ⚠ The lane's own SLOTS need a store release: admission lives in `ikigai-store`, and 0.7.2
//! has no lane class. What gonk holds on its own is pinned here: where the token is carried
//! (the QUIC door and the socket, from `grants.json`), where it is not (a script or plan run,
//! and the HTTP door, whose strip `doors.rs`'s unit test checks through `http_scopes_for`), that
//! it splits the answer cache, and that `grants.json` files of the last three tags load
//! unchanged beside it.
//!
//! Nothing here touches a live gonk: every file is in a tempdir config home.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use futures::executor::block_on;
use ikigai_core::{
    Capability, EndpointSpace, Exact, FnEndpoint, Iri, Kernel, ReprType, Representation, Request,
    Verb,
};
use ikigai_gonk::budget::AGENT_LANE;
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::{identity, quic, script};

/// A ledger reader's grant on `default`, plus the lane.
fn agent_grant() -> Vec<String> {
    let mut scopes = grants_for("default", Authority::Read).unwrap();
    scopes.push(AGENT_LANE.to_string());
    scopes
}

/// A config home whose `grants.json` is `grants`.
fn layout_with(grants: &serde_json::Value) -> (tempfile::TempDir, quic::Layout) {
    let dir = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(dir.path());
    std::fs::create_dir_all(layout.grants_json().parent().unwrap()).unwrap();
    std::fs::write(
        layout.grants_json(),
        serde_json::to_vec_pretty(grants).unwrap(),
    )
    .unwrap();
    (dir, layout)
}

/// ★ The token is an ordinary scope in an ordinary grant: `grant_refusal` admits it, and the
/// paths that turn a grant into scopes off the HTTP door carry it, the QUIC door's and the
/// passkey resolution alike. So the HTTP door's strip is what keeps it off a page read
/// (`doors::tests::the_http_door_strips_the_agent_lane_from_every_capability`).
#[test]
fn a_grant_naming_the_lane_is_admitted_and_carried_off_the_http_door() {
    let grants: BTreeMap<String, Vec<String>> =
        [("agent".to_string(), agent_grant())].into_iter().collect();
    quic::check_grants(&grants).expect("the lane is a grant a host may write");
    let quic_scopes = quic::scopes_for_grant(&grants, "agent").unwrap();
    assert!(
        quic_scopes.iter().any(|s| s == AGENT_LANE),
        "{quic_scopes:?}"
    );

    let (_dir, layout) = layout_with(&serde_json::json!({ "agent": agent_grant() }));
    let passkey = identity::scopes_of_all(&layout, &["agent".to_string()]).unwrap();
    assert!(
        passkey.iter().any(|s| s == AGENT_LANE),
        "a passkey grant resolves with the token, so only the door can drop it: {passkey:?}"
    );
}

/// ★ A script or plan run under a lane holder does not use the lane (decision 9): a run's
/// capability is the runner's attenuated to what the script declared, the publisher held AND
/// the ceiling allows, and the ceiling is the ledgers' reads only. So even a script that
/// declares the token, published and run by a holder, runs without it.
#[test]
fn a_script_or_plan_run_drops_the_lane() {
    assert!(!script::ceiling().allows(AGENT_LANE));
    assert!(!script::ceiling_over(["default"]).allows(AGENT_LANE));
    let held: BTreeSet<String> = agent_grant().into_iter().collect();
    for ceiling in [script::ceiling(), script::ceiling_over(["default"])] {
        let run = ikigai_script::authority::effective(&held, &held, &BTreeSet::new(), &ceiling);
        assert!(!run.contains(AGENT_LANE), "{run:?}");
        assert!(
            run.contains("urn:cap:ledger:read:default"),
            "the run keeps the ledger read: {run:?}"
        );
        let capability = Capability::scoped(held.clone()).attenuate(run);
        assert!(!capability.allows(AGENT_LANE));
    }
}

/// ★ The cache key with the token in a scope set: the kernel hashes every scope, so a lane
/// holder and a peer on otherwise equal scopes keep separate entries, and each is still served
/// from its own entry (the token neither collides with nor defeats the cache).
#[test]
fn the_cache_fingerprint_keeps_the_lane_apart() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let leaf = FnEndpoint::new("leaf", move |_inv| {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(Representation::new(ReprType::new("text/plain"), b"answer".to_vec()).cacheable())
    });
    let space = EndpointSpace::new().bind(Exact::new("urn:example:answer"), leaf);
    let kernel = Kernel::new(Arc::new(space));
    let issue = |scopes: Vec<String>| {
        let request = Request::new(Verb::Source, Iri::parse("urn:example:answer").unwrap());
        block_on(kernel.issue(request, &Capability::scoped(scopes))).expect("answered");
        calls.load(Ordering::SeqCst)
    };
    let without = grants_for("default", Authority::Read).unwrap();
    let with = agent_grant();
    assert_eq!(issue(without.clone()), 1);
    assert_eq!(issue(without.clone()), 1, "the plain read is cached");
    assert_eq!(
        issue(with.clone()),
        2,
        "a lane holder never takes a non-holder's entry"
    );
    assert_eq!(issue(with), 2, "the holder's own entry serves it");
    assert_eq!(issue(without), 2);
}

/// One `grants.json` as each of the last three tags writes it (`ledger-v0.27.2`, `…6`, `…7`:
/// `parse_grants` and `grant_refusal` are byte-identical in all three and here), with and
/// without the token. Each loads, and loads unchanged: the scopes are carried as written and
/// the file is not rewritten. Because those tags share this `grant_refusal`, the run with the
/// token is also what an older gonk does after a downgrade: it admits the grant and carries
/// the token as a scope that grants nothing.
#[test]
fn grants_files_of_the_last_three_tags_load_unchanged() {
    for tag in ["ledger-v0.27.2", "ledger-v0.27.6", "ledger-v0.27.7"] {
        for lane in [false, true] {
            let mut agent = grants_for("default", Authority::Worker).unwrap();
            if lane {
                agent.push(AGENT_LANE.to_string());
            }
            let file = serde_json::json!({
                "brian": grants_for("default", Authority::Write).unwrap(),
                "agent": agent,
                "reviewer": { "scopes": grants_for("default", Authority::Read).unwrap() },
            });
            let (_dir, layout) = layout_with(&file);
            let before = std::fs::read(layout.grants_json()).unwrap();
            let read = quic::read_grants(&layout.grants_json()).unwrap();
            quic::check_grants(&read).unwrap_or_else(|e| panic!("{tag} lane={lane}: {e}"));
            assert_eq!(read["agent"], agent, "{tag} lane={lane}");
            for name in ["brian", "agent", "reviewer"] {
                assert_eq!(
                    quic::scopes_for_grant(&read, name).unwrap(),
                    read[name],
                    "{tag} lane={lane} {name}"
                );
                identity::scopes_of(&layout, name)
                    .unwrap_or_else(|e| panic!("{tag} lane={lane} {name}: {e}"));
            }
            assert_eq!(
                std::fs::read(layout.grants_json()).unwrap(),
                before,
                "{tag} lane={lane}: the file was rewritten"
            );
        }
    }
}
