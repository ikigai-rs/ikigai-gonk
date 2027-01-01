//! Backup and restore — the one export door this dataset has, and the only one it can
//! have.
//!
//! # Why this is a gonk capability and not an ops script
//!
//! RocksDB permits one writer per directory, so on a machine that runs gonk, gonk holds
//! `~/.ikigai/store` and nothing else may open it ([`crate::compose`]'s decision of record).
//! Two consequences, and together they decide the whole design:
//!
//! - **No second process can export the dataset.** There is no `ikigai -c 'source
//!   urn:iki:store:…'` that opens the files; there is only this process.
//! - **`cp -r` of the live directory is a torn snapshot.** SST files and the write-ahead
//!   log mutate under the copy, and the result may not open, or may open and be quietly
//!   short.
//!
//! So the export has to be a face this server offers, and it is [`BACKUP`].
//!
//! # ⚠ The format is N-Quads, and the easy mistake is Turtle
//!
//! **CONSTRUCT returns TRIPLES.** This dataset is partitioned by named graph — a graph per
//! named ledger, its graveyard beside it, `ikigai-browse`'s own graphs, the reserved set —
//! and that partition is what every per-graph capability
//! ([`crate::grants`]) is written against. A backup serialized as Turtle or N-Triples
//! collapses every graph into one: the quad count still matches, every triple round-trips,
//! and the restored dataset has every tenant's statements in the default graph with the
//! tenancy boundary gone. Nothing in a count would tell you.
//!
//! Measured 2026-09-16 on this machine: one named graph,
//! `urn:iki:ledger:graph:default`, holding all 2850 quads, and a default graph holding
//! zero — so today's data would survive a Turtle dump by luck. The format does not depend
//! on today's data shape.
//!
//! # ★ The dump is the engine's own words, and it is STREAMED
//!
//! A backup reads every quad of every graph from ONE snapshot of the store (oxigraph's own
//! `Store::iter`, through the handle a [`Dataset`] holds) and writes each with **oxigraph's own
//! N-Quads serializer** straight into a gzip encoder, hashing and counting the N-Quads as they
//! pass (ledger [#1699](http://localhost:1062/l/default/item/1699)). It is never string
//! surgery: this dataset holds ledger item bodies with newlines, quotation marks and trailing
//! periods in them, and a hand-rolled `?s ?p ?o .` writer corrupts exactly those rows, in the
//! one file nobody reads until the day they need it.
//!
//! ★ Until #1699 it was `urn:iki:store:select` over `{ GRAPH ?g { ?s ?p ?o } } UNION
//! { ?s ?p ?o } ORDER BY ?g ?s ?p ?o`: the store sorted the whole dataset and held the answer
//! as SPARQL JSON (121 MB at 361,607 quads), and the backup held the N-Quads it parsed out of
//! that and a copy of them for `urn:compress:gzip` beside it. Now what is held is the
//! compressed archive and one quad at a time; `examples/backup-memory.rs` measures it.
//!
//! The order is the store's own index order, a function of the dataset's contents on RocksDB,
//! so an unchanged dataset still dumps to identical bytes; the gzip header and level are the
//! ones `urn:compress:gzip` writes (`GZIP_LEVEL`), so identical bytes still compress to an
//! identical archive and "the data has not changed since the last backup" stays a digest
//! comparison. ⚠ It is not the sorted order of the backups before #1699, so the first backup
//! after that change is not "identical to the previous" even over unchanged data.
//!
//! # Capability posture — the two most dangerous grants in the system
//!
//! - **A backup reads EVERY graph**, which is exactly the authority the per-graph boundary
//!   exists to avoid handing out. [`BACKUP`] therefore declares `urn:cap:store:read` (the
//!   broad token) *and* [`CAP_BACKUP`], which names the second authority it exercises and
//!   `urn:cap:store:read` does not: writing into and pruning gonk's backup directory.
//! - **A restore writes EVERY graph.** [`RESTORE`] declares [`CAP_RESTORE`].
//! - **Neither is reachable from the HTTP door, and that is structural rather than
//!   careful.** The HTTP door's capability is exactly the per-ledger token list
//!   [`crate::grants::grants_for_all`] computes, plus a signed-in passkey's grant; none of
//!   those lists can contain any of these three tokens, because
//!   [`crate::quic::check_grants`] refuses a `grants.json` that names one. So the
//!   privileged half of this feature lives behind the owner-only socket — its own door, not
//!   a flag on the public one — and `tests/doors.rs` proves the public door still cannot
//!   reach even `urn:iki:store:info`.
//!
//! # A backup you have not restored is not a backup
//!
//! [`RESTORE`] is the verifier as well as the restore path. It loads an archive into a
//! **new** store directory and compares the graph set and the per-graph quad counts of the
//! restored dataset against the archive it was built from — not just a total, because a
//! total is exactly the number the Turtle trap preserves. `tests/backup.rs` runs it against
//! the real stopgap archive the hub took before this feature existed.
//!
//! # A merge is not a restore
//!
//! Loading a backup into a non-empty store yields a UNION: deleted items come back, and the
//! result can never be the state that was backed up. So [`RESTORE`] **refuses** a target
//! that already holds quads, and refuses the live store outright. What it produces is a
//! complete store directory beside the live one; swapping them is an operator's act, with
//! the server stopped, which is the one moment when the destructive step is visible.
//!
//! # The scripts are in the backup too (ledger [#1175](http://localhost:1060/l/default/item/1175))
//!
//! `urn:script:*`'s atoms are not in the dataset: they are plain files in the scripts directory
//! (`gonk.script.dir`, `~/.ikigai/scripts`, [`crate::script::Scripts::open`] says why). So each
//! backup takes TWO archives under one stamp — `gonk-store-<stamp>.nq.gz` and
//! `gonk-scripts-<stamp>.json.gz`, every file of that directory's layout (`<name>/head.json`,
//! `<name>/versions/<sha256>.json`, `<name>/runs/<id>.json`) as one JSON document — and one
//! sidecar describing both. They rotate, are read out and are pruned together.
//! [`RESTORE_SCRIPTS`] is that archive's restore AND its verifier, as [`RESTORE`] is the store's:
//! it writes the files into a NEW directory and then reads every one back through
//! `ikigai-script`'s own `DirBackend`, which checks each version against the digest it is named
//! by — so a snapshot whose head points at a version it does not hold, or whose bytes were
//! altered, does not verify.
//!
//! # ★ The schedule is untrustworthy without [`STATUS`]
//!
//! gonk sits inside the accepted heartbeat-coverage gap, and a scheduled job that HANGS
//! reads STALE forever and never reads FAILING. At a 24-hour cadence a wedged backup is
//! invisible for a day at best and permanently at worst. [`STATUS`] is what makes the
//! schedule worth having: it answers from BOTH sides — the newest archive actually on disk
//! with its counts and digests, and the live timer's own health (`runs`, time since the
//! last run, time since the last SUCCESS, failures in a row). A job that has not fired
//! shows as a growing `since_last`; a job that fires and fails shows as
//! `failures_in_a_row`. Neither reads as "fine".

mod chunked;
mod export;
pub mod rehearse;
pub use chunked::{BACKUP_CHUNKS, RESTORE_CHUNKS};
pub use export::{
    ExportLimits, DEFAULT_EXPORTS_PER_CALLER, DEFAULT_EXPORT_IDLE, DEFAULT_EXPORT_TOTAL,
    EXPORT_GRAPH, EXPORT_IDLE_KEY, EXPORT_PER_CALLER_KEY, EXPORT_TOTAL_KEY,
};

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::headroom::Measurement;

use async_trait::async_trait;
use ikigai_core::{
    ArgRef, ArgSpec, Body, ByteStream, Bytes, Capability, ContentHasher, ContentId, Description,
    Endpoint, EndpointSpace, Error, Exact, InputGroup, Invocation, Iri, Kernel, Replay, ReprType,
    Representation, Request, Result, UriTemplate, Verb,
};
use ikigai_time::JobRegistry;
use oxigraph::io::{RdfFormat, RdfParser, RdfSerializer};
use oxigraph::model::{GraphName, Quad, Term};
use oxigraph::sparql::results::{
    QueryResultsFormat, QueryResultsParser, ReaderQueryResultsParserOutput,
};
use sha2::{Digest, Sha256};

/// Take a backup, read [`STATUS`], and read an archive back out.
///
/// One token for all three reads of the family, deliberately: the status readout names
/// every graph in the dataset with its size, which is the tenancy map. A caller who may
/// not read the graphs has no business reading their shape either.
pub const CAP_BACKUP: &str = "urn:cap:gonk:backup";

/// Load an archive into a new store directory.
pub const CAP_RESTORE: &str = "urn:cap:gonk:restore";

/// `ikigai-store`'s whole-dataset read token. Spelled through the crate rather than
/// transcribed, because a grant file elsewhere has to match it exactly.
pub fn cap_store_read() -> &'static str {
    ikigai_store::CAP_READ
}

/// Take a backup now: `Source urn:iki:gonk:backup`.
pub const BACKUP: &str = "urn:iki:gonk:backup";

/// The last successful backup, and the timer's health: `Source urn:iki:gonk:backup:status`.
pub const STATUS: &str = "urn:iki:gonk:backup:status";

/// One archive's bytes, by file name: `Source urn:iki:gonk:backup:archive:{name}`.
pub const ARCHIVE: &str = "urn:iki:gonk:backup:archive:{name}";

/// Load an archive into a new store: `Sink urn:iki:gonk:restore into=<dir>`.
pub const RESTORE: &str = "urn:iki:gonk:restore";

/// Write a scripts archive into a new directory, and verify it:
/// `Sink urn:iki:gonk:restore:scripts into=<dir>`.
pub const RESTORE_SCRIPTS: &str = "urn:iki:gonk:restore:scripts";

/// Every scope the scheduled backup job fires under — and nothing else.
///
/// ★ This is why the timer is a private [`JobRegistry`] rather than a bound
/// `urn:time:schedule`. A registry fires under ONE capability, whatever target it is given;
/// binding the control plane would mean any caller who could reach `urn:time:schedule`
/// could have this server issue any request under this list. The list is narrow, but the
/// principle is that the target set is fixed at startup by this server, not chosen at call
/// time by a caller.
///
/// It also holds the store's host reserve ([`crate::budget::STORE_RESERVE`], ledger
/// [#1598](http://localhost:1062/l/default/item/1598)): the job names no principal, so from the
/// store release after 0.2.23 it would otherwise share ONE per-caller share with every anonymous
/// request, and one anonymous runaway query would refuse it.
pub const JOB_SCOPES: [&str; 6] = [
    CAP_BACKUP,
    ikigai_store::CAP_READ,
    JOB_BUDGET,
    JOB_ANSWER_ROWS,
    JOB_ANSWER_BYTES,
    crate::budget::STORE_RESERVE,
];

/// How long the scheduled backup's dump may run, in milliseconds: **120 s**, which is also
/// `ikigai-store`'s ceiling (ledger [#979](http://localhost:1060/l/default/item/979)). Since
/// ledger #1699 the dump reads the store directly and applies the store's own rule to the grant
/// ([`Dataset`]): the caller's largest `urn:cap:store:budget:<ms>`, never below the store's base
/// and never above its ceiling. The measurements below are of the sorted SPARQL query it
/// replaced, which is why the grant is this generous.
///
/// ★ Since store 0.2.8 every SPARQL evaluation runs within a time budget, and a capability
/// with no `urn:cap:store:budget:<ms>` grant gets the store's 5 s BASE. The job fires under
/// [`JOB_SCOPES`] — scoped, not root — so without this grant it got 5 s, and its query (every
/// quad, sorted, as SPARQL JSON) does not fit: measured 2026-10-09 on a RocksDB store restored
/// from the live dataset's archive (361,607 quads; `examples/backup-cost.rs`, release build),
/// a whole backup took 14.7–15.4 s on a quiet machine and 27 s beside three runaway
/// evaluations, and the store arc measured the query alone at 24.6 s. Without the grant every
/// run was refused at 5.0 s with a typed `Timeout`.
///
/// Why 120 s and not a tighter multiple: the dataset grows (almost all of it is the browse
/// graph, which grows with every explained file), the backup is the only export this dataset
/// has, and a refused backup is a silent loss of the one guarantee it exists for — while a
/// slow one costs a core for two minutes once a day. The store clamps every grant to its
/// ceiling, so asking for more would buy nothing; this is the most a scoped caller can hold,
/// about five times the slowest measured run.
pub const JOB_BUDGET_MS: u64 = 120_000;

/// The store's budget grant for [`JOB_BUDGET_MS`]:
/// `ikigai_store::budget::cap_budget(JOB_BUDGET_MS)`, spelled as a literal because a `const`
/// cannot call it (a unit test pins that the two agree).
pub const JOB_BUDGET: &str = "urn:cap:store:budget:120000";

/// How many rows the scheduled backup's answer may hold: **10,000,000**, `ikigai-store`'s
/// ceiling (ledger [#993](http://localhost:1060/l/default/item/993)). Since ledger #1699 a row
/// is a quad of the dump and the bytes are its N-Quads (no longer SPARQL JSON), counted as they
/// are written and refused, never truncated, at the bound the store would set for the caller
/// ([`Dataset`]). The history below is of the SPARQL answer the dump replaced.
///
/// ★ Since store 0.2.9 every SPARQL answer is bounded in SIZE as well as time, and a
/// capability with no `urn:cap:store:answer:*` grant gets the store's BASE: 100,000 rows and
/// 16 MiB. The backup's answer is one row per quad of the WHOLE dataset, as SPARQL JSON:
/// measured 2026-10-10 on a RocksDB store restored from the 2026-10-09 archive (361,607 quads;
/// `examples/backup-cost.rs`, release build), it is refused on BYTES after 13.9–23.4 s under the
/// time grant alone — the `ORDER BY` materializes every row before the first is written, so
/// the refusal costs the whole sort — and the store arc measured the same answer at 121,625,465
/// bytes (ledger #970). Over the row bound too: the dataset is 3.6 times it.
///
/// Why the ceilings and not a measured multiple, for [`JOB_BUDGET_MS`]'s reason: the dataset
/// grows, the backup is the only export this dataset has, and a refused backup is a silent loss
/// of the one guarantee it exists for. The store clamps every grant to its ceiling, so asking
/// for more would buy nothing. ⚠ The byte ceiling (1 GiB) is about nine times today's answer, so
/// it is the first of the three bounds a growing dataset will reach; the backup's status
/// readout names the archive's N-Quads size, which is about two thirds of the answer's.
pub const JOB_ANSWER_ROWS_MAX: u64 = 10_000_000;

/// How many serialized bytes the scheduled backup's answer may hold: **1 GiB**,
/// `ikigai-store`'s ceiling. See [`JOB_ANSWER_ROWS_MAX`]: a row grant raises rows and nothing
/// else, so a backup holding only it is still refused on bytes, and the job needs both.
pub const JOB_ANSWER_BYTES_MAX: u64 = 1 << 30;

/// The store's row grant for [`JOB_ANSWER_ROWS_MAX`]:
/// `ikigai_store::budget::cap_answer(JOB_ANSWER_ROWS_MAX)`, spelled as a literal for the reason
/// [`JOB_BUDGET`] is (a unit test pins that the two agree).
pub const JOB_ANSWER_ROWS: &str = "urn:cap:store:answer:10000000";

/// The store's byte grant for [`JOB_ANSWER_BYTES_MAX`]:
/// `ikigai_store::budget::cap_answer_bytes(JOB_ANSWER_BYTES_MAX)`, spelled as a literal for the
/// reason [`JOB_BUDGET`] is (a unit test pins that the two agree).
pub const JOB_ANSWER_BYTES: &str = "urn:cap:store:answer:bytes:1073741824";

const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";
const N_QUADS: &str = "application/n-quads";
const GZIP: &str = "application/gzip";
const JSON: &str = "application/json";

/// The archive suffix: plain N-Quads, gzipped.
pub const ARCHIVE_SUFFIX: &str = ".nq.gz";
/// The sidecar suffix, carrying one archive's counts and digests.
pub const META_SUFFIX: &str = ".meta.json";

/// The scripts archive's name: `gonk-scripts-<stamp>.json.gz`, the stamp of the store archive
/// it was taken with.
pub const SCRIPTS_PREFIX: &str = "gonk-scripts-";
/// The scripts archive's suffix: one JSON document, gzipped.
pub const SCRIPTS_SUFFIX: &str = ".json.gz";
/// What a scripts archive's document says it is, under `format`.
pub const SCRIPTS_FORMAT: &str = "gonk-scripts/1";

/// The most bytes of N-Quads a restore takes: **1 GiB**. It is the ceiling handed to
/// `urn:decompress:gzip` (`ikigai-compress`'s own maximum, `MAX_BYTES_CEILING`), AND the load
/// cap of the store a restore builds, so one number bounds both halves (ledger
/// [#1664](http://localhost:1062/l/default/item/1664)).
///
/// ⚠ The second half is the one that was missing. The restored store used to open with
/// `ikigai-store`'s DEFAULT load cap, 256 MiB (`ikigai_store::limits::MAX_LOAD_BYTES`), so an
/// archive past 256 MiB of N-Quads gunzipped cleanly and was then refused by
/// `urn:iki:store:load`: a backup that could not be restored. Nothing failed at backup time,
/// which is when it could have been noticed.
///
/// ★ Why 1 GiB covers every archive a backup can write: since ledger #1699 the backup's byte
/// bound is on the N-Quads themselves, at most [`JOB_ANSWER_BYTES_MAX`] (1 GiB), so every dump
/// the backup writes is one this restore takes IN SIZE. ⚠ Not through the pipe: an archive past
/// [`PIPE_MAX_BYTES`] (64 MiB, the wire frame) cannot cross a connection as one answer, so it
/// restores BY NAME (`archive=<name>`, ledger #4832), which `tests/restore_by_name_4832.rs`
/// proves over a real socket for an archive past the frame. (Before, it bounded the SPARQL JSON answer, and
/// a quad's N-Quads line is always shorter than its JSON row.)
/// The two assertions below are checked at COMPILE time: raising the backup's bound past this
/// one, or a decompressor whose ceiling moved, is a build that fails rather than a backup that
/// cannot be restored.
///
/// ⚠ The bound REFUSES rather than truncates, which is the property that matters: a
/// truncated restore would load cleanly and be short, and the per-graph comparison below
/// would be the only thing that noticed.
pub(crate) const RESTORE_MAX_BYTES: u64 = 1024 * 1024 * 1024;

/// Maximum encoded archive size read or copied: **2 GiB**. This leaves room for gzip
/// framing and incompressible data from a backup of at most 1 GiB of N-Quads.
/// Expanded restore data still has the separate 1 GiB `RESTORE_MAX_BYTES` bound.
/// Oversized input is refused with `OverBudget`, never returned as a truncated document.
pub const ARCHIVE_MAX_BYTES: u64 = 2 * RESTORE_MAX_BYTES;

/// The most bytes a PIPED restore can carry: **64 MiB**, `ikigai_wire::MAX_FRAME`, the frame a
/// collected answer crosses a connection in (ledger #4832). The archive in `source
/// urn:iki:gonk:backup:archive:<name> | sink urn:iki:gonk:restore` is one such answer, so an
/// archive past this is refused on the way out, whatever the bounds above admit. A restore
/// BY NAME (`archive=<name>`) reads it in process and never crosses a connection.
pub const PIPE_MAX_BYTES: u64 = ikigai_wire::MAX_FRAME as u64;

/// The sentence the backup's answer, its status and the system readout say for an archive
/// past [`PIPE_MAX_BYTES`]: its size, that the piped restore cannot carry it, and the by-name
/// command that restores it. `None` for an archive the pipe carries.
///
/// The command says "your gonk socket" in words rather than a path: the backup family is
/// composed without the socket the host serves (`backup::Settings` holds none), and a
/// hard-coded `~/.ikigai/gonk.sock` would be wrong for every host that configures another.
pub fn past_the_pipe(name: &str, bytes: u64) -> Option<String> {
    let endpoint = if name.ends_with(SCRIPTS_SUFFIX) {
        RESTORE_SCRIPTS
    } else {
        RESTORE
    };
    (bytes > PIPE_MAX_BYTES).then(|| {
        format!(
            "{name} is {bytes} bytes, past the {PIPE_MAX_BYTES}-byte frame a piped restore \
             carries, so the piped restore cannot carry it; restore it by name through your \
             gonk socket: ikigai --connect <your gonk socket> -c 'sink {endpoint} \
             archive={name} into=<dir>'"
        )
    })
}

// Every archive a backup can write is one a restore takes (ledger #1664).
const _: () = assert!(RESTORE_MAX_BYTES >= JOB_ANSWER_BYTES_MAX);
// The decompressor refuses a `max-bytes` over its ceiling, so this cannot be larger, and a
// smaller one would refuse archives the decompressor could expand.
const _: () = assert!(RESTORE_MAX_BYTES == ikigai_compress::MAX_BYTES_CEILING as u64);
// The restore expands the archive into the run, under the kernel's byte budget, and root gets
// its ceiling: a smaller ceiling refuses archives every bound above admits (ledger #3715).
const _: () = assert!(crate::STREAM_MEMORY_CEILING >= RESTORE_MAX_BYTES);

