//! The backup family, walked over the composition `main` serves.
//!
//! ⚠ **This file composes WITH the backup family**, which `tests/conformance.rs`
//! deliberately does not: that one asserts the store-and-ledger catalog exactly, and
//! keeping the two apart is what lets it go on doing so. The same split
//! `tests/browse.rs` uses for the browse composition.
//!
//! The load-bearing test here is [`a_backup_restores_to_the_same_graphs_and_per_graph_counts`]
//! — a backup that has not been restored is not a backup, and a total quad count is exactly
//! the number a Turtle dump preserves while destroying the graph partition. Everything
//! compared here is compared PER GRAPH.

#[path = "support/body_conformance.rs"]
mod body_conformance;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::executor::block_on;
use ikigai_conformance::{Check, Fixture, Suite};
use ikigai_core::{ArgRef, Capability, Error, Iri, Kernel, Request, Space, Verb};
use ikigai_gonk::backup::{self, Backups};
use ikigai_gonk::{compose_serving_with_space, compose_with, doors};
use ikigai_store::{DurableStore, SharerWrites, Store};

/// The stopgap the hub took on 2026-09-16, through `urn:iki:store:select` with no downtime,
/// and recorded as a backup on the strength of STRUCTURAL checks alone — 2850 rows became
/// 2850 terminated, graph-qualified lines, and 290 item IRIs matched the live store exactly.
/// It was never loaded, because the installed `ikigai` carries no `store` feature.
///
/// ★ Loading it is the first thing this arc does. When the file is here, this suite proves
/// the claim; when it is not (CI, another machine), the round-trip tests below still prove
/// the code, and this one says out loud that it did not run.
const STOPGAP: &str = "gonk-store-2026-09-16T172813Z.nq";

// ikigai-store 0.2.24 adds `store-graph-info` (needs the graph's read token) and `store-dump`
// (needs the broad `urn:cap:store:read`, which gonk grants no client: only the owner holds it).
// Store 0.5 adds the per-graph freshness marker, writable with that graph's token.
const STORE_IDS: [&str; 16] = [
    "store-select",
    "store-ask",
    "store-construct",
    "store-describe",
    "store-graph-select",
    "store-graph-ask",
    "store-graph-construct",
    "store-graph-describe",
    "store-graph-info",
    "store-info",
    "store-graphs",
    "store-dump",
    "store-update",
    "store-graph-update",
    "store-graph-written",
    "store-load",
];

const LEDGER_IDS: [&str; 45] = [
    // ikigai-ledger 0.27.7 and 0.27.8, additive: the revisit read for deferred items (ledger
    // #4916, #4935) and the stuck close-condition read (ledger #4830).
    "ledger-revisit",
    "ledger-condition-stuck",
    // ikigai-ledger 0.27.6, additive: the declared close condition (ledger #4825), its `met`
    // question, the acknowledgment Sink and the evidence-kind read.
    "ledger-acknowledgment",
    "ledger-condition",
    "ledger-condition-met",
    "ledger-evidence-kind",
    // ikigai-ledger 0.26.x to 0.27.1, additive: the wait and offers reads, the transition action
    // and the sweep-replays read now served here (moved to ikigai-core 0.5.7, ledger #4677).
    "ledger-offers",
    "ledger-sweep-replays",
    "ledger-transition",
    "ledger-wait",
    "alias",
    "alias-scheme",
    "ledger-append",
    "ledger-backfill-closed-at",
    "ledger-claim",
    "ledger-close",
    "ledger-comment",
    "ledger-count",
    "ledger-counts",
    "ledger-decision",
    "ledger-defer",
    "ledger-doctor",
    "ledger-history",
    "ledger-item",
    "ledger-item-about",
    "ledger-item-closed",
    "ledger-item-history",
    // ikigai-ledger 0.23.0: dispatch notes (ledger #3718) and stalled claims (ledger #3709).
    "ledger-item-notes",
    "ledger-note",
    "ledger-stalled",
    "ledger-lapse",
    "ledger-item-sessions",
    "ledger-item-holder-is",
    "ledger-item-state",
    "ledger-item-state-is",
    "ledger-items",
    "ledger-label",
    "ledger-ledgers",
    "ledger-lifecycle",
    "ledger-link",
    "ledger-next",
    "ledger-policy",
    "ledger-purge",
    "ledger-reopen",
    "ledger-sessions",
];

/// gonk's own hub resources: the page renderer's chunk transform and the four `urn:sparql:*`
/// forms, in every composition (`tests/conformance.rs` walks and pins them; here they are
/// only counted).
const HUB_IDS: [&str; 7] = [
    "gonk-dispatch",
    "gonk-render",
    "gonk-render-markdown",
    "sparql-select",
    "sparql-ask",
    "sparql-construct",
    "sparql-describe",
];

const BACKUP_IDS: [&str; 8] = [
    "gonk-backup",
    "gonk-backup-status",
    "gonk-backup-archive",
    "gonk-restore",
    "gonk-restore-scripts",
    "gonk-backup-chunks",
    "gonk-restore-chunks",
    // A tenant's whole-graph export (ledger #3649), beside the backup that reads the same way.
    "gonk-export-graph",
];

const COMPRESS_IDS: [&str; 4] = [
    "compress-gzip",
    "decompress-gzip",
    "compress-zlib",
    "decompress-zlib",
];

/// An in-memory store opened as `main` opens the live one, shared with a declaration, and the
/// handle the backup reads it through (ledger #1699).
fn shared() -> (DurableStore, Arc<Store>) {
    DurableStore::in_memory_shared_declaring(SharerWrites::only_the_default_graph())
        .expect("an in-memory store")
}

/// [`shared`], with the backup's view of it.
fn shared_dataset() -> (DurableStore, backup::Dataset) {
    let (store, handle) = shared();
    let dataset = backup::Dataset::new(&store, handle);
    (store, dataset)
}

/// A hub with the backup family bound over an in-memory store, rotating into `dir`.
fn hub(dir: &Path, keep: usize) -> Arc<Kernel> {
    Arc::new(hub_with_space(dir, keep).0)
}

fn hub_with_space(dir: &Path, keep: usize) -> (Kernel, Arc<dyn Space>) {
    let (store, dataset) = shared_dataset();
    compose_serving_with_space(
        store,
        None,
        Vec::new(),
        Vec::new(),
        Some(Backups {
            settings: Arc::new(backup::Settings {
                dir: dir.to_path_buf(),
                keep,
                every: Some(std::time::Duration::from_secs(86_400)),
                // Nothing in these tests opens it; it is the path a restore refuses.
                store_path: PathBuf::from("/nonexistent/live/store"),
                scripts: None,
                workspaces: None,
            }),
            jobs: None,
            next: Default::default(),
            dataset,
        }),
        None,
        None,
        None,
    )
}

fn issue(kernel: &Kernel, verb: Verb, iri: &str, args: &[(&str, &[u8])]) -> String {
    String::from_utf8_lossy(&try_issue(kernel, verb, iri, args).unwrap_or_else(|e| {
        panic!("{verb:?} {iri}: {e}");
    }))
    .into_owned()
}

