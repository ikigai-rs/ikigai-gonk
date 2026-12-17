//! The hub's consulted-prefix shadow (ledger #4986): `gonk.kernel.prefix_shadow = true` builds the
//! serving hub with core's shadow on, and `urn:iki:gonk:kernel:shadow:prefix` reads what it
//! counted.
//!
//! - [`the_shadow_counts_kept_answers_and_changes_none`]: real requests through a door into a hub
//!   with the switch on keep answers the shadow counts, and every answer is byte for byte the one
//!   the same hub gives with the switch off.
//! - [`with_the_switch_off_the_resource_says_so`]: off is an answer, never an error.
//! - [`the_counts_need_the_operators_read`]: declared and enforced, the System tab's token.

use std::sync::Arc;

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Verb};
use ikigai_gonk::{compose_serving_with_shadow, doors, shadow, system};
use ikigai_store::DurableStore;
use serde_json::Value;

/// A hub over `store` with the shadow switch at `on`, the shadow family bound and attached, the
/// way `main` builds it.
fn hub(store: DurableStore, on: bool) -> Arc<Kernel> {
    let family = shadow::Shadow::new();
    let hub = Arc::new(
        compose_serving_with_shadow(
            store,
            None,
            Vec::new(),
            vec![Arc::new(family.space())],
            None,
            None,
            None,
            None,
            ikigai_ledger::lifecycle::Lifecycles::default(),
            &std::collections::BTreeMap::new(),
            None,
            on,
        )
        .0,
    );
    family.attach(&hub);
    hub
}

fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).expect("a test IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

/// Issue through `kernel` under `capability`, as the text of the answer.
fn read(kernel: &Kernel, request: Request, capability: &Capability) -> String {
    let answer =
        block_on(Kernel::issue(kernel, request, capability)).unwrap_or_else(|e| panic!("{e}"));
    String::from_utf8(answer.bytes).expect("utf-8")
}

/// The reads the comparison makes: ledger reads a door sends, each more than once so later ones
/// are hits.
fn reads() -> Vec<Request> {
    let mut reads = Vec::new();
    for _ in 0..3 {
        reads.push(request(Verb::Source, "urn:iki:ledger:items", &[]));
        reads.push(request(Verb::Source, "urn:iki:ledger:item:1", &[]));
        reads.push(request(Verb::Source, "urn:iki:ledger:default:count", &[]));
    }
    reads
}

fn counts(hub: &Kernel) -> Value {
    let operator = Capability::scoped([system::CAP_READ]);
    let text = read(
        hub,
        request(Verb::Source, shadow::COUNTS, &[("as", "application/json")]),
        &operator,
    );
    serde_json::from_str(&text).expect("the counts as JSON")
}

#[test]
fn the_shadow_counts_kept_answers_and_changes_none() {
    let store = DurableStore::in_memory().expect("an in-memory store");
    let root = Capability::root();

    // Off: write two items, then read. Dropped before the next hub binds the same dataset, so
    // each hub is the dataset's only space, as in a server (`DurableStore::spaces_bound`).
    let off = {
        let hub = hub(store.clone(), false);
        let door = doors::door_kernel(Arc::clone(&hub));
        for title in ["first", "second"] {
            read(
                &door,
                request(Verb::Sink, "urn:iki:ledger:append", &[("content", title)]),
                &root,
            );
        }
        assert_eq!(hub.prefix_shadow_counts(), None, "off builds no shadow");
        assert_eq!(counts(&hub)["on"], false);
        reads()
            .into_iter()
            .map(|r| read(&door, r, &root))
            .collect::<Vec<_>>()
    };
    assert!(
        off[0].contains("first") && off[0].contains("second"),
        "{}",
        off[0]
    );

    // On: the same reads over the same dataset.
    let hub = hub(store, true);
    let door = doors::door_kernel(Arc::clone(&hub));
    let on: Vec<String> = reads().into_iter().map(|r| read(&door, r, &root)).collect();
    assert_eq!(on, off, "the shadow changes no answer");

    let counts = counts(&hub);
    eprintln!("prefix shadow after the reads: {counts}");
    assert_eq!(counts["on"], true, "{counts}");
    let kept = counts["kept"].as_u64().expect("kept");
    assert!(
        kept > 0,
        "the hub kept answers and the shadow counted them: {counts}"
    );
    assert_eq!(counts["untracked"], 0, "{counts}");
    assert!(
        counts["chain_members"].as_u64().unwrap() >= kept,
        "every kept answer's chain has at least the root: {counts}"
    );
    // Every request a door sends the hub runs in one chain, the hub's root, so no answer can be
    // shared by a shorter key (see the PR's reading of gonk's scope calls).
    assert_eq!(counts["shared"], 0, "{counts}");

    // The text face, for people: labeled sentences with the same numbers.
    let text = read(
        &door,
        request(Verb::Source, shadow::COUNTS, &[]),
        &Capability::scoped([system::CAP_READ]),
    );
    assert!(
        text.starts_with("The consulted-prefix shadow is on in this hub."),
        "{text}"
    );
    assert!(text.contains(&format!("Kept: {kept} answers")), "{text}");
    for label in [
        "Exact: ",
        "Shared: ",
        "Consulted members: ",
        "Chain members: ",
        "Whole keys: ",
        "Prefix keys: ",
        "Untracked: ",
        "Shared per kept answer: ",
        "Mean R, the consulted members per kept answer: ",
        "Mean chain length, the chain members per kept answer: ",
        "Since the hub was built: ",
    ] {
        assert!(text.contains(label), "{label} missing from:\n{text}");
    }
}

#[test]
fn with_the_switch_off_the_resource_says_so() {
    let hub = hub(DurableStore::in_memory().expect("a store"), false);
    let door = doors::door_kernel(Arc::clone(&hub));
    let text = read(
        &door,
        request(Verb::Source, shadow::COUNTS, &[]),
        &Capability::scoped([system::CAP_READ]),
    );
    assert!(
        text.starts_with("The consulted-prefix shadow is off in this hub"),
        "{text}"
    );
    assert!(text.contains(shadow::KEY), "{text}");
}

#[test]
fn the_counts_need_the_operators_read() {
    let hub = hub(DurableStore::in_memory().expect("a store"), true);
    let door = doors::door_kernel(Arc::clone(&hub));
    let reader = Capability::scoped(["urn:cap:ledger:read:default"]);
    let refused = block_on(Kernel::issue(
        &door,
        request(Verb::Source, shadow::COUNTS, &[]),
        &reader,
    ))
    .expect_err("a ledger reader is not an operator");
    assert!(
        refused.to_string().contains(system::CAP_READ),
        "the refusal names the token: {refused}"
    );
    let declared = hub
        .describe(&Iri::parse(shadow::COUNTS).unwrap())
        .expect("bound");
    assert!(
        declared
            .requires
            .iter()
            .any(|r| r.as_str() == system::CAP_READ),
        "declared as well as enforced: {:?}",
        declared.requires
    );
}