/// Where backups land, how many are kept, and how often one is taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The rotation directory. gonk owns it and writes nothing else there.
    pub dir: PathBuf,
    /// How many archives to keep. Pruned oldest-first, after a successful write.
    pub keep: usize,
    /// The cadence, or `None` for "no schedule" — the resources are still bound, because
    /// an operator who has turned the timer off still has a dataset to export.
    pub every: Option<Duration>,
    /// The live store's directory, so a restore can refuse to be pointed at it.
    pub store_path: PathBuf,
    /// The live scripts directory (`gonk.script.dir`), snapshotted with every backup and the
    /// directory [`RESTORE_SCRIPTS`] refuses to write into; `None` for a server that binds no
    /// script family (its backups hold the dataset alone).
    pub scripts: Option<PathBuf>,
    /// `gonk.backup.rehearse` (ledger #4837): the cadence a scheduled backup is rehearsed at, or
    /// `None` when the key is off. [`STATUS`] and the System tab read a standing rehearsal
    /// failure ([`rehearse::State::failing`]) as needing attention only while it is set.
    pub rehearse: Option<rehearse::Cadence>,
}

/// What the backup family is composed against: the settings, and the timer whose health
/// [`STATUS`] reports (absent when nothing is scheduled).
#[derive(Clone)]
pub struct Backups {
    /// Where and how often.
    pub settings: Arc<Settings>,
    /// The registry the scheduled job lives in, for the health half of [`STATUS`].
    pub jobs: Option<JobRegistry>,
    /// When the scheduled job fires next, as its [`BackupTimer`] records it — what
    /// [`STATUS`] says is due (ledger #1087). Never written when nothing is scheduled.
    pub next: NextRun,
    /// What [`BACKUP`] reads, and the store's bounds on it (ledger #1699).
    pub dataset: Dataset,
}

/// The backup family's space: [`BACKUP`], [`STATUS`], [`ARCHIVE`], [`RESTORE`] and
/// [`RESTORE_SCRIPTS`], plus [`BACKUP_CHUNKS`] and [`RESTORE_CHUNKS`], and a tenant's own
/// graph export, [`EXPORT_GRAPH`].
pub fn space(backups: Backups) -> EndpointSpace {
    let space = export::bind(EndpointSpace::new(), backups.clone());
    chunked::bind(space, backups.clone())
        .bind(
            Exact::new(BACKUP),
            TakeBackup {
                backups: backups.clone(),
            },
        )
        .bind(
            Exact::new(STATUS),
            Status {
                backups: backups.clone(),
            },
        )
        .bind(
            UriTemplate::parse(ARCHIVE).expect("a constant template"),
            ReadArchive {
                backups: backups.clone(),
            },
        )
        .bind(
            Exact::new(RESTORE),
            Restore {
                backups: backups.clone(),
            },
        )
        .bind(Exact::new(RESTORE_SCRIPTS), RestoreScripts { backups })
        .named(crate::spaces::iri(crate::spaces::BACKUP))
}

// ---------------------------------------------------------------- the dump

/// One graph's name as it appears in a count table: the IRI, or `""` for the default graph.
const DEFAULT_GRAPH_KEY: &str = "";

/// The deflate level and the two pinned header fields `urn:compress:gzip` writes
/// (`ikigai-compress` 0.2.0: level 6, mtime 0, OS byte 255 "unknown"), so a streamed archive is
/// byte for byte what resolving `urn:compress:gzip` over the same N-Quads gives, and two
/// backups of an unchanged dataset are the same bytes. `tests/backup.rs`'s
/// `a_streamed_archive_is_what_urn_compress_gzip_writes` pins the equality.
const GZIP_LEVEL: u32 = 6;
const GZIP_MTIME: u32 = 0;
const GZIP_OS: u8 = 255;

/// How many quads are written between two looks at the clock.
const CLOCK_EVERY: u64 = 64;

/// What a backup reads, and the store's own bounds on how much of it a caller may take
/// (ledger [#1699](http://localhost:1062/l/default/item/1699)).
///
/// `handle` is the `Arc<Store>` the store's shared constructor handed out
/// (`DurableStore::open_shared_declaring`), and the two budgets are that store's, so the dump
/// is bounded by exactly the grants, bases and ceilings the store applies to a SPARQL answer.
///
/// ⚠ Nothing here can check that `handle` is `store`'s: a handle to another dataset backs up
/// that dataset. Build one on the line that opens the store, from what that line returned.
#[derive(Clone)]
pub struct Dataset {
    handle: Arc<ikigai_store::Store>,
    time: ikigai_store::TimeBudget,
    answer: ikigai_store::AnswerBudget,
    /// The graph exports reading this dataset now, and their limits (ledger #4447).
    exports: Arc<export::Exports>,
}

impl Dataset {
    /// This dataset with a graph export's limits set to `limits` (`gonk.export.*`, ledger
    /// [#4447](http://localhost:1062/l/default/item/4447)). Set before any export opens: the
    /// exports already reading keep the limits they were opened under.
    pub fn with_export_limits(mut self, limits: ExportLimits) -> Dataset {
        let clock = self.exports.clock().clone();
        self.exports = Arc::new(export::Exports::new(limits, clock));
        self
    }

    /// This dataset with the graph exports' limits read from `clock` rather than the native
    /// elapsed clock: a test moves it by hand, so no test sleeps.
    pub fn with_export_clock(mut self, clock: ikigai_core::MonotonicClock) -> Dataset {
        let limits = *self.exports.limits();
        self.exports = Arc::new(export::Exports::new(limits, clock));
        self
    }

    /// End every graph export past one of its limits now, dropping its snapshot and giving its
    /// slot back; how many were ended. The next export asked for does this first, and a reaper
    /// thread, started with the first export, does it on its own.
    pub fn sweep_exports(&self) -> usize {
        self.exports.sweep()
    }

    /// How many graph exports hold a slot now.
    pub fn exports_reading(&self) -> usize {
        self.exports.reading()
    }

    /// The dataset `store` holds, read through `handle` (the handle `store`'s shared
    /// constructor returned), under `store`'s time and answer budgets as they are now.
    pub fn new(store: &ikigai_store::DurableStore, handle: Arc<ikigai_store::Store>) -> Dataset {
        Dataset {
            handle,
            time: store.time_budget(),
            answer: store.answer_budget(),
            exports: Arc::new(export::Exports::new(
                ExportLimits::default(),
                ikigai_core::MonotonicClock::native(),
            )),
        }
    }
}

/// A dump: the gzipped N-Quads, what the N-Quads were, and the per-graph counts measured while
/// writing them.
#[derive(Debug)]
struct Dump {
    archive: Vec<u8>,
    nquads_bytes: u64,
    nquads_sha256: String,
    graphs: BTreeMap<String, u64>,
}

impl Dump {
    fn quads(&self) -> u64 {
        self.graphs.values().sum()
    }
}

/// The bounds one dump runs under: the caller's grants as the store reads them.
#[derive(Clone, Copy)]
struct Bounds {
    time: Duration,
    rows: u64,
    bytes: u64,
}

impl Bounds {
    fn for_caller(dataset: &Dataset, capability: &Capability) -> Bounds {
        let answer = dataset.answer.for_capability(capability);
        Bounds {
            time: dataset.time.for_capability(capability),
            rows: answer.rows(),
            bytes: answer.bytes(),
        }
    }
}

/// The N-Quads on their way into gzip: hashed, counted and bounded as they pass, never held.
struct Tee<W: Write> {
    inner: W,
    hasher: Sha256,
    bytes: u64,
    cap: u64,
}

impl<W: Write> Write for Tee<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.bytes + buf.len() as u64 > self.cap {
            return Err(std::io::Error::other(PastBound));
        }
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        self.bytes += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

impl<W: Write> Tee<W> {
    fn new(inner: W, cap: u64) -> Self {
        Tee {
            inner,
            hasher: Sha256::new(),
            bytes: 0,
            cap,
        }
    }
}

/// What a [`Tee`] answers at its byte bound, so the dump can tell its own refusal from an
/// encoder that failed.
#[derive(Debug)]
struct PastBound;

impl std::fmt::Display for PastBound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the dump is past its byte bound")
    }
}

impl std::error::Error for PastBound {}

/// Whether `error` is a [`Tee`]'s refusal at its byte bound, passed on by the writers above it.
fn is_past_bound(error: &std::io::Error) -> bool {
    error.get_ref().is_some_and(|inner| inner.is::<PastBound>())
}

/// The refusal of a dump past its row or byte bound: the store's own answer-bound refusal
/// (`ikigai_store::budget::too_large`, the shape a backup was refused with before ledger #1699),
/// saying first what was being answered.
fn past(measure: ikigai_store::budget::Measure, bound: u64) -> Error {
    match ikigai_store::budget::too_large(measure, bound) {
        Error::InvalidArgument { name, detail } => Error::InvalidArgument {
            name,
            detail: format!("the backup's dump of every quad: {detail}. Nothing was written."),
        },
        other => other,
    }
}

/// The refusal of a dump past its time budget.
fn past_time(budget: Duration) -> Error {
    Error::Timeout(format!(
        "the backup's dump of every quad ran past its time budget of {} ms and was stopped; \
         nothing was written. A `urn:cap:store:budget:<ms>` grant raises it, up to the store's \
         ceiling",
        budget.as_millis()
    ))
}

/// The key of `graph` in a count table.
fn graph_key(graph: &GraphName) -> String {
    match graph {
        GraphName::DefaultGraph => DEFAULT_GRAPH_KEY.to_string(),
        GraphName::NamedNode(node) => node.as_str().to_string(),
        GraphName::BlankNode(node) => format!("_:{}", node.as_str()),
    }
}

/// The whole dataset, every graph, as gzipped N-Quads, within `bounds` (ledger #1699).
///
/// One snapshot: `Store::iter` reads every quad, default graph and named graphs alike, from the
/// snapshot it opens, so a write landing meanwhile is wholly in the dump or wholly not. The
/// N-Quads are never held: each quad is serialized into a small buffer that drains through a
/// [`Tee`] (hash, count, byte bound) into the gzip encoder, and what is held is the archive.
///
/// The UNION the SPARQL dump needed is gone with it: `Store::iter` is every quad of every graph,
/// the default graph included, where `{ ?s ?p ?o }` alone reads the default graph only and
/// `GRAPH ?g { … }` alone never sees it.
///
/// Every bound REFUSES rather than truncates (a short archive that verifies against its own
/// short sidecar is the failure a backup exists to prevent): past the rows, the bytes or the
/// time, the dump stops and nothing is written.
fn dump(dataset: &Dataset, bounds: Bounds) -> Result<Dump> {
    use ikigai_store::budget::Measure;
    let deadline = Instant::now() + bounds.time;
    let encoder = flate2::GzBuilder::new()
        .mtime(GZIP_MTIME)
        .operating_system(GZIP_OS)
        .write(Vec::new(), flate2::Compression::new(GZIP_LEVEL));
    let buffered = std::io::BufWriter::with_capacity(64 << 10, Tee::new(encoder, bounds.bytes));
    let mut writer = RdfSerializer::from_format(RdfFormat::NQuads).for_writer(buffered);
    let failed = |e: std::io::Error| {
        if is_past_bound(&e) {
            past(Measure::Bytes, bounds.bytes)
        } else {
            Error::Endpoint(format!("writing the dump: {e}"))
        }
    };
    let mut graphs: BTreeMap<String, u64> = BTreeMap::new();
    let mut quads: u64 = 0;
    for quad in dataset.handle.iter() {
        let quad = quad.map_err(|e| Error::Endpoint(format!("reading the store: {e}")))?;
        quads += 1;
        if quads > bounds.rows {
            return Err(past(Measure::Rows, bounds.rows));
        }
        if quads.is_multiple_of(CLOCK_EVERY) && Instant::now() >= deadline {
            return Err(past_time(bounds.time));
        }
        *graphs.entry(graph_key(&quad.graph_name)).or_default() += 1;
        writer.serialize_quad(&quad).map_err(failed)?;
    }
    let buffered = writer.finish().map_err(failed)?;
    let tee = buffered.into_inner().map_err(|e| failed(e.into_error()))?;
    if Instant::now() >= deadline {
        return Err(past_time(bounds.time));
    }
    let nquads_bytes = tee.bytes;
    let nquads_sha256 = hex(&tee.hasher.finalize());
    let archive = tee
        .inner
        .finish()
        .map_err(|e| Error::Endpoint(format!("finishing the archive: {e}")))?;
    Ok(Dump {
        archive,
        nquads_bytes,
        nquads_sha256,
        graphs,
    })
}

/// [`dump`] on a thread of its own: seconds of CPU at the live dataset's size, which the door
/// that asked should not spend from its runtime's workers.
async fn dump_off_thread(dataset: Dataset, bounds: Bounds) -> Result<Dump> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("gonk-backup-dump".to_string())
        .spawn(move || {
            let _ = tx.send(dump(&dataset, bounds));
        })
        .map_err(|e| Error::Endpoint(format!("no thread for the backup's dump: {e}")))?;
    rx.await
        .map_err(|_| Error::Endpoint("the backup's dump panicked".to_string()))?
}

/// `urn:iki:store:select`, which the backup's after-count and the restore's verifier read.
const BACKUP_SELECT: &str = "urn:iki:store:select";

/// The per-graph counts of an N-Quads document, measured by parsing it — the independent
/// half of the restore comparison.
///
/// ⚠ It must not come from the same code path that produced the dump. A dump and a
/// comparison that share a counter agree with each other about a dataset neither of them
/// read.
///
/// It counts distinct QUADS, not lines: a dataset is a set, a document may repeat a
/// statement, and the store keeps one — so a line count reports a correct restore as a
/// mismatch (ledger #737).
///
/// ★ And distinct as the STORE tells them apart (ledger
/// [#1718](http://localhost:1062/l/default/item/1718)): it keeps a literal of a datatype it
/// knows as its VALUE, so `"1"` and `"01"` as `xsd:integer` (or `"1"` as `xsd:int`) are one
/// object there and were two here, and a document holding both was refused as a mismatch
/// although it restored correctly. Each object is counted in [`as_stored`]'s form. gonk's own
/// backups never hold such a pair (they are written from the store); a hand-written or
/// foreign archive can.
fn counts_in_nquads(bytes: &[u8]) -> Result<BTreeMap<String, u64>> {
    let mut graphs: BTreeMap<String, u64> = BTreeMap::new();
    let mut seen: std::collections::HashSet<Quad> = std::collections::HashSet::new();
    for quad in RdfParser::from_format(RdfFormat::NQuads).for_reader(bytes) {
        let mut quad = quad.map_err(|e| Error::InvalidArgument {
            name: "content".to_string(),
            detail: format!("parsing N-Quads: {e}"),
        })?;
        quad.object = as_stored(quad.object);
        if !seen.insert(quad.clone()) {
            continue;
        }
        *graphs.entry(graph_key(&quad.graph_name)).or_default() += 1;
    }
    Ok(graphs)
}

/// `term` as the store gives it back: a literal of an XSD datatype the store keeps as a VALUE
/// (oxigraph 0.5's `EncodedTerm` from a literal: boolean, the numbers, the date and time types,
/// the durations, and every derived integer type, all of which come back as `xsd:integer`) in
/// that value's canonical form; anything else, including a lexical form its datatype does not
/// parse, unchanged. Two terms the store holds as one object are equal here, and two it keeps
/// apart are not, so [`counts_in_nquads`] counts the quads a load will hold (ledger #1718).
fn as_stored(term: Term) -> Term {
    use oxigraph::model::Literal;
    use oxsdatatypes::{
        Boolean, Date, DateTime, DayTimeDuration, Decimal, Double, Duration as XsdDuration, Float,
        GDay, GMonth, GMonthDay, GYear, GYearMonth, Integer, Time, YearMonthDuration,
    };
    fn value<T: std::str::FromStr>(lexical: &str) -> Option<Literal>
    where
        Literal: From<T>,
    {
        lexical.parse::<T>().ok().map(Literal::from)
    }
    let Term::Literal(literal) = &term else {
        return term;
    };
    let lexical = literal.value();
    let stored = match literal.datatype().as_str() {
        "http://www.w3.org/2001/XMLSchema#boolean" => value::<Boolean>(lexical),
        "http://www.w3.org/2001/XMLSchema#float" => value::<Float>(lexical),
        "http://www.w3.org/2001/XMLSchema#double" => value::<Double>(lexical),
        "http://www.w3.org/2001/XMLSchema#integer"
        | "http://www.w3.org/2001/XMLSchema#byte"
        | "http://www.w3.org/2001/XMLSchema#short"
        | "http://www.w3.org/2001/XMLSchema#int"
        | "http://www.w3.org/2001/XMLSchema#long"
        | "http://www.w3.org/2001/XMLSchema#unsignedByte"
        | "http://www.w3.org/2001/XMLSchema#unsignedShort"
        | "http://www.w3.org/2001/XMLSchema#unsignedInt"
        | "http://www.w3.org/2001/XMLSchema#unsignedLong"
        | "http://www.w3.org/2001/XMLSchema#positiveInteger"
        | "http://www.w3.org/2001/XMLSchema#negativeInteger"
        | "http://www.w3.org/2001/XMLSchema#nonPositiveInteger"
        | "http://www.w3.org/2001/XMLSchema#nonNegativeInteger" => value::<Integer>(lexical),
        "http://www.w3.org/2001/XMLSchema#decimal" => value::<Decimal>(lexical),
        "http://www.w3.org/2001/XMLSchema#dateTime"
        | "http://www.w3.org/2001/XMLSchema#dateTimeStamp" => value::<DateTime>(lexical),
        "http://www.w3.org/2001/XMLSchema#time" => value::<Time>(lexical),
        "http://www.w3.org/2001/XMLSchema#date" => value::<Date>(lexical),
        "http://www.w3.org/2001/XMLSchema#gYearMonth" => value::<GYearMonth>(lexical),
        "http://www.w3.org/2001/XMLSchema#gYear" => value::<GYear>(lexical),
        "http://www.w3.org/2001/XMLSchema#gMonthDay" => value::<GMonthDay>(lexical),
        "http://www.w3.org/2001/XMLSchema#gDay" => value::<GDay>(lexical),
        "http://www.w3.org/2001/XMLSchema#gMonth" => value::<GMonth>(lexical),
        "http://www.w3.org/2001/XMLSchema#duration" => value::<XsdDuration>(lexical),
        "http://www.w3.org/2001/XMLSchema#yearMonthDuration" => value::<YearMonthDuration>(lexical),
        "http://www.w3.org/2001/XMLSchema#dayTimeDuration" => value::<DayTimeDuration>(lexical),
        _ => None,
    };
    match stored {
        Some(literal) => Term::Literal(literal),
        None => term,
    }
}

// ---------------------------------------------------------------- archives

/// One archive on disk, with whatever its sidecar recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    /// The file name, which is also the `{name}` [`ARCHIVE`] captures.
    pub name: String,
    /// Its size in bytes.
    pub bytes: u64,
    /// The sidecar's JSON text, when there is one.
    pub meta: Option<String>,
}

/// The rotation set, oldest first: gonk's OWN archives and nothing else in the directory.
///
/// ★ **Only names this server mints** — `gonk-store-<stamp>.nq.gz`, the stamp exactly as
/// [`stamp_compact`] spells it. `gonk.backup.dir` is a directory an
/// operator names, so it can hold an export of their own, a copy, a `latest` link; before
/// ledger #737 every `*.nq.gz` in it was rotated, so such a file was DELETED by the prune, or
/// — sorting after `gonk-store-…` — kept as "the newest" while the backup just taken went.
///
/// Among its own names the sort is by the instant each was taken: the stamp in the name IS
/// that instant, at one-second resolution and zero-padded, so the names sort chronologically
/// — one fewer thing depending on a file system's idea of mtime.
pub fn archives(dir: &Path) -> Vec<Archive> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<Archive> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !is_own_archive(&name) {
                return None;
            }
            let bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let meta = std::fs::read_to_string(dir.join(format!("{name}{META_SUFFIX}"))).ok();
            Some(Archive { name, bytes, meta })
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// Whether `name` is an archive this server writes: `gonk-store-YYYY-MM-DDTHHMMSSZ.nq.gz`,
/// digits where [`stamp_compact`] puts digits, and nothing before or after.
pub(crate) fn is_own_archive(name: &str) -> bool {
    let Some(stamp) = name
        .strip_prefix("gonk-store-")
        .and_then(|rest| rest.strip_suffix(ARCHIVE_SUFFIX))
    else {
        return false;
    };
    let shape = b"dddd-dd-ddTddddddZ";
    stamp.len() == shape.len()
        && stamp.bytes().zip(shape).all(|(byte, want)| match want {
            b'd' => byte.is_ascii_digit(),
            literal => byte == *literal,
        })
}

/// When the newest archive in `dir` was taken, from its sidecar — `None` when there is no
/// archive, or none whose sidecar says.
///
/// This is what `main` asks at startup to decide whether a backup is already overdue. It
/// reads the RECORDED instant rather than the file's mtime, because a rotation directory
/// that was copied, restored or rsynced keeps its names and contents and loses its mtimes —
/// and the wrong answer here is "a backup was taken recently", which is the answer mtime
/// gives on a freshly copied directory.
pub fn newest_taken_at_ms(dir: &Path) -> Option<u64> {
    let single = archives(dir).last().and_then(|archive| {
        archive
            .meta
            .as_deref()
            .and_then(|meta| field(meta, "taken_at_ms"))
            .and_then(|value| value.parse::<u64>().ok())
    });
    let chunks = chunked::newest(dir).map(|latest| latest.taken_at_ms);
    single.into_iter().chain(chunks).max()
}