fn try_issue(
    kernel: &Kernel,
    verb: Verb,
    iri: &str,
    args: &[(&str, &[u8])],
) -> Result<Vec<u8>, Error> {
    let request = args.iter().fold(
        Request::new(verb, Iri::parse(iri).expect("a test IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.to_vec())),
    );
    block_on(kernel.issue(request, &Capability::root())).map(|repr| repr.bytes)
}

/// Concurrent publications must leave a complete rotation set, even at keep = 1.
/// Different fixed seconds exercise mutual pruning; the same second exercises the
/// shared temporary names. Separate bindings also cover callers sharing a directory.
#[test]
fn two_backups_at_once_leave_an_archive() {
    for same_second in [false, true] {
        let backups = tempfile::tempdir().expect("tempdir");
        let hubs: Vec<_> = (0..2)
            .map(|i| {
                hub_with_space(backups.path(), 1).0.with_clock(Arc::new(
                    ikigai_core::FixedClock::at(
                        1_789_579_693_000 + if same_second { 0 } else { i * 1000 },
                    ),
                ))
            })
            .collect();
        seed(&hubs[0]);
        for round in 0..30 {
            let barrier = std::sync::Barrier::new(2);
            let results = std::thread::scope(|scope| {
                let handles: Vec<_> = hubs
                    .iter()
                    .map(|hub| {
                        let barrier = &barrier;
                        scope.spawn(move || {
                            barrier.wait();
                            try_issue(hub, Verb::Source, backup::BACKUP, &[])
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().unwrap())
                    .collect::<Vec<_>>()
            });
            assert!(
                results.iter().all(Result::is_ok),
                "same_second={same_second}, round={round}: {results:?}"
            );
            let archives = backup::archives(backups.path());
            assert_eq!(
                archives.len(),
                1,
                "same_second={same_second}, round={round}"
            );
            let meta: serde_json::Value = serde_json::from_str(
                archives[0]
                    .meta
                    .as_deref()
                    .expect("archive must have its sidecar"),
            )
            .unwrap();
            let bytes = std::fs::read(backups.path().join(&archives[0].name)).unwrap();
            use sha2::{Digest, Sha256};
            assert_eq!(
                meta["archive_sha256"],
                format!("{:x}", Sha256::digest(&bytes))
            );
            let nquads = try_issue(
                &hubs[0],
                Verb::Source,
                "urn:decompress:gzip",
                &[("content", &bytes)],
            )
            .expect("archive must decompress");
            assert_eq!(
                meta["nquads_sha256"],
                format!("{:x}", Sha256::digest(&nquads))
            );
        }
    }
}

/// Four named graphs (a ledger's own, another tenant's, a graveyard and, since ikigai-ledger
/// 0.23.0, a session graph) and the default graph, so every comparison below has a partition to
/// lose. A single-graph dataset — which is what this store holds today — would pass a
/// Turtle round trip by luck.
const SEED: &str = "\
<urn:item:1> <urn:ik:title> \"one\" <urn:iki:ledger:graph:default> .
<urn:item:2> <urn:ik:title> \"two\" <urn:iki:ledger:graph:default> .
<urn:item:3> <urn:ik:title> \"tenant a\" <urn:iki:ledger:graph:acme> .
<urn:item:4> <urn:ik:title> \"he said \\\"stop\\\".\\nThen .\" <urn:iki:ledger:graph:acme> .
<urn:item:5> <urn:ik:title> \"gone\" <urn:iki:ledger:graph:default:deleted> .
<urn:session:1> <urn:ik:item> <urn:item:1> <urn:iki:ledger:graph:default:session> .
<urn:note:1> <urn:ik:body> \"in the default graph\" .
";

fn seed(kernel: &Kernel) {
    issue(
        kernel,
        Verb::Sink,
        "urn:iki:store:load",
        &[
            ("content", SEED.as_bytes()),
            ("format", b"application/n-quads"),
        ],
    );
}

/// The expected partition of [`SEED`] — five graphs, the unnamed one included.
fn seeded_counts() -> BTreeMap<String, u64> {
    BTreeMap::from([
        ("urn:iki:ledger:graph:default".to_string(), 2),
        ("urn:iki:ledger:graph:acme".to_string(), 2),
        ("urn:iki:ledger:graph:default:deleted".to_string(), 1),
        ("urn:iki:ledger:graph:default:session".to_string(), 1),
        (String::new(), 1),
    ])
}

/// The per-graph counts of a store directory, read by opening it — deliberately NOT through
/// the code that wrote it.
fn counts_on_disk(dir: &Path) -> BTreeMap<String, u64> {
    let store = DurableStore::open(dir).expect("the restored store opens");
    let kernel = Kernel::new(Arc::new(ikigai_store::space(store)));
    let json = String::from_utf8(
        block_on(
            kernel.issue(
                Request::new(Verb::Source, Iri::parse("urn:iki:store:select").unwrap())
                    .with_arg(
                        "query",
                        ArgRef::Inline(
                            b"SELECT ?g (COUNT(*) AS ?n) WHERE { { GRAPH ?g { ?s ?p ?o } } \
                              UNION { ?s ?p ?o } } GROUP BY ?g"
                                .to_vec(),
                        ),
                    )
                    .with_arg(
                        "as",
                        ArgRef::Inline(b"application/sparql-results+json".to_vec()),
                    ),
                &Capability::root(),
            ),
        )
        .expect("the restored store answers")
        .bytes,
    )
    .expect("utf-8");
    let value: serde_json::Value = serde_json::from_str(&json).expect("results json");
    let mut counts = BTreeMap::new();
    for binding in value["results"]["bindings"].as_array().expect("bindings") {
        let graph = binding
            .get("g")
            .and_then(|g| g["value"].as_str())
            .unwrap_or("")
            .to_string();
        let count: u64 = binding["n"]["value"]
            .as_str()
            .expect("a count")
            .parse()
            .expect("a number");
        counts.insert(graph, count);
    }
    counts
}

/// The newest archive's bytes, through `urn:iki:gonk:backup:archive:{name}` — never by
/// reading the directory, because reading an archive back out is itself a resource this
/// family has to get right.
fn newest_archive(kernel: &Kernel, dir: &Path) -> Vec<u8> {
    let name = backup::archives(dir)
        .last()
        .expect("an archive was written")
        .name
        .clone();
    try_issue(
        kernel,
        Verb::Source,
        &format!("urn:iki:gonk:backup:archive:{name}"),
        &[],
    )
    .expect("the archive reads back")
}

// ------------------------------------------------------------------ the catalog

/// The linkage gate, extended: composing the backup family puts EIGHT more resources behind
/// every door this binary opens — four of gonk's own and the four `ikigai-compress` binds,
/// which are here because a backup compresses by resolving `urn:compress:gzip` through the
/// kernel rather than by calling a gzip crate. A dependency bump that widens either set is a
/// red test.
#[test]
fn the_backup_composition_serves_the_store_the_ledger_the_family_and_compress() {
    let dir = tempfile::tempdir().expect("tempdir");
    let hub = hub(dir.path(), 5);
    let expected: std::collections::BTreeSet<String> = STORE_IDS
        .iter()
        .chain(LEDGER_IDS.iter())
        .chain(HUB_IDS.iter())
        .chain(BACKUP_IDS.iter())
        .chain(COMPRESS_IDS.iter())
        .map(|id| id.to_string())
        .collect();
    assert_eq!(served_ids(&hub), expected);
    let door = doors::door_kernel(Arc::clone(&hub));
    assert_eq!(
        served_ids(&door),
        expected,
        "a door serves exactly the hub's catalog"
    );
}

/// ⚠ **`urn:time:*` is NOT in the catalog, and that is the point of the check.**
/// `ikigai-time` is linked and the backup job runs in one of its registries, but nothing here
/// needs a caller to schedule: the target set is fixed at startup by `main`. Through
/// ikigai-time 0.3.0 a bound `urn:time:schedule` would also have fired any target at the
/// registry's own capability (ledger #79); 0.4.0 closes that in the crate, and this server
/// still binds none of the control plane, because every bound endpoint is surface.
#[test]
fn the_timer_control_plane_is_not_served() {
    let dir = tempfile::tempdir().expect("tempdir");
    let hub = hub(dir.path(), 5);
    for iri in ["urn:time:schedule", "urn:time:cancel", "urn:time:jobs"] {
        assert!(
            hub.describe(&Iri::parse(iri).unwrap()).is_none(),
            "`{iri}` must not be bound in this server"
        );
    }
}

fn served_ids(kernel: &Kernel) -> std::collections::BTreeSet<String> {
    kernel
        .entries()
        .expect("an enumerable root")
        .iter()
        .filter(|entry| !entry.pattern.starts_with("urn:kernel:"))
        .map(|entry| {
            kernel
                .describe_pattern(&entry.pattern)
                .unwrap_or_else(|| panic!("`{}` describes itself", entry.pattern))
                .id
        })
        .collect()
}

/// The module recipe over the composition that carries the backup family.
#[test]
fn the_backup_composition_conforms() {
    let dir = tempfile::tempdir().expect("tempdir");
    // A pre-seeded archive so the walk's `{name}` fixture names a real file. It is not a
    // valid gzip stream and does not need to be: the endpoint's job is to hand back bytes.
    let planted = format!("gonk-store-2000-01-01T000000Z{}", backup::ARCHIVE_SUFFIX);
    std::fs::write(dir.path().join(&planted), b"planted").expect("plant an archive");
    let (hub, space) = hub_with_space(dir.path(), 5);
    seed(&hub);
    // Scoped to the backup family (conformance 0.8's `Suite::own`): everything else in this
    // composition is inherited, not walked, and pinned exactly below. The store, the ledger
    // and the compressors are walked by their own crates' suites, and gonk's hub resources by
    // `tests/conformance.rs` over this same composition.
    let suite = BACKUP_IDS
        .iter()
        .fold(Suite::new(), |suite, id| suite.own(*id));
    let suite = suite
        // FAILURES (conformance 0.10, ledger #1546), opted into as `tests/conformance.rs` does,
        // ahead of 0.11.0 making it the default. The backup family declares no `fails` yet.
        .check_failures()
        .opt_out(
            "gonk-restore",
            None,
            "a synthesized `into` would build a RocksDB directory wherever the walk's \
             argument happened to point; it is walked with real archives by \
             `a_backup_restores_to_the_same_graphs_and_per_graph_counts` below",
        )
        .opt_out(
            "gonk-restore-scripts",
            None,
            "a synthesized `into` would write a scripts directory wherever the walk's argument \
             happened to point; it is walked with real archives by `tests/script_backup_1175.rs`",
        )
        .opt_out("gonk-backup-chunks", None, "chunked snapshots write directories; exercised by chunked endpoint tests")
        .opt_out("gonk-restore-chunks", None, "restores need a real snapshot and isolated target; exercised by chunked endpoint tests")
        .fixture(Fixture::new("gonk-backup-archive", Verb::Source).binding("name", &planted))
        .fixture(Fixture::new("gonk-backup-archive", Verb::Exists).binding("name", &planted))
        .fixture(Fixture::new("gonk-backup-status", Verb::Source))
        .fixture(Fixture::new("gonk-backup", Verb::Source))
        .opt_out_check(
            "gonk-export-graph",
            Check::Vocabulary,
            "an export's terms are the tenant's DATA, whatever its graph holds (here the seed's \
             test terms), not a vocabulary this module mints",
        )
        .fixture(
            Fixture::new("gonk-export-graph", Verb::Source)
                .arg("graph", "urn:iki:ledger:graph:acme"),
        );
    let (hub, suite) = body_conformance::wire(hub, space, suite);
    let report = suite.run_blocking(&hub);
    println!("--- backup composition ---\n{report}");
    assert!(report.is_clean(), "{report}");
    body_conformance::assert_probed(&report);
    let mut walked: Vec<&str> = report.walked.iter().map(String::as_str).collect();
    walked.sort_unstable();
    walked.dedup();
    let mut family = BACKUP_IDS.to_vec();
    family.sort_unstable();
    assert_eq!(walked, family, "{report}");
    let mut inherited: Vec<&str> = report
        .declared
        .inherited
        .iter()
        .map(String::as_str)
        .collect();
    inherited.sort_unstable();
    let mut rest: Vec<&str> = STORE_IDS
        .iter()
        .chain(LEDGER_IDS.iter())
        .chain(HUB_IDS.iter())
        .chain(COMPRESS_IDS.iter())
        .copied()
        .collect();
    rest.sort_unstable();
    assert_eq!(inherited, rest, "{report}");
}

// ------------------------------------------------------------------ the round trip

/// ★★ **The test this whole feature turns on.** Back up a partitioned dataset, read the
/// archive back out through its own resource, restore it into a fresh store, and compare the
/// GRAPH SET and the PER-GRAPH counts — never just a total, because a total is exactly what
/// a Turtle or N-Triples dump preserves while collapsing every tenant into one graph.
#[test]
fn a_backup_restores_to_the_same_graphs_and_per_graph_counts() {
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    seed(&hub);

    let report = issue(&hub, Verb::Source, backup::BACKUP, &[]);
    assert!(report.contains("7 quads in 5 graph(s)"), "{report}");
    assert!(report.contains("urn:iki:ledger:graph:acme"), "{report}");
    assert!(report.contains("(default graph)"), "{report}");

    let archive = newest_archive(&hub, backups.path());
    assert_eq!(&archive[..2], b"\x1f\x8b", "the archive is gzip");

    let into = tempfile::tempdir().expect("tempdir");
    let restored = into.path().join("store");
    let answer = issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", &archive),
            ("into", restored.to_string_lossy().as_bytes()),
        ],
    );
    assert!(answer.contains("restored 7 quads"), "{answer}");
    assert!(
        answer.contains("graph set and per-graph counts match"),
        "{answer}"
    );
    assert_eq!(
        counts_on_disk(&restored),
        seeded_counts(),
        "the restored dataset must be the same partition, not the same total"
    );
}

/// A literal with a quotation mark, an escaped newline and a trailing period is the row a
/// hand-rolled N-Quads writer corrupts. It comes back byte for byte.
#[test]
fn an_awkward_literal_survives_the_whole_round_trip() {
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    seed(&hub);
    issue(&hub, Verb::Source, backup::BACKUP, &[]);
    let archive = newest_archive(&hub, backups.path());
    let into = tempfile::tempdir().expect("tempdir");
    let restored = into.path().join("store");
    issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", &archive),
            ("into", restored.to_string_lossy().as_bytes()),
        ],
    );
    let store = DurableStore::open(&restored).expect("opens");
    let kernel = Kernel::new(Arc::new(ikigai_store::space(store)));
    let answer = String::from_utf8(
        block_on(
            kernel.issue(
                Request::new(Verb::Source, Iri::parse("urn:iki:store:select").unwrap())
                    .with_arg(
                        "query",
                        ArgRef::Inline(
                            b"SELECT ?t WHERE { GRAPH <urn:iki:ledger:graph:acme> { \
                          <urn:item:4> <urn:ik:title> ?t } }"
                                .to_vec(),
                        ),
                    )
                    .with_arg(
                        "as",
                        ArgRef::Inline(b"application/sparql-results+json".to_vec()),
                    ),
                &Capability::root(),
            ),
        )
        .expect("the restored store answers")
        .bytes,
    )
    .expect("utf-8");
    let value: serde_json::Value = serde_json::from_str(&answer).expect("json");
    assert_eq!(
        value["results"]["bindings"][0]["t"]["value"]
            .as_str()
            .expect("the title"),
        "he said \"stop\".\nThen ."
    );
}

/// ★ Ledger #1699: the backup streams its N-Quads into a gzip encoder of its own instead of
/// holding them whole for `urn:compress:gzip`, and the archive is the same bytes resolving
/// `urn:compress:gzip` over those N-Quads gives (its level, its pinned mtime and OS byte). So
/// the archive format did not change, and an archive is still a pure function of its N-Quads.
#[test]
fn a_streamed_archive_is_what_urn_compress_gzip_writes() {
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    seed(&hub);
    issue(&hub, Verb::Source, backup::BACKUP, &[]);
    let archive = newest_archive(&hub, backups.path());
    let nquads = try_issue(
        &hub,
        Verb::Source,
        "urn:decompress:gzip",
        &[("content", &archive)],
    )
    .expect("the archive expands");
    let composed = try_issue(
        &hub,
        Verb::Source,
        "urn:compress:gzip",
        &[("content", &nquads)],
    )
    .expect("urn:compress:gzip answers");
    assert_eq!(archive, composed, "the same bytes urn:compress:gzip writes");
    let meta = backup::archives(backups.path())
        .last()
        .and_then(|a| a.meta.clone())
        .expect("a sidecar");
    let value: serde_json::Value = serde_json::from_str(&meta).expect("the sidecar is JSON");
    assert_eq!(value["nquads_bytes"], nquads.len() as u64, "{meta}");
    assert_eq!(value["archive_bytes"], archive.len() as u64, "{meta}");
}

/// An archive of unchanged data is byte-identical to the one before it, because the gzip
/// header is pinned and the dump's order is the store's. That is what makes
/// "has anything changed since the last backup" a digest comparison.
#[test]
fn two_backups_of_unchanged_data_are_the_same_bytes() {
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    seed(&hub);
    issue(&hub, Verb::Source, backup::BACKUP, &[]);
    let first = newest_archive(&hub, backups.path());
    // A second dump of the same data, compared as bytes rather than by taking a second
    // archive — two archives a second apart share a name at this stamp's resolution.
    let second_report = issue(&hub, Verb::Source, backup::BACKUP, &[]);
    let second = newest_archive(&hub, backups.path());
    assert_eq!(first, second, "identical data, identical archive");
    assert!(
        second_report.contains("identical to the previous backup")
            || backup::archives(backups.path()).len() == 1,
        "{second_report}"
    );
}

// ------------------------------------------------------------------ a merge is not a restore

/// ★ Restoring into a dataset that already holds quads is a UNION: it resurrects everything
/// either side deleted and can never reproduce the backed-up state. It is refused.
#[test]
fn restoring_into_a_non_empty_store_is_refused() {
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    seed(&hub);
    issue(&hub, Verb::Source, backup::BACKUP, &[]);
    let archive = newest_archive(&hub, backups.path());
    let into = tempfile::tempdir().expect("tempdir");
    let restored = into.path().join("store");
    issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", &archive),
            ("into", restored.to_string_lossy().as_bytes()),
        ],
    );
    let again = try_issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", &archive),
            ("into", restored.to_string_lossy().as_bytes()),
        ],
    )
    .expect_err("a second restore into the same directory is a merge");
    let message = again.to_string();
    assert!(message.contains("not empty"), "{message}");
    assert!(message.contains("MERGE"), "{message}");
}

