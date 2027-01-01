//! Ledger [#4447](http://localhost:1062/l/default/item/4447): a reader that takes its time
//! must not hold a graph export's slot, or the store snapshot behind it, for as long as it
//! likes, and one caller must not hold every slot.
//!
//! The first test is the reproduction: one caller opens two exports and reads them slowly (a
//! chunk each, then nothing), and a second caller, another principal, is refused. Before the
//! fix it is refused `RetryAfter` for as long as the first caller keeps its bodies.

use std::path::PathBuf;
use std::sync::Arc;

use futures::executor::block_on;
use futures::StreamExt as _;
use ikigai_core::{ArgRef, Body, Capability, Error, Iri, Kernel, Request, Verb};
use ikigai_gonk::backup::{self, Backups};
use ikigai_gonk::compose_with;
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_store::{DurableStore, SharerWrites};

const ACME: &str = "urn:iki:ledger:graph:acme";
const EXPORT: &str = "urn:iki:gonk:export:graph";

fn hub_with(dataset: impl FnOnce(backup::Dataset) -> backup::Dataset) -> Arc<Kernel> {
    let (store, handle) =
        DurableStore::in_memory_shared_declaring(SharerWrites::only_the_default_graph())
            .expect("an in-memory store");
    let dataset = dataset(backup::Dataset::new(&store, handle));
    let dir = tempfile::tempdir().expect("tempdir").keep();
    let hub = Arc::new(compose_with(
        store,
        None,
        Vec::new(),
        Vec::new(),
        Some(Backups {
            settings: Arc::new(backup::Settings {
                dir,
                keep: 5,
                every: None,
                store_path: PathBuf::from("/nonexistent/live/store"),
                scripts: None,
                rehearse: None,
            }),
            jobs: None,
            next: Default::default(),
            dataset,
        }),
        None,
        None,
    ));
    // About 360 KB of N-Quads: several 64 KiB chunks, so a body read one chunk is still open.
    let padding = "x".repeat(120);
    let mut doc = String::new();
    for n in 0..2_000 {
        doc.push_str(&format!(
            "<urn:item:{n}> <urn:ik:title> \"{padding} {n}\" <{ACME}> .\n"
        ));
    }
    let load = Request::new(Verb::Sink, Iri::parse("urn:iki:store:load").unwrap())
        .with_arg("content", ArgRef::Inline(doc.into_bytes()))
        .with_arg("format", ArgRef::Inline(b"application/n-quads".to_vec()));
    block_on(hub.issue(load, &Capability::root())).expect("the load");
    hub
}

/// A caller holding exactly acme's read grant, named `who` as a door names it.
fn caller(who: &str) -> Capability {
    Capability::scoped(grants_for("acme", Authority::Read).unwrap())
        .with_principal(&format!("urn:iki:gonk:passkey:{who}"))
        .unwrap()
}

fn export() -> Request {
    Request::new(Verb::Source, Iri::parse(EXPORT).unwrap())
        .with_arg("graph", ArgRef::Inline(ACME.as_bytes().to_vec()))
}

/// An export opened and read one chunk, then left: a slow reader.
fn open_and_read_a_little(hub: &Kernel, who: &Capability) -> ikigai_core::ByteStream {
    let answer = block_on(hub.issue_body(export(), who)).expect("the export opens");
    let mut stream: ikigai_core::ByteStream = answer.bytes.into_stream();
    let first = block_on(stream.next())
        .expect("a chunk")
        .expect("a good chunk");
    assert!(!first.is_empty());
    stream
}

fn opened(hub: &Kernel, who: &Capability) -> Result<Body, Error> {
    block_on(hub.issue_body(export(), who)).map(|answer| answer.bytes)
}

/// ★ The reproduction. One caller holds two exports it reads slowly; another caller must
/// still be able to export. Before #4447 the server's two slots are both the first caller's,
/// and the second is refused `RetryAfter` for as long as the first keeps its bodies.
#[test]
fn one_slow_caller_does_not_lock_another_out() {
    let hub = hub_with(|dataset| dataset);
    let slow = caller("slow");
    let _first = open_and_read_a_little(&hub, &slow);
    // The first caller's second export is refused: one at a time for one caller.
    let second = opened(&hub, &slow);
    let _held = match second {
        Err(Error::RetryAfter { detail, .. }) => {
            assert!(detail.contains("one caller"), "{detail}");
            None
        }
        Ok(body) => Some(body),
        Err(other) => panic!("{other:?}"),
    };
    let other = opened(&hub, &caller("other"));
    assert!(
        other.is_ok(),
        "another caller is refused while one slow caller holds the slots: {:?}",
        other.map(|_| ())
    );
}

/// The whole path at the hub, on a test clock: two callers read slowly and hold both slots, a
/// third is refused with the time until one can be free, and once a reader has read nothing for
/// the idle limit the third caller's own request takes its slot back. The slow reader's next read
/// is the error saying which limit ended it, never a clean end.
#[test]
fn a_slot_held_past_the_idle_limit_is_taken_back_by_the_next_caller() {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;
    let millis = Arc::new(AtomicU64::new(0));
    let read = Arc::clone(&millis);
    let clock = ikigai_core::MonotonicClock::from_host(move || {
        Duration::from_millis(read.load(Ordering::SeqCst))
    });
    let hub = hub_with(|dataset| dataset.with_export_clock(clock));
    let mut first = open_and_read_a_little(&hub, &caller("first"));
    let _second = open_and_read_a_little(&hub, &caller("second"));
    match opened(&hub, &caller("third")).map(|_| ()) {
        Err(Error::RetryAfter { detail, delay }) => {
            assert_eq!(delay, Some(Duration::from_secs(60)), "{detail}");
        }
        other => panic!("both slots are held: {other:?}"),
    }
    millis.fetch_add(60_000, Ordering::SeqCst);
    let third = opened(&hub, &caller("third"));
    assert!(third.is_ok(), "{:?}", third.map(|_| ()));
    match block_on(first.next()) {
        Some(Err(Error::Timeout(why))) => {
            assert!(why.contains("gonk.export.idle"), "{why}");
            assert!(why.contains("60 s"), "{why}");
            assert!(why.contains("start the export again"), "{why}");
        }
        other => panic!("an ended export ends with an error: {other:?}"),
    }
    assert!(block_on(first.next()).is_none());
}