// ---------------------------------------------------------------- when the timer fires

/// The soonest the scheduled backup's first fire comes after startup: long enough that a
/// restart loop does not take one per restart, short enough that an operator watching a
/// deploy sees it.
pub const CATCH_UP: Duration = Duration::from_secs(60);

/// How long from `now_ms` until the scheduled backup's FIRST fire: one cadence after the
/// newest archive on disk (`newest_ms`, from [`newest_taken_at_ms`]), never sooner than
/// [`CATCH_UP`] and never later than one cadence; [`CATCH_UP`] when there is no archive.
///
/// ★★ **The phase of a daily backup belongs to the ROTATION, not to the process** (ledger
/// #1087). A recurring timer's first tick is one interval after it starts, so a 1-day timer
/// on a server restarted at 23:21 whose newest archive was taken at 12:27 first fires at
/// 23:21 the next day: a 35-hour gap, and every restart before an archive is a day old moved
/// the next backup again. Until this, startup only caught up an archive ALREADY older than
/// the cadence; now every start schedules the first fire for when the newest archive comes
/// due, so a restart costs a backup nothing and the gap between archives stays one cadence.
///
/// A newest archive stamped in the future (a clock stepped back) is answered with one
/// cadence, not a longer wait: the bound is on how long a backup can be put off.
///
/// ```
/// use std::time::Duration;
/// use ikigai_gonk::backup::{first_delay, CATCH_UP};
/// let day = Duration::from_secs(86_400);
/// let hour = 3_600_000;
/// // Restarted 11 h after the newest archive: the first fire is 13 h out, not 24.
/// assert_eq!(first_delay(11 * hour, Some(0), day), Duration::from_secs(13 * 3_600));
/// // Already overdue, or never taken: a catch-up a minute out.
/// assert_eq!(first_delay(30 * hour, Some(0), day), CATCH_UP);
/// assert_eq!(first_delay(30 * hour, None, day), CATCH_UP);
/// ```
pub fn first_delay(now_ms: u64, newest_ms: Option<u64>, every: Duration) -> Duration {
    let Some(newest) = newest_ms else {
        return CATCH_UP;
    };
    let every_ms = u64::try_from(every.as_millis()).unwrap_or(u64::MAX);
    let due = newest.saturating_add(every_ms);
    Duration::from_millis(due.saturating_sub(now_ms))
        .min(every)
        .max(CATCH_UP)
}

/// When the scheduled backup fires next, in milliseconds since the epoch on the clock that
/// stamps it: written by [`BackupTimer`] each time it arms, read by [`STATUS`] against the same
/// clock. `None` while a run is in progress (and before the timer starts).
#[derive(Clone)]
pub struct NextRun {
    due: Arc<std::sync::Mutex<Option<u64>>>,
    clock: Arc<dyn ikigai_core::Clock>,
}

impl Default for NextRun {
    /// On the system wall clock — what the server runs on.
    fn default() -> Self {
        NextRun::with_clock(Arc::new(ikigai_core::SystemClock))
    }
}

impl NextRun {
    /// Stamped and read on `clock` — a fixed one in a test.
    pub fn with_clock(clock: Arc<dyn ikigai_core::Clock>) -> Self {
        NextRun {
            due: Arc::default(),
            clock,
        }
    }

    /// When the next run is due, or `None` while one is running.
    pub fn due_ms(&self) -> Option<u64> {
        *self.due.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The clock it stamps and reads on, for a registry built over the same one.
    pub fn clock(&self) -> Arc<dyn ikigai_core::Clock> {
        Arc::clone(&self.clock)
    }

    /// The clock's reading now, in milliseconds since the epoch.
    pub fn now_ms(&self) -> u64 {
        self.clock.now().0
    }

    fn set(&self, due: Option<u64>) {
        *self.due.lock().unwrap_or_else(|e| e.into_inner()) = due;
    }

    /// Record the next run as `wait` from now.
    fn arm(&self, wait: Duration) {
        let wait = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
        self.set(Some(self.now_ms().saturating_add(wait)));
    }
}

/// The backup registry's timer: `ikigai_time::ThreadTimer`'s sleeping thread, except that
/// the FIRST tick comes after `first` rather than after one interval ([`first_delay`]), and
/// that it records when each next tick is due ([`NextRun`]) so [`STATUS`] can say so.
///
/// ⚠ `first` applies to every job started on this backend. The backup registry holds one job
/// (`urn:iki:gonk:backup`, scheduled by [`start`]), which is the only reason that is right;
/// do not schedule a second job on a registry built over it. The lapse sweep's registry
/// ([`crate::lapse::Lapses`], ledger #3790) is a second registry over a second instance, with
/// one job of its own, for the same reason.
pub struct BackupTimer {
    first: Duration,
    next: NextRun,
    rehearsal: Option<Arc<rehearse::Rehearsal>>,
}

impl BackupTimer {
    /// A timer whose first tick is `first` from its start, recording each next tick in `next`.
    pub fn new(first: Duration, next: NextRun) -> Self {
        BackupTimer {
            first,
            next,
            rehearsal: None,
        }
    }

    /// Rehearse the archive each tick writes ([`rehearse`], ledger #4837), in this timer's own
    /// thread after the tick returns, so the next tick waits for it.
    pub fn with_rehearsal(mut self, rehearsal: rehearse::Rehearsal) -> Self {
        self.rehearsal = Some(Arc::new(rehearsal));
        self
    }
}

impl ikigai_time::TimerBackend for BackupTimer {
    fn start(
        &self,
        interval: Duration,
        recurring: bool,
        on_tick: Arc<dyn Fn() + Send + Sync>,
    ) -> ikigai_time::TimerHandle {
        let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = Arc::clone(&cancelled);
        let (first, next) = (self.first, self.next.clone());
        let rehearsal = self.rehearsal.clone();
        next.arm(first);
        std::thread::spawn(move || {
            let mut wait = first;
            loop {
                std::thread::sleep(wait);
                if flag.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                next.set(None);
                let before = rehearsal.as_ref().map(|r| r.seen());
                on_tick();
                // ★ The rehearsal runs HERE, after the tick and before the next is armed (ledger
                // #4837): a rehearsal still running when the next backup is due delays that
                // backup, which then fires at once; the two never overlap. Its time is taken
                // out of the wait, so the cadence does not drift by it.
                let mut spent = Duration::ZERO;
                if let Some(rehearsal) = &rehearsal {
                    let rehearsing = Instant::now();
                    // A panic anywhere in it ends the rehearsal, never the schedule (`after_tick`
                    // records one inside the restore as failed; this catches the rest).
                    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        rehearsal.after_tick(before.clone().unwrap_or_default(), &flag)
                    }));
                    if ran.is_err() {
                        eprintln!(
                            "ikigai-gonk: backup rehearsal: it stopped on an internal error; the \
                             backup schedule goes on"
                        );
                    }
                    spent = rehearsing.elapsed();
                }
                if !recurring {
                    break;
                }
                wait = interval.saturating_sub(spent);
                next.arm(wait);
            }
        });
        ikigai_time::TimerHandle::new(move || {
            cancelled.store(true, std::sync::atomic::Ordering::Relaxed)
        })
    }
}

/// Build the registry the scheduled backup fires from, phased to the rotation: its timer's
/// first tick is [`first_delay`] from now. Returns the registry (for [`Backups::jobs`]) and that
/// delay, for the banner. Nothing is scheduled yet — [`start`] does that once the kernel the
/// job resolves through exists.
///
/// The registry's ceiling is [`JOB_SCOPES`] and so is the job's own capability ([`start`]), so
/// the clamp each tick takes (ikigai-time 0.4.0, ledger #79) is exactly `JOB_SCOPES`. `next`
/// carries the clock everything here reads, so a test passes a fixed one.
///
/// It reads the schedule and the rehearsal from the config's own `policy`, so the server's
/// start cannot build a backup schedule that leaves `gonk.backup.rehearse` out (ledger #4837).
/// `None` when nothing is scheduled (`gonk.backup.every = "off"` or `--no-backup`).
pub fn registry(
    settings: &Settings,
    policy: &crate::config::BackupPolicy,
    next: &NextRun,
) -> Option<(JobRegistry, Duration)> {
    let (timer, first) = timer_for(settings, policy, next)?;
    let jobs = JobRegistry::new(Arc::new(timer), Arc::clone(&next.clock))
        .with_capability(Capability::scoped(JOB_SCOPES));
    Some((jobs, first))
}

/// [`registry`]'s timer: every `policy.every`, phased to the rotation, rehearsing at
/// `policy.rehearse`'s cadence ([`rehearse`]) when it is set.
fn timer_for(
    settings: &Settings,
    policy: &crate::config::BackupPolicy,
    next: &NextRun,
) -> Option<(BackupTimer, Duration)> {
    let every = policy.every?;
    let first = first_delay(next.now_ms(), newest_taken_at_ms(&settings.dir), every);
    let mut timer = BackupTimer::new(first, next.clone());
    if let Some(cadence) = policy.rehearse {
        timer = timer.with_rehearsal(rehearse::Rehearsal::new(
            Arc::new(settings.clone()),
            cadence,
            next.clock(),
        ));
    }
    Some((timer, first))
}

/// Install `resolver` in a [`registry`] and schedule the backup on it, every `every`, under
/// exactly [`JOB_SCOPES`]. Returns the job's id.
pub fn start(
    jobs: &JobRegistry,
    every: Duration,
    resolver: Arc<dyn ikigai_resolve::Resolver>,
) -> std::result::Result<u64, String> {
    jobs.set_resolver(resolver);
    jobs.schedule_persistent(
        BACKUP.to_string(),
        Verb::Source,
        ikigai_time::Schedule::Every(every),
        true,
        Capability::scoped(JOB_SCOPES),
    )
}

/// Reject anything that is not a bare file name in the rotation directory.
///
/// `{name}` arrives from a caller, and the endpoint reads the file it names. A segment with
/// a separator or a `..` in it would make this an arbitrary-file read behind a capability
/// that says "backups".
fn archive_path(dir: &Path, name: &str) -> Result<PathBuf> {
    let bad = name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || !(name.ends_with(ARCHIVE_SUFFIX) || name.ends_with(SCRIPTS_SUFFIX));
    if bad {
        return Err(Error::InvalidArgument {
            name: "name".to_string(),
            detail: format!(
                "`{name}` is not an archive in this server's backup directory — a bare file \
                 name ending `{ARCHIVE_SUFFIX}` or `{SCRIPTS_SUFFIX}`, as `{STATUS}` lists them"
            ),
        });
    }
    Ok(dir.join(name))
}

// ---------------------------------------------------------------- taking one

struct TakeBackup {
    backups: Backups,
}

/// Backups this process is taking, per rotation directory (ledger #4837). The scheduled job's
/// call returns at its 60-second deadline while the backup goes on in the job's own thread; a
/// rehearsal waits on this for the archive to publish, rather than finding no new archive and
/// leaving the one that publishes later never rehearsed.
static TAKING: std::sync::Mutex<BTreeMap<PathBuf, usize>> = std::sync::Mutex::new(BTreeMap::new());

/// One backup in progress in a rotation directory, until dropped (on success, error or unwind).
pub(crate) struct Taking(PathBuf);

impl Taking {
    pub(crate) fn begin(dir: &Path) -> Taking {
        let mut taking = TAKING.lock().unwrap_or_else(|e| e.into_inner());
        *taking.entry(dir.to_path_buf()).or_default() += 1;
        Taking(dir.to_path_buf())
    }
}

impl Drop for Taking {
    fn drop(&mut self) {
        let mut taking = TAKING.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = taking.get_mut(&self.0) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                taking.remove(&self.0);
            }
        }
    }
}

/// Whether this process is taking a backup into `dir` now.
pub(crate) fn taking(dir: &Path) -> bool {
    TAKING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(dir)
}

#[async_trait]
impl Endpoint for TakeBackup {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        match inv.request.verb {
            Verb::Source => {
                let started = Instant::now();
                let report = self.take(inv).await?;
                Ok(backup_answer(
                    &self.backups.settings,
                    report,
                    started,
                    inv.capability.allows(crate::system::CAP_READ),
                ))
            }
            other => Err(unsupported("gonk-backup", other)),
        }
    }

    fn name(&self) -> &str {
        "gonk-backup"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-backup")
            .title("Take a backup of the whole dataset")
            .summary(
                "Streams EVERY graph as N-Quads from one snapshot of the store into a gzip \
                 archive (the bytes `urn:compress:gzip` writes for them), within the store's \
                 time and answer bounds for the caller, writes it into this server's backup \
                 directory with a sidecar recording the per-graph counts and both digests, \
                 and prunes the rotation set oldest-first. At the full answer ceilings, a size or \
                 time refusal retries as bounded per-graph pieces (backup:chunks). Quad-shaped on purpose: a Turtle \
                 or N-Triples dump collapses every named graph into one and destroys the \
                 per-graph tenancy boundary while the quad count still matches.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(CAP_BACKUP)
            .requires(ikigai_store::CAP_READ)
            .output("text/plain")
    }
}

impl TakeBackup {
    async fn take(&self, inv: &Invocation<'_>) -> Result<String> {
        let settings = &self.backups.settings;
        // Until this returns, a rehearsal waits for what it publishes (`taking`).
        let _taking = Taking::begin(&settings.dir);
        // The scripts FIRST: a directory that cannot be read fails the backup before anything
        // is written, rather than leaving a store archive whose sidecar says nothing of them.
        let scripts = match &settings.scripts {
            Some(dir) => Some(snapshot_scripts(dir)?),
            None => None,
        };
        // The kernel's floor has refused a caller without these already (they are declared);
        // checked again here because the dump reads the store through a handle, not a door.
        for scope in [CAP_BACKUP, ikigai_store::CAP_READ] {
            if !inv.capability.allows(scope) {
                return Err(Error::Denied(
                    format!("a backup reads every graph, which needs {scope}").into(),
                ));
            }
        }
        // ★ Streamed (ledger #1699): the N-Quads go straight into a gzip encoder with the
        // header `urn:compress:gzip` pins, rather than being held whole and handed to it. The
        // archive is the same bytes either way (`tests/backup.rs` pins that); what is no longer
        // held is the dataset, two or three times over.
        let bounds = Bounds::for_caller(&self.backups.dataset, inv.capability);
        let dump = match dump_off_thread(self.backups.dataset.clone(), bounds).await {
            Ok(dump) => dump,
            Err(error)
                if bounds.bytes == JOB_ANSWER_BYTES_MAX
                    && bounds.rows == JOB_ANSWER_ROWS_MAX
                    && (matches!(&error, Error::InvalidArgument { name, detail }
                    if name == "query" && detail.contains("answer exceeds"))
                        || matches!(&error, Error::Timeout(_))
                        // ikigai-store 0.6.5 / 0.7.0 answers a dump past its time budget with
                        // `OverBudget` (ledger #4504): still "outgrown one answer", so chunk.
                        || crate::dashboard::past_time_budget(&error)) =>
            {
                // A full-authority scheduled/owner backup has outgrown a single answer.
                // Restart from a NEW consistent snapshot in bounded per-graph pieces.
                return chunked::backup(&self.backups, inv).await;
            }
            Err(error) => return Err(error),
        };
        let quads = dump.quads();
        let nquads_digest = dump.nquads_sha256.clone();
        let nquads_bytes = usize::try_from(dump.nquads_bytes).unwrap_or(usize::MAX);
        let archive = &dump.archive;
        let archive_digest = digest(archive);
        let archive_id = ContentId::of(archive).to_string();
        let scripts_archive = match &scripts {
            Some(snapshot) => Some(
                inv.issue(
                    Request::new(Verb::Source, iri("urn:compress:gzip")?)
                        .with_arg("content", ArgRef::Inline(snapshot.json.clone())),
                )
                .await?
                .bytes,
            ),
            None => None,
        };

        // Re-count the store AFTER the dump. A SELECT is one snapshot, so this cannot
        // "fix" a torn dump — it is evidence about whether the dataset was moving while
        // the backup was taken, which is worth recording next to a number a restore will
        // be compared against.
        let after = self.count(inv).await?;

        let now = inv
            .now()
            .map(|t| t.as_millis())
            .ok_or_else(|| Error::Endpoint("no clock: a backup must be able to say when".into()))?;
        let stamp = stamp_compact(now);
        let name = format!("gonk-store-{stamp}{ARCHIVE_SUFFIX}");
        let scripts_name = format!("{SCRIPTS_PREFIX}{stamp}{SCRIPTS_SUFFIX}");
        create_private_dir(&settings.dir)
            .map_err(|e| Error::Endpoint(format!("creating {}: {e}", settings.dir.display())))?;

        let meta = meta_json(&MetaFields {
            archive: &name,
            taken_at: &stamp_iso(now),
            taken_at_ms: now,
            quads,
            graphs: &dump.graphs,
            nquads_bytes,
            nquads_sha256: &nquads_digest,
            archive_bytes: archive.len(),
            archive_sha256: &archive_digest,
            archive_content_id: &archive_id,
            store_quads_after_dump: after,
            scripts: match (&scripts, &scripts_archive) {
                (Some(snapshot), Some(archive)) => Some(ScriptsMeta {
                    archive: &scripts_name,
                    names: snapshot.names,
                    files: snapshot.files,
                    json_bytes: snapshot.json.len(),
                    json_sha256: digest(&snapshot.json),
                    archive_bytes: archive.len(),
                    archive_sha256: digest(archive),
                    archive_content_id: ContentId::of(archive).to_string(),
                }),
                _ => None,
            },
        });

        // Serialize publication AND the read/delete decision in prune. Otherwise two
        // backups can each spare their own archive and delete the other's at keep = 1.
        // The same lock protects the temporary names of same-second publications.
        // Lock the directory on disk so separate bindings/processes share the boundary;
        // snapshots and compression above remain concurrent, outside the lock.
        let rotation = lock_rotation(&settings.dir)?;

        // Write the archive first and the sidecar second, each through a temporary name.
        // A crash between them leaves an archive without a sidecar, which `STATUS` reports
        // as exactly that; the reverse order would leave a sidecar describing a file that
        // does not exist, which reads as a good backup.
        write_atomic(&settings.dir.join(&name), archive)?;
        if let Some(archive) = &scripts_archive {
            write_atomic(&settings.dir.join(&scripts_name), archive)?;
        }
        write_atomic(
            &settings.dir.join(format!("{name}{META_SUFFIX}")),
            meta.as_bytes(),
        )?;

        let pruned = prune(&settings.dir, settings.keep, &name);
        let previous = archives(&settings.dir)
            .iter()
            .rev()
            .filter(|a| a.name != name)
            .find_map(|a| a.meta.as_deref().and_then(|m| field(m, "nquads_sha256")));
        let unchanged = previous.as_deref() == Some(nquads_digest.as_str());
        drop(rotation);

        let mut report = String::new();
        report.push_str(&format!("backup {name}\n"));
        report.push_str(&format!(
            "  {quads} quads in {} graph(s), {nquads_bytes} bytes of N-Quads -> {} bytes gzipped\n",
            dump.graphs.len(),
            archive.len()
        ));
        for (graph, count) in &dump.graphs {
            let shown = if graph.is_empty() {
                "(default graph)"
            } else {
                graph.as_str()
            };
            report.push_str(&format!("  {count:>8}  {shown}\n"));
        }
        report.push_str(&format!("  sha256 (n-quads) {nquads_digest}\n"));
        report.push_str(&format!("  sha256 (archive) {archive_digest}\n"));
        if let Some(sentence) = past_the_pipe(&name, archive.len() as u64) {
            report.push_str(&format!("  ⚠ {sentence}\n"));
        }
        if let Some(scripts_archive) = &scripts_archive {
            if let Some(sentence) = past_the_pipe(&scripts_name, scripts_archive.len() as u64) {
                report.push_str(&format!("  ⚠ {sentence}\n"));
            }
        }
        match (&scripts, &scripts_archive) {
            (Some(snapshot), Some(archive)) => report.push_str(&format!(
                "  scripts {scripts_name}: {} script(s), {} file(s), {} bytes gzipped\n",
                snapshot.names,
                snapshot.files,
                archive.len()
            )),
            _ => report.push_str("  scripts: none bound on this server\n"),
        }
        if after != quads {
            report.push_str(&format!(
                "  ⚠ the store held {after} quads after the dump, not {quads} — the dataset \
                 was written while the backup was taken. The archive is one consistent \
                 snapshot; this is a note about what changed after it.\n"
            ));
        }
        if unchanged {
            report.push_str("  identical to the previous backup (same N-Quads digest)\n");
        }
        report.push_str(&format!("  kept {}", settings.keep));
        if pruned.is_empty() {
            report.push_str(", pruned nothing\n");
        } else {
            report.push_str(&format!(", pruned {}\n", pruned.join(", ")));
        }
        Ok(report)
    }