/// And the live store is refused by name, whatever else is true of it.
#[test]
fn restoring_over_the_live_store_is_refused() {
    let backups = tempfile::tempdir().expect("tempdir");
    let (store, dataset) = shared_dataset();
    let hub = Arc::new(compose_with(
        store,
        None,
        Vec::new(),
        Vec::new(),
        Some(Backups {
            settings: Arc::new(backup::Settings {
                dir: backups.path().to_path_buf(),
                keep: 5,
                every: None,
                store_path: PathBuf::from("/Users/nobody/.ikigai/store"),
                scripts: None,
                workspaces: None,
            }),
            jobs: None,
            next: Default::default(),
            dataset,
        }),
        None,
        None,
    ));
    let error = try_issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", b"<urn:a> <urn:b> <urn:c> .\n"),
            ("into", b"/Users/nobody/.ikigai/store"),
        ],
    )
    .expect_err("the live store is not a restore target");
    let message = error.to_string();
    assert!(message.contains("LIVE store"), "{message}");
}

/// A plain N-Quads document may repeat a statement — a dataset is a set, and the store
/// dedups on load — and it restores correctly. Before ledger #737 the archive side counted
/// LINES and the store side QUADS, so the restore was refused as a mismatch (and the target
/// directory left behind). Reproduction from the review-value experiment (ledger #723).
#[test]
fn a_document_that_repeats_a_statement_restores_and_verifies() {
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    let into = tempfile::tempdir().expect("tempdir");
    let target = into.path().join("restored");
    let doc = "<urn:a> <urn:p> \"x\" <urn:g:1> .\n<urn:a> <urn:p> \"x\" <urn:g:1> .\n\
               <urn:b> <urn:p> \"y\" .\n";
    let report = issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", doc.as_bytes()),
            ("into", target.to_str().expect("utf-8").as_bytes()),
        ],
    );
    assert!(report.contains("restored 2 quads"), "{report}");
    assert_eq!(
        counts_on_disk(&target),
        BTreeMap::from([("urn:g:1".to_string(), 1), (String::new(), 1)])
    );
}

/// A blank-node graph label is legal N-Quads, and the store mints its own label for it, so
/// a comparison keyed by label could never match. Blank-node graphs are compared as what
/// survives a load: how many there are and how many quads each holds. Reproduction from the
/// review-value experiment (ledger #723).
#[test]
fn a_blank_node_graph_restores_and_verifies() {
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    let into = tempfile::tempdir().expect("tempdir");
    let target = into.path().join("restored");
    let doc = "<urn:a> <urn:p> \"x\" _:g1 .\n<urn:b> <urn:p> \"y\" _:g1 .\n\
               <urn:c> <urn:p> \"z\" _:g2 .\n<urn:d> <urn:p> \"w\" <urn:g:1> .\n";
    let report = issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", doc.as_bytes()),
            ("into", target.to_str().expect("utf-8").as_bytes()),
        ],
    );
    assert!(report.contains("restored 4 quads"), "{report}");
    assert!(report.contains("match the archive exactly"), "{report}");
}

/// ★ Ledger [#1718](http://localhost:1062/l/default/item/1718): the verifier counts an archive's
/// literals as the store keeps them. The store holds a literal of an XSD datatype it knows by
/// its VALUE, so `"1"` and `"01"` as `xsd:integer` (and `"1"` as `xsd:int`) are one object
/// there; the verifier counted the terms as written, and a hand-written archive holding such a
/// pair was refused as a mismatch although it had restored correctly. A lexical form its
/// datatype does not parse (`"abc"` as `xsd:integer`) is kept as written, by both.
#[test]
fn equal_values_written_differently_restore_and_verify() {
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    let scratch = tempfile::tempdir().expect("tempdir");
    let target = scratch.path().join("restored");
    let xsd = "http://www.w3.org/2001/XMLSchema#";
    let doc = format!(
        "<urn:a> <urn:p> \"1\"^^<{xsd}integer> <urn:g:1> .\n\
         <urn:a> <urn:p> \"01\"^^<{xsd}integer> <urn:g:1> .\n\
         <urn:a> <urn:p> \"1\"^^<{xsd}int> <urn:g:1> .\n\
         <urn:a> <urn:p> \"2\"^^<{xsd}integer> <urn:g:1> .\n\
         <urn:b> <urn:p> \"1.0\"^^<{xsd}decimal> .\n\
         <urn:b> <urn:p> \"1\"^^<{xsd}decimal> .\n\
         <urn:b> <urn:p> \"true\"^^<{xsd}boolean> .\n\
         <urn:b> <urn:p> \"1\"^^<{xsd}boolean> .\n\
         <urn:b> <urn:p> \"abc\"^^<{xsd}integer> .\n"
    );
    let report = String::from_utf8(
        restore_into(&hub, &doc, &target).expect("equal values verify as the store holds them"),
    )
    .expect("utf-8");
    assert!(report.contains("restored 5 quads"), "{report}");
    assert!(report.contains("match the archive exactly"), "{report}");
    assert_eq!(
        counts_on_disk(&target),
        BTreeMap::from([("urn:g:1".to_string(), 2), (String::new(), 3)])
    );
}

fn restore_into(hub: &Kernel, doc: &str, into: &Path) -> Result<Vec<u8>, Error> {
    try_issue(
        hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", doc.as_bytes()),
            ("into", into.to_str().expect("utf-8").as_bytes()),
        ],
    )
}

// A restore refused AFTER its store was opened leaves nothing behind (ledger #1698): those tests
// are in `src/backup.rs` (`a_refused_restore_leaves_nothing_…`), where the verifier can be
// handed counts the load cannot meet. Through this resource no valid document can do that any
// more (the equal-values test above was the one that did), and that is the point of #1718.

// ------------------------------------------------------------------ retention and status

#[test]
fn the_rotation_keeps_the_last_five_and_prunes_the_oldest() {
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    seed(&hub);
    // Six archives, planted with distinct stamps because a real run would not produce six
    // within one second, and the name is the sort key.
    for day in 1..=6 {
        let name = format!(
            "gonk-store-2026-09-0{day}T000000Z{}",
            backup::ARCHIVE_SUFFIX
        );
        std::fs::write(backups.path().join(&name), b"planted").expect("plant");
        std::fs::write(
            backups
                .path()
                .join(format!("{name}{}", backup::META_SUFFIX)),
            b"{}",
        )
        .expect("plant a sidecar");
    }
    assert_eq!(backup::archives(backups.path()).len(), 6);
    let report = issue(&hub, Verb::Source, backup::BACKUP, &[]);
    // Seven now exist; five are kept.
    assert_eq!(backup::archives(backups.path()).len(), 5, "{report}");
    let left: Vec<String> = backup::archives(backups.path())
        .into_iter()
        .map(|a| a.name)
        .collect();
    assert!(
        !left.iter().any(|name| name.contains("2026-09-01")),
        "the oldest went first: {left:?}"
    );
    assert!(report.contains("pruned"), "{report}");
}

/// The rotation directory is a directory an operator can name (`gonk.backup.dir`), so it
/// can hold files gonk did not write. The rotation is over gonk's OWN archives — the
/// `gonk-store-<stamp>.nq.gz` names it mints — and nothing else in the directory is
/// listed, counted against `keep`, or deleted. Reproduction from the review-value
/// experiment (ledger #723, led arm P5a): on 4c1caec an operator's own export was pruned.
#[test]
fn the_rotation_never_deletes_a_file_gonk_did_not_write() {
    let backups = tempfile::tempdir().expect("tempdir");
    let foreign = [
        "a-export.nq.gz",
        "zz-export.nq.gz",
        "gonk-store-latest.nq.gz",
        "gonk-store-2026-09-01T000000Z.copy.nq.gz",
    ];
    for name in foreign {
        std::fs::write(backups.path().join(name), b"not gonk's").expect("plant");
    }
    let hub = hub(backups.path(), 1);
    seed(&hub);
    let report = issue(&hub, Verb::Source, backup::BACKUP, &[]);
    for name in foreign {
        assert!(
            backups.path().join(name).exists(),
            "the rotation deleted `{name}`, which this server did not write:\n{report}"
        );
    }
    let listed: Vec<String> = backup::archives(backups.path())
        .into_iter()
        .map(|a| a.name)
        .collect();
    assert_eq!(
        listed.len(),
        1,
        "only gonk's own archive is listed: {listed:?}"
    );
    assert!(listed[0].starts_with("gonk-store-"), "{listed:?}");
}

/// ★ **The backup just taken survives its own prune**, whatever else is in the rotation.
/// On 4c1caec it did not when the directory held a file that sorted after it: a foreign
/// `zz-export.nq.gz` (led arm P5b), or `keep` archives stamped later than the clock — copied
/// in from a machine whose clock ran ahead, or left by a clock stepped back (unled arm). Each
/// sorted as "newest", so every backup taken here was pruned the moment it was written.
#[test]
fn the_backup_just_taken_survives_its_own_prune() {
    // A file that sorts after `gonk-store-…`, with `keep` 1.
    let backups = tempfile::tempdir().expect("tempdir");
    std::fs::write(backups.path().join("zz-export.nq.gz"), b"not gonk's").expect("plant");
    let late = hub(backups.path(), 1);
    seed(&late);
    let report = issue(&late, Verb::Source, backup::BACKUP, &[]);
    let taken = report
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("backup "))
        .expect("the report names the archive")
        .to_string();
    assert!(backups.path().join(&taken).exists(), "{report}");

    // `keep` archives stamped in the future, with `keep` 2.
    let backups = tempfile::tempdir().expect("tempdir");
    for day in 1..=2 {
        let name = format!(
            "gonk-store-2099-01-0{day}T000000Z{}",
            backup::ARCHIVE_SUFFIX
        );
        std::fs::write(backups.path().join(&name), b"planted").expect("plant");
        std::fs::write(
            backups
                .path()
                .join(format!("{name}{}", backup::META_SUFFIX)),
            b"{}",
        )
        .expect("plant a sidecar");
    }
    let ahead = hub(backups.path(), 2);
    seed(&ahead);
    let report = issue(&ahead, Verb::Source, backup::BACKUP, &[]);
    let taken = report
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("backup "))
        .expect("the report names the archive")
        .to_string();
    assert!(
        backups.path().join(&taken).exists(),
        "the backup just taken was deleted by its own prune:\n{report}"
    );
    assert_eq!(
        backup::archives(backups.path()).len(),
        2,
        "`keep` still holds: {report}"
    );
}

/// ★ `STATUS` is what makes a 24-hour schedule worth having: a job that HANGS reads STALE
/// forever and never reads FAILING, so "when was the last good backup" has to be a query
/// against what is actually on disk.
#[test]
fn the_status_answers_from_what_is_actually_on_disk() {
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    let before = issue(&hub, Verb::Source, backup::STATUS, &[]);
    assert!(before.contains("NO BACKUP HAS EVER BEEN TAKEN"), "{before}");

    seed(&hub);
    issue(&hub, Verb::Source, backup::BACKUP, &[]);
    let after = issue(&hub, Verb::Source, backup::STATUS, &[]);
    assert!(after.contains("quads          7"), "{after}");
    assert!(after.contains("urn:iki:ledger:graph:acme"), "{after}");
    assert!(after.contains("nquads_sha256"), "{after}");

    let json = issue(
        &hub,
        Verb::Source,
        backup::STATUS,
        &[("as", b"application/json")],
    );
    let value: serde_json::Value = serde_json::from_str(&json).expect("the JSON face parses");
    assert_eq!(value["newest"]["quads"], 7);
    assert_eq!(value["rotation"].as_array().expect("rotation").len(), 1);
    assert_eq!(value["keep"], 5);
    // The timer half is null here because these tests bind no registry; `main` builds one.
    assert!(value["timer"].is_null(), "{json}");
}

#[test]
fn both_backups_and_both_status_faces_warn_about_a_frame_at_risk() {
    let backups = tempfile::tempdir().unwrap();
    // A previously published archive can be newer than a run started after the wall clock
    // steps back. Keep it in the rotation while taking both forms of backup.
    let built = Arc::new(
        hub_with_space(backups.path(), 5)
            .0
            .with_clock(Arc::new(ikigai_core::FixedClock::at(1_793_404_800_000))),
    );
    let name = "gonk-store-2026-11-01T000000Z.nq.gz";
    std::fs::File::create(backups.path().join(name))
        .unwrap()
        .set_len(60 * (1 << 20))
        .unwrap();
    std::fs::write(
        backups.path().join(format!("{name}.meta.json")),
        include_str!("fixtures/headroom/original.json"),
    )
    .unwrap();
    seed(&built);
    let prefix = "Act now on Piped restore frame";
    for target in [backup::BACKUP, backup::BACKUP_CHUNKS, backup::STATUS] {
        let text = issue(&built, Verb::Source, target, &[]);
        assert_eq!(text.matches(prefix).count(), 1, "{text}");
        if target != backup::STATUS {
            assert!(
                text.lines()
                    .nth(1)
                    .unwrap()
                    .trim_start()
                    .strip_prefix("runtime_ms ")
                    .is_some_and(|elapsed| elapsed.parse::<u64>().is_ok()),
                "{text}"
            );
        }
    }
    let json = issue(
        &built,
        Verb::Source,
        backup::STATUS,
        &[("as", b"application/json")],
    );
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        json["headroom_warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|w| w.as_str().is_some_and(|w| w.starts_with(prefix)))
            .count(),
        1
    );
}

#[cfg(target_os = "linux")]
#[test]
fn free_space_warnings_follow_the_callers_system_grant() {
    let parent = std::path::Path::new("/dev/shm");
    let dir = tempfile::tempdir_in(parent)
        .or_else(|_| tempfile::tempdir())
        .unwrap();
    let (store, dataset) = shared_dataset();
    let hub = compose_with(
        store,
        None,
        Vec::new(),
        Vec::new(),
        Some(Backups {
            settings: Arc::new(backup::Settings {
                dir: dir.path().into(),
                keep: 5,
                every: None,
                store_path: dir.path().into(),
                workspaces: None,
                scripts: None,
            }),
            jobs: None,
            next: Default::default(),
            dataset,
        }),
        None,
        None,
    );
    let limited = Capability::scoped(backup::JOB_SCOPES);
    let full = Capability::root();
    for (capability, allowed) in [(&limited, false), (&full, true)] {
        for (target, face) in [
            (backup::STATUS, "text/plain"),
            (backup::STATUS, "application/json"),
            (backup::BACKUP, "text/plain"),
            (backup::BACKUP_CHUNKS, "text/plain"),
        ] {
            let stats = rustix::fs::statvfs(dir.path()).unwrap();
            let free = stats.f_bavail.saturating_mul(stats.f_frsize);
            let at_risk =
                free == 0 || ikigai_gonk::system::DISK_FLOOR_BYTES as f64 / free as f64 >= 0.90;
            let req = Request::new(Verb::Source, Iri::parse(target).unwrap())
                .with_arg("as", ArgRef::Inline(face.as_bytes().to_vec()));
            let answer = block_on(hub.issue(req, capability)).unwrap();
            let text = String::from_utf8(answer.bytes).unwrap();
            assert_eq!(
                text.contains("Act now on Store volume free space"),
                allowed && at_risk,
                "{target}: {text}"
            );
            assert_eq!(
                text.contains("Act now on Backup volume free space"),
                allowed && at_risk,
                "{target}: {text}"
            );
        }
    }
}

#[test]
fn runtime_comes_from_the_scheduler_without_changing_the_sidecar() {
    use std::time::{Duration, Instant};

    let rotation = tempfile::tempdir().unwrap();
    let next = backup::NextRun::default();
    let jobs = ikigai_time::JobRegistry::new(
        Arc::new(backup::BackupTimer::new(
            Duration::from_millis(10),
            next.clone(),
        )),
        Arc::new(ikigai_core::SystemClock),
    )
    .with_capability(Capability::scoped(backup::JOB_SCOPES));
    let (store, dataset) = shared_dataset();
    let every = Duration::from_secs(86_400);
    let system = ikigai_gonk::system::System::with_backup_jobs(
        rotation.path().into(),
        rotation.path().into(),
        Some(every),
        store.time_budget(),
        Some(jobs.clone()),
    );
    let hub = Arc::new(compose_with(
        store,
        None,
        Vec::new(),
        vec![Arc::new(system.space())],
        Some(Backups {
            settings: Arc::new(backup::Settings {
                dir: rotation.path().into(),
                keep: 5,
                every: Some(every),
                store_path: "/nonexistent/live/store".into(),
                workspaces: None,
                scripts: None,
            }),
            jobs: Some(jobs.clone()),
            next,
            dataset,
        }),
        None,
        None,
    ));
    let runtime = || {
        let body = issue(&hub, Verb::Source, ikigai_gonk::system::HEADROOM, &[]);
        let answer: serde_json::Value = serde_json::from_str(&body).unwrap();
        answer["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == "backup-time")
            .unwrap()
            .clone()
    };
    assert!(runtime()["current"].is_null());
    seed(&hub);
    let job = backup::start(
        &jobs,
        every,
        Arc::clone(&hub) as Arc<dyn ikigai_resolve::Resolver>,
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let health = loop {
        let health = jobs.health();
        if let Some(done) = health.into_iter().find(|j| j.runs == 1) {
            break done;
        }
        assert!(
            Instant::now() < deadline,
            "scheduled test backup did not complete"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(health.failures_in_a_row, 0, "{}", health.last_output);
    let ms = health
        .last_output
        .split_whitespace()
        .nth(3)
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert_eq!(runtime()["current"], ms);
    let archive = backup::archives(rotation.path()).pop().unwrap();
    let meta: serde_json::Value = serde_json::from_str(&archive.meta.unwrap()).unwrap();
    assert!(meta.get("runtime_ms").is_none(), "{meta}");
    jobs.cancel(job);
}

/// ★ Ledger [#1087](http://localhost:1060/l/default/item/1087): the live gonk restarted at
/// 23:21Z with its newest archive taken at 12:27Z, and its 1-day timer first fired one day
/// after the RESTART — a ~35 h gap, and every restart before an archive was a day old moved
/// the next backup again. The first run is now due one cadence after the newest archive, and
/// the status says when. A scratch store, a real archive, and a fixed clock 11 hours later.
#[test]
fn a_restart_does_not_postpone_the_next_backup_and_the_status_says_when_it_is_due() {
    let backups = tempfile::tempdir().expect("tempdir");
    let first_hub = hub(backups.path(), 5);
    seed(&first_hub);
    issue(&first_hub, Verb::Source, backup::BACKUP, &[]);
    let taken = backup::newest_taken_at_ms(backups.path()).expect("recorded");

    const HOUR: u64 = 3_600_000;
    let day = std::time::Duration::from_secs(86_400);
    // The server restarts 11 hours after that archive.
    let next =
        backup::NextRun::with_clock(Arc::new(ikigai_core::FixedClock::at(taken + 11 * HOUR)));
    let settings = Arc::new(backup::Settings {
        dir: backups.path().to_path_buf(),
        keep: 5,
        every: Some(day),
        store_path: PathBuf::from("/nonexistent/live/store"),
        scripts: None,
        workspaces: None,
    });
    let (jobs, first) = backup::registry(&settings, day, &next);
    assert_eq!(
        first,
        std::time::Duration::from_millis(13 * HOUR),
        "the first run is one cadence after the newest archive, not one after the restart"
    );
    let (store, dataset) = shared_dataset();
    let restarted: Arc<Kernel> = Arc::new(compose_with(
        store,
        None,
        Vec::new(),
        Vec::new(),
        Some(Backups {
            settings: Arc::clone(&settings),
            jobs: Some(jobs.clone()),
            next: next.clone(),
            dataset,
        }),
        None,
        None,
    ));
    backup::start(
        &jobs,
        day,
        Arc::clone(&restarted) as Arc<dyn ikigai_resolve::Resolver>,
    )
    .expect("scheduled");

    let due = backup::stamp_iso(taken + 24 * HOUR);
    let status = issue(&restarted, Verb::Source, backup::STATUS, &[]);
    assert!(
        status.contains(&format!("next run            {due} (in 13h0m)")),
        "{status}"
    );
    let json = issue(
        &restarted,
        Verb::Source,
        backup::STATUS,
        &[("as", b"application/json")],
    );
    let value: serde_json::Value = serde_json::from_str(&json).expect("the JSON face parses");
    assert_eq!(value["timer"]["next_run_due"], due.as_str(), "{json}");
    assert_eq!(value["timer"]["runs"], 0, "{json}");
    jobs.cancel_target(backup::BACKUP);
}

/// Startup asks the rotation directory when the last backup was, so a daily job on a daemon
/// that restarts nightly is not a job that never fires.
#[test]
fn the_recorded_instant_is_what_startup_reads_not_the_file_mtime() {
    let backups = tempfile::tempdir().expect("tempdir");
    assert_eq!(backup::newest_taken_at_ms(backups.path()), None);
    let hub = hub(backups.path(), 5);
    seed(&hub);
    issue(&hub, Verb::Source, backup::BACKUP, &[]);
    let taken = backup::newest_taken_at_ms(backups.path()).expect("recorded");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    assert!(
        now.saturating_sub(taken) < 60_000,
        "the sidecar records the instant the backup was taken: {taken} vs {now}"
    );
}

// ------------------------------------------------------------------ owner-only on disk

/// ★ A backup is the whole dataset in one file, every graph the per-graph capabilities
/// separate included, so it is owner-only from the first byte or it has undone them. The
/// rotation directory gonk creates is `0700` and every file in it `0600` — checked on a
/// directory that does NOT exist yet, because a `tempdir` is already `0700` and would hide
/// a directory created world-listable.
#[cfg(unix)]
#[test]
fn the_rotation_directory_and_every_file_in_it_are_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let parent = tempfile::tempdir().expect("tempdir");
    let dir = parent.path().join("nested").join("rotation");
    let hub = hub(&dir, 5);
    seed(&hub);
    issue(&hub, Verb::Source, backup::BACKUP, &[]);
    for created in [dir.as_path(), dir.parent().expect("a parent")] {
        let mode = std::fs::metadata(created)
            .expect("created")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700, "{} is {mode:o}", created.display());
    }
    let files: Vec<_> = std::fs::read_dir(&dir)
        .expect("the rotation directory")
        .flatten()
        .collect();
    assert_eq!(
        files.len(),
        3,
        "an archive, its sidecar, and the rotation lock: {files:?}"
    );
    for file in files {
        let mode = file.metadata().expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "{:?} is {mode:o}", file.file_name());
    }
}

/// The same promise observed WHILE the archive is written, not only after: a watcher polls
/// the directory during real backups of a dataset big enough that the write is not
/// instantaneous, and no file with bytes in it may ever be readable by group or other.
/// Reproduction from the review-value experiment (ledger #723, unled arm): before the fix
/// the temporary was created by `std::fs::write` at `0644` and narrowed only after the whole
/// archive was in it. Timing-based, so it can miss on a fast write; it cannot fail falsely.
#[cfg(unix)]
#[test]
fn no_backup_byte_is_ever_readable_by_group_or_other() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = tempfile::tempdir().expect("tempdir");
    let hub = hub(dir.path(), 5);
    // Distinct literals, so the gzipped archive is megabytes rather than a few kilobytes.
    let mut doc = String::new();
    for i in 0..60_000u64 {
        let noise = i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        doc.push_str(&format!(
            "<urn:item:{i}> <urn:p> \"{noise:x}-{:x}-{:x}\" <urn:g:{}> .\n",
            noise.rotate_left(17),
            noise.rotate_left(41),
            i % 7
        ));
    }
    issue(
        &hub,
        Verb::Sink,
        "urn:iki:store:load",
        &[
            ("content", doc.as_bytes()),
            ("format", b"application/n-quads"),
        ],
    );
    let done = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(std::sync::Mutex::new(Vec::<(String, u32, u64)>::new()));
    let watcher = {
        let (done, seen, path) = (done.clone(), seen.clone(), dir.path().to_path_buf());
        std::thread::spawn(move || {
            while !done.load(Ordering::Relaxed) {
                let Ok(entries) = std::fs::read_dir(&path) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let Ok(meta) = entry.metadata() else {
                        continue;
                    };
                    let mode = meta.permissions().mode() & 0o777;
                    if mode & 0o044 != 0 && meta.len() > 0 {
                        seen.lock().expect("lock").push((
                            entry.file_name().to_string_lossy().into_owned(),
                            mode,
                            meta.len(),
                        ));
                    }
                }
            }
        })
    };
    // Distinct stamps (the name has one-second resolution), so each is a fresh write.
    for _ in 0..3 {
        issue(&hub, Verb::Source, backup::BACKUP, &[]);
        std::thread::sleep(std::time::Duration::from_millis(1100));
    }
    done.store(true, Ordering::Relaxed);
    watcher.join().expect("the watcher");
    let seen = seen.lock().expect("lock");
    assert!(
        seen.is_empty(),
        "backup bytes readable by group or other while being written: {:?}",
        &seen[..seen.len().min(5)]
    );
}

// ------------------------------------------------------------------ the real artifact

/// ★★ **The stopgap archive, actually loaded.** The hub recorded
/// `~/.ikigai/backups/gonk-store-2026-09-16T172813Z.nq` as a backup on structural checks
/// alone and said so: 2850 rows became 2850 terminated, graph-qualified lines, 290 item
/// IRIs matched the live store — and none of that proves the file LOADS.
///
/// When the file is present this restores it into a scratch store and reports the graph set
/// and the per-graph counts. When it is not (CI, a different machine) the test says so
/// rather than passing quietly: a skipped proof that reads like a passing one is the shape
/// this whole item is about.
#[test]
fn the_stopgap_archive_the_hub_took_actually_restores() {
    let Some(home) = std::env::var_os("HOME") else {
        println!("SKIPPED: no HOME");
        return;
    };
    let path = PathBuf::from(home).join(".ikigai/backups").join(STOPGAP);
    let Ok(nquads) = std::fs::read(&path) else {
        println!(
            "SKIPPED: {} is not on this machine — the round-trip tests above still cover the \
             code; this one covers THAT FILE",
            path.display()
        );
        return;
    };
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    let into = tempfile::tempdir().expect("tempdir");
    let restored = into.path().join("store");
    let answer = issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", &nquads),
            ("into", restored.to_string_lossy().as_bytes()),
        ],
    );
    println!("--- the stopgap archive restored ---\n{answer}");
    let counts = counts_on_disk(&restored);
    let total: u64 = counts.values().sum();
    assert!(total > 0, "the archive is not empty");
    assert!(
        counts.contains_key("urn:iki:ledger:graph:default"),
        "the ledger's graph survived as a NAMED graph, not collapsed into the default one: \
         {counts:?}"
    );
    println!("restored {total} quads in {} graph(s)", counts.len());
}