    /// The store's quad count, through the same door the dump used.
    async fn count(&self, inv: &Invocation<'_>) -> Result<u64> {
        let query = "SELECT (COUNT(*) AS ?n) WHERE { { GRAPH ?g { ?s ?p ?o } } UNION \
                     { ?s ?p ?o } }";
        let results = inv
            .issue(
                Request::new(Verb::Source, iri(BACKUP_SELECT)?)
                    .with_arg("query", ArgRef::Inline(query.as_bytes().to_vec()))
                    .with_arg(
                        "as",
                        ArgRef::Inline(b"application/sparql-results+json".to_vec()),
                    ),
            )
            .await?;
        let parser = QueryResultsParser::from_format(QueryResultsFormat::Json);
        let Ok(ReaderQueryResultsParserOutput::Solutions(solutions)) =
            parser.for_reader(results.bytes.as_slice())
        else {
            return Err(Error::Endpoint(
                "counting the store: not a solution set".into(),
            ));
        };
        for solution in solutions {
            let solution = solution.map_err(|e| Error::Endpoint(format!("counting: {e}")))?;
            if let Some(Term::Literal(literal)) = solution.get("n") {
                return literal
                    .value()
                    .parse()
                    .map_err(|_| Error::Endpoint("counting: not a number".into()));
            }
        }
        Err(Error::Endpoint("counting the store: no rows".into()))
    }
}

/// Hold the rotation's publication/pruning lock until the returned file is dropped.
///
/// This file must stay in place: unlinking it would let a new caller lock a different
/// inode while an existing caller still holds the old one. In particular, do not use
/// `create_private`, which removes an existing temporary file before opening it.
fn lock_rotation(dir: &Path) -> Result<std::fs::File> {
    let path = dir.join(".rotation.lock");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options
        .open(&path)
        .map_err(|e| Error::Endpoint(format!("opening {}: {e}", path.display())))?;
    file.lock()
        .map_err(|e| Error::Endpoint(format!("locking {}: {e}", path.display())))?;
    Ok(file)
}

/// Keep the newest `keep` archives, deleting the rest with their sidecars. Returns what
/// went.
///
/// ★ **`taken` — the archive this backup just wrote — is never pruned, and counts as one of
/// the `keep`.** Without that, `keep` archives stamped LATER than the clock (copied in from
/// a machine whose clock ran ahead, or left by a clock stepped back) sort as the newest for
/// ever, and every backup taken here is deleted the moment it is written while the report
/// says "backup gonk-store-…". `keep` is at least 1 ([`crate::config`] refuses 0).
// The caller must hold `lock_rotation` from before publication until pruning completes.
fn prune(dir: &Path, keep: usize, taken: &str) -> Vec<String> {
    let others: Vec<Archive> = archives(dir)
        .into_iter()
        .filter(|archive| archive.name != taken)
        .collect();
    let keep_others = keep.saturating_sub(1);
    if others.len() <= keep_others {
        return Vec::new();
    }
    let mut gone = Vec::new();
    for archive in &others[..others.len() - keep_others] {
        // The sidecar goes FIRST. A sidecar left behind describes a file that is not there,
        // which is the one state that reads like a backup and is not.
        let _ = std::fs::remove_file(dir.join(format!("{}{META_SUFFIX}", archive.name)));
        if let Some(scripts) = scripts_archive_for(&archive.name) {
            let _ = std::fs::remove_file(dir.join(scripts));
        }
        if std::fs::remove_file(dir.join(&archive.name)).is_ok() {
            gone.push(archive.name.clone());
        }
    }
    gone
}

/// Write through a temporary name in the same directory, then rename.
///
/// A backup interrupted halfway is the failure this exists for: a rename is atomic within
/// a directory, so the rotation set never holds a half-written archive that a later restore
/// would discover was short.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let temporary = path.with_extension("partial");
    let mut file = create_private(&temporary)
        .map_err(|e| Error::Endpoint(format!("creating {}: {e}", temporary.display())))?;
    file.write_all(bytes)
        .map_err(|e| Error::Endpoint(format!("writing {}: {e}", temporary.display())))?;
    drop(file);
    std::fs::rename(&temporary, path)
        .map_err(|e| Error::Endpoint(format!("renaming into {}: {e}", path.display())))
}

/// A new, empty file that is `0600` FROM THE MOMENT IT EXISTS. A backup is the whole dataset
/// in one file, including every graph the per-graph capabilities exist to separate; it is
/// owner-only or it has undone them — and narrowing the mode after the bytes are written
/// leaves them readable for as long as the write takes.
///
/// A temporary left by a crash is removed first rather than reopened: opening an existing
/// file keeps ITS mode, whatever this one asks for. `create_new` also refuses to follow a
/// symlink planted at the name.
pub(crate) fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// The rotation directory and any parent it needs, created `0700` — no one else lists the
/// archives. A directory that already exists keeps the mode its operator gave it: the
/// files in it are owner-only either way, and narrowing a directory gonk did not create is
/// not this function's call.
pub(crate) fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// The newest chunked snapshot's recorded time and total, never a graph name.
pub(crate) fn newest_chunked_measurement(
    dir: &Path,
    single_at: Option<i64>,
) -> Option<(Option<i64>, Measurement)> {
    chunked::headroom(dir, single_at)
}

fn backup_answer(
    settings: &Settings,
    report: String,
    started: Instant,
    system_read: bool,
) -> Representation {
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let warnings = headroom_warnings(settings, Ok(elapsed_ms), system_read);
    // ikigai-time retains only the first 80 characters of the flattened answer.
    // Keep the duration right after the archive name (whose line stays unchanged),
    // with no new field on disk and no new state in the registry.
    let (first, rest) = report
        .split_once('\n')
        .expect("each backup report starts with its name");
    let mut out = format!("{first}\n  runtime_ms {elapsed_ms}\n{rest}");
    append_headroom_warnings(&mut out, &warnings);
    plain(out)
}

fn runtime_from_answer(answer: &str) -> Option<u64> {
    let mut words = answer.split_whitespace();
    if words.next()? != "backup" {
        return None;
    }
    words.next()?; // archive name
    if words.next()? != "runtime_ms" {
        return None;
    }
    words.next()?.parse().ok()
}

/// The last scheduled run, as recorded in the existing (volatile) job answer.
pub(crate) fn last_runtime(jobs: Option<&JobRegistry>) -> Measurement {
    let jobs = jobs.ok_or("No backup timer is scheduled.")?;
    let job = jobs
        .health()
        .into_iter()
        .find(|job| job.target == BACKUP)
        .ok_or("No backup timer is scheduled.")?;
    if job.runs == 0 {
        return Err("The scheduled backup has not completed a run yet.");
    }
    if job.last_output.starts_with("error: timeout: job exceeded ") {
        return Err("The last scheduled run timed out.");
    }
    runtime_from_answer(&job.last_output)
        .ok_or("Runtime is not recorded for the last scheduled run.")
}

fn headroom_warnings(settings: &Settings, runtime: Measurement, system_read: bool) -> Vec<String> {
    let mut rows =
        crate::headroom::rows(&settings.store_path, &settings.dir, runtime, false, 0, None);
    warnings_for_caller(&mut rows, system_read)
}

fn warnings_for_caller(rows: &mut Vec<crate::headroom::Row>, system_read: bool) -> Vec<String> {
    if !system_read {
        rows.retain(|row| row.id != "store-free" && row.id != "backup-free");
    }
    // Past the frame, `past_the_pipe` already names the archive and the by-name restore that
    // carries it (ledger #4832), so the frame row's act-now sentence would only repeat it with
    // weaker advice. The headroom table keeps the row; only the sentence is dropped.
    rows.retain(|row| {
        !(row.id == "restore-frame" && row.current.is_some_and(|bytes| bytes > PIPE_MAX_BYTES))
    });
    crate::headroom::warnings(rows)
}

fn append_headroom_warnings(out: &mut String, warnings: &[String]) {
    for warning in warnings {
        out.push_str("  ");
        out.push_str(warning);
        out.push('\n');
    }
}

// ---------------------------------------------------------------- the status

struct Status {
    backups: Backups,
}

#[async_trait]
impl Endpoint for Status {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        match inv.request.verb {
            Verb::Source => {
                let json =
                    crate::web::response_face(inv, "text/plain", &["text/plain", JSON])? == JSON;
                if json {
                    Ok(Representation::new(
                        ReprType::new(JSON).with_param("charset", "utf-8"),
                        self.json(inv.capability.allows(crate::system::CAP_READ))
                            .into_bytes(),
                    ))
                } else {
                    Ok(plain(
                        self.text(inv.capability.allows(crate::system::CAP_READ)),
                    ))
                }
            }
            other => Err(unsupported("gonk-backup-status", other)),
        }
    }

    fn name(&self) -> &str {
        "gonk-backup-status"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-backup-status")
            .title("When the last good backup was, and whether the timer is still alive")
            .summary(
                "Answers from both sides: the newest archive actually on disk with its \
                 per-graph counts and digests, the whole rotation set, and — when a backup \
                 is scheduled — the timer's own health (runs, time since the last run, time \
                 since the last SUCCESS, failures in a row). A job that HANGS reads STALE \
                 forever and never reads FAILING, so a schedule without this manufactures \
                 confidence rather than providing it.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(CAP_BACKUP)
            .input(
                ArgSpec::new("as")
                    .summary("the representation to answer in")
                    .class(XSD_STRING)
                    .one_of(["text/plain", JSON])
                    .default_value("text/plain")
                    .optional(),
            )
            .output("text/plain")
            .output(JSON)
    }
}

impl Status {
    fn text(&self, system_read: bool) -> String {
        let settings = &self.backups.settings;
        let found = archives(&settings.dir);
        let mut out = format!("backups in {}\n", settings.dir.display());
        match settings.every {
            Some(every) => out.push_str(&format!(
                "  schedule  every {} — keep {}\n",
                humanize(every),
                settings.keep
            )),
            None => out.push_str(&format!(
                "  schedule  OFF (gonk.backup.every = \"off\") — keep {}\n",
                settings.keep
            )),
        }
        let chunks = chunked::newest(&settings.dir);
        let single_time = found
            .last()
            .and_then(|a| a.meta.as_deref())
            .and_then(|m| field(m, "taken_at_ms"))
            .and_then(|v| v.parse::<u64>().ok());
        if let Some(latest) =
            chunks.filter(|latest| single_time.is_none_or(|s| latest.taken_at_ms >= s))
        {
            out.push_str(&format!(
                "  newest    {} (per-graph pieces)\n{}",
                latest.name, latest.text
            ));
        } else {
            match found.last() {
                None => out.push_str(
                    "  ⚠ NO BACKUP HAS EVER BEEN TAKEN — there is nothing here to restore\n",
                ),
                Some(newest) => {
                    out.push_str(&format!("  newest    {}\n", newest.name));
                    if let Some(sentence) = past_the_pipe(&newest.name, newest.bytes) {
                        out.push_str(&format!("    ⚠ {sentence}\n"));
                    }
                    match &newest.meta {
                        None => out.push_str(
                            "    ⚠ no sidecar: this archive was written but its counts were not \
                         recorded. Treat it as unverified.\n",
                        ),
                        Some(meta) => {
                            for key in [
                                "taken_at",
                                "quads",
                                "nquads_bytes",
                                "archive_bytes",
                                "nquads_sha256",
                            ] {
                                if let Some(value) = field(meta, key) {
                                    out.push_str(&format!("    {key:<14} {value}\n"));
                                }
                            }
                            out.push_str(&format!("    graphs         {}\n", graph_line(meta)));
                            match field(meta, "scripts_archive") {
                            Some(scripts) => out.push_str(&format!(
                                "    scripts        {scripts}: {} script(s), {} file(s)\n",
                                field(meta, "scripts_names").unwrap_or_default(),
                                field(meta, "scripts_files").unwrap_or_default()
                            )),
                            None => out.push_str(
                                "    scripts        not in this backup (no script family bound, \
                                 or taken before ledger #1175)\n",
                            ),
                        }
                            out.push_str(&rehearse::status_line(
                                rehearse::sidecar_record(meta).as_ref(),
                            ));
                        }
                    }
                }
            }
        }
        out.push_str(&rehearse::failing_line(settings));
        out.push_str(&format!("  rotation  {} archive(s)\n", found.len()));
        for archive in &found {
            out.push_str(&format!(
                "    {:>10}  {} — {}\n",
                archive.bytes,
                archive.name,
                rehearse::rotation_word(
                    archive
                        .meta
                        .as_deref()
                        .and_then(rehearse::sidecar_record)
                        .as_ref()
                )
            ));
        }
        out.push_str(&self.health_text());
        append_headroom_warnings(&mut out, &self.warnings(system_read));
        out
    }

    /// The timer half. Facts, not a verdict — but the facts are chosen so that the two
    /// failure shapes a 24-hour job has are both visible: never fired (`runs 0`, `since
    /// last` growing) and firing but failing (`failures in a row`).
    fn health_text(&self) -> String {
        let Some(jobs) = &self.backups.jobs else {
            return "  timer     not scheduled in this process\n".to_string();
        };
        let health = jobs.health();
        let Some(job) = health.iter().find(|job| job.target == BACKUP) else {
            return "  ⚠ timer  a registry exists but NO JOB fires urn:iki:gonk:backup — \
                    nothing is taking backups\n"
                .to_string();
        };
        let mut out = format!(
            "  timer     job #{} every {} — {} run(s)\n",
            job.id,
            humanize(job.interval),
            job.runs
        );
        out.push_str(&self.next_line());
        match job.since_last {
            None => out.push_str(
                "    has not fired since this server started: the first run is phased to the \
                 newest archive, so `next run` above is when it is due — past that, the timer \
                 is wedged.\n",
            ),
            Some(since) => out.push_str(&format!("    since last run      {}\n", humanize(since))),
        }
        match job.since_last_success {
            None if job.runs > 0 => out.push_str(
                "    ⚠ has NEVER SUCCEEDED — every run so far failed\n"
                    .to_string()
                    .as_str(),
            ),
            None => {}
            Some(since) => out.push_str(&format!("    since last success  {}\n", humanize(since))),
        }
        if job.failures_in_a_row > 0 {
            out.push_str(&format!(
                "    ⚠ {} failure(s) in a row\n",
                job.failures_in_a_row
            ));
        }
        if !job.last_output.is_empty() {
            out.push_str(&format!("    last                {}\n", job.last_output));
        }
        out
    }

    /// When the timer's next run is due, against the server's clock — or that one is running.
    fn next_line(&self) -> String {
        match self.backups.next.due_ms() {
            Some(due) => {
                let now = self.backups.next.now_ms();
                let when = if due >= now {
                    format!("in {}", humanize(Duration::from_millis(due - now)))
                } else {
                    format!("⚠ {} OVERDUE", humanize(Duration::from_millis(now - due)))
                };
                format!("    next run            {} ({when})\n", stamp_iso(due))
            }
            None => "    next run            — a run is in progress\n".to_string(),
        }
    }

    fn warnings(&self, system_read: bool) -> Vec<String> {
        headroom_warnings(
            &self.backups.settings,
            last_runtime(self.backups.jobs.as_ref()),
            system_read,
        )
    }

    /// The JSON face: the newest sidecar verbatim under `newest`, the rotation set, and the
    /// timer's health. The sidecar is passed through rather than re-rendered so that what a
    /// query reads is exactly what the backup recorded.
    fn json(&self, system_read: bool) -> String {
        let settings = &self.backups.settings;
        let found = archives(&settings.dir);
        let mut newest = found
            .last()
            .and_then(|a| a.meta.clone())
            .unwrap_or_else(|| "null".to_string());
        let single_time = field(&newest, "taken_at_ms").and_then(|v| v.parse::<u64>().ok());
        let mut chunks_newest = false;
        if let Some(latest) = chunked::newest(&settings.dir)
            .filter(|latest| single_time.is_none_or(|s| latest.taken_at_ms >= s))
        {
            newest = latest.json.to_string();
            chunks_newest = true;
        }
        // The newest single-file archive past the pipe (ledger #4832), chosen by the text
        // face's own rule: whenever the text prints the sentence, sidecar or none, so does
        // `pipe`, and `pipe` is null exactly when the text says nothing.
        let pipe = found
            .last()
            .filter(|_| !chunks_newest)
            .and_then(|a| past_the_pipe(&a.name, a.bytes))
            .map(|sentence| quote(&sentence))
            .unwrap_or_else(|| "null".to_string());
        let rotation: Vec<String> = found
            .iter()
            .map(|a| {
                let record = a.meta.as_deref().and_then(rehearse::sidecar_record);
                format!(
                    "{{\"name\":{},\"bytes\":{},\"rehearsal\":{}}}",
                    quote(&a.name),
                    a.bytes,
                    serde_json::to_string(&record).expect("a record serializes")
                )
            })
            .collect();
        let schedule = match settings.every {
            Some(every) => quote(&humanize(every)),
            None => "null".to_string(),
        };
        let timer = match &self.backups.jobs {
            None => "null".to_string(),
            Some(jobs) => match jobs.health().into_iter().find(|job| job.target == BACKUP) {
                None => "null".to_string(),
                Some(job) => format!(
                    "{{\"id\":{},\"runs\":{},\"interval_seconds\":{},\"next_run_due\":{},\
                     \"seconds_since_last_run\":{},\"seconds_since_last_success\":{},\
                     \"failures_in_a_row\":{},\"last_output\":{}}}",
                    job.id,
                    job.runs,
                    job.interval.as_secs(),
                    self.backups
                        .next
                        .due_ms()
                        .map(|due| quote(&stamp_iso(due)))
                        .unwrap_or_else(|| "null".to_string()),
                    job.since_last
                        .map(|d| d.as_secs().to_string())
                        .unwrap_or_else(|| "null".to_string()),
                    job.since_last_success
                        .map(|d| d.as_secs().to_string())
                        .unwrap_or_else(|| "null".to_string()),
                    job.failures_in_a_row,
                    quote(&job.last_output),
                ),
            },
        };
        format!(
            "{{\"directory\":{},\"keep\":{},\"schedule\":{},\"newest\":{},\
             \"rotation\":[{}],\"rehearsal_failing\":{},\"timer\":{},\"pipe\":{},\
             \"headroom_warnings\":{}}}\n",
            quote(&settings.dir.display().to_string()),
            settings.keep,
            schedule,
            newest,
            rotation.join(","),
            rehearse::failing_json(settings),
            timer,
            pipe,
            serde_json::json!(self.warnings(system_read)),
        )
    }
}

// ---------------------------------------------------------------- reading one back

fn check_bytes(bytes: u64, max: u64) -> Result<()> {
    if bytes > max {
        return Err(Error::OverBudget {
            detail: format!("backup archive exceeds the {max}-byte limit"),
        });
    }
    Ok(())
}

fn read_archive_bytes(path: &Path, max: u64) -> Result<Vec<u8>> {
    let read_error = |e| Error::NotFound(format!("reading archive {}: {e}", path.display()));
    let file = std::fs::File::open(path).map_err(read_error)?;
    // Reject large files before allocating. Also bound the read itself: the file may
    // grow after metadata was read, or report a length smaller than its contents.
    check_bytes(file.metadata().map_err(read_error)?.len(), max)?;
    read_archive_input(file, max).map_err(|e| match e {
        Error::OverBudget { .. } => e,
        other => Error::Endpoint(format!("reading archive {}: {other}", path.display())),
    })
}

fn read_archive_input(reader: impl std::io::Read, max: u64) -> Result<Vec<u8>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    reader
        .take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| Error::Endpoint(format!("reading archive: {e}")))?;
    check_bytes(bytes.len() as u64, max)?;
    Ok(bytes)
}

fn check_restore_input(content: &[u8]) -> Result<()> {
    check_restore_size(content.len() as u64, content.starts_with(&[0x1f, 0x8b]))
}

fn check_restore_size(bytes: u64, gzip: bool) -> Result<()> {
    check_bytes(bytes, ARCHIVE_MAX_BYTES)?;
    if !gzip {
        check_bytes(bytes, RESTORE_MAX_BYTES)?;
    }
    Ok(())
}

struct ReadArchive {
    backups: Backups,
}

#[async_trait]
impl Endpoint for ReadArchive {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        let name = inv
            .bindings
            .get("name")
            .ok_or_else(|| Error::MissingArgument("name".to_string()))?;
        match inv.request.verb {
            Verb::Exists => {
                let there = archive_path(&self.backups.settings.dir, name)
                    .map(|path| path.is_file())
                    .unwrap_or(false);
                Ok(plain(format!("{there}\n")))
            }
            Verb::Source => {
                let path = archive_path(&self.backups.settings.dir, name)?;
                let bytes = read_archive_bytes(&path, ARCHIVE_MAX_BYTES)?;
                Ok(Representation::new(ReprType::new(GZIP), bytes))
            }
            other => Err(unsupported("gonk-backup-archive", other)),
        }
    }

    /// A `Source` as a body over the file (ledger #2730): an [`ArchiveFile`], so a download
    /// holds a chunk at a time rather than the archive, and a door that serves ranges can
    /// resume one. The same refusals as [`invoke`](Self::invoke): a name outside the rotation
    /// directory, a missing file, and an archive over [`ARCHIVE_MAX_BYTES`].
    async fn invoke_body(&self, inv: &Invocation<'_>) -> Result<Representation<Body>> {
        if inv.request.verb != Verb::Source {
            return self.invoke(inv).await.map(Representation::into_body);
        }
        let name = inv
            .bindings
            .get("name")
            .ok_or_else(|| Error::MissingArgument("name".to_string()))?;
        let path = archive_path(&self.backups.settings.dir, name)?;
        let file = ArchiveFile::open(&self.backups.settings.dir, name, path)?;
        Ok(Representation::from_body(
            ReprType::new(GZIP),
            Body::replay(file),
        ))
    }

    fn name(&self) -> &str {
        "gonk-backup-archive"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-backup-archive")
            .title("One archive's bytes, by name")
            .summary(
                "Reads one archive out of this server's backup directory as \
                 `application/gzip`. This is what makes a backup reachable at all without \
                 linking a filesystem family into a server that holds the dataset: pipe it \
                 into `urn:iki:gonk:restore` to verify it, or off the machine to have a \
                 copy somewhere the disk holding the data is not. `{name}` is a bare file \
                 name in that directory — `urn:iki:gonk:backup:status` lists them. \
                 Archives over 2 GiB are refused with OverBudget, never truncated. The \
                 answer is a body over the file, read a chunk at a time: seekable, with the \
                 archive's content id (which the sidecar records) as its strong validator, \
                 so a door that serves byte ranges can resume an interrupted download.",
            )
            .verb(Verb::Source)
            .verb(Verb::Exists)
            .verb(Verb::Meta)
            .requires(CAP_BACKUP)
            .input(
                ArgSpec::new("name")
                    .summary("the archive's file name, as `urn:iki:gonk:backup:status` lists it")
                    .class(XSD_STRING)
                    .binding(),
            )
            .output(GZIP)
            // `Exists` answers `true`/`false` as text, which is a second face and therefore
            // a second declaration: a face the manifold does not announce is one no caller
            // can plan for.
            .output("text/plain")
    }
}

/// The largest chunk an [`ArchiveFile`] reader yields.
const ARCHIVE_CHUNK: u64 = 64 * 1024;

/// One archive on disk as a body that can be read again (ledger #2730): what [`ARCHIVE`]'s
/// `Source` answers, in place of the whole file read into memory first.
///
/// - **Seekable, with its length**: every reader is a fresh handle on the path, from byte 0
///   or any offset, reading chunks of at most [`ARCHIVE_CHUNK`]. Memory stays one chunk
///   whatever the archive's size.
/// - **A strong validator**: the archive's content id. The backup records it in the sidecar
///   when it writes the archive (`archive_content_id`, `scripts_archive_content_id`), from the
///   bytes it holds then, as it records the SHA-256; an archive whose sidecar does not (one
///   taken before #2730, or no sidecar) is hashed by one reader the first time it is asked
///   for. A seekable body with a length and a strong validator is what an HTTP door answers
///   `206` over, so an interrupted download resumes with `Range` / `If-Range`.
/// - **Never torn**: the file's version (length, mtime, inode) is taken at open and checked
///   when each reader opens and when it ends. An archive replaced or written in place since
///   ends the reader with [`Error::Conflict`], never a short or spliced body. The rotation
///   writes an archive once, through a temporary name, so the only change it makes is a prune.
struct ArchiveFile {
    path: PathBuf,
    version: FileVersion,
    /// The content id the sidecar recorded for exactly this length, if it did.
    recorded: Option<ContentId>,
    hashed: std::sync::OnceLock<Option<ContentId>>,
}

/// What [`ArchiveFile`] compares to tell an archive has changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileVersion {
    len: u64,
    modified: Option<std::time::SystemTime>,
    inode: u64,
}

impl FileVersion {
    fn of(meta: &std::fs::Metadata) -> Self {
        #[cfg(unix)]
        let inode = std::os::unix::fs::MetadataExt::ino(meta);
        #[cfg(not(unix))]
        let inode = 0;
        FileVersion {
            len: meta.len(),
            modified: meta.modified().ok(),
            inode,
        }
    }
}

impl ArchiveFile {
    /// The archive at `path` (named `name` in `dir`), refused as [`read_archive_bytes`]
    /// refuses it: missing is `NotFound`, past [`ARCHIVE_MAX_BYTES`] is `OverBudget`.
    fn open(dir: &Path, name: &str, path: PathBuf) -> Result<Self> {
        let meta = std::fs::metadata(&path)
            .map_err(|e| Error::NotFound(format!("reading archive {}: {e}", path.display())))?;
        if !meta.is_file() {
            return Err(Error::NotFound(format!(
                "reading archive {}: not a file",
                path.display()
            )));
        }
        check_bytes(meta.len(), ARCHIVE_MAX_BYTES)?;
        let version = FileVersion::of(&meta);
        Ok(ArchiveFile {
            recorded: recorded_content_id(dir, name, version.len),
            path,
            version,
            hashed: std::sync::OnceLock::new(),
        })
    }

    fn reader(&self, offset: u64) -> ArchiveReader {
        use std::io::{Seek, SeekFrom};
        let opened = std::fs::File::open(&self.path)
            .map_err(|_| self.changed())
            .and_then(|mut file| {
                let now = file.metadata().map_err(|_| self.changed())?;
                if FileVersion::of(&now) != self.version {
                    return Err(self.changed());
                }
                file.seek(SeekFrom::Start(offset)).map_err(|e| {
                    Error::Endpoint(format!("reading archive {}: {e}", self.path.display()))
                })?;
                Ok(file)
            });
        match opened {
            Ok(file) => ArchiveReader {
                file: Some(file),
                remaining: self.version.len.saturating_sub(offset),
                path: self.path.clone(),
                version: self.version,
                failed: None,
            },
            Err(e) => ArchiveReader {
                file: None,
                remaining: 0,
                path: self.path.clone(),
                version: self.version,
                failed: Some(e),
            },
        }
    }

    fn changed(&self) -> Error {
        changed_while_read(&self.path)
    }
}

impl Replay for ArchiveFile {
    fn open(&self) -> ByteStream {
        Box::pin(self.reader(0))
    }

    fn open_at(&self, offset: u64) -> Option<ByteStream> {
        Some(Box::pin(self.reader(offset)))
    }

    fn len_hint(&self) -> Option<u64> {
        Some(self.version.len)
    }

    fn validator(&self) -> Option<ContentId> {
        if self.recorded.is_some() {
            return self.recorded;
        }
        *self.hashed.get_or_init(|| {
            let mut hasher = ContentHasher::new();
            let mut reader = self.reader(0);
            while let Some(chunk) = reader.next_chunk() {
                hasher.update(&chunk.ok()?);
            }
            Some(hasher.finish())
        })
    }
}

/// The content id the backup recorded for archive `name` of `len` bytes, from the sidecar it
/// wrote with it: a store archive's own, or the store sidecar of the same stamp for a scripts
/// archive. `None` when there is none, or it names another file or another length.
fn recorded_content_id(dir: &Path, name: &str, len: u64) -> Option<ContentId> {
    let (sidecar, prefix) = match name.strip_prefix(SCRIPTS_PREFIX) {
        Some(rest) => {
            let stamp = rest.strip_suffix(SCRIPTS_SUFFIX)?;
            (format!("gonk-store-{stamp}{ARCHIVE_SUFFIX}"), "scripts_")
        }
        None => (name.to_string(), ""),
    };
    let meta = std::fs::read_to_string(dir.join(format!("{sidecar}{META_SUFFIX}"))).ok()?;
    let says = |key: &str| field(&meta, &format!("{prefix}{key}"));
    if says("archive")? != name || says("archive_bytes")? != len.to_string() {
        return None;
    }
    ContentId::parse(&says("archive_content_id")?).ok()
}

/// One reader of an [`ArchiveFile`]: its own handle, the bytes the version at open leaves to
/// read, and the version to check again at the end.
struct ArchiveReader {
    /// The handle; `None` once the stream ended.
    file: Option<std::fs::File>,
    remaining: u64,
    path: PathBuf,
    version: FileVersion,
    failed: Option<Error>,
}

impl ArchiveReader {
    /// The next chunk, the error that ends the stream, or `None` at a clean end. One bounded
    /// blocking read on the polling thread, as a file body is read in ikigai-fs.
    fn next_chunk(&mut self) -> Option<Result<Bytes>> {
        use std::io::Read as _;
        if let Some(error) = self.failed.take() {
            self.file = None;
            return Some(Err(error));
        }
        let file = self.file.as_mut()?;
        if self.remaining == 0 {
            // The end: still the version this body opened, or the bytes read were torn.
            let now = file.metadata().map(|meta| FileVersion::of(&meta));
            self.file = None;
            return match now {
                Ok(now) if now == self.version => None,
                _ => Some(Err(self.changed())),
            };
        }
        let mut buf = vec![0u8; self.remaining.min(ARCHIVE_CHUNK) as usize];
        let read = loop {
            match file.read(&mut buf) {
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                other => break other,
            }
        };
        match read {
            // Shorter than the version at open: it shrank under the reader.
            Ok(0) => {
                self.file = None;
                Some(Err(self.changed()))
            }
            Ok(n) => {
                self.remaining -= n as u64;
                buf.truncate(n);
                Some(Ok(Bytes::from(buf)))
            }
            Err(e) => {
                self.file = None;
                Some(Err(Error::Endpoint(format!(
                    "reading archive {}: {e}",
                    self.path.display()
                ))))
            }
        }
    }

    fn changed(&self) -> Error {
        changed_while_read(&self.path)
    }
}

impl futures_core::Stream for ArchiveReader {
    type Item = Result<Bytes>;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        std::task::Poll::Ready(self.get_mut().next_chunk())
    }
}

fn changed_while_read(path: &Path) -> Error {
    Error::Conflict(format!(
        "archive {} changed while it was read",
        path.display()
    ))
}

// ---------------------------------------------------------------- restoring

/// The archive a restore loads: `content`, the archive itself (what the pipe fills), or
/// `archive`, the name of one in this server's backup directory (ledger #4832). Exactly one.
///
/// ★ By name, the archive never crosses a connection. A collected answer travels in one wire
/// frame ([`ikigai_wire::MAX_FRAME`], 64 MiB), so `source urn:iki:gonk:backup:archive:<name> |
/// sink urn:iki:gonk:restore` cannot carry an archive past it, and the backup writes single
/// files far larger than that. The name is read here, in process, through [`ARCHIVE`] itself
/// and under the CALLER's capability: the same name check (no separator, no `..`, an archive
/// suffix), the same `urn:cap:gonk:backup` it requires, and its body collected up to
/// [`ARCHIVE_MAX_BYTES`], the bound the inline form is checked against, so a by-name restore
/// holds no more than the inline one already does.
async fn restore_input<'a>(inv: &'a Invocation<'_>) -> Result<std::borrow::Cow<'a, [u8]>> {
    // A member is GIVEN when it carries a non-empty value, as `InputGroup` counts it: a
    // Sink's engine always sends `content`, empty when nothing is piped, so the cli's
    // `sink urn:iki:gonk:restore archive=<name> into=<dir>` arrives with an empty `content`.
    let content = inv.optional_arg("content")?.filter(|c| !c.is_empty());
    let archive = inv.optional_str("archive")?.filter(|a| !a.is_empty());
    match (content, archive) {
        (Some(content), None) => Ok(std::borrow::Cow::Borrowed(content)),
        (None, Some(name)) => {
            let target = iri(&ARCHIVE.replace("{name}", name))?;
            let answer = inv.issue_body(Request::new(Verb::Source, target)).await?;
            let cap = usize::try_from(ARCHIVE_MAX_BYTES).unwrap_or(usize::MAX);
            let bytes = answer.bytes.collect(cap).await?;
            Ok(std::borrow::Cow::Owned(bytes.to_vec()))
        }
        (Some(_), Some(_)) => Err(Error::InvalidArgument {
            name: "archive".to_string(),
            detail: RESTORE_BOTH.to_string(),
        }),
        (None, None) => Err(Error::InvalidArgument {
            name: "content".to_string(),
            detail: RESTORE_NEITHER.to_string(),
        }),
    }
}

/// The refusal of a restore given both `content` and `archive`.
pub const RESTORE_BOTH: &str = "a restore takes exactly one of `content` (the archive itself, \
     from the pipe) and `archive` (the name of an archive in this server's backup directory), \
     and was given both";

/// The refusal of a restore given neither `content` nor `archive`.
pub const RESTORE_NEITHER: &str = "a restore takes exactly one of `content` (the archive \
     itself, from the pipe) and `archive` (the name of an archive in this server's backup \
     directory), and was given neither";

/// The `archive` argument both restores take (ledger #4832). Optional: the contract's
/// [`restore_inputs`] group says "exactly one of `content` and `archive`".
///
/// ⚠ Its extra capability is not declared. Given `archive=`, the inner read of
/// `urn:iki:gonk:backup:archive:{name}` needs `urn:cap:gonk:backup`, which the kernel enforces
/// under the caller's capability, so a holder of `urn:cap:gonk:restore` alone is offered the
/// restore and then denied the by-name form. It is NOT added to the endpoint's `requires`,
/// because the piped form (`content`) needs only `urn:cap:gonk:restore` and must keep its
/// declared authority. It will be declared on this argument (`ArgSpec::requires`) once
/// ikigai-core's per-argument capabilities (0.5.11) are released; the pinned 0.5.8 has none.
fn archive_arg() -> ArgSpec {
    ArgSpec::new("archive")
        .summary(
            "the name of an archive in this server's backup directory, as \
             `urn:iki:gonk:backup:status` lists it, read in process through \
             `urn:iki:gonk:backup:archive:{name}` under the caller's capability (so this form, \
             and only this one, also needs `urn:cap:gonk:backup`), and so never carried across \
             a connection. Give exactly one of `content` and `archive`",
        )
        .class(XSD_STRING)
        .optional()
}

/// The `content` argument both restores take: the archive itself, what the pipe fills.
/// Optional, in the "exactly one of `content` and `archive`" group (ledger #4832).
fn content_arg(what: &str) -> ArgSpec {
    ArgSpec::new("content")
        .summary(format!(
            "{what}; filled from the pipe. Give exactly one of `content` and `archive`"
        ))
        .class(XSD_STRING)
        .optional()
}

/// The relation between the two: exactly one, and a pipe fills `content`.
fn restore_inputs() -> InputGroup {
    InputGroup::exactly_one(["content", "archive"]).pipe("content")
}

struct Restore {
    backups: Backups,
}

#[async_trait]
impl Endpoint for Restore {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        match inv.request.verb {
            Verb::Sink => self.restore(inv).await,
            other => Err(unsupported("gonk-restore", other)),
        }
    }

    fn name(&self) -> &str {
        "gonk-restore"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-restore")
            .title("Load a backup into a NEW store directory, and verify it")
            .summary(
                "Expands the archive (gzip or plain N-Quads: piped as `content`, or named as \
                 `archive` and read in process), opens a store at \
                 `into`, loads every quad, and then compares the restored dataset's GRAPH \
                 SET and PER-GRAPH counts against the archive — not just a total, because a \
                 total is exactly what a collapsed-to-one-graph dump preserves. `into` must \
                 not exist or must be empty, and may not be the live store: a merge into a \
                 non-empty dataset is a UNION, which resurrects deleted items and can never \
                 reproduce the state that was backed up. The store is built under a \
                 temporary name beside `into` and renamed to `into` only once it verifies, \
                 so a refused restore leaves nothing there and a retry into the same path \
                 is not refused as a merge. Swapping the restored directory into place is an \
                 operator's act with this server stopped.",
            )
            .verb(Verb::Sink)
            .verb(Verb::Meta)
            .requires(CAP_RESTORE)
            .input(content_arg(
                "the archive: gzip (at most 2 GiB, expanding to at most 1 GiB) or plain \
                 N-Quads (at most 1 GiB)",
            ))
            .input(archive_arg())
            .group(restore_inputs())
            .input(
                ArgSpec::new("into")
                    .summary(
                        "the NEW store directory to build — absent or empty, never the live one",
                    )
                    .class(XSD_STRING),
            )
            .output("text/plain")
    }
}

/// Open the NEW store a restore builds, at `into`, with its load cap raised to
/// [`RESTORE_MAX_BYTES`] so that every document the decompressor hands over can be loaded
/// (ledger [#1664](http://localhost:1062/l/default/item/1664)). Only this store: the live
/// store keeps the default cap, because its load door serves callers, not an archive.
fn restore_store(into: &Path) -> Result<ikigai_store::DurableStore> {
    let store = ikigai_store::DurableStore::open(into)
        .map_err(|e| Error::Endpoint(format!("opening a store at {}: {e}", into.display())))?;
    let cap = usize::try_from(RESTORE_MAX_BYTES).unwrap_or(usize::MAX);
    Ok(store.with_max_load_bytes(cap))
}

impl Restore {
    async fn restore(&self, inv: &Invocation<'_>) -> Result<Representation> {
        let into = PathBuf::from(inv.inline_str("into")?);
        self.check_target(&into)?;
        let content = restore_input(inv).await?;
        let content: &[u8] = &content;
        check_restore_input(content)?;
        let (nquads, how) = if content.starts_with(&[0x1f, 0x8b]) {
            let expanded = inv
                .issue(
                    Request::new(Verb::Source, iri("urn:decompress:gzip")?)
                        .with_arg("content", ArgRef::Inline(content.to_vec()))
                        .with_arg("as", ArgRef::Inline(N_QUADS.as_bytes().to_vec()))
                        .with_arg(
                            "max-bytes",
                            ArgRef::Inline(RESTORE_MAX_BYTES.to_string().into_bytes()),
                        ),
                )
                .await?;
            (expanded.bytes, "gzip")
        } else {
            (content.to_vec(), "plain n-quads")
        };
        let expected = blank_graphs_by_shape(counts_in_nquads(&nquads)?);
        let expected_total: u64 = expected.values().sum();

        // ★ Built under a temporary name beside `into`, renamed to `into` only once it has
        // verified (ledger #1698). Every refusal from here on, the load's and the verifier's,
        // drops `staging`, which removes what this restore wrote; before, the directory was
        // left holding a half-built store, and a retry into the same path was refused as a
        // MERGE by `check_target`.
        let staging = Staging::begin(&into)?;
        let actual = load_and_verify(staging.path(), nquads, &expected, expected_total).await?;
        staging.finish(&into)?;

        let mut report = format!(
            "restored {expected_total} quads into {} ({how}, sha256 {})\n",
            into.display(),
            digest(content)
        );
        for (graph, count) in &actual {
            report.push_str(&format!("  {count:>8}  {}\n", shown(graph)));
        }
        report.push_str(
            "  graph set and per-graph counts match the archive exactly\n  this server still \
             holds the LIVE store; to adopt this one, stop gonk and swap the directories\n",
        );
        Ok(plain(report))
    }

    /// `into` is not the live store, and is not a directory that already holds something.
    fn check_target(&self, into: &Path) -> Result<()> {
        let live = &self.backups.settings.store_path;
        let same = into == live
            || match (std::fs::canonicalize(into), std::fs::canonicalize(live)) {
                (Ok(a), Ok(b)) => a == b,
                _ => false,
            };
        if same {
            return Err(Error::InvalidArgument {
                name: "into".to_string(),
                detail: format!(
                    "{} is the LIVE store this server holds. A restore replaces; loading an \
                     archive over a live dataset merges, which resurrects deleted items and \
                     can never reproduce the backed-up state. Restore into a new directory \
                     and swap it in with the server stopped.",
                    live.display()
                ),
            });
        }
        if into.is_dir() {
            let empty = std::fs::read_dir(into)
                .map(|mut entries| entries.next().is_none())
                .unwrap_or(false);
            if !empty {
                return Err(Error::InvalidArgument {
                    name: "into".to_string(),
                    detail: format!(
                        "{} is not empty. Restoring into a non-empty store is a MERGE, not a \
                         restore: the union of two datasets brings back everything either of \
                         them deleted. Name a directory that does not exist yet.",
                        into.display()
                    ),
                });
            }
        } else if into.exists() {
            return Err(Error::InvalidArgument {
                name: "into".to_string(),
                detail: format!("{} exists and is not a directory", into.display()),
            });
        }
        Ok(())
    }
}

/// The directory a restore builds, under a temporary name beside `into`, until it has
/// verified (ledger [#1698](http://localhost:1062/l/default/item/1698)).
///
/// Dropped without [`finish`](Self::finish), on any refusal or a panic, it removes the
/// temporary directory and every ancestor of `into` it created, so a refused restore leaves
/// the filesystem as it found it. The name is visible, not a dotfile, so a restore killed
/// outright (where no destructor runs) leaves something an operator can see and delete:
/// `<into>.restoring-<pid>-<n>`.
struct Staging {
    temporary: PathBuf,
    /// Whether this restore created `temporary`: a name that was already there is never
    /// removed, since it is not this restore's.
    made: bool,
    /// The ancestors of `into` that did not exist, deepest first.
    created: Vec<PathBuf>,
    finished: bool,
}