// ------------------------------------------------------------------ the time budget

/// A hub over `store` with the backup family bound, rotating into `dir`.
/// `handle` is the one `store`'s shared constructor returned, and `store` carries whatever budgets
/// the test set on it: the backup's dump reads them (ledger #1699).
fn hub_over(store: DurableStore, handle: Arc<Store>, dir: &Path) -> Arc<Kernel> {
    let dataset = backup::Dataset::new(&store, handle);
    Arc::new(compose_with(
        store,
        None,
        Vec::new(),
        Vec::new(),
        Some(Backups {
            settings: Arc::new(backup::Settings {
                dir: dir.to_path_buf(),
                keep: 5,
                every: Some(std::time::Duration::from_secs(86_400)),
                store_path: PathBuf::from("/nonexistent/live/store"),
                scripts: None,
                workspaces: None,
            }),
            jobs: None,
            next: Default::default(),
            dataset,
        }),
        None,
        None,
    ))
}

/// Twenty thousand quads in two named graphs: enough that the backup's dump cannot finish
/// inside a 1 ms budget on any machine CI runs on.
fn bulk_nquads() -> Vec<u8> {
    let mut out = String::new();
    for n in 0..20_000 {
        let graph = if n % 2 == 0 { "default" } else { "acme" };
        out.push_str(&format!(
            "<urn:item:{n}> <urn:ik:title> \"item {n}\" <urn:iki:ledger:graph:{graph}> .\n"
        ));
    }
    out.into_bytes()
}

/// ★ Ledger [#979](http://localhost:1060/l/default/item/979): since `ikigai-store` 0.2.8 every
/// SPARQL evaluation runs within a time budget, and a caller holding no budget grant gets the
/// store's BASE. The scheduled backup fires under exactly [`backup::JOB_SCOPES`] — scoped, not
/// root — and its whole-dataset query takes 15–25 s on the live dataset (RocksDB) against a
/// 5 s base, so a lock move without a grant would have refused every backup from then on.
///
/// The base is made small here (1 ms) instead of the dataset large, so the test is fast. The
/// first half is the reproduction: the job's scopes WITHOUT the grant are refused with the
/// typed `Timeout`, and nothing is written. The second is the fix: the same backup under
/// `JOB_SCOPES` — the list the registry fires under — completes and verifies.
#[test]
fn the_scheduled_backup_holds_a_budget_grant_and_completes_past_the_base() {
    let rotation = tempfile::tempdir().expect("tempdir");
    let (store, handle) = shared();
    let store = store.with_time_budget(
        ikigai_store::budget::TimeBudget::new(std::time::Duration::from_millis(1))
            // The refused run below goes on evaluating after its caller is answered (an
            // `ORDER BY` does not check the cancellation token), and the store refuses new
            // work while `max_overdue` runs are overdue — a quarter of the cores, which is
            // ONE on a CI runner. So the cap is lifted here, or the second backup would be
            // refused `Unavailable` for the first one's sake.
            .with_max_overdue(64),
    );
    let hub = hub_over(store, handle, rotation.path());
    issue(
        &hub,
        Verb::Sink,
        "urn:iki:store:load",
        &[
            ("content", &bulk_nquads()),
            ("format", b"application/n-quads"),
        ],
    );

    let without_grant: Vec<&str> = backup::JOB_SCOPES
        .iter()
        .copied()
        .filter(|scope| *scope != backup::JOB_BUDGET)
        .collect();
    assert_eq!(without_grant.len(), backup::JOB_SCOPES.len() - 1);
    let refused = block_on(hub.issue(
        Request::new(Verb::Source, Iri::parse(backup::BACKUP).unwrap()),
        &Capability::scoped(without_grant),
    ));
    match refused {
        Err(Error::Timeout(message)) => assert!(message.contains("time budget"), "{message}"),
        other => panic!("without the grant the backup must time out, got {other:?}"),
    }
    assert!(
        backup::archives(rotation.path()).is_empty(),
        "a refused backup writes no archive"
    );

    let report = block_on(hub.issue(
        Request::new(Verb::Source, Iri::parse(backup::BACKUP).unwrap()),
        &Capability::scoped(backup::JOB_SCOPES),
    ))
    .map(|repr| String::from_utf8_lossy(&repr.bytes).into_owned())
    .expect("under JOB_SCOPES the backup completes");
    assert!(report.contains("20000 quads in 2 graph(s)"), "{report}");
    assert_eq!(backup::archives(rotation.path()).len(), 1);
}

/// The backup under `capability`, from a hub over `store` writing into `rotation`.
fn backup_under(hub: &Kernel, capability: &Capability) -> Result<String, Error> {
    block_on(hub.issue(
        Request::new(Verb::Source, Iri::parse(backup::BACKUP).unwrap()),
        capability,
    ))
    .map(|repr| String::from_utf8_lossy(&repr.bytes).into_owned())
}

/// [`backup::JOB_SCOPES`] without the scopes `dropped` names.
fn job_scopes_without(dropped: &[&str]) -> Capability {
    let kept: Vec<&str> = backup::JOB_SCOPES
        .iter()
        .copied()
        .filter(|scope| !dropped.contains(scope))
        .collect();
    assert_eq!(kept.len(), backup::JOB_SCOPES.len() - dropped.len());
    Capability::scoped(kept)
}

/// ★ Ledger [#993](http://localhost:1060/l/default/item/993): since `ikigai-store` 0.2.9 every
/// SPARQL answer is bounded in SIZE, and a caller holding no `urn:cap:store:answer:*` grant gets
/// the store's BASE (100,000 rows, 16 MiB). The backup's answer is every quad in the dataset:
/// the live one's is 361,607 rows and 121,625,465 bytes, so under the time grant alone every
/// backup would have been refused on bytes from the lock move on.
///
/// The base is made small here (1,000 rows, 1 MiB) instead of the dataset large, so the test
/// is fast; `a_full_backup_of_a_live_sized_dataset_completes_at_the_stores_own_bounds` is the
/// same at the store's real bounds. Each half of the grant is proven necessary: without either
/// the backup is refused, by name, on the bound that grant lifts, and nothing is written. With
/// both — exactly `JOB_SCOPES`, the list the registry fires under — it completes.
#[test]
fn the_scheduled_backup_holds_both_answer_grants_and_completes_past_the_base() {
    use ikigai_store::budget::{AnswerBound, AnswerBudget};
    let rotation = tempfile::tempdir().expect("tempdir");
    let (store, handle) = shared();
    let store = store.with_answer_budget(AnswerBudget::new(
        AnswerBound::new(1_000, 1 << 20).expect("a valid base"),
    ));
    let hub = hub_over(store, handle, rotation.path());
    issue(
        &hub,
        Verb::Sink,
        "urn:iki:store:load",
        &[
            ("content", &bulk_nquads()),
            ("format", b"application/n-quads"),
        ],
    );

    let refused_on = |capability: &Capability, bound: &str| {
        match backup_under(&hub, capability) {
            Err(Error::InvalidArgument { name, detail }) => {
                assert_eq!(name, "query", "{detail}");
                assert!(
                    detail.contains(&format!("the answer exceeds {bound}")),
                    "refused on {bound}: {detail}"
                );
                assert!(detail.contains("refused, not truncated"), "{detail}");
            }
            other => panic!("refused on {bound}, got {other:?}"),
        }
        assert!(
            backup::archives(rotation.path()).is_empty(),
            "a refused backup writes no archive"
        );
    };
    // The reproduction: the job's scopes as they were through store 0.2.8.
    refused_on(
        &job_scopes_without(&[backup::JOB_ANSWER_ROWS, backup::JOB_ANSWER_BYTES]),
        "1000 rows",
    );
    // A row grant raises rows and nothing else: 20,000 quads of N-Quads are past 1 MiB.
    refused_on(
        &job_scopes_without(&[backup::JOB_ANSWER_BYTES]),
        "1048576 bytes",
    );
    // And a byte grant raises bytes and nothing else.
    refused_on(&job_scopes_without(&[backup::JOB_ANSWER_ROWS]), "1000 rows");

    let report = backup_under(&hub, &Capability::scoped(backup::JOB_SCOPES))
        .expect("under JOB_SCOPES the backup completes");
    assert!(report.contains("20000 quads in 2 graph(s)"), "{report}");
    assert_eq!(backup::archives(rotation.path()).len(), 1);
}

/// A dataset the live one's size and shape: 361,607 quads, almost all in one graph (the
/// browse graph) beside a ledger graph, with literals wide enough that the backup's answer is
/// past the store's 16 MiB base several times over, as the live one's 116 MiB is.
fn live_sized_nquads() -> Vec<u8> {
    let filler = "x".repeat(160);
    let mut out = String::with_capacity(361_607 * 260);
    for n in 0..361_607u32 {
        let graph = if n % 27 == 0 {
            "urn:iki:ledger:graph:default"
        } else {
            "urn:iki:browse:graph:default"
        };
        out.push_str(&format!(
            "<urn:item:{}> <urn:ik:p{}> \"{n} {filler}\" <{graph}> .\n",
            n / 8,
            n % 8
        ));
    }
    out.into_bytes()
}

/// ★ The backup of a live-sized dataset completes at the store's OWN bounds (ledger #993):
/// the default 100,000-row, 16 MiB base for a scoped caller, the 120 s time ceiling, and no
/// lowered base standing in for size. Under `JOB_SCOPES` without the answer grants the same
/// backup is refused on bytes.
///
/// Ignored because it is a measurement-sized run (two sorted whole-dataset answers, each past
/// 16 MiB, over an in-memory store): measured 2026-10-10 at 4.4 s in a release build and 38 s in a
/// debug one on an 18-core machine, which on a CI runner is minutes of a test binary that already
/// runs the fast proof above. Run it with
/// `cargo test --release --test backup -- --ignored a_full_backup`. The live archive's own run is
/// `examples/backup-cost.rs`, which restores a real archive into a scratch RocksDB store.
#[test]
#[ignore = "measurement-sized: run in release with --ignored"]
fn a_full_backup_of_a_live_sized_dataset_completes_at_the_stores_own_bounds() {
    let rotation = tempfile::tempdir().expect("tempdir");
    let (store, handle) = shared();
    let hub = hub_over(store, handle, rotation.path());
    issue(
        &hub,
        Verb::Sink,
        "urn:iki:store:load",
        &[
            ("content", &live_sized_nquads()),
            ("format", b"application/n-quads"),
        ],
    );
    match backup_under(
        &hub,
        &job_scopes_without(&[backup::JOB_ANSWER_ROWS, backup::JOB_ANSWER_BYTES]),
    ) {
        Err(Error::InvalidArgument { detail, .. }) => {
            assert!(
                detail.contains("the answer exceeds 16777216 bytes"),
                "{detail}"
            )
        }
        other => panic!("without the answer grants, refused on bytes; got {other:?}"),
    }
    let report = backup_under(&hub, &Capability::scoped(backup::JOB_SCOPES))
        .expect("under JOB_SCOPES a live-sized backup completes");
    assert!(report.contains("361607 quads in 2 graph(s)"), "{report}");
    assert_eq!(backup::archives(rotation.path()).len(), 1);
}

// ------------------------------------------------------------------ past the store's load cap

/// A dataset whose N-Quads are past `ikigai-store`'s default load cap
/// (`ikigai_store::limits::MAX_LOAD_BYTES`, 256 MiB) by a margin: 4,400 quads in three graphs,
/// each carrying the same 64 KiB literal, so the document is about 275 MiB while the store
/// holds the literal once and has only a few thousand quads to index. The cost is in bytes,
/// not quads, which is what keeps a restore past the cap cheap enough to run on every push.
fn past_the_load_cap_nquads() -> Vec<u8> {
    let filler = "x".repeat(64 * 1024);
    let mut out = String::with_capacity(4_400 * (64 * 1024 + 96));
    for n in 0..4_400u32 {
        let graph = match n % 3 {
            0 => "urn:iki:browse:graph:default",
            1 => "urn:iki:ledger:graph:default",
            _ => "urn:iki:ledger:graph:acme",
        };
        out.push_str(&format!(
            "<urn:item:{n}> <urn:ik:body> \"{filler}\" <{graph}> .\n"
        ));
    }
    let out = out.into_bytes();
    assert!(
        out.len() > ikigai_store::limits::MAX_LOAD_BYTES,
        "the fixture must be past the default load cap: {} bytes",
        out.len()
    );
    out
}

/// What [`past_the_load_cap_nquads`] restores to, per graph.
fn past_the_load_cap_counts() -> BTreeMap<String, u64> {
    BTreeMap::from([
        ("urn:iki:browse:graph:default".to_string(), 1467),
        ("urn:iki:ledger:graph:default".to_string(), 1467),
        ("urn:iki:ledger:graph:acme".to_string(), 1466),
    ])
}