impl Staging {
    fn begin(into: &Path) -> Result<Staging> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);

        let name = into.file_name().ok_or_else(|| Error::InvalidArgument {
            name: "into".to_string(),
            detail: format!("{} does not name a directory to create", into.display()),
        })?;
        let parent = match into.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let mut created = Vec::new();
        let mut ancestor = Some(parent.as_path());
        while let Some(dir) = ancestor {
            if dir.as_os_str().is_empty() || dir.exists() {
                break;
            }
            created.push(dir.to_path_buf());
            ancestor = dir.parent();
        }
        let temporary = parent.join(format!(
            "{}.restoring-{}-{}",
            name.to_string_lossy(),
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        // From here a refusal drops `staging`, which removes whatever was created.
        let mut staging = Staging {
            temporary,
            made: false,
            created,
            finished: false,
        };
        std::fs::create_dir_all(&parent)
            .map_err(|e| Error::Endpoint(format!("creating {}: {e}", parent.display())))?;
        // `create_dir`, not `create_dir_all`: a name that already exists is not this restore's.
        std::fs::create_dir(&staging.temporary).map_err(|e| {
            Error::Endpoint(format!("creating {}: {e}", staging.temporary.display()))
        })?;
        staging.made = true;
        Ok(staging)
    }

    fn path(&self) -> &Path {
        &self.temporary
    }

    /// Rename the verified store to `into`. `into` is absent or an empty directory
    /// ([`Restore::check_target`]), and POSIX `rename` replaces an empty directory and refuses
    /// a non-empty one, so a directory filled meanwhile by someone else is refused here, not
    /// merged, and this restore's copy is removed.
    fn finish(mut self, into: &Path) -> Result<()> {
        std::fs::rename(&self.temporary, into).map_err(|e| {
            Error::Endpoint(format!(
                "moving the restored store from {} to {}: {e}. Nothing was left behind",
                self.temporary.display(),
                into.display()
            ))
        })?;
        self.finished = true;
        Ok(())
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        // Best effort, and quiet: the refusal that brought us here is the answer.
        if self.made {
            let _ = std::fs::remove_dir_all(&self.temporary);
        }
        for dir in &self.created {
            // `remove_dir`, never `_all`: an ancestor someone else wrote into meanwhile stays.
            let _ = std::fs::remove_dir(dir);
        }
    }
}

/// Load `nquads` into a new store at `dir` and compare its graph set and per-graph counts
/// with `expected`; the restored counts on success. The store is closed when this returns,
/// either way, so its directory can be renamed or removed.
async fn load_and_verify(
    dir: &Path,
    nquads: Vec<u8>,
    expected: &BTreeMap<String, u64>,
    expected_total: u64,
) -> Result<BTreeMap<String, u64>> {
    let store = restore_store(dir)?;
    // A kernel of its own over the NEW store. The restore goes through
    // `urn:iki:store:load` — the same door a bulk load comes in by anywhere else —
    // rather than through a private back entrance, and it runs under exactly the write
    // token that door enforces.
    let restored = crate::with_stream_budget(Kernel::new(Arc::new(ikigai_store::space(store))));
    let write = Capability::scoped([ikigai_store::CAP_WRITE]);
    // Moved, not cloned: nothing below reads the document again, and at the bound it is a
    // gibibyte held twice for nothing.
    restored
        .issue(
            Request::new(Verb::Sink, iri("urn:iki:store:load")?)
                .with_arg("content", ArgRef::Inline(nquads))
                .with_arg("format", ArgRef::Inline(N_QUADS.as_bytes().to_vec())),
            &write,
        )
        .await?;

    // ★ The verifier's count is a whole-dataset query too, so it holds the backup's
    // budget grant (ledger #979): on the restored store's 5 s base, a dataset that grew
    // past it would fail the verification of a restore that succeeded. Measured
    // 2026-10-09: the whole restore of the live dataset, count included, took 2.9 s.
    // It needs no ANSWER grant (ledger #993): its answer is one row per graph, far
    // inside the store's base of 100,000 rows and 16 MiB.
    let read = Capability::scoped([ikigai_store::CAP_READ, JOB_BUDGET]);
    let actual = blank_graphs_by_shape(graph_counts(&restored, &read).await?);
    let actual_total: u64 = actual.values().sum();
    // Drop the store so the RocksDB lock is released before the directory is renamed into
    // place, or removed.
    drop(restored);

    let mut differences: Vec<String> = Vec::new();
    for (graph, count) in expected {
        match actual.get(graph) {
            Some(got) if got == count => {}
            Some(got) => {
                differences.push(format!("{}: archive {count}, restored {got}", shown(graph)))
            }
            None => differences.push(format!("{}: in the archive, MISSING", shown(graph))),
        }
    }
    for graph in actual.keys() {
        if !expected.contains_key(graph) {
            differences.push(format!("{}: restored, NOT in the archive", shown(graph)));
        }
    }
    if !differences.is_empty() {
        return Err(Error::Endpoint(format!(
            "the restored dataset does not match the archive:\n  {}\n  (archive \
             {expected_total} quads in {} graph(s); restored {actual_total} in {}; nothing \
             was left behind)",
            differences.join("\n  "),
            expected.len(),
            actual.len()
        )));
    }
    Ok(actual)
}

/// The per-graph counts of a dataset, read through `urn:iki:store:select`.
async fn graph_counts(kernel: &Kernel, capability: &Capability) -> Result<BTreeMap<String, u64>> {
    let query = "SELECT ?g (COUNT(*) AS ?n) WHERE { { GRAPH ?g { ?s ?p ?o } } UNION \
                 { ?s ?p ?o } } GROUP BY ?g";
    let results = kernel
        .issue(
            Request::new(Verb::Source, iri(BACKUP_SELECT)?)
                .with_arg("query", ArgRef::Inline(query.as_bytes().to_vec()))
                .with_arg(
                    "as",
                    ArgRef::Inline(b"application/sparql-results+json".to_vec()),
                ),
            capability,
        )
        .await?;
    let parser = QueryResultsParser::from_format(QueryResultsFormat::Json);
    let Ok(ReaderQueryResultsParserOutput::Solutions(solutions)) =
        parser.for_reader(results.bytes.as_slice())
    else {
        return Err(Error::Endpoint(
            "counting the restored graphs: not a solution set".into(),
        ));
    };
    let mut counts = BTreeMap::new();
    for solution in solutions {
        let solution = solution.map_err(|e| Error::Endpoint(format!("counting: {e}")))?;
        let key = match solution.get("g") {
            None => DEFAULT_GRAPH_KEY.to_string(),
            Some(Term::NamedNode(node)) => node.as_str().to_string(),
            Some(Term::BlankNode(node)) => format!("_:{}", node.as_str()),
            other => {
                return Err(Error::Endpoint(format!(
                    "a graph that is not an IRI: {other:?}"
                )))
            }
        };
        let Some(Term::Literal(literal)) = solution.get("n") else {
            return Err(Error::Endpoint("a count that is not a literal".into()));
        };
        let count: u64 = literal
            .value()
            .parse()
            .map_err(|_| Error::Endpoint("a count that is not a number".into()))?;
        counts.insert(key, count);
    }
    Ok(counts)
}

/// Re-key blank-node graphs by what survives a load: their number and their sizes.
///
/// A blank-node graph label is local to the document that wrote it, and the store mints its
/// own on load, so a comparison keyed by label could never match (ledger #737). Each side's
/// blank graphs are renamed `_:blank-graph-1…n` in order of size, which makes the per-graph
/// comparison a comparison of the two multisets of sizes; named and default graphs are
/// untouched.
fn blank_graphs_by_shape(counts: BTreeMap<String, u64>) -> BTreeMap<String, u64> {
    let mut named = BTreeMap::new();
    let mut sizes: Vec<u64> = Vec::new();
    for (graph, count) in counts {
        if graph.starts_with("_:") {
            sizes.push(count);
        } else {
            named.insert(graph, count);
        }
    }
    sizes.sort_unstable();
    for (n, count) in sizes.into_iter().enumerate() {
        named.insert(format!("_:blank-graph-{}", n + 1), count);
    }
    named
}

// ---------------------------------------------------------------- the scripts

/// The scripts archive taken with the store archive `store_archive`, by name, or `None` for a
/// name that is not one of this server's store archives.
///
/// ```
/// use ikigai_gonk::backup::scripts_archive_for;
/// assert_eq!(
///     scripts_archive_for("gonk-store-2026-10-10T120000Z.nq.gz").as_deref(),
///     Some("gonk-scripts-2026-10-10T120000Z.json.gz")
/// );
/// assert_eq!(scripts_archive_for("export.nq.gz"), None);
/// ```
pub fn scripts_archive_for(store_archive: &str) -> Option<String> {
    let stamp = store_archive
        .strip_prefix("gonk-store-")?
        .strip_suffix(ARCHIVE_SUFFIX)?;
    Some(format!("{SCRIPTS_PREFIX}{stamp}{SCRIPTS_SUFFIX}"))
}

/// One file of `ikigai-script`'s `DirBackend` layout, by its place in it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ScriptFile {
    /// `<name>/head.json`.
    Head,
    /// `<name>/versions/<64 hex>.json`: the version `sha256:<hex>`.
    Version(String),
    /// `<name>/runs/<id>.json`.
    Run(u64),
}

/// Where `path` (relative, `/`-separated) sits in the scripts layout, or `None` for anything
/// else — a temporary (`*.json.tmp`), an editor's backup, a name that is no script's, a `..`.
///
/// ★ This is the ONLY gate between a caller's archive and the file system on a restore: every
/// path a snapshot holds must be one of the three shapes, each segment checked, so no path can
/// name a file outside `<into>/<script name>/`.
///
/// ```
/// use ikigai_gonk::backup::is_script_file;
/// let hex = "a".repeat(64);
/// assert!(is_script_file("triage/head.json"));
/// assert!(is_script_file(&format!("triage/versions/{hex}.json")));
/// assert!(is_script_file("triage/runs/12.json"));
/// assert!(!is_script_file("triage/head.json.tmp"));
/// assert!(!is_script_file("../triage/head.json"));
/// assert!(!is_script_file("Triage/head.json"));
/// assert!(!is_script_file("triage/runs/012.json"));
/// assert!(!is_script_file("triage/versions/abc.json"));
/// assert!(!is_script_file("/etc/passwd"));
/// ```
pub fn is_script_file(path: &str) -> bool {
    script_file(path).is_some()
}

fn script_file(path: &str) -> Option<(String, ScriptFile)> {
    let parts: Vec<&str> = path.split('/').collect();
    let name = parts.first()?;
    ikigai_script::name::validate(name).ok()?;
    let file = match parts.as_slice() {
        [_, "head.json"] => ScriptFile::Head,
        [_, "versions", file] => {
            let hex = file.strip_suffix(".json")?;
            let ok = hex.len() == 64
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            if !ok {
                return None;
            }
            ScriptFile::Version(hex.to_string())
        }
        [_, "runs", file] => {
            let stem = file.strip_suffix(".json")?;
            let id: u64 = stem.parse().ok()?;
            if id.to_string() != stem {
                return None;
            }
            ScriptFile::Run(id)
        }
        _ => return None,
    };
    Some((name.to_string(), file))
}

/// The scripts directory as one JSON document, with what it holds.
struct ScriptsSnapshot {
    json: Vec<u8>,
    /// Scripts with a head.
    names: usize,
    /// Files in the document.
    files: usize,
}

/// Every file of the scripts layout under `dir`, as `{"format": …, "files": {path: text}}`,
/// paths sorted, so an unchanged directory gives identical bytes and the digest says so.
///
/// Per script the head is read BEFORE its versions: `ikigai-script` writes a version before it
/// points a head at it, and never deletes one, so every version a head read here names is on
/// disk by the time the versions are listed. Every write there is a rename, so a file is read
/// whole or not at all. A file outside the layout (a temporary, an editor's backup) is left
/// out; a file inside it that cannot be read fails the backup by name.
fn snapshot_scripts(dir: &Path) -> Result<ScriptsSnapshot> {
    let failed = |path: &Path, e: std::io::Error| {
        Error::Endpoint(format!(
            "backing up the scripts: reading {}: {e}",
            path.display()
        ))
    };
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    let mut names = 0;
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        // Never created: no script was ever published. An empty snapshot says exactly that.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ScriptsSnapshot {
                json: scripts_document(&files),
                names: 0,
                files: 0,
            })
        }
        Err(e) => return Err(failed(dir, e)),
    };
    let mut scripts: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .filter(|name| ikigai_script::name::validate(name).is_ok())
        .collect();
    scripts.sort();
    for name in scripts {
        let head = dir.join(&name).join("head.json");
        match std::fs::read_to_string(&head) {
            Ok(text) => {
                files.insert(format!("{name}/head.json"), text);
                names += 1;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(failed(&head, e)),
        }
        for sub in ["versions", "runs"] {
            let place = dir.join(&name).join(sub);
            let listed = match std::fs::read_dir(&place) {
                Ok(listed) => listed,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(failed(&place, e)),
            };
            for entry in listed.flatten() {
                let Some(file) = entry.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                let relative = format!("{name}/{sub}/{file}");
                if !is_script_file(&relative) {
                    continue;
                }
                let text =
                    std::fs::read_to_string(entry.path()).map_err(|e| failed(&entry.path(), e))?;
                files.insert(relative, text);
            }
        }
    }
    Ok(ScriptsSnapshot {
        json: scripts_document(&files),
        names,
        files: files.len(),
    })
}

fn scripts_document(files: &BTreeMap<String, String>) -> Vec<u8> {
    let mut document = serde_json::Map::new();
    document.insert("format".to_string(), SCRIPTS_FORMAT.into());
    document.insert(
        "files".to_string(),
        serde_json::Value::Object(
            files
                .iter()
                .map(|(path, text)| (path.clone(), serde_json::Value::from(text.as_str())))
                .collect(),
        ),
    );
    let mut json = serde_json::to_vec(&serde_json::Value::Object(document))
        .expect("a map of strings serializes");
    json.push(b'\n');
    json
}

/// A scripts archive's document, read back: every path checked against the layout.
fn parse_scripts(bytes: &[u8]) -> Result<BTreeMap<String, String>> {
    let bad = |detail: String| Error::InvalidArgument {
        name: "content".to_string(),
        detail,
    };
    let document: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|e| bad(format!("not a scripts archive (not JSON): {e}")))?;
    if document["format"].as_str() != Some(SCRIPTS_FORMAT) {
        return Err(bad(format!(
            "not a scripts archive: `format` is not \"{SCRIPTS_FORMAT}\" (a store archive \
             restores at {RESTORE})"
        )));
    }
    let listed = document["files"]
        .as_object()
        .ok_or_else(|| bad("a scripts archive's `files` must be an object".to_string()))?;
    let mut files = BTreeMap::new();
    for (path, text) in listed {
        if !is_script_file(path) {
            return Err(bad(format!(
                "`{path}` is not a file of the scripts layout (`<name>/head.json`, \
                 `<name>/versions/<sha256>.json`, `<name>/runs/<id>.json`); nothing was written"
            )));
        }
        let text = text
            .as_str()
            .ok_or_else(|| bad(format!("`{path}` is not text")))?;
        files.insert(path.clone(), text.to_string());
    }
    Ok(files)
}

struct RestoreScripts {
    backups: Backups,
}

#[async_trait]
impl Endpoint for RestoreScripts {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        match inv.request.verb {
            Verb::Sink => self.restore(inv).await,
            other => Err(unsupported("gonk-restore-scripts", other)),
        }
    }

    fn name(&self) -> &str {
        "gonk-restore-scripts"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-restore-scripts")
            .title("Write a scripts archive into a NEW directory, and verify it")
            .summary(
                "Expands the scripts archive (gzip or plain JSON: piped as `content`, or named \
                 as `archive` and read in process), checks every path \
                 against the scripts layout, writes the files into `into`, and then reads every \
                 script back through ikigai-script's own DirBackend: each head, every version \
                 it or its history names, every version file (checked against the digest it \
                 is named by) and every run. `into` must not exist or must be empty, and may \
                 not be the live scripts directory. Swapping it into place is an operator's \
                 act with this server stopped.",
            )
            .verb(Verb::Sink)
            .verb(Verb::Meta)
            .requires(CAP_RESTORE)
            .input(content_arg(
                "the scripts archive: gzip (at most 2 GiB, expanding to at most 1 GiB) or \
                 plain JSON (at most 1 GiB)",
            ))
            .input(archive_arg())
            .group(restore_inputs())
            .input(
                ArgSpec::new("into")
                    .summary(
                        "the NEW scripts directory to build — absent or empty, never the live one",
                    )
                    .class(XSD_STRING),
            )
            .output("text/plain")
    }
}

impl RestoreScripts {
    async fn restore(&self, inv: &Invocation<'_>) -> Result<Representation> {
        let into = PathBuf::from(inv.inline_str("into")?);
        self.check_target(&into)?;
        let content = restore_input(inv).await?;
        let content: &[u8] = &content;
        check_restore_input(content)?;
        let json = if content.starts_with(&[0x1f, 0x8b]) {
            inv.issue(
                Request::new(Verb::Source, iri("urn:decompress:gzip")?)
                    .with_arg("content", ArgRef::Inline(content.to_vec()))
                    .with_arg("as", ArgRef::Inline(JSON.as_bytes().to_vec()))
                    .with_arg(
                        "max-bytes",
                        ArgRef::Inline(RESTORE_MAX_BYTES.to_string().into_bytes()),
                    ),
            )
            .await?
            .bytes
        } else {
            content.to_vec()
        };
        let restored = write_and_verify_scripts(&json, &into, true)?;
        Ok(plain(format!(
            "restored {} script(s) into {} (sha256 {})\n  {} file(s): {} head(s), {} \
             version(s), {} run(s), every one read back through the script library\n  this \
             server still holds the LIVE scripts directory; to adopt this one, stop gonk and \
             swap the directories\n",
            restored.heads,
            into.display(),
            digest(content),
            restored.files,
            restored.heads,
            restored.versions,
            restored.runs,
        )))
    }

    /// `into` is not the live scripts directory, and is not a directory that holds something.
    fn check_target(&self, into: &Path) -> Result<()> {
        if let Some(live) = &self.backups.settings.scripts {
            let same = into == live
                || match (std::fs::canonicalize(into), std::fs::canonicalize(live)) {
                    (Ok(a), Ok(b)) => a == b,
                    _ => false,
                };
            if same {
                return Err(Error::InvalidArgument {
                    name: "into".to_string(),
                    detail: format!(
                        "{} is the LIVE scripts directory this server holds. Restore into a new \
                         directory and swap it in with the server stopped.",
                        live.display()
                    ),
                });
            }
        }
        if into.is_dir() {
            let empty = std::fs::read_dir(into)
                .map(|mut entries| entries.next().is_none())
                .unwrap_or(false);
            if !empty {
                return Err(Error::InvalidArgument {
                    name: "into".to_string(),
                    detail: format!(
                        "{} is not empty. A restore into a directory that holds scripts would \
                         mix two histories; name a directory that does not exist yet.",
                        into.display()
                    ),
                });
            }
        } else if into.exists() {
            return Err(Error::InvalidArgument {
                name: "into".to_string(),
                detail: format!("{} exists and is not a directory", into.display()),
            });
        }
        Ok(())
    }
}

/// What [`write_and_verify_scripts`] restored and read back.
pub(crate) struct ScriptsRestored {
    pub(crate) heads: usize,
    pub(crate) files: usize,
    pub(crate) versions: usize,
    pub(crate) runs: usize,
}

/// Write a scripts archive's JSON document into `into` and read every file back through
/// `ikigai-script`'s own `DirBackend`: [`RESTORE_SCRIPTS`]'s restore and its verifier, which a
/// rehearsal ([`rehearse`]) runs too. `kept` says whether `into` stays after a failure (a
/// restore's does; a rehearsal removes its own), so the failure says where the files are only
/// when they are still there.
pub(crate) fn write_and_verify_scripts(
    json: &[u8],
    into: &Path,
    kept: bool,
) -> Result<ScriptsRestored> {
    use ikigai_script::Backend as _;
    // Every path is checked before the first byte is written.
    let files = parse_scripts(json)?;
    for (path, text) in &files {
        let target = into.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::Endpoint(format!("creating {}: {e}", parent.display())))?;
        }
        std::fs::write(&target, text)
            .map_err(|e| Error::Endpoint(format!("writing {}: {e}", target.display())))?;
    }

    // ★ The verification reads through the library, not through what this function wrote:
    // a head the library cannot parse, a version whose bytes do not match its digest, a
    // head naming a version the archive does not hold all fail here, by name.
    let backend = ikigai_script::DirBackend::open(into)
        .map_err(|e| Error::Endpoint(format!("opening {}: {e}", into.display())))?;
    let mut expected: BTreeMap<String, Vec<ScriptFile>> = BTreeMap::new();
    for path in files.keys() {
        if let Some((name, file)) = script_file(path) {
            expected.entry(name).or_default().push(file);
        }
    }
    let with_heads: Vec<&String> = expected
        .iter()
        .filter(|(_, held)| held.contains(&ScriptFile::Head))
        .map(|(name, _)| name)
        .collect();
    let listed = backend.names()?;
    if listed.iter().collect::<Vec<_>>() != with_heads {
        return Err(Error::Endpoint(format!(
            "the restored directory lists the scripts {listed:?}, the archive holds heads \
             for {with_heads:?}"
        )));
    }
    // A restore's directory stays, so its problems say the library's words whole. A
    // rehearsal's is removed before anyone reads them: its problems name each file within the
    // archive, and say no error class.
    let said = |e: &dyn std::fmt::Display| -> String {
        let text = e.to_string();
        if kept {
            return text;
        }
        text.strip_prefix("endpoint error: ")
            .unwrap_or(&text)
            .replace(&format!("{}/", into.display()), "")
    };
    let (mut versions, mut runs) = (0, 0);
    let mut problems: Vec<String> = Vec::new();
    for (name, held) in &expected {
        if held.contains(&ScriptFile::Head) {
            match backend.head(name) {
                Ok(Some(head)) => {
                    let named = std::iter::once(head.version.clone())
                        .chain(head.history.iter().map(|event| event.version.clone()));
                    for digest in named {
                        match backend.version(name, &digest) {
                            Ok(Some(_)) => {}
                            Ok(None) => problems.push(format!(
                                "{name}: its head names {digest}, which the archive does not hold"
                            )),
                            Err(e) => problems.push(format!("{name}: {digest}: {}", said(&e))),
                        }
                    }
                }
                Ok(None) => problems.push(format!("{name}: the head did not restore")),
                Err(e) => problems.push(format!("{name}: {}", said(&e))),
            }
        }
        for file in held {
            match file {
                ScriptFile::Head => {}
                ScriptFile::Version(hex) => match backend.version(name, &format!("sha256:{hex}")) {
                    Ok(Some(_)) => versions += 1,
                    Ok(None) => problems.push(format!("{name}: version {hex} is missing")),
                    Err(e) => problems.push(format!("{name}: version {hex}: {}", said(&e))),
                },
                ScriptFile::Run(id) => match backend.run(name, *id) {
                    Ok(Some(_)) => runs += 1,
                    Ok(None) => problems.push(format!("{name}: run {id} is missing")),
                    Err(e) => problems.push(format!("{name}: run {id}: {}", said(&e))),
                },
            }
        }
    }
    if !problems.is_empty() {
        let where_ = if kept {
            format!(
                "\n  (the files are in {}; nothing live was touched)",
                into.display()
            )
        } else {
            String::new()
        };
        return Err(Error::Endpoint(format!(
            "the restored scripts do not verify:\n  {}{where_}",
            problems.join("\n  "),
        )));
    }
    Ok(ScriptsRestored {
        heads: with_heads.len(),
        files: files.len(),
        versions,
        runs,
    })
}