/// ★ Ledger [#1664](http://localhost:1062/l/default/item/1664): a dump over 256 MiB of N-Quads
/// restores. The restore built its new store with the DEFAULT load cap (256 MiB) while it
/// gunzips up to `RESTORE_MAX_BYTES` (1 GiB), so a dump past 256 MiB was refused by
/// `urn:iki:store:load` at the last step: "this document is 288643292 bytes, and this store
/// loads none over 268435456". A backup that cannot be restored.
///
/// Plain N-Quads, not gzip, so this runs on every push: the document reaches the same load
/// door either way, and gzip in a debug build is most of the cost of the whole path (measured
/// 2026-10-15: the backup of this fixture, gzip included, took 39 s of the end-to-end test's
/// 58 s). The end-to-end path is the ignored test below.
#[test]
fn a_dump_past_the_stores_default_load_cap_restores() {
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    let into = tempfile::tempdir().expect("tempdir");
    let restored = into.path().join("store");
    let answer = issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", &past_the_load_cap_nquads()),
            ("into", restored.to_string_lossy().as_bytes()),
        ],
    );
    assert!(answer.contains("restored 4400 quads"), "{answer}");
    assert!(answer.contains("plain n-quads"), "{answer}");
    assert_eq!(counts_on_disk(&restored), past_the_load_cap_counts());
}

/// ★ Ledger [#3715](http://localhost:1062/l/default/item/3715): a gzip archive whose N-Quads are
/// past ikigai-core's default stream budget (`DEFAULT_STREAM_MEMORY`, 64 MiB) restores. The
/// restore has `urn:decompress:gzip` expand the whole archive into the run, and the run's byte
/// budget is the kernel's stream memory; gonk never raised it, so root got core's 64 MiB ceiling
/// and every backup past 64 MiB of N-Quads was refused by its own restore: "over budget ... at
/// least 67125248 needed". The hub's ceiling is the restore bound now
/// (`ikigai_gonk::STREAM_MEMORY_CEILING`).
///
/// 1,100 quads carrying one 64 KiB literal: about 70 MiB of N-Quads that gzip to well under
/// 1 MiB, so the archive is cheap and the expansion is what is measured.
#[test]
fn a_gzip_backup_past_the_default_stream_budget_restores() {
    use std::io::Write as _;
    let filler = "x".repeat(64 * 1024);
    let mut doc = String::with_capacity(1_100 * (64 * 1024 + 96));
    for n in 0..1_100u32 {
        let graph = if n % 2 == 0 {
            "urn:iki:ledger:graph:default"
        } else {
            "urn:iki:ledger:graph:acme"
        };
        doc.push_str(&format!(
            "<urn:item:{n}> <urn:ik:body> \"{filler}\" <{graph}> .\n"
        ));
    }
    assert!(
        doc.len() as u64 > ikigai_core::DEFAULT_STREAM_MEMORY,
        "the fixture must be past core's default stream budget: {} bytes",
        doc.len()
    );
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(doc.as_bytes()).expect("gzip");
    let archive = gz.finish().expect("gzip");
    drop(doc);

    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    let into = tempfile::tempdir().expect("tempdir");
    let restored = into.path().join("store");
    let answer = issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", &archive),
            ("into", restored.to_string_lossy().as_bytes()),
        ],
    );
    assert!(answer.contains("restored 1100 quads"), "{answer}");
    assert!(answer.contains("(gzip,"), "{answer}");
    assert_eq!(
        counts_on_disk(&restored),
        BTreeMap::from([
            ("urn:iki:ledger:graph:default".to_string(), 550),
            ("urn:iki:ledger:graph:acme".to_string(), 550),
        ])
    );
}

/// ★ Ledger [#1664](http://localhost:1062/l/default/item/1664), the whole path: a dataset that
/// grew past 256 MiB of N-Quads by many small writes, backed up through the scheduled job's own
/// resource, read back as its gzip archive and restored. The claim is about what a backup can
/// PRODUCE, so this is the proof that what it produces comes back; the test above is the same
/// load door, fast enough for CI.
///
/// Ignored because it is measurement-sized: 58 s in a debug build on an 18-core machine (39 s
/// of it the backup, gzip in debug). Run it with
/// `cargo test --release --test backup -- --ignored a_backup_past`.
#[test]
#[ignore = "measurement-sized: run in release with --ignored"]
fn a_backup_past_the_stores_default_load_cap_restores() {
    let doc = past_the_load_cap_nquads();
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    // Seeded in four loads, each under the live store's own default cap, the way a live
    // dataset grows past it: by many small writes, never one document this size.
    let lines: Vec<&[u8]> = doc.split_inclusive(|b| *b == b'\n').collect();
    for chunk in lines.chunks(1_100) {
        issue(
            &hub,
            Verb::Sink,
            "urn:iki:store:load",
            &[
                ("content", &chunk.concat()),
                ("format", b"application/n-quads"),
            ],
        );
    }
    drop(lines);
    drop(doc);
    let report = issue(&hub, Verb::Source, backup::BACKUP, &[]);
    assert!(report.contains("4400 quads in 3 graph(s)"), "{report}");

    let archive = newest_archive(&hub, backups.path());
    let into = tempfile::tempdir().expect("tempdir");
    let restored = into.path().join("store");
    let answer = issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", &archive),
            ("into", restored.to_string_lossy().as_bytes()),
        ],
    );
    assert!(answer.contains("restored 4400 quads"), "{answer}");
    assert!(answer.contains("(gzip,"), "{answer}");
    assert_eq!(counts_on_disk(&restored), past_the_load_cap_counts());
}

/// A sparse file exercises the production bound without allocating a 2 GiB buffer.
#[test]
fn archive_source_refuses_one_byte_over_its_stated_bound() {
    let dir = tempfile::tempdir().unwrap();
    let name = "gonk-store-2026-10-25T000000Z.nq.gz";
    std::fs::File::create(dir.path().join(name))
        .unwrap()
        .set_len(backup::ARCHIVE_MAX_BYTES + 1)
        .unwrap();
    let hub = hub(dir.path(), 5);
    let result = try_issue(
        &hub,
        Verb::Source,
        &format!("urn:iki:gonk:backup:archive:{name}"),
        &[],
    );
    assert!(
        matches!(result, Err(Error::OverBudget { .. })),
        "{result:?}"
    );
}

// ------------------------------------------------------------------ the download as a body

/// The archive's whole body, read through `urn:iki:gonk:backup:archive:{name}` as the kernel
/// hands it to a door ([`Kernel::issue_body`]), not collected by the test.
fn archive_body(kernel: &Kernel, name: &str) -> ikigai_core::Representation<ikigai_core::Body> {
    block_on(kernel.issue_body(
        Request::new(
            Verb::Source,
            Iri::parse(format!("urn:iki:gonk:backup:archive:{name}")).expect("an archive IRI"),
        ),
        &Capability::root(),
    ))
    .expect("the archive reads as a body")
}

/// Everything `stream` yields, in order; its error if it fails.
fn drain(stream: ikigai_core::ByteStream) -> Result<Vec<u8>, Error> {
    use futures::StreamExt as _;
    block_on(stream.fold(Ok(Vec::new()), |held, chunk| async move {
        let mut held = held?;
        held.extend_from_slice(&chunk?);
        Ok(held)
    }))
}

/// ★ Ledger [#2730](http://localhost:1062/l/default/item/2730): the download is answered over
/// the FILE, not read whole first. A sparse archive larger than the kernel's default stream
/// budget is answered at once, as a seekable body whose length is the file's, and a reader
/// opened near its end reads only what lies past the offset. Before #2730 the endpoint read
/// the whole file into one buffer before it answered (`Body::Bytes`), so the memory a download
/// held was the archive's size.
#[test]
fn the_archive_download_is_a_seekable_body_over_the_file_not_a_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let name = "gonk-store-2026-10-30T000000Z.nq.gz";
    let size = ikigai_core::DEFAULT_STREAM_MEMORY + 1;
    let file = std::fs::File::create(dir.path().join(name)).unwrap();
    file.set_len(size).unwrap();
    {
        use std::os::unix::fs::FileExt as _;
        file.write_at(b"tail", size - 4).unwrap();
    }
    let hub = hub(dir.path(), 5);
    let answer = archive_body(&hub, name);
    assert_eq!(answer.repr_type.media_type, "application/gzip");
    let ikigai_core::Body::Replay(replay) = &answer.bytes else {
        panic!(
            "the archive was buffered whole: {:?}",
            answer.bytes.len_hint()
        );
    };
    assert_eq!(replay.len_hint(), Some(size));
    let tail = replay
        .open_at(size - 6)
        .expect("the archive body is seekable");
    assert_eq!(drain(tail).unwrap(), b"\0\0tail");
}

/// ★ Ledger #2730: a byte range of the download is the same slice of the archive file, every
/// reader reads the same bytes, and the body's content id (its strong validator, what a door
/// answers `ETag` and `If-Range` with) is the archive's digest, the one the backup recorded
/// in its sidecar when it wrote the archive.
#[test]
fn a_byte_range_of_the_download_is_that_slice_of_the_archive_and_its_content_id_is_recorded() {
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    seed(&hub);
    issue(&hub, Verb::Source, backup::BACKUP, &[]);
    let newest = backup::archives(backups.path()).pop().expect("an archive");
    let on_disk = std::fs::read(backups.path().join(&newest.name)).unwrap();
    let id = ikigai_core::ContentId::of(&on_disk);
    let meta = newest.meta.expect("a sidecar");
    assert!(
        meta.contains(&format!("\"archive_content_id\":\"{id}\"")),
        "the sidecar records the archive's content id: {meta}"
    );

    let answer = archive_body(&hub, &newest.name);
    let ikigai_core::Body::Replay(replay) = &answer.bytes else {
        panic!("the archive was buffered whole");
    };
    assert_eq!(replay.len_hint(), Some(on_disk.len() as u64));
    assert_eq!(replay.validator(), Some(id));
    assert_eq!(drain(replay.open()).unwrap(), on_disk);
    assert_eq!(drain(replay.open()).unwrap(), on_disk, "read again");
    for offset in [0, 1, on_disk.len() / 2, on_disk.len() - 1, on_disk.len()] {
        let part = replay.open_at(offset as u64).expect("seekable");
        assert_eq!(
            drain(part).unwrap(),
            &on_disk[offset..],
            "from byte {offset}"
        );
    }
    // The buffered face reads the same bytes.
    assert_eq!(newest_archive(&hub, backups.path()), on_disk);
}

/// ★ Ledger #2730: an archive with no sidecar entry for its content id (one taken before
/// #2730, or a scripts archive) still states one: the digest of the file's own bytes.
#[test]
fn an_archive_without_a_recorded_content_id_states_the_digest_of_its_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let name = "gonk-store-2026-10-29T000000Z.nq.gz";
    let bytes: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
    std::fs::write(dir.path().join(name), &bytes).unwrap();
    std::fs::write(
        dir.path().join(format!("{name}{}", backup::META_SUFFIX)),
        b"{\"archive\":\"x\",\"archive_bytes\":200000}",
    )
    .unwrap();
    let hub = hub(dir.path(), 5);
    let answer = archive_body(&hub, name);
    let ikigai_core::Body::Replay(replay) = &answer.bytes else {
        panic!("the archive was buffered whole");
    };
    assert_eq!(replay.validator(), Some(ikigai_core::ContentId::of(&bytes)));
}

/// ★ Ledger #2730: a file changed under an open body ends its reader with `Conflict`, never a
/// short or mixed body: a resumed download must not splice two versions together.
#[test]
fn an_archive_changed_under_its_body_is_refused_not_spliced() {
    let dir = tempfile::tempdir().unwrap();
    let name = "gonk-store-2026-10-28T000000Z.nq.gz";
    std::fs::write(dir.path().join(name), vec![1u8; 100_000]).unwrap();
    let hub = hub(dir.path(), 5);
    let answer = archive_body(&hub, name);
    let ikigai_core::Body::Replay(replay) = &answer.bytes else {
        panic!("the archive was buffered whole");
    };
    std::fs::write(dir.path().join(name), vec![2u8; 100_001]).unwrap();
    let read = drain(replay.open_at(10).expect("seekable"));
    assert!(matches!(read, Err(Error::Conflict(_))), "{read:?}");
}

/// One HTTP/1.1 `GET` of `path` with `headers`: the status line and headers (lowercased),
/// and the body's bytes.
fn http_get(addr: std::net::SocketAddr, path: &str, headers: &str) -> (String, Vec<u8>) {
    use std::io::{Read as _, Write as _};
    let mut stream = std::net::TcpStream::connect(addr).expect("connect");
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: localhost\r\n{headers}Connection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let split = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a header block");
    let head = String::from_utf8_lossy(&response[..split]).to_ascii_lowercase();
    (head, response[split + 4..].to_vec())
}

/// ★ Ledger #2730, end to end: over ikigai-web's HTTP door, a caller that holds the backup
/// capability (the test hands the root capability to every request; gonk's own HTTP door
/// grants no backup token, and that does not change) can resume an interrupted download. The
/// whole download says `Accept-Ranges: bytes` and carries a strong `ETag` (the door's, from
/// the archive's content id); a `Range` with that `If-Range` is answered `206` with exactly
/// that slice of the archive file; an `If-Range` naming another version gets the whole
/// archive again, never a slice of a different file.
#[test]
fn an_http_range_of_the_download_is_answered_206_with_that_slice() {
    let backups = tempfile::tempdir().expect("tempdir");
    let hub = hub(backups.path(), 5);
    seed(&hub);
    issue(&hub, Verb::Source, backup::BACKUP, &[]);
    let name = backup::archives(backups.path()).pop().unwrap().name;
    let on_disk = std::fs::read(backups.path().join(&name)).unwrap();

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let cap: ikigai_web::CapFn = Arc::new(|_| Capability::root());
    std::thread::spawn(move || {
        runtime.block_on(ikigai_web::serve_with_listener(
            hub,
            cap,
            listener,
            ikigai_web::EdgeConfig::default(),
        ))
    });
    let path = format!("/iki/gonk/backup/archive/{name}");

    let (head, body) = http_get(addr, &path, "");
    assert!(head.starts_with("http/1.1 200"), "{head}");
    assert!(head.contains("accept-ranges: bytes"), "{head}");
    assert_eq!(body, on_disk);
    let etag = head
        .lines()
        .find_map(|line| line.strip_prefix("etag: "))
        .expect("a strong ETag")
        .to_string();
    assert!(!etag.starts_with("w/"), "{etag}");

    let (first, last) = (on_disk.len() / 3, on_disk.len() - 2);
    let (head, body) = http_get(
        addr,
        &path,
        &format!("Range: bytes={first}-{last}\r\nIf-Range: {etag}\r\n"),
    );
    assert!(head.starts_with("http/1.1 206"), "{head}");
    assert!(
        head.contains(&format!(
            "content-range: bytes {first}-{last}/{}",
            on_disk.len()
        )),
        "{head}"
    );
    assert_eq!(body, &on_disk[first..=last]);

    let (head, body) = http_get(
        addr,
        &path,
        &format!("Range: bytes={first}-\r\nIf-Range: \"another-version\"\r\n"),
    );
    assert!(head.starts_with("http/1.1 200"), "{head}");
    assert_eq!(body, on_disk);
}

/// ★ Ledger #2730: through the socket door (where the owner, who holds the backup capability,
/// downloads an archive) the body reaches the door as the hub's endpoint produced it: the
/// same seekable body over the file, not one the hub collected under its default stream
/// budget first. The sparse archive here is past that budget, so a collect would refuse it.
#[test]
fn the_socket_door_hands_the_archive_on_as_the_same_body() {
    let dir = tempfile::tempdir().unwrap();
    let name = "gonk-store-2026-10-27T000000Z.nq.gz";
    let size = ikigai_core::DEFAULT_STREAM_MEMORY + 1;
    std::fs::File::create(dir.path().join(name))
        .unwrap()
        .set_len(size)
        .unwrap();
    let door = doors::door_kernel(hub(dir.path(), 5));
    let answer = archive_body(&door, name);
    let ikigai_core::Body::Replay(replay) = &answer.bytes else {
        panic!("the door was handed a buffer");
    };
    assert_eq!(replay.len_hint(), Some(size));
    let tail = replay.open_at(size - 3).expect("seekable");
    assert_eq!(drain(tail).unwrap(), b"\0\0\0");
}

/// The scalable format is reachable under the same private capability boundary as the
/// single-file backup. Restoring never changes the live dataset, and status/startup phase
/// recognize chunked snapshots as successful backups.
#[test]
fn chunked_endpoints_restore_verify_report_status_and_rotate() {
    let rotation = tempfile::tempdir().unwrap();
    let hub = hub(rotation.path(), 1);
    seed(&hub);
    let report = issue(&hub, Verb::Source, backup::BACKUP_CHUNKS, &[]);
    let name = report
        .lines()
        .next()
        .unwrap()
        .strip_prefix("backup ")
        .unwrap();
    let status = issue(&hub, Verb::Source, backup::STATUS, &[]);
    assert!(status.contains(name), "{status}");
    assert!(!status.contains("NO BACKUP"), "{status}");
    let json: serde_json::Value = serde_json::from_str(&issue(
        &hub,
        Verb::Source,
        backup::STATUS,
        &[("as", b"application/json")],
    ))
    .unwrap();
    assert_eq!(json["newest"]["archive"], name);
    assert_eq!(json["newest"]["quads"], 7);
    assert!(json["newest"]["taken_at_ms"].as_u64().is_some());
    assert_eq!(json["newest"]["graphs"]["urn:iki:ledger:graph:default"], 2);
    assert!(backup::newest_taken_at_ms(rotation.path()).is_some());
    let scratch = tempfile::tempdir().unwrap();
    let into = scratch.path().join("restored");
    let restored = issue(
        &hub,
        Verb::Sink,
        backup::RESTORE_CHUNKS,
        &[
            ("content", name.as_bytes()),
            ("into", into.to_str().unwrap().as_bytes()),
        ],
    );
    assert!(restored.contains("restored 7 quads"), "{restored}");
    assert_eq!(counts_on_disk(&into), seeded_counts());
    assert!(
        try_issue(
            &hub,
            Verb::Sink,
            backup::RESTORE_CHUNKS,
            &[
                ("content", name.as_bytes()),
                ("into", into.to_str().unwrap().as_bytes()),
            ]
        )
        .is_err(),
        "a second restore would merge"
    );
    // A denied caller cannot create directories or read snapshot metadata.
    for (target, verb) in [
        (backup::BACKUP_CHUNKS, Verb::Source),
        (backup::RESTORE_CHUNKS, Verb::Sink),
    ] {
        assert!(matches!(
            block_on(hub.issue(
                Request::new(verb, Iri::parse(target).unwrap()),
                &Capability::scoped(Vec::<String>::new())
            )),
            Err(Error::Denied(_))
        ));
    }
    let second = issue(&hub, Verb::Source, backup::BACKUP_CHUNKS, &[]);
    assert_ne!(second.lines().next(), report.lines().next());
    assert!(
        !rotation.path().join(name).exists(),
        "keep=1 prunes the old chunked snapshot"
    );
    let newer = second
        .lines()
        .next()
        .unwrap()
        .strip_prefix("backup ")
        .unwrap();
    assert!(rotation.path().join(newer).is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&into).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(rotation.path().join(newer))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(rotation.path().join(newer).join("manifest.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

const WORKSPACE_ATOM: &[u8] = br#"{"label":"Test","layout":{"split":"row","children":[{"share":300,"pane":"dashboard"},{"share":700,"pane":"item"}]},"panes":{"dashboard":{"label":"Dashboard","content":"lens:gonk-dashboard:resource:urn:iki:ledger:default","emits":"item"},"item":{"label":"Item","content":"lens:gonk-item:resource:{item}","follows":"item"}},"selection":{"item":"urn:iki:ledger:default:item:1"}}"#;

#[test]
fn a_backup_restores_saved_workspaces() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("workspaces");
    let versions = ikigai_gonk::workspace_store::Versions::at(&root);
    let name = "urn:iki:ui:workspace:person:urn:person:alice:name:item";
    let atom = WORKSPACE_ATOM;
    let bob = "urn:iki:ui:workspace:person:urn:person:bob:name:item";
    for person in [name, bob] {
        versions
            .save(person, atom, chrono::Utc::now(), None)
            .unwrap();
        let second = String::from_utf8(atom.to_vec())
            .unwrap()
            .replace("Test", "Second");
        versions
            .save(person, second.as_bytes(), chrono::Utc::now(), None)
            .unwrap();
    }
    let hub = workspace_backup_hub(home.path());
    issue(&hub, Verb::Source, backup::BACKUP, &[]);
    let archive = newest_archive(&hub, &home.path().join("backups"));
    let target = tempfile::tempdir().unwrap();
    let store = target.path().join("store");
    issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", &archive),
            ("into", store.to_str().unwrap().as_bytes()),
        ],
    );
    let restored = ikigai_gonk::workspace_store::Versions::at(target.path().join("workspaces"));
    for person in [name, bob] {
        assert_eq!(
            restored.list(person).unwrap(),
            versions.list(person).unwrap()
        );
    }
    #[cfg(unix)]
    assert_eq!(
        workspace_tree(&root),
        workspace_tree(&target.path().join("workspaces"))
    );

    // The archive-by-name path must carry the same workspace tree as piped content.
    let by_name = tempfile::tempdir().unwrap();
    let by_name_store = by_name.path().join("store");
    let archive_name = backup::archives(&home.path().join("backups"))
        .pop()
        .unwrap()
        .name;
    issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("archive", archive_name.as_bytes()),
            ("into", by_name_store.to_str().unwrap().as_bytes()),
        ],
    );
    let by_name_versions =
        ikigai_gonk::workspace_store::Versions::at(by_name.path().join("workspaces"));
    for person in [name, bob] {
        assert_eq!(
            by_name_versions.list(person).unwrap(),
            versions.list(person).unwrap()
        );
    }
    #[cfg(unix)]
    assert_eq!(
        workspace_tree(&root),
        workspace_tree(&by_name.path().join("workspaces"))
    );

    // A differing version refuses before the store is published and leaves existing bytes alone.
    let conflict_home = tempfile::tempdir().unwrap();
    let conflict_versions =
        ikigai_gonk::workspace_store::Versions::at(conflict_home.path().join("workspaces"));
    let other = String::from_utf8(atom.to_vec())
        .unwrap()
        .replace("Test", "Different");
    conflict_versions
        .save(bob, other.as_bytes(), chrono::Utc::now(), None)
        .unwrap();
    // Alice sorts before Bob by digest, so a one-pass restore would write her files
    // before discovering Bob's conflict.
    #[cfg(unix)]
    let conflict_path = conflict_home.path().join("workspaces");
    #[cfg(unix)]
    let before_tree = workspace_tree(&conflict_path);
    let before = conflict_versions.list(bob).unwrap();
    let conflict_store = conflict_home.path().join("store");
    let error = try_issue(
        &hub,
        Verb::Sink,
        backup::RESTORE,
        &[
            ("content", &archive),
            ("into", conflict_store.to_str().unwrap().as_bytes()),
        ],
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("different version") && error.contains("empty data home"),
        "{error}"
    );
    assert!(!conflict_store.exists());
    assert_eq!(before, conflict_versions.list(bob).unwrap());
    assert!(conflict_versions.list(name).unwrap().is_empty());
    #[cfg(unix)]
    assert_eq!(before_tree, workspace_tree(&conflict_path));

    // The chunked fallback carries the same workspace tree.
    let report = issue(&hub, Verb::Source, "urn:iki:gonk:backup:chunks", &[]);
    let snapshot = report
        .lines()
        .next()
        .unwrap()
        .strip_prefix("backup ")
        .unwrap();
    let chunk_home = tempfile::tempdir().unwrap();
    let chunk_store = chunk_home.path().join("store");
    issue(
        &hub,
        Verb::Sink,
        "urn:iki:gonk:restore:chunks",
        &[
            ("content", snapshot.as_bytes()),
            ("into", chunk_store.to_str().unwrap().as_bytes()),
        ],
    );
    #[cfg(unix)]
    assert_eq!(
        workspace_tree(&root),
        workspace_tree(&chunk_home.path().join("workspaces"))
    );
    let conflict_chunk_store = conflict_home.path().join("chunk-store");
    let error = try_issue(
        &hub,
        Verb::Sink,
        "urn:iki:gonk:restore:chunks",
        &[
            ("content", snapshot.as_bytes()),
            ("into", conflict_chunk_store.to_str().unwrap().as_bytes()),
        ],
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("different version"), "{error}");
    assert!(!conflict_chunk_store.exists());
    assert_eq!(before, conflict_versions.list(bob).unwrap());
    assert!(conflict_versions.list(name).unwrap().is_empty());
    #[cfg(unix)]
    assert_eq!(before_tree, workspace_tree(&conflict_path));
    std::fs::write(
        home.path()
            .join("backups")
            .join(snapshot)
            .join("workspaces.json"),
        b"corrupt",
    )
    .unwrap();
    let corrupt_home = tempfile::tempdir().unwrap();
    let corrupt_store = corrupt_home.path().join("store");
    let error = try_issue(
        &hub,
        Verb::Sink,
        "urn:iki:gonk:restore:chunks",
        &[
            ("content", snapshot.as_bytes()),
            ("into", corrupt_store.to_str().unwrap().as_bytes()),
        ],
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("workspace archive digest mismatch"),
        "{error}"
    );
    assert!(!corrupt_store.exists());
}

#[cfg(unix)]
fn workspace_tree(root: &Path) -> std::collections::BTreeMap<PathBuf, (u32, Vec<u8>)> {
    use std::os::unix::fs::PermissionsExt;
    fn visit(
        root: &Path,
        path: &Path,
        out: &mut std::collections::BTreeMap<PathBuf, (u32, Vec<u8>)>,
    ) {
        let meta = std::fs::symlink_metadata(path).unwrap();
        let mode = meta.permissions().mode() & 0o777;
        let bytes = if meta.is_dir() {
            assert_eq!(mode, 0o700);
            for entry in std::fs::read_dir(path).unwrap() {
                visit(root, &entry.unwrap().path(), out);
            }
            Vec::new()
        } else {
            assert_eq!(mode, 0o600);
            std::fs::read(path).unwrap()
        };
        out.insert(
            path.strip_prefix(root).unwrap().to_path_buf(),
            (mode, bytes),
        );
    }
    let mut out = std::collections::BTreeMap::new();
    visit(root, root, &mut out);
    out
}