// ---------------------------------------------------------------- odds and ends

/// How a graph name reads in a report.
fn shown(graph: &str) -> &str {
    if graph.is_empty() {
        "(default graph)"
    } else {
        graph
    }
}

fn iri(text: &str) -> Result<Iri> {
    Iri::parse(text).map_err(|e| Error::Endpoint(format!("`{text}` is not an IRI: {e}")))
}

fn plain(text: String) -> Representation {
    Representation::new(
        ReprType::new("text/plain").with_param("charset", "utf-8"),
        text.into_bytes(),
    )
}

fn unsupported(id: &str, verb: Verb) -> Error {
    Error::Endpoint(format!("{id} does not support the {verb:?} verb"))
}

fn digest(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A duration as an operator reads it.
pub fn humanize(duration: Duration) -> String {
    let seconds = duration.as_secs();
    match seconds {
        0 => "less than a second".to_string(),
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h{}m", s / 3600, (s % 3600) / 60),
        s => format!("{}d{}h", s / 86_400, (s % 86_400) / 3600),
    }
}

/// The fields a sidecar records.
struct MetaFields<'a> {
    archive: &'a str,
    taken_at: &'a str,
    taken_at_ms: u64,
    quads: u64,
    graphs: &'a BTreeMap<String, u64>,
    nquads_bytes: usize,
    nquads_sha256: &'a str,
    archive_bytes: usize,
    archive_sha256: &'a str,
    /// The archive's content id (`b3:…`, core's identity rule): the strong validator its
    /// download states ([`ArchiveFile`], ledger #2730).
    archive_content_id: &'a str,
    store_quads_after_dump: u64,
    scripts: Option<ScriptsMeta<'a>>,
}

/// What a sidecar records of the scripts archive taken with the store's.
struct ScriptsMeta<'a> {
    archive: &'a str,
    names: usize,
    files: usize,
    json_bytes: usize,
    json_sha256: String,
    archive_bytes: usize,
    archive_sha256: String,
    archive_content_id: String,
}

fn meta_json(fields: &MetaFields<'_>) -> String {
    let graphs: Vec<String> = fields
        .graphs
        .iter()
        .map(|(graph, count)| format!("{}:{count}", quote(graph)))
        .collect();
    // Flat keys, after the store's, so `field` reads each one by name.
    let scripts = match &fields.scripts {
        Some(scripts) => format!(
            ",\"scripts_archive\":{},\"scripts_names\":{},\"scripts_files\":{},\
             \"scripts_json_bytes\":{},\"scripts_json_sha256\":{},\
             \"scripts_archive_bytes\":{},\"scripts_archive_sha256\":{},\
             \"scripts_archive_content_id\":{}",
            quote(scripts.archive),
            scripts.names,
            scripts.files,
            scripts.json_bytes,
            quote(&scripts.json_sha256),
            scripts.archive_bytes,
            quote(&scripts.archive_sha256),
            quote(&scripts.archive_content_id),
        ),
        None => String::new(),
    };
    format!(
        "{{\"archive\":{},\"taken_at\":{},\"taken_at_ms\":{},\"quads\":{},\
         \"graphs\":{{{}}},\"nquads_bytes\":{},\"nquads_sha256\":{},\
         \"archive_bytes\":{},\"archive_sha256\":{},\"archive_content_id\":{},\
         \"store_quads_after_dump\":{}{}}}\n",
        quote(fields.archive),
        quote(fields.taken_at),
        fields.taken_at_ms,
        fields.quads,
        graphs.join(","),
        fields.nquads_bytes,
        quote(fields.nquads_sha256),
        fields.archive_bytes,
        quote(fields.archive_sha256),
        quote(fields.archive_content_id),
        fields.store_quads_after_dump,
        scripts,
    )
}

/// A JSON string literal. The only values that reach it are IRIs, file names, digests and
/// one line of a job's last output, but the last of those is an error message from
/// anywhere, so it is escaped properly rather than trusted to be tame.
fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One scalar field out of a sidecar, by name — enough to render a status line without
/// taking a JSON parser as a dependency for four keys this module wrote itself.
///
/// ⚠ It reads gonk's OWN sidecars, which this module is the only writer of. It is not a
/// JSON parser and must not be pointed at anyone else's document.
fn field(meta: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\":");
    let rest = &meta[meta.find(&needle)? + needle.len()..];
    let rest = rest.trim_start();
    if let Some(body) = rest.strip_prefix('"') {
        let end = body.find('"')?;
        Some(body[..end].to_string())
    } else {
        let end = rest.find([',', '}'])?;
        Some(rest[..end].trim().to_string())
    }
}

/// The `graphs` object of a sidecar, rendered as one line.
fn graph_line(meta: &str) -> String {
    let Some(start) = meta.find("\"graphs\":{") else {
        return "(not recorded)".to_string();
    };
    let body = &meta[start + "\"graphs\":{".len()..];
    let Some(end) = body.find('}') else {
        return "(not recorded)".to_string();
    };
    let body = &body[..end];
    if body.is_empty() {
        return "(none)".to_string();
    }
    body.replace("\":", "\" ").replace(',', ", ")
}

// ---------------------------------------------------------------- the clock

/// `2026-09-16T172813Z` — a file name that sorts chronologically and has no colons in it,
/// because a colon in a file name is a path separator on one platform and an escape on
/// several tools.
pub fn stamp_compact(millis: u64) -> String {
    let (y, mo, d, h, mi, s) = civil(millis);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}{mi:02}{s:02}Z")
}