const LEGACY_CHUNKS: &str = "gonk-chunks-2026-12-06T214223Z-571";

#[test]
fn current_release_backup_without_workspaces_still_restores() {
    // The test subprocess captures real stderr even though the harness intercepts eprintln!.
    const CHILD: &str = "GONK_TEST_LEGACY_BACKUP_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "current_release_backup_without_workspaces_still_restores",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "{}\n{stderr}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert_eq!(
            stderr
                .matches("This backup held no workspaces; none were restored.")
                .count(),
            2,
            "{stderr}"
        );
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("backups");
    let chunk = dir.join(LEGACY_CHUNKS);
    std::fs::create_dir_all(&chunk).unwrap();
    macro_rules! fixture {
        ($name:literal) => {
            std::fs::write(
                chunk.join($name),
                include_bytes!(concat!(
                    "fixtures/gonk-chunks-2026-12-06T214223Z-571/",
                    $name
                )),
            )
            .unwrap();
        };
    }
    fixture!("manifest.json");
    fixture!("00000000.nq.gz");
    fixture!("00000001.nq.gz");
    fixture!("scripts.json.gz");
    let hub = workspace_backup_hub(home.path());
    for (endpoint, content) in [
        (
            backup::RESTORE,
            include_bytes!("fixtures/backup-before-workspaces.nq.gz").as_slice(),
        ),
        ("urn:iki:gonk:restore:chunks", LEGACY_CHUNKS.as_bytes()),
    ] {
        // Legacy backups can still be drilled beside the live store since they don't write workspaces.
        let store = home.path().join(if endpoint == backup::RESTORE {
            "restored-file"
        } else {
            "restored-chunks"
        });
        let answer = issue(
            &hub,
            Verb::Sink,
            endpoint,
            &[
                ("content", content),
                ("into", store.to_str().unwrap().as_bytes()),
            ],
        );
        assert!(answer.contains("held no workspaces"), "{answer}");
        assert!(!home.path().join("workspaces").exists());
        assert_eq!(
            counts_on_disk(&store),
            BTreeMap::from([(String::new(), 1), ("urn:fixture:graph".into(), 1),])
        );
    }
}

fn workspace_backup_hub(home: &Path) -> Kernel {
    let (store, dataset) = shared_dataset();
    let backups = home.join("backups");
    compose_serving_with_space(
        store,
        None,
        Vec::new(),
        Vec::new(),
        Some(Backups {
            settings: Arc::new(backup::Settings {
                dir: backups,
                keep: 5,
                every: None,
                store_path: home.join("store"),
                scripts: None,
                workspaces: Some(home.join("workspaces")),
            }),
            jobs: None,
            next: Default::default(),
            dataset,
        }),
        None,
        None,
        None,
    )
    .0
}

#[test]
fn large_workspace_tree_round_trips_in_both_formats() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("workspaces");
    let versions = root.join("a".repeat(64)).join("b".repeat(64));
    std::fs::create_dir_all(&versions).unwrap();
    for i in 1..=300 {
        std::fs::write(versions.join(format!("{i}.json")), vec![i as u8; 60_000]).unwrap();
    }
    let backups = home.path().join("backups");
    let hub = workspace_backup_hub(home.path());
    issue(&hub, Verb::Source, backup::BACKUP, &[]);
    let archive = newest_archive(&hub, &backups);
    let chunk_report = issue(&hub, Verb::Source, "urn:iki:gonk:backup:chunks", &[]);
    let snapshot = chunk_report
        .lines()
        .next()
        .unwrap()
        .strip_prefix("backup ")
        .unwrap();
    for (endpoint, content) in [
        (backup::RESTORE, archive.as_slice()),
        ("urn:iki:gonk:restore:chunks", snapshot.as_bytes()),
    ] {
        let target = tempfile::tempdir().unwrap();
        let store = target.path().join("store");
        issue(
            &hub,
            Verb::Sink,
            endpoint,
            &[
                ("content", content),
                ("into", store.to_str().unwrap().as_bytes()),
            ],
        );
        let restored = target
            .path()
            .join("workspaces")
            .join("a".repeat(64))
            .join("b".repeat(64));
        assert_eq!(std::fs::read_dir(&restored).unwrap().count(), 300);
        for i in 1..=300 {
            let file = format!("{i}.json");
            assert_eq!(
                std::fs::read(restored.join(&file)).unwrap(),
                std::fs::read(versions.join(file)).unwrap()
            );
        }
    }
}

#[test]
fn workspace_tree_skips_strays_in_both_formats() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("workspaces");
    let person = root.join("a".repeat(64));
    let workspace = person.join("b".repeat(64));
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::create_dir(root.join("lost+found")).unwrap();
    for dir in [&root, &person, &workspace] {
        std::fs::write(dir.join(".DS_Store"), b"stray").unwrap();
    }
    std::fs::write(workspace.join("1.json"), b"saved").unwrap();
    let hub = workspace_backup_hub(home.path());
    for endpoint in [backup::BACKUP, "urn:iki:gonk:backup:chunks"] {
        let report = issue(&hub, Verb::Source, endpoint, &[]);
        assert!(
            report.contains("1 version(s) for 1 person, 4 entries left out"),
            "{report}"
        );
        let status = issue(&hub, Verb::Source, backup::STATUS, &[]);
        let archive = report
            .lines()
            .next()
            .unwrap()
            .strip_prefix("backup ")
            .unwrap();
        assert!(status.contains(&format!("newest    {archive}")), "{status}");
        assert!(
            status.contains("1 version(s) for 1 person, 4 entries left out"),
            "{status}"
        );
    }
}

#[test]
fn oversized_workspace_version_refuses_the_single_file_backup_by_name() {
    let home = tempfile::tempdir().unwrap();
    let person = "a".repeat(64);
    let workspace = "b".repeat(64);
    let versions = home
        .path()
        .join("workspaces")
        .join(&person)
        .join(&workspace);
    std::fs::create_dir_all(&versions).unwrap();
    std::fs::File::create(versions.join("17.json"))
        .unwrap()
        .set_len(13 << 20)
        .unwrap();
    let hub = workspace_backup_hub(home.path());
    let error = try_issue(&hub, Verb::Source, backup::BACKUP, &[])
        .unwrap_err()
        .to_string();
    assert!(
        error.contains(&format!("{person}/{workspace}/17.json"))
            && error.contains("use urn:iki:gonk:backup:chunks"),
        "{error}"
    );
    assert!(!home.path().join("backups").exists());
}

#[cfg(unix)]
#[test]
fn expected_workspace_symlinks_are_refused_in_both_backup_formats() {
    use std::os::unix::fs::symlink;

    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("workspaces");
    let outside = home.path().join("other");
    std::fs::create_dir(&outside).unwrap();
    symlink(&outside, &root).unwrap();
    // The save API accepts a symlinked workspace root. Backup deliberately does not.
    let versions = ikigai_gonk::workspace_store::Versions::at(&root);
    versions
        .save(
            "urn:iki:ui:workspace:person:urn:person:alice:name:item",
            WORKSPACE_ATOM,
            chrono::Utc::now(),
            None,
        )
        .unwrap();
    let hub = workspace_backup_hub(home.path());
    let refuses = |path: &Path| {
        for endpoint in [backup::BACKUP, "urn:iki:gonk:backup:chunks"] {
            let error = try_issue(&hub, Verb::Source, endpoint, &[])
                .unwrap_err()
                .to_string();
            assert!(
                error.contains(path.to_str().unwrap()) && error.contains("symlink"),
                "{error}"
            );
        }
    };
    refuses(&root);

    std::fs::remove_file(&root).unwrap();
    std::fs::create_dir(&root).unwrap();
    let person = root.join("a".repeat(64));
    symlink(&outside, &person).unwrap();
    refuses(&person);

    std::fs::remove_file(&person).unwrap();
    let workspace = person.join("b".repeat(64));
    std::fs::create_dir_all(&workspace).unwrap();
    let version = workspace.join("1.json");
    let secret = outside.join("not-a-version");
    std::fs::write(&secret, b"must not read this into an archive").unwrap();
    symlink(&secret, &version).unwrap();
    refuses(&version);
}

#[cfg(unix)]
#[test]
fn workspace_restore_requires_an_explicit_target_beside_live_store_and_keeps_modes() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("workspaces");
    let partial = PathBuf::from("a".repeat(64)).join("b".repeat(64));
    let source = root.join(&partial);
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(source.join("1.json"), b"saved").unwrap();
    let hub = workspace_backup_hub(home.path());
    issue(&hub, Verb::Source, backup::BACKUP, &[]);
    let archive = newest_archive(&hub, &home.path().join("backups"));
    let chunk_report = issue(&hub, Verb::Source, "urn:iki:gonk:backup:chunks", &[]);
    let chunks = chunk_report
        .lines()
        .next()
        .unwrap()
        .strip_prefix("backup ")
        .unwrap();
    // Use a path through an alias, not the literal configured location.
    let alias = home.path().join("alias");
    symlink(home.path(), &alias).unwrap();
    std::fs::remove_file(source.join("1.json")).unwrap();
    for (index, (endpoint, content)) in [
        (backup::RESTORE, archive.as_slice()),
        ("urn:iki:gonk:restore:chunks", chunks.as_bytes()),
    ]
    .into_iter()
    .enumerate()
    {
        let store = alias.join(format!("restore-{index}"));
        let args = [
            ("content", content),
            ("into", store.to_str().unwrap().as_bytes()),
        ];
        let error = try_issue(&hub, Verb::Sink, endpoint, &args)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("workspaces-into") && error.contains("live"),
            "{error}"
        );
        assert!(!store.exists());
        assert!(!source.join("1.json").exists());

        let mut args = args.to_vec();
        args.push(("workspaces-into", b""));
        let error = try_issue(&hub, Verb::Sink, endpoint, &args)
            .unwrap_err()
            .to_string();
        assert!(error.contains("workspaces-into"), "{error}");
        assert!(!store.exists());

        let linked = home.path().join(format!("linked-{index}"));
        symlink(&root, &linked).unwrap();
        let trailing_slash = format!("{}/", linked.display());
        args[2].1 = trailing_slash.as_bytes();
        let error = try_issue(&hub, Verb::Sink, endpoint, &args)
            .unwrap_err()
            .to_string();
        assert!(error.contains("not a real directory"), "{error}");
        assert!(!store.exists());
        assert!(!source.join("1.json").exists());

        let recovery = home.path().join(format!("recovered-{index}"));
        std::fs::create_dir(&recovery).unwrap();
        std::fs::set_permissions(&recovery, std::fs::Permissions::from_mode(0o755)).unwrap();
        args[2].1 = recovery.to_str().unwrap().as_bytes();
        let answer = issue(&hub, Verb::Sink, endpoint, &args);
        assert!(answer.contains("wrote 1 version(s), kept 0"), "{answer}");
        let version = recovery.join(&partial).join("1.json");
        assert_eq!(std::fs::read(&version).unwrap(), b"saved");
        assert!(!source.join("1.json").exists());
        assert_eq!(
            std::fs::metadata(&recovery).unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(
            std::fs::metadata(version.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(&version).unwrap().permissions().mode() & 0o777,
            0o600
        );

        std::fs::set_permissions(&version, std::fs::Permissions::from_mode(0o640)).unwrap();
        std::fs::remove_dir_all(&store).unwrap();
        let answer = issue(&hub, Verb::Sink, endpoint, &args);
        assert!(answer.contains("wrote 0 version(s), kept 1"), "{answer}");
        assert_eq!(
            std::fs::metadata(&version).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }
}

#[test]
fn chunked_backup_without_versions_has_the_legacy_manifest_shape() {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LegacyManifest {
        format: String,
        taken_at_ms: u64,
        pieces: Vec<serde_json::Value>,
        graphs: BTreeMap<String, u64>,
        scripts_sha256: Option<String>,
    }

    for make_root in [false, true] {
        let home = tempfile::tempdir().unwrap();
        if make_root {
            let root = home.path().join("workspaces");
            std::fs::create_dir(&root).unwrap();
            std::fs::write(root.join(".DS_Store"), b"stray").unwrap();
        }
        let hub = workspace_backup_hub(home.path());
        let report = issue(&hub, Verb::Source, "urn:iki:gonk:backup:chunks", &[]);
        let name = report
            .lines()
            .next()
            .unwrap()
            .strip_prefix("backup ")
            .unwrap();
        let snapshot = home.path().join("backups").join(name);
        let manifest: LegacyManifest =
            serde_json::from_slice(&std::fs::read(snapshot.join("manifest.json")).unwrap())
                .unwrap();
        assert_eq!(manifest.format, "gonk-chunks/1");
        assert!(manifest.taken_at_ms > 0);
        assert!(manifest.pieces.is_empty() && manifest.graphs.is_empty());
        assert!(manifest.scripts_sha256.is_none());
        assert!(!snapshot.join("workspaces.json").exists());
    }
}