/// `2026-09-16T17:28:13Z` — the same instant as an operator and an `xsd:dateTime` read it.
pub fn stamp_iso(millis: u64) -> String {
    let (y, mo, d, h, mi, s) = civil(millis);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// `2026-09-16T17:28:13.042Z` — [`stamp_iso`] with its milliseconds, the RFC 3339 instant an
/// `ikigai-log` line opens with (and the access log's first column, [`crate::access`]).
pub fn stamp_iso_ms(millis: u64) -> String {
    let (y, mo, d, h, mi, s) = civil(millis);
    format!(
        "{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{:03}Z",
        millis % 1000
    )
}

/// Milliseconds since the epoch → UTC civil time.
///
/// ⚠ **This is the THIRD copy of Howard Hinnant's `civil_from_days` in the ecosystem**
/// (`ikigai-ledger`'s `sparql.rs` and `ikigai-log`'s `line.rs` hold the others), and it is
/// a copy rather than a shared seam on purpose: three correct copies of a closed-form
/// algorithm with no drift is count without drift, not duplication that justifies an API.
/// What would justify one is a branch none of them has taken. Reported to the hub instead
/// of fixed sideways.
fn civil(millis: u64) -> (i64, u32, u32, u64, u64, u64) {
    let days = (millis / 86_400_000) as i64;
    let rest = millis % 86_400_000;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if m <= 2 { y + 1 } else { y };
    (
        year,
        m,
        d,
        rest / 3_600_000,
        (rest % 3_600_000) / 60_000,
        (rest % 60_000) / 1000,
    )
}

#[cfg(test)]
mod tests {

    fn frame_row(current: u64) -> crate::headroom::Row {
        crate::headroom::Row {
            id: "restore-frame".into(),
            name: "Piped restore frame".into(),
            unit: "bytes".into(),
            limit: PIPE_MAX_BYTES,
            defined_by: "ikigai_wire::MAX_FRAME".into(),
            current: Some(current),
            unread: None,
            fraction_used: Some(current as f64 / PIPE_MAX_BYTES as f64),
            state: "act now".into(),
            at_limit: "at".into(),
            action: "act".into(),
            estimate: None,
        }
    }

    // Ledger #4834 beside #4832: below the frame the row warns early; past it the by-name
    // sentence speaks, and the row's sentence is not repeated.
    #[test]
    fn the_frame_warning_yields_to_the_by_name_sentence_past_the_frame() {
        let mut below = vec![frame_row(PIPE_MAX_BYTES - 1)];
        assert_eq!(warnings_for_caller(&mut below, true).len(), 1);
        let mut at = vec![frame_row(PIPE_MAX_BYTES)];
        assert_eq!(warnings_for_caller(&mut at, true).len(), 1);
        let mut past = vec![frame_row(PIPE_MAX_BYTES + 1)];
        assert!(warnings_for_caller(&mut past, true).is_empty());
        assert!(past_the_pipe("x.nq.gz", PIPE_MAX_BYTES + 1).is_some());
    }
    use super::*;

    #[test]
    fn free_space_warnings_require_system_read() {
        let dir = tempfile::tempdir().unwrap();
        let mut rows = crate::headroom::rows(dir.path(), dir.path(), Ok(0), false, 0, None);
        for row in &mut rows {
            if row.id == "store-free" || row.id == "backup-free" {
                row.current = Some(1);
                row.fraction_used = Some(row.limit as f64);
                row.state = "act now".into();
            }
        }
        let full = warnings_for_caller(&mut rows, true);
        assert!(full.iter().any(|w| w.contains("Store volume free space")));
        assert!(full.iter().any(|w| w.contains("Backup volume free space")));
        let limited = warnings_for_caller(&mut rows, false);
        assert!(!limited.iter().any(|w| w.contains("volume free space")));
    }

    #[test]
    fn timed_out_job_is_at_the_runtime_limit() {
        struct Slow;
        impl ikigai_resolve::Resolver for Slow {
            fn issue(
                &self,
                _: ikigai_core::Request,
            ) -> std::result::Result<(Representation, ikigai_resolve::CacheStatus), Error>
            {
                std::thread::sleep(Duration::from_millis(200));
                Ok((
                    plain("late".into()),
                    ikigai_resolve::CacheStatus::Uncacheable,
                ))
            }
            fn is_cached(&self, _: &ikigai_core::Request, _: &Capability) -> bool {
                false
            }
            fn entries(&self) -> Option<Vec<ikigai_core::SpaceEntry>> {
                None
            }
        }
        let next = NextRun::default();
        let jobs = JobRegistry::new(
            Arc::new(BackupTimer::new(Duration::from_millis(10), next)),
            Arc::new(ikigai_core::SystemClock),
        );
        jobs.set_resolver(Arc::new(Slow));
        let id = jobs
            .schedule_with_timeout(
                BACKUP.into(),
                Verb::Source,
                ikigai_time::Schedule::Every(Duration::from_secs(60)),
                true,
                Capability::root(),
                Duration::from_millis(20),
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while jobs.health()[0].runs == 0 {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        let dir = tempfile::tempdir().unwrap();
        let rows = crate::headroom::rows(
            dir.path(),
            dir.path(),
            last_runtime(Some(&jobs)),
            false,
            0,
            None,
        );
        let row = rows.iter().find(|r| r.id == "backup-time").unwrap();
        assert_eq!(row.state, "act now");
        assert_eq!(
            row.current,
            Some(ikigai_time::DEFAULT_JOB_TIMEOUT.as_millis() as u64)
        );
        assert!(row.at_limit.contains("timed out"));
        assert!(crate::headroom::warnings(&rows)
            .iter()
            .any(|w| w.contains("timed out")));
        jobs.cancel(id);
    }

    #[test]
    fn archive_one_byte_over_the_bound_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive");
        std::fs::write(&path, [0_u8; 33]).unwrap();
        assert!(matches!(
            read_archive_bytes(&path, 32),
            Err(Error::OverBudget { .. })
        ));
        let mut growing = std::io::Cursor::new([0_u8; 64]);
        assert!(matches!(
            read_archive_input(&mut growing, 32),
            Err(Error::OverBudget { .. })
        ));
        assert_eq!(growing.position(), 33, "read only one byte past the limit");
        std::fs::write(&path, [7_u8; 32]).unwrap();
        assert_eq!(read_archive_bytes(&path, 32).unwrap(), [7_u8; 32]);
        assert_eq!(read_archive_input(&[7_u8; 32][..], 32).unwrap(), [7_u8; 32]);
    }

    #[test]
    fn restore_refuses_one_byte_over_each_bound_before_copying() {
        assert!(check_restore_size(ARCHIVE_MAX_BYTES, true).is_ok());
        assert!(matches!(
            check_restore_size(ARCHIVE_MAX_BYTES + 1, true),
            Err(Error::OverBudget { .. })
        ));
        assert!(check_restore_size(RESTORE_MAX_BYTES, false).is_ok());
        assert!(matches!(
            check_restore_size(RESTORE_MAX_BYTES + 1, false),
            Err(Error::OverBudget { .. })
        ));
    }

    /// A dataset over an empty in-memory store, for a test that never takes a backup.
    fn scratch_dataset() -> Dataset {
        let (store, handle) =
            ikigai_store::DurableStore::in_memory_shared().expect("an in-memory store");
        Dataset::new(&store, handle)
    }

    const RESTORES: &str = "<urn:a> <urn:p> \"x\" <urn:g:1> .\n<urn:b> <urn:p> \"y\" .\n";

    /// The names in `dir`.
    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("the directory reads")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }

    /// What `RESTORES` restores to, per graph.
    fn restores_counts() -> BTreeMap<String, u64> {
        BTreeMap::from([("urn:g:1".to_string(), 1), (String::new(), 1)])
    }

    /// One restore into `into`, as `Restore::restore` runs it once the archive is counted:
    /// staged, loaded, verified against `expected`, and renamed into place on success.
    fn staged(into: &Path, expected: &BTreeMap<String, u64>) -> Result<BTreeMap<String, u64>> {
        let staging = Staging::begin(into)?;
        let total = expected.values().sum();
        let actual = futures::executor::block_on(load_and_verify(
            staging.path(),
            RESTORES.as_bytes().to_vec(),
            expected,
            total,
        ))?;
        staging.finish(into)?;
        Ok(actual)
    }

    /// ★ Ledger #1698: a restore refused after its store was opened leaves nothing behind: not
    /// the store it half-built, not a temporary, not the parent directories it created for
    /// `into`. And so a retry into the same path restores, where before it was refused as a
    /// MERGE into a "not empty" directory holding the refused attempt's store.
    ///
    /// The refusal is the verifier's, handed counts the load cannot meet. Through the resource
    /// no valid archive produces one since ledger #1718 (it counts as the store does), so this
    /// is where the path is driven; `tests/backup.rs` drives the rest through the resource.
    #[test]
    fn a_refused_restore_leaves_nothing_and_a_retry_into_the_same_path_restores() {
        let scratch = tempfile::tempdir().expect("tempdir");
        let target = scratch.path().join("new").join("restored");
        let wrong = BTreeMap::from([("urn:g:1".to_string(), 2), (String::new(), 1)]);

        let refused = staged(&target, &wrong).expect_err("the verifier refuses");
        assert!(refused.to_string().contains("does not match"), "{refused}");
        assert!(
            entries(scratch.path()).is_empty(),
            "a refused restore left {:?} behind",
            entries(scratch.path())
        );

        let restored = staged(&target, &restores_counts()).expect("the retry restores");
        assert_eq!(restored, restores_counts());
        assert_eq!(
            entries(&scratch.path().join("new")),
            vec!["restored".to_string()],
            "the store was renamed into place, and no temporary is left beside it"
        );
    }

    /// `into` may already exist as an EMPTY directory. A refused restore leaves it as it was,
    /// empty and in place, and a retry renames the verified store over it.
    #[test]
    fn a_refused_restore_into_an_empty_directory_leaves_it_empty_and_a_retry_restores() {
        let scratch = tempfile::tempdir().expect("tempdir");
        let target = scratch.path().join("restored");
        std::fs::create_dir(&target).expect("an empty target");
        let wrong = BTreeMap::from([("urn:g:1".to_string(), 1)]);

        staged(&target, &wrong).expect_err("the verifier refuses");
        assert_eq!(entries(scratch.path()), vec!["restored".to_string()]);
        assert!(entries(&target).is_empty(), "{:?}", entries(&target));

        staged(&target, &restores_counts()).expect("the retry restores");
        assert_eq!(entries(scratch.path()), vec!["restored".to_string()]);
        assert!(!entries(&target).is_empty(), "the store is in place");
    }

    /// ★ Ledger #1718: the verifier's count keys each literal as the store keeps it.
    #[test]
    fn a_literal_is_counted_in_the_form_the_store_keeps() {
        let xsd = "http://www.w3.org/2001/XMLSchema#";
        let counted = |doc: String| counts_in_nquads(doc.as_bytes()).expect("parses");
        let one = BTreeMap::from([(String::new(), 1)]);
        for (a, b) in [
            ("\"1\"", "\"01\""),
            ("\"1\"", "\"+1\""),
            ("\"1.0\"^^<D>", "\"1\"^^<D>"),
            ("\"true\"^^<B>", "\"1\"^^<B>"),
            ("\"1\"^^<I>", "\"1\"^^<{xsd}long>"),
        ] {
            let typed = |t: &str| {
                let t = t.replace("<D>", &format!("<{xsd}decimal>"));
                let t = t.replace("<B>", &format!("<{xsd}boolean>"));
                let t = t.replace("<I>", &format!("<{xsd}integer>"));
                let t = t.replace("{xsd}", xsd);
                if t.contains("^^") {
                    t
                } else {
                    format!("{t}^^<{xsd}integer>")
                }
            };
            let doc = format!(
                "<urn:a> <urn:p> {} .\n<urn:a> <urn:p> {} .\n",
                typed(a),
                typed(b)
            );
            assert_eq!(counted(doc.clone()), one, "{doc}");
        }
        // Kept apart, as the store keeps them: another value, another type, an unparsed form.
        for doc in [
            format!("<urn:a> <urn:p> \"1\"^^<{xsd}integer> .\n<urn:a> <urn:p> \"1\"^^<{xsd}decimal> .\n"),
            format!("<urn:a> <urn:p> \"1\" .\n<urn:a> <urn:p> \"1\"^^<{xsd}integer> .\n"),
            format!("<urn:a> <urn:p> \"x\"^^<{xsd}integer> .\n<urn:a> <urn:p> \"x \"^^<{xsd}integer> .\n"),
        ] {
            assert_eq!(counted(doc.clone()), BTreeMap::from([(String::new(), 2)]), "{doc}");
        }
    }

    /// ★ Ledger #1664: the store a restore builds loads everything the decompressor may hand
    /// it. Before the fix it opened with the store's default load cap (256 MiB) under a 1 GiB
    /// decompression bound. `tests/backup.rs`'s
    /// `a_backup_past_the_stores_default_load_cap_restores` runs the whole path past 256 MiB.
    #[test]
    fn the_restored_store_loads_everything_the_decompressor_hands_over() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = restore_store(&dir.path().join("store")).expect("a scratch store opens");
        assert_eq!(store.max_load_bytes() as u64, RESTORE_MAX_BYTES);
        assert!(store.max_load_bytes() > ikigai_store::limits::MAX_LOAD_BYTES);
    }

    /// The literal grant is the store's own spelling of [`JOB_BUDGET_MS`], and the job's scope
    /// list holds it (ledger #979).
    /// ★ Ledger #1087's numbers: an archive at 12:27, a restart at 23:21, a 1-day cadence.
    #[test]
    fn the_first_backup_is_due_one_cadence_after_the_newest_archive() {
        let day = Duration::from_secs(86_400);
        let archive = 1_760_012_820_000; // 2026-10-09T12:27:00Z
        let restart = 1_760_052_060_000; // 2026-10-09T23:21:00Z
        assert_eq!(
            first_delay(restart, Some(archive), day),
            Duration::from_millis(archive + 86_400_000 - restart),
            "13h06m, not the 24h a timer started at the restart waits"
        );
        // Overdue or never taken: a catch-up, never sooner than CATCH_UP.
        assert_eq!(
            first_delay(restart, Some(restart - 90_000_000), day),
            CATCH_UP
        );
        assert_eq!(first_delay(restart, None, day), CATCH_UP);
        // Due in ten seconds: still a minute out, so a restart loop takes one per minute at most.
        assert_eq!(
            first_delay(restart, Some(restart - 86_390_000), day),
            CATCH_UP
        );
        // An archive stamped in the future (a clock stepped back) waits one cadence, no more.
        assert_eq!(
            first_delay(restart, Some(restart + 5 * 86_400_000), day),
            day
        );
    }

    /// The timer's first tick comes after `first`, not after the interval, and it records
    /// when each next tick is due on the clock it was given.
    #[test]
    fn the_backup_timer_fires_first_after_its_phase_and_records_the_next_run() {
        use ikigai_time::TimerBackend;
        let clock = Arc::new(ikigai_core::FixedClock::at(1_000_000));
        let next = NextRun::with_clock(clock);
        let timer = BackupTimer::new(Duration::from_millis(20), next.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = timer.start(
            Duration::from_secs(3_600),
            true,
            Arc::new(move || {
                let _ = tx.send(());
            }),
        );
        assert_eq!(
            next.due_ms(),
            Some(1_000_020),
            "armed for its phase, not the interval"
        );
        rx.recv_timeout(Duration::from_secs(30))
            .expect("the first tick comes after 20 ms, not after an hour");
        // Re-armed for one interval after the tick (the clock is fixed, so exactly this).
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while next.due_ms() != Some(1_000_000 + 3_600_000) {
            assert!(std::time::Instant::now() < deadline, "{:?}", next.due_ms());
            std::thread::sleep(Duration::from_millis(5));
        }
        handle.cancel();
    }

    /// The job fires under `JOB_SCOPES` (the registry's ceiling and the job's own capability),
    /// and that capability holds the store's host reserve, spelled here as the store spells it
    /// (ledger #1598): a principal-less job without it shares one share with every anonymous
    /// caller once gonk takes the store release after 0.2.23.
    #[test]
    fn the_job_holds_the_stores_host_reserve() {
        let job = Capability::scoped(JOB_SCOPES);
        assert!(job.allows("urn:cap:store:reserve"), "{JOB_SCOPES:?}");
        assert_eq!(
            job.principal(),
            None,
            "why it needs the reserve: no principal"
        );
    }

    #[test]
    fn the_job_budget_grant_is_the_stores_spelling_of_its_milliseconds() {
        assert_eq!(JOB_BUDGET, ikigai_store::budget::cap_budget(JOB_BUDGET_MS));
        assert!(JOB_SCOPES.contains(&JOB_BUDGET));
        let job = Capability::scoped(JOB_SCOPES);
        assert_eq!(
            ikigai_store::budget::TimeBudget::default().for_capability(&job),
            Duration::from_millis(JOB_BUDGET_MS),
            "the store gives the job exactly its grant: at or below the default ceiling"
        );
    }

    /// The two answer grants are the store's own spellings of their bounds, the job's scope
    /// list holds both, and under the store's DEFAULT answer budget they lift the job to the
    /// ceiling on rows AND bytes (ledger #993). The store's base is the bound a job without
    /// them gets, which the dataset is past on both.
    #[test]
    fn the_job_answer_grants_are_the_stores_spellings_and_reach_the_ceiling() {
        use ikigai_store::budget::{cap_answer, cap_answer_bytes, AnswerBound, AnswerBudget};
        assert_eq!(JOB_ANSWER_ROWS, cap_answer(JOB_ANSWER_ROWS_MAX));
        assert_eq!(JOB_ANSWER_BYTES, cap_answer_bytes(JOB_ANSWER_BYTES_MAX));
        assert!(JOB_SCOPES.contains(&JOB_ANSWER_ROWS));
        assert!(JOB_SCOPES.contains(&JOB_ANSWER_BYTES));
        let store = AnswerBudget::default();
        assert_eq!(
            store.for_capability(&Capability::scoped(JOB_SCOPES)),
            AnswerBound::CEILING,
            "the job gets the store's ceiling on both measures"
        );
        assert_eq!(
            AnswerBound::new(JOB_ANSWER_ROWS_MAX, JOB_ANSWER_BYTES_MAX).ok(),
            Some(AnswerBound::CEILING),
            "the grants ask for exactly the ceiling: no more, which the store would clamp"
        );
        let without = |dropped: &str| {
            Capability::scoped(JOB_SCOPES.iter().copied().filter(|s| *s != dropped))
        };
        assert_eq!(
            store.for_capability(&without(JOB_ANSWER_BYTES)).bytes(),
            store.base().bytes(),
            "a row grant alone leaves the byte bound at the base"
        );
        assert_eq!(
            store.for_capability(&without(JOB_ANSWER_ROWS)).rows(),
            store.base().rows(),
            "a byte grant alone leaves the row bound at the base"
        );
    }

    /// ★ The stamp is a file name an operator reads and a sort key the rotation depends
    /// on, so it is pinned at literals rather than round-tripped against itself.
    #[test]
    fn a_stamp_is_the_instant_it_claims() {
        // 2026-09-16T17:28:13Z — the instant the hub's stopgap archive was taken.
        let millis = 1_789_579_693_000;
        assert_eq!(stamp_iso(millis), "2026-09-16T17:28:13Z");
        assert_eq!(stamp_compact(millis), "2026-09-16T172813Z");
        assert_eq!(stamp_iso(0), "1970-01-01T00:00:00Z");
        // A leap day, which is where a civil-time algorithm goes wrong if it is going to.
        assert_eq!(stamp_iso(1_709_164_800_000), "2024-02-29T00:00:00Z");
    }

    /// Archive names sort chronologically as plain strings — which is what makes
    /// "prune the oldest" a sort rather than a stat of every file's mtime.
    #[test]
    fn archive_names_sort_by_time() {
        let mut names = [
            format!(
                "gonk-store-{}{ARCHIVE_SUFFIX}",
                stamp_compact(1_789_579_693_000)
            ),
            format!(
                "gonk-store-{}{ARCHIVE_SUFFIX}",
                stamp_compact(1_700_000_000_000)
            ),
            format!(
                "gonk-store-{}{ARCHIVE_SUFFIX}",
                stamp_compact(1_789_666_093_000)
            ),
        ];
        names.sort();
        assert_eq!(names[0], "gonk-store-2023-11-14T221320Z.nq.gz");
        assert_eq!(names[2], "gonk-store-2026-09-17T172813Z.nq.gz");
    }

    /// The rotation's notion of "ours" is exactly the name [`TakeBackup`] mints.
    #[test]
    fn only_the_names_this_server_mints_are_its_archives() {
        let minted = format!(
            "gonk-store-{}{ARCHIVE_SUFFIX}",
            stamp_compact(1_789_579_693_000)
        );
        assert!(is_own_archive(&minted), "{minted}");
        for foreign in [
            "a-export.nq.gz",
            "zz-export.nq.gz",
            "gonk-store-latest.nq.gz",
            "gonk-store-2026-09-16T172813Z.nq",
            "gonk-store-2026-09-16T172813Z.copy.nq.gz",
            "old-gonk-store-2026-09-16T172813Z.nq.gz",
            "gonk-store-2026-09-16T17281Z.nq.gz",
            "gonk-store-2026-09-16 172813Z.nq.gz",
            "gonk-store-2026-09-16T172813Z.nq.gz.meta.json",
        ] {
            assert!(!is_own_archive(foreign), "{foreign}");
        }
    }

    /// The archive just written stays, even when every other one sorts after it.
    #[test]
    fn pruning_never_takes_the_archive_just_written() {
        let dir = tempfile::tempdir().expect("tempdir");
        let taken = format!("gonk-store-2026-10-03T000000Z{ARCHIVE_SUFFIX}");
        for stamp in ["2099-01-01T000000Z", "2099-01-02T000000Z"] {
            let name = format!("gonk-store-{stamp}{ARCHIVE_SUFFIX}");
            std::fs::write(dir.path().join(&name), b"x").unwrap();
        }
        std::fs::write(dir.path().join(&taken), b"x").unwrap();
        let gone = prune(dir.path(), 2, &taken);
        assert_eq!(gone, ["gonk-store-2099-01-01T000000Z.nq.gz"]);
        assert!(dir.path().join(&taken).exists());
        assert_eq!(archives(dir.path()).len(), 2);
    }

    /// ★ `{name}` comes from a caller and names a file this endpoint reads. Every escape
    /// out of the backup directory is refused, not sanitized.
    #[test]
    fn an_archive_name_cannot_leave_the_backup_directory() {
        let dir = Path::new("/tmp/backups");
        assert!(archive_path(dir, "../../etc/passwd").is_err());
        assert!(archive_path(dir, "a/b.nq.gz").is_err());
        assert!(archive_path(dir, "..nq.gz").is_err(), "contains ..");
        assert!(archive_path(dir, "").is_err());
        assert!(archive_path(dir, "notes.txt").is_err(), "not an archive");
        assert_eq!(
            archive_path(dir, "gonk-store-2026-09-16T172813Z.nq.gz").unwrap(),
            dir.join("gonk-store-2026-09-16T172813Z.nq.gz")
        );
    }

    #[test]
    fn a_sidecar_reads_back_the_fields_it_wrote() {
        let mut graphs = BTreeMap::new();
        graphs.insert("urn:iki:ledger:graph:default".to_string(), 2850u64);
        graphs.insert(DEFAULT_GRAPH_KEY.to_string(), 0u64);
        let json = meta_json(&MetaFields {
            archive: "gonk-store-2026-09-16T172813Z.nq.gz",
            taken_at: "2026-09-16T17:28:13Z",
            taken_at_ms: 1_789_579_693_000,
            quads: 2850,
            graphs: &graphs,
            nquads_bytes: 784_085,
            nquads_sha256: "abc",
            archive_bytes: 91_234,
            archive_sha256: "def",
            archive_content_id: "b3:00",
            store_quads_after_dump: 2850,
            scripts: Some(ScriptsMeta {
                archive: "gonk-scripts-2026-09-16T172813Z.json.gz",
                names: 3,
                files: 11,
                json_bytes: 4_096,
                json_sha256: "fed".to_string(),
                archive_bytes: 1_024,
                archive_sha256: "cba".to_string(),
                archive_content_id: "b3:11".to_string(),
            }),
        });
        assert_eq!(field(&json, "quads").as_deref(), Some("2850"));
        assert_eq!(
            field(&json, "taken_at").as_deref(),
            Some("2026-09-16T17:28:13Z")
        );
        assert_eq!(field(&json, "nquads_sha256").as_deref(), Some("abc"));
        assert_eq!(field(&json, "archive_bytes").as_deref(), Some("91234"));
        assert!(graph_line(&json).contains("urn:iki:ledger:graph:default"));
        // The scripts' keys sit after the store's and never shadow them.
        assert_eq!(
            field(&json, "archive").as_deref(),
            Some("gonk-store-2026-09-16T172813Z.nq.gz")
        );
        assert_eq!(
            field(&json, "scripts_archive").as_deref(),
            Some("gonk-scripts-2026-09-16T172813Z.json.gz")
        );
        assert_eq!(field(&json, "scripts_files").as_deref(), Some("11"));
        assert_eq!(
            field(&json, "scripts_archive_bytes").as_deref(),
            Some("1024")
        );
        assert_eq!(field(&json, "archive_content_id").as_deref(), Some("b3:00"));
        assert_eq!(
            field(&json, "scripts_archive_content_id").as_deref(),
            Some("b3:11")
        );
        serde_json::from_str::<serde_json::Value>(&json).expect("a sidecar is JSON");
    }

    /// A ledger body carries newlines, quotation marks and trailing periods; a JSON writer
    /// that did not escape them would write a sidecar nothing could read.
    #[test]
    fn a_json_string_escapes_what_it_must() {
        assert_eq!(quote("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
        assert_eq!(quote("\u{1}"), "\"\\u0001\"");
    }

    /// A dataset holding `nquads`, and the dump of it under the store's ceilings.
    fn dumped(nquads: &str) -> (Dump, String) {
        let (store, handle) =
            ikigai_store::DurableStore::in_memory_shared().expect("an in-memory store");
        handle
            .load_from_slice(RdfFormat::NQuads, nquads.as_bytes())
            .expect("the fixture loads");
        let dataset = Dataset::new(&store, handle);
        let dump =
            dump(&dataset, Bounds::for_caller(&dataset, &Capability::root())).expect("dumps");
        let mut text = String::new();
        std::io::Read::read_to_string(
            &mut flate2::read::GzDecoder::new(dump.archive.as_slice()),
            &mut text,
        )
        .expect("the archive is gzip");
        (dump, text)
    }

    /// ★ The N-Quads writer is oxigraph's, and this is the row it exists for: a literal
    /// holding a quotation mark, a newline and a trailing period, in a named graph.
    #[test]
    fn a_literal_with_a_trailing_period_survives_the_dump() {
        let (dump, text) = dumped(
            "<urn:iki:ledger:default:item:1> <urn:ik:body> \"he said \\\"stop\\\".\\nThen .\" \
             <urn:iki:ledger:graph:default> .\n<urn:a> <urn:b> <urn:c> .\n",
        );
        assert_eq!(dump.quads(), 2);
        assert_eq!(dump.graphs["urn:iki:ledger:graph:default"], 1);
        assert_eq!(dump.graphs[DEFAULT_GRAPH_KEY], 1, "the default-graph row");
        // The round trip is the assertion: re-reading the bytes gives the same shape back.
        let back = counts_in_nquads(text.as_bytes()).expect("re-parses");
        assert_eq!(back, dump.graphs);
        assert_eq!(text.lines().count(), 2, "one line per quad: {text}");
        assert!(
            text.contains("<urn:iki:ledger:graph:default> ."),
            "the named-graph row is graph-qualified: {text}"
        );
        assert!(text.contains(r#"he said \"stop\".\nThen ."#), "{text}");
        // What the sidecar records is what the archive holds.
        assert_eq!(dump.nquads_bytes, text.len() as u64);
        assert_eq!(dump.nquads_sha256, digest(text.as_bytes()));
    }

    /// The whole point of the format, as one test: a graph-qualified dump keeps the
    /// partition, and the count alone would not have noticed if it had not.
    #[test]
    fn the_dump_keeps_the_graph_partition_that_a_triple_format_would_collapse() {
        let (dump, text) = dumped(
            "<urn:x> <urn:p> <urn:y> <urn:iki:ledger:graph:a> .\n\
             <urn:x> <urn:p> <urn:y> <urn:iki:ledger:graph:b> .\n",
        );
        assert_eq!(dump.quads(), 2);
        assert_eq!(dump.graphs.len(), 2, "two tenants, two graphs");
        let back = counts_in_nquads(text.as_bytes()).expect("re-parses");
        assert_eq!(back.len(), 2, "and the file still says so");
    }

    /// ★ Ledger #1699: every bound refuses, by name, and is never a short archive. The rows and
    /// bytes are the dump's quads and N-Quads; the time is checked as it goes.
    #[test]
    fn a_dump_past_a_bound_is_refused_not_truncated() {
        let (store, handle) =
            ikigai_store::DurableStore::in_memory_shared().expect("an in-memory store");
        let mut doc = String::new();
        for n in 0..1_000 {
            doc.push_str(&format!("<urn:s:{n}> <urn:p> \"{n}\" <urn:g> .\n"));
        }
        handle
            .load_from_slice(RdfFormat::NQuads, doc.as_bytes())
            .expect("loads");
        let dataset = Dataset::new(&store, handle);
        let ceiling = Bounds::for_caller(&dataset, &Capability::root());
        let whole = dump(&dataset, ceiling).expect("within the ceiling");
        assert_eq!(whole.quads(), 1_000);

        let rows = dump(
            &dataset,
            Bounds {
                rows: 999,
                ..ceiling
            },
        )
        .expect_err("one row over");
        assert!(
            rows.to_string().contains("the answer exceeds 999 rows"),
            "{rows}"
        );
        assert!(
            rows.to_string().contains("refused, not truncated"),
            "{rows}"
        );
        let exact = dump(
            &dataset,
            Bounds {
                rows: 1_000,
                ..ceiling
            },
        )
        .expect("exactly at it");
        assert_eq!(exact.archive, whole.archive);

        let at = whole.nquads_bytes;
        let bytes = dump(
            &dataset,
            Bounds {
                bytes: at - 1,
                ..ceiling
            },
        )
        .expect_err("a byte over");
        assert!(
            bytes
                .to_string()
                .contains(&format!("the answer exceeds {} bytes", at - 1)),
            "{bytes}"
        );
        dump(
            &dataset,
            Bounds {
                bytes: at,
                ..ceiling
            },
        )
        .expect("exactly at it");

        match dump(
            &dataset,
            Bounds {
                time: Duration::ZERO,
                ..ceiling
            },
        ) {
            Err(Error::Timeout(why)) => assert!(why.contains("time budget"), "{why}"),
            other => panic!(
                "past its time budget, a Timeout; got {:?}",
                other.map(|d| d.quads())
            ),
        }
    }

    /// ★ The temporary is owner-only from the moment it exists, before a byte is in it —
    /// and a stale one a crash left at `0644` is replaced, not reopened with its old mode.
    #[cfg(unix)]
    #[test]
    fn the_temporary_is_owner_only_before_a_byte_is_written() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join(format!("gonk-store-x{ARCHIVE_SUFFIX}"));
        let stale = target.with_extension("partial");
        std::fs::write(&stale, b"left by a crash").unwrap();
        std::fs::set_permissions(&stale, std::fs::Permissions::from_mode(0o644)).unwrap();
        let file = create_private(&stale).expect("created");
        let mode = file.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(
            mode, 0o600,
            "the temporary was {mode:o} before anything was written"
        );
        assert_eq!(
            file.metadata().unwrap().len(),
            0,
            "the stale bytes are gone"
        );
        drop(file);
        write_atomic(&target, b"the archive").expect("written");
        let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(!stale.exists(), "the temporary was renamed into place");
    }

    #[test]
    fn pruning_keeps_the_newest_and_takes_the_sidecar_with_the_archive() {
        let dir = tempfile::tempdir().expect("tempdir");
        for stamp in [
            "2026-09-10T000000Z",
            "2026-09-11T000000Z",
            "2026-09-12T000000Z",
        ] {
            let name = format!("gonk-store-{stamp}{ARCHIVE_SUFFIX}");
            std::fs::write(dir.path().join(&name), b"x").unwrap();
            std::fs::write(dir.path().join(format!("{name}{META_SUFFIX}")), b"{}").unwrap();
        }
        assert_eq!(archives(dir.path()).len(), 3);
        let gone = prune(dir.path(), 2, "gonk-store-2026-09-12T000000Z.nq.gz");
        assert_eq!(gone, ["gonk-store-2026-09-10T000000Z.nq.gz"]);
        let left = archives(dir.path());
        assert_eq!(left.len(), 2);
        assert_eq!(left[0].name, "gonk-store-2026-09-11T000000Z.nq.gz");
        assert!(
            !dir.path()
                .join(format!(
                    "gonk-store-2026-09-10T000000Z{ARCHIVE_SUFFIX}{META_SUFFIX}"
                ))
                .exists(),
            "the sidecar goes with its archive — one left behind reads like a backup"
        );
    }

    /// An archive with no sidecar is listed and flagged, never counted as verified.
    #[test]
    fn an_archive_without_a_sidecar_is_reported_as_unverified() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path()
                .join(format!("gonk-store-2026-09-10T000000Z{ARCHIVE_SUFFIX}")),
            b"x",
        )
        .unwrap();
        let status = Status {
            backups: Backups {
                settings: Arc::new(Settings {
                    dir: dir.path().to_path_buf(),
                    keep: 5,
                    every: Some(Duration::from_secs(86_400)),
                    store_path: PathBuf::from("/nonexistent/store"),
                    scripts: None,
                    rehearse: None,
                }),
                jobs: None,
                next: Default::default(),
                dataset: scratch_dataset(),
            },
        };
        let text = status.text(true);
        assert!(text.contains("no sidecar"), "{text}");
        assert!(text.contains("every 1d0h"), "{text}");
    }

    #[test]
    fn an_empty_backup_directory_says_so_loudly() {
        let dir = tempfile::tempdir().expect("tempdir");
        let status = Status {
            backups: Backups {
                settings: Arc::new(Settings {
                    dir: dir.path().to_path_buf(),
                    keep: 5,
                    every: None,
                    store_path: PathBuf::from("/nonexistent/store"),
                    scripts: None,
                    rehearse: None,
                }),
                jobs: None,
                next: Default::default(),
                dataset: scratch_dataset(),
            },
        };
        let text = status.text(true);
        assert!(text.contains("NO BACKUP HAS EVER BEEN TAKEN"), "{text}");
        assert!(text.contains("schedule  OFF"), "{text}");
        let json = status.json(true);
        assert!(json.contains("\"newest\":null"), "{json}");
        assert!(json.contains("\"timer\":null"), "{json}");
    }
}
