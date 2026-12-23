//! What the operator reads about this server: its disks, its store, itself (ledger
//! [#2972](http://localhost:1062/l/default/item/2972)). The Dashboard's System tab draws these
//! ([`crate::operator`]); each answers JSON to anyone holding [`CAP_READ`], at every door.
//!
//! ```text
//! urn:iki:gonk:system:headroom Source  headroom for backup, restore and volume limits
//! urn:iki:gonk:system:disk     Source  free and total for the store's and the backups' volumes
//! urn:iki:gonk:system:store    Source  quads, size on disk, evaluation slots, the last backup and its age
//! urn:iki:gonk:system:gonk     Source  version, commit, build time, uptime, doors, linked crates
//! ```
//!
//! `urn:iki:gonk:system:workers` is another row. It reads ledgers, so it lives where the ledgers'
//! names do: [`crate::operator::Workers`].
//!
//! ★ **[`CAP_READ`] is a real grant, and an operator's alone.** It says how large the store is and
//! where it and the backups are on disk. An anonymous caller never holds it
//! (`grants::anonymous_http_grants` mints ledger tokens only), and a page another site navigated to
//! loses it (`admit::FOREIGN_PAGE_KEEPS` is an allowlist).
//!
//! ★ **It does not say what a graph is called (ledger #3039).** A graph's name names a project, and
//! this token is meant for a second operator, so [`STORE`] lists a graph only to a holder who may
//! read it (`may_see_graph`) and counts the rest. The hold is here, not in the page, because this
//! JSON answers at every door.
//!
//! ★ **This module reads the store and the backup status as ITSELF, and only those two.** Their
//! tokens (`urn:cap:store:read`, `urn:cap:gonk:backup`) read or export every graph, so no grant may
//! hold them and a viewer's capability could never reach them. So [`STORE`] answers from them under
//! [`store_scopes`], after the kernel has checked [`CAP_READ`], and returns counts and times, never
//! a quad, with one exception: `backup.pipe` (ledger #4832), which, when the newest single-file
//! archive is past what a piped restore carries, is the backup status's own sentence naming that
//! archive, its size in bytes and the by-name restore command (`backup::past_the_pipe`), and
//! `null` otherwise. So a holder of `CAP_READ` learns that archive's file name (a time stamp,
//! `gonk-store-<when>.nq.gz`) and size; nothing in the sentence names a graph or carries a quad. `urn:iki:store:info` carries one total, not a count per graph, so the per-graph counts are
//! the ones the newest backup recorded, labeled as of that backup: a live count per graph is a scan
//! of the dataset, on every poll of an open tab.
//!
//! ⚠ **The hub's readouts are the ones that count.** A door kernel caches nothing, so
//! `urn:kernel:cache` at a door is empty; see [`crate::operator`].

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use ikigai_core::{
    ArgSpec, Capability, Description, Endpoint, EndpointSpace, Error, Exact, Expiry, Invocation,
    Iri, Kernel, ReprType, Representation, Request, Result, Verb,
};
use ikigai_ledger::Ledger;
use ikigai_store::budget::TimeBudget;
use serde_json::{json, Value};

/// What every System resource requires, and the System tab with them.
pub const CAP_READ: &str = "urn:cap:gonk:system:read";

/// Free and total for the volumes this server writes.
pub const DISK: &str = "urn:iki:gonk:system:disk";
/// The store's size and the last backup.
pub const STORE: &str = "urn:iki:gonk:system:store";
/// This binary and this process.
pub const GONK: &str = "urn:iki:gonk:system:gonk";

/// Backup and volume headroom.
pub const HEADROOM: &str = "urn:iki:gonk:system:headroom";

const JSON: &str = "application/json";

/// The free space under which a volume needs attention: 30 GiB, the workers' own `[disk] floor_gb`
/// default, so the tab and a worker holding back agree. A constant for the reason
/// `dashboard::POLL_EVERY` is one: nothing has asked to tune it.
pub const DISK_FLOOR_BYTES: u64 = 30 * (1 << 30);

/// How far past its cadence a backup may be before it needs attention: the fire is phased to the
/// newest archive and then takes its own time, so the moment a cadence ends is not yet late.
const BACKUP_GRACE: Duration = Duration::from_secs(15 * 60);

/// How long [`STORE`] reuses the dataset's quad total (ledger #4103). `urn:iki:store:info` counts
/// it by scanning every quad, a second or more on a live store, and every write cuts the threads
/// its cache entry hangs from, so before this an open tab's poll scanned the whole dataset every
/// 30 seconds. The total is a size, read for its order of magnitude, so it is counted at most this
/// often and said with its age; what is cheap (the size on disk, the backup) stays live.
pub const QUADS_EVERY: Duration = Duration::from_secs(10 * 60);

/// The dataset's total as last counted, and when.
#[derive(Clone)]
struct Counted {
    at: Instant,
    at_ms: u64,
    quads: u64,
    backing: Option<String>,
}

/// A door this process has open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Door {
    /// `socket`, `QUIC` or `HTTP`.
    pub name: &'static str,
    /// Where it listens.
    pub at: String,
}

/// What the family is built from. `main` builds one before the hub, hands [`System::space`] to it,
/// then [attaches](System::attach) the hub and records each [door](System::listening) as it binds.
pub struct System {
    store_path: PathBuf,
    backup_dir: PathBuf,
    backup_every: Option<Duration>,
    backup_jobs: Option<ikigai_time::JobRegistry>,
    store_time_budget: TimeBudget,
    started: Instant,
    doors: Mutex<Vec<Door>>,
    hub: OnceLock<Weak<Kernel>>,
    /// The `grants.json` the QUIC door reads, for the System tab's COUNT of the grants holding
    /// the agent lane's token (ledger #5079). Unset, the count is 0.
    grants_json: OnceLock<PathBuf>,
    /// Whether `gonk.backup.rehearse` is set (ledger #4837). Unset, it is off: a failure the
    /// rehearsal's state file still holds is not read as needing attention.
    rehearsing: OnceLock<bool>,
    /// Held across a count, so tabs polling together wait for one scan instead of each starting
    /// their own.
    counted: tokio::sync::Mutex<Option<Counted>>,
}

impl System {
    /// A family for the store at `store_path` and the backups in `backup_dir`, every
    /// `backup_every` (`None` when none is scheduled). Read the budget from the live store.
    /// Uptime counts from here.
    pub fn new(
        store_path: PathBuf,
        backup_dir: PathBuf,
        backup_every: Option<Duration>,
        store_time_budget: TimeBudget,
    ) -> Arc<System> {
        Self::with_backup_jobs(
            store_path,
            backup_dir,
            backup_every,
            store_time_budget,
            None,
        )
    }

    /// Build the System family with access to the scheduler's existing last backup answer.
    pub fn with_backup_jobs(
        store_path: PathBuf,
        backup_dir: PathBuf,
        backup_every: Option<Duration>,
        store_time_budget: TimeBudget,
        backup_jobs: Option<ikigai_time::JobRegistry>,
    ) -> Arc<System> {
        Arc::new(System {
            store_path,
            backup_dir,
            backup_every,
            backup_jobs,
            store_time_budget,
            started: Instant::now(),
            doors: Mutex::new(Vec::new()),
            hub: OnceLock::new(),
            grants_json: OnceLock::new(),
            rehearsing: OnceLock::new(),
            counted: tokio::sync::Mutex::new(None),
        })
    }

    /// Tell the family whether `gonk.backup.rehearse` is set (once; a second call is a no-op).
    /// Only while it is does a failed rehearsal the state file keeps need attention.
    pub fn set_rehearsing(&self, on: bool) {
        let _ = self.rehearsing.set(on);
    }

    /// Tell the family where `grants.json` is (once; a second call is a no-op).
    pub fn set_grants_json(&self, path: PathBuf) {
        let _ = self.grants_json.set(path);
    }

    /// How many grants in `grants.json` hold the agent lane's token, read the way the QUIC
    /// door reads the file ([`crate::quic::read_grants`]). A file that cannot be read says so
    /// as `Err`.
    ///
    /// ★ A COUNT, never the names (ledger #5079 review): [`STORE`] answers at every door to a
    /// holder of the system read grant, a second operator among them, and a grant's name is
    /// often a person's or a machine's. The owner reads the names in `grants.json` itself.
    fn lane_grants(&self) -> std::result::Result<usize, String> {
        let Some(path) = self.grants_json.get() else {
            return Ok(0);
        };
        let grants = crate::quic::read_grants(path)?;
        Ok(grants
            .values()
            .filter(|scopes| scopes.iter().any(|s| s == crate::budget::AGENT_LANE))
            .count())
    }

    /// Hand the family the hub it is bound in. Called once, after the hub is built; a second call
    /// is a no-op, and until the first, [`STORE`] says it cannot read yet.
    pub fn attach(&self, hub: &Arc<Kernel>) {
        let _ = self.hub.set(Arc::downgrade(hub));
    }

    /// Record a door once it is bound, so this never names one that failed to open.
    pub fn listening(&self, name: &'static str, at: impl Into<String>) {
        self.doors.lock().expect("the doors lock").push(Door {
            name,
            at: at.into(),
        });
    }

    /// The system resources.
    pub fn space(self: &Arc<Self>) -> EndpointSpace {
        EndpointSpace::new()
            .bind(Exact::new(HEADROOM), HeadroomEndpoint(Arc::clone(self)))
            .bind(Exact::new(DISK), DiskEndpoint(Arc::clone(self)))
            .bind(Exact::new(STORE), StoreEndpoint(Arc::clone(self)))
            .bind(Exact::new(GONK), GonkEndpoint(Arc::clone(self)))
    }

    fn doors(&self) -> Vec<Door> {
        self.doors.lock().expect("the doors lock").clone()
    }

    /// The dataset's quad total and backing, counted at most once per [`QUADS_EVERY`]. A count that
    /// failed is not kept: the next poll tries again.
    async fn counted(&self, now_ms: u64) -> Result<Counted> {
        let mut held = self.counted.lock().await;
        if let Some(counted) = held.as_ref().filter(|c| c.at.elapsed() < QUADS_EVERY) {
            return Ok(counted.clone());
        }
        let bytes = self
            .read_as("urn:iki:store:info", &store_scopes(), None)
            .await?;
        let text = String::from_utf8_lossy(&bytes);
        let quads = info_line(&text, "quads")
            .and_then(|n| n.parse::<u64>().ok())
            .ok_or_else(|| Error::Endpoint("urn:iki:store:info: no quads line".to_string()))?;
        let counted = Counted {
            at: Instant::now(),
            at_ms: now_ms,
            quads,
            backing: info_line(&text, "backing").map(str::to_string),
        };
        *held = Some(counted.clone());
        Ok(counted)
    }

    /// `(what, how)` for a read of `target` under `scopes`.
    async fn read_as(&self, target: &str, scopes: &[&str], face: Option<&str>) -> Result<Vec<u8>> {
        let hub = self
            .hub
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| Error::Unavailable("the hub is not attached yet".to_string()))?;
        let iri = Iri::parse(target).map_err(|e| Error::Endpoint(e.to_string()))?;
        let mut read = Request::new(Verb::Source, iri);
        if let Some(face) = face {
            read = crate::web::with(read, "as", face);
        }
        let capability = Capability::scoped(scopes.iter().copied());
        Ok(hub.issue(read, &capability).await?.bytes)
    }
}

/// The internal scopes [`STORE`] reads under: the store's total and the backup status, nothing else.
pub fn store_scopes() -> [&'static str; 2] {
    [ikigai_store::CAP_READ, crate::backup::CAP_BACKUP]
}

/// The tab's gate, in the one place the page and the resources share: this resource is enforced
/// here as well as declared, so an embedding that reached the endpoint directly gets the same
/// answer as a door.
pub(crate) fn require(capability: &Capability) -> Result<()> {
    if capability.allows(CAP_READ) {
        Ok(())
    } else {
        Err(Error::Denied(
            format!("reading this server's health needs {CAP_READ} in the grant").into(),
        ))
    }
}

/// The ledger a graph is part of: the ledger's own graph, its graveyard or its session graph
/// (`ikigai-ledger` 0.23.0, ledger #3661), and nothing else under that prefix, however it begins.
fn ledger_of_graph(graph: &str) -> Option<Ledger> {
    let rest = graph.strip_prefix(crate::grants::LEDGER_GRAPH_PREFIX)?;
    let name = rest
        .strip_suffix(":deleted")
        .or_else(|| rest.strip_suffix(":session"))
        .unwrap_or(rest);
    let ledger = Ledger::parse(name).ok()?;
    (ledger.graph() == graph || ledger.deleted_graph() == graph || ledger.session_graph() == graph)
        .then_some(ledger)
}

/// Whether [`STORE`] names `graph` to this holder: a ledger's graphs by the test every ledger list
/// uses (`web::require_read`), and any other by the store's own token for that one graph.
pub fn may_see_graph(capability: &Capability, graph: &str) -> bool {
    match ledger_of_graph(graph) {
        Some(ledger) => crate::web::require_read(capability, &ledger).is_ok(),
        None => capability.allows(&ikigai_store::cap_read_graph(graph)),
    }
}

/// `graphs` as this holder may see them, and how many were left out. Anything but an object (no
/// backup has recorded any) stays as it is.
fn seen_graphs(graphs: Value, capability: &Capability) -> (Value, usize) {
    let Value::Object(graphs) = graphs else {
        return (graphs, 0);
    };
    let total = graphs.len();
    let seen: serde_json::Map<String, Value> = graphs
        .into_iter()
        .filter(|(graph, _)| may_see_graph(capability, graph))
        .collect();
    let hidden = total - seen.len();
    (Value::Object(seen), hidden)
}

/// A live answer: never cached, since time alone moves every number in it.
fn live(value: Value) -> Representation {
    Representation::new(
        ReprType::new(JSON).with_param("charset", "utf-8"),
        value.to_string().into_bytes(),
    )
    .with_expiry(Expiry::Always)
}

fn described(name: &str, title: &str, summary: &str) -> Description {
    Description::new(name)
        .title(title)
        .summary(summary)
        .verb(Verb::Source)
        .verb(Verb::Meta)
        .requires(CAP_READ)
        .output(JSON)
}

/// `(free to this process, total)` in bytes of the volume holding `path`, or of the nearest
/// ancestor that exists: the backup directory is not made until the first backup.
#[cfg(unix)]
pub(crate) fn volume(path: &Path) -> std::io::Result<(u64, u64)> {
    for ancestor in path.ancestors() {
        // A missing backup directory uses its parent's volume. A directory we
        // cannot inspect is not evidence that its parent's volume is the same.
        let ancestor = if ancestor.as_os_str().is_empty() {
            Path::new(".")
        } else {
            ancestor
        };
        match rustix::fs::statvfs(ancestor) {
            Ok(stats) => {
                return Ok((
                    stats.f_bavail.saturating_mul(stats.f_frsize),
                    stats.f_blocks.saturating_mul(stats.f_frsize),
                ));
            }
            Err(rustix::io::Errno::NOENT) => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(rustix::io::Errno::NOENT.into())
}

#[cfg(not(unix))]
pub(crate) fn volume(_path: &Path) -> std::io::Result<(u64, u64)> {
    Err(std::io::Error::other("this platform has no statvfs"))
}

/// One volume's row: what [`DISK`] answers and the tab draws.
pub fn volume_row(name: &str, path: &Path, read: std::io::Result<(u64, u64)>, floor: u64) -> Value {
    let path = path.display().to_string();
    match read {
        Ok((free, total)) => json!({
            "name": name,
            "path": path,
            "free_bytes": free,
            "total_bytes": total,
            "floor_bytes": floor,
            "attention": free < floor,
        }),
        Err(error) => json!({
            "name": name,
            "path": path,
            "error": error.to_string(),
            "floor_bytes": floor,
            "attention": true,
        }),
    }
}

struct HeadroomEndpoint(Arc<System>);

#[async_trait]
impl Endpoint for HeadroomEndpoint {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        require(inv.capability)?;
        let system = &self.0;
        let as_plain = crate::web::response_face(inv, JSON, &[JSON, "text/plain"])? == "text/plain";
        let rows = crate::headroom::rows(
            &system.store_path,
            &system.backup_dir,
            crate::backup::last_runtime(system.backup_jobs.as_ref()),
            true,
            i64::try_from(crate::agents::now_ms(inv)?).unwrap_or(i64::MAX),
            system.backup_every,
        );
        let report = crate::headroom::Report { rows };
        if as_plain {
            Ok(Representation::new(
                ReprType::new("text/plain").with_param("charset", "utf-8"),
                report.plain().into_bytes(),
            )
            .with_expiry(Expiry::Always))
        } else {
            Ok(Representation::new(
                ReprType::new(JSON).with_param("charset", "utf-8"),
                report.json(),
            )
            .with_expiry(Expiry::Always))
        }
    }

    fn name(&self) -> &str {
        "gonk-system-headroom"
    }

    fn describe(&self) -> Description {
        described(
            self.name(),
            "Headroom against backup, restore and volume limits",
            "Current use, operating guidance and estimates from kept backups, without reading the dataset.",
        )
        .input(
            ArgSpec::new("as")
                .class("http://www.w3.org/2001/XMLSchema#string")
                .one_of([JSON, "text/plain"])
                .default_value(JSON)
                .optional(),
        )
        .output("text/plain")
    }
}

struct DiskEndpoint(Arc<System>);

#[async_trait]
impl Endpoint for DiskEndpoint {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        require(inv.capability)?;
        let row = |name, path: &Path| volume_row(name, path, volume(path), DISK_FLOOR_BYTES);
        Ok(live(json!({
            "volumes": [
                row("Store", &self.0.store_path),
                row("Backups", &self.0.backup_dir),
            ],
        })))
    }

    fn name(&self) -> &str {
        "gonk-system-disk"
    }

    fn describe(&self) -> Description {
        described(
            self.name(),
            "Free and total space on this server's volumes",
            "For the volume holding the store and the volume holding the backups: their paths, \
             the bytes free to this process, the total, the floor under which a volume needs \
             attention, and whether it does.",
        )
    }
}

/// The bytes of the regular files under `path`. Symbolic links are not followed, and a file that
/// goes while this walks (RocksDB compacts) is simply not counted.
fn size_on_disk(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(meta) if meta.is_dir() => size_on_disk(&entry.path()),
            Ok(meta) if meta.is_file() => meta.len(),
            _ => 0,
        })
        .sum()
}

/// Whether the newest backup needs attention, given when it was taken and the cadence: there is
/// none, or the schedule should have replaced it. Time since a backup with nothing scheduled is
/// a fact, not a fault.
pub fn backup_late(age: Option<Duration>, every: Option<Duration>) -> bool {
    match (age, every) {
        (None, _) => true,
        (Some(age), Some(every)) => age > every + BACKUP_GRACE,
        (Some(_), None) => false,
    }
}

/// `backing: …`/`quads: …` lines, as `urn:iki:store:info` writes them.
fn info_line<'a>(info: &'a str, key: &str) -> Option<&'a str> {
    info.lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(": "))
}

struct StoreEndpoint(Arc<System>);

impl StoreEndpoint {
    async fn answer(&self, now_ms: u64, capability: &Capability) -> Value {
        let system = &self.0;
        let counted = system.counted(now_ms).await;
        let status: Option<Value> = system
            .read_as(crate::backup::STATUS, &store_scopes(), Some(JSON))
            .await
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let newest = status.as_ref().map(|s| &s["newest"]);
        let taken = newest.and_then(|n| n["taken_at_ms"].as_u64());
        let age = taken.map(|at| Duration::from_millis(now_ms.saturating_sub(at)));
        let failures = status
            .as_ref()
            .and_then(|s| s["timer"]["failures_in_a_row"].as_u64())
            .unwrap_or(0);
        // The newest backup's rehearsal (ledger #4837), or null: never rehearsed, which is not
        // a failure. A failed one needs attention. Only its result, times and class reach
        // this face: the record's sentence can name a graph this caller may not read, and a
        // path (`rehearse::system_view`).
        let record: Option<crate::backup::rehearse::Record> =
            newest.and_then(|n| serde_json::from_value(n["rehearsal"].clone()).ok());
        let rehearsal = crate::backup::rehearse::system_view(record.as_ref());
        // A failed rehearsal keeps its attention until a later one PASSES: a newer archive with
        // no record (taken by hand, or skipped by the cadence) does not clear it.
        // Only while the key is set: with it off no rehearsal runs to clear the failure, so it
        // asks nothing of anyone (`rehearse::standing_failure`); the file is kept as it is.
        let rehearsing = system.rehearsing.get().copied().unwrap_or(false);
        let failing = rehearsing
            .then(|| crate::backup::rehearse::read_state(&system.backup_dir))
            .flatten()
            .and_then(|state| state.failing)
            .map(|(_, record)| record);
        let rehearsal_failing = match &failing {
            Some(record) => crate::backup::rehearse::system_view(Some(record)),
            None if rehearsal["result"] == crate::backup::rehearse::FAILED => rehearsal.clone(),
            None => Value::Null,
        };
        let (quads, counted_at, backing, unread) = match counted {
            Ok(counted) => (
                Some(counted.quads),
                Some(counted.at_ms),
                counted.backing,
                None,
            ),
            // Said by class: what an error carries is written for a log.
            Err(error) => (None, None, None, Some(error.class().to_string())),
        };
        let (graphs, graphs_hidden) = seen_graphs(
            newest.map_or(Value::Null, |n| n["graphs"].clone()),
            capability,
        );
        json!({
            "quads": quads,
            "quads_counted_at_ms": counted_at,
            "backing": backing,
            "unread": unread,
            "size_bytes": size_on_disk(&system.store_path),
            "evaluation_slots": {
                "max_overdue": system.store_time_budget.max_overdue(),
                "reserve": system.store_time_budget.reserve(),
                "caller_share": system.store_time_budget.caller_share(),
                "agent_lane": system.store_time_budget.lane(),
            },
            "agent_lane_grants": match system.lane_grants() {
                Ok(count) => json!(count),
                Err(_) => Value::Null,
            },
            "graphs": graphs,
            "graphs_hidden": graphs_hidden,
            "backup": {
                "family_bound": status.is_some(),
                "taken_at_ms": taken,
                "age_seconds": age.map(|a| a.as_secs()),
                "every_seconds": system.backup_every.map(|e| e.as_secs()),
                "failures_in_a_row": failures,
                "attention": backup_late(age, system.backup_every)
                    || failures > 0
                    || !rehearsal_failing.is_null(),
                // The newest backup's rehearsal: result, when, how long and its cause in
                // words, never the record's sentence (ledger #4837); null when it was never
                // rehearsed. `urn:iki:gonk:backup:status` carries the detail.
                "rehearsal": rehearsal,
                // The last failed rehearsal, until one passes (in the same shape), or null.
                // With the key off, only the newest archive's own failed record.
                "rehearsal_failing": rehearsal_failing,
                // Whether `gonk.backup.rehearse` is set: with it off no later backup is
                // rehearsed, and the System tab must not promise one (ledger #4837).
                "rehearsing": rehearsing,
                // The newest archive past what a piped restore carries, and how to restore it
                // by name (ledger #4832); null when the pipe carries it.
                "pipe": status.as_ref().map_or(Value::Null, |s| s["pipe"].clone()),
            },
        })
    }
}

#[async_trait]
impl Endpoint for StoreEndpoint {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        require(inv.capability)?;
        let now_ms = crate::agents::now_ms(inv)?;
        Ok(live(self.answer(now_ms, inv.capability).await))
    }

    fn name(&self) -> &str {
        "gonk-system-store"
    }

    fn describe(&self) -> Description {
        described(
            self.name(),
            "How large the store is, and how old its last backup",
            "The dataset's total quads and backing from urn:iki:store:info, counted at most every \
             ten minutes and said with when, the store's bytes on disk and effective evaluation \
             slot limits, the quads per graph the newest backup recorded for the graphs this caller may \
             read with a count of the rest, and that backup's time and age with whether it is \
             older than its schedule allows. Counts and times, never a quad.",
        )
    }
}

struct GonkEndpoint(Arc<System>);

#[async_trait]
impl Endpoint for GonkEndpoint {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        require(inv.capability)?;
        let doors: Vec<Value> = self
            .0
            .doors()
            .into_iter()
            .map(|door| json!({ "name": door.name, "at": door.at }))
            .collect();
        Ok(live(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "commit": env!("GONK_BUILD_COMMIT"),
            "built_at_seconds": env!("GONK_BUILT_AT_SECONDS").parse::<u64>().unwrap_or(0),
            "uptime_seconds": self.0.started.elapsed().as_secs(),
            "doors": doors,
            "ledger_version": env!("GONK_LINKS_LEDGER"),
            "browse_version": env!("GONK_LINKS_BROWSE"),
        })))
    }

    fn name(&self) -> &str {
        "gonk-system-gonk"
    }

    fn describe(&self) -> Description {
        described(
            self.name(),
            "This binary and this process",
            "gonk's version, the commit it was built from and when, how long this process has \
             been up, the doors it has open, and the ledger and browse crate versions it links.",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: Duration = Duration::from_secs(3600);

    #[test]
    fn a_volume_under_the_floor_needs_attention_and_says_its_numbers() {
        let path = Path::new("/sample");
        let row = volume_row("Store", path, Ok((9, 100)), 10);
        assert_eq!(row["attention"], true);
        assert_eq!(row["free_bytes"], 9);
        assert_eq!(row["total_bytes"], 100);
        assert_eq!(
            volume_row("Store", path, Ok((10, 100)), 10)["attention"],
            false
        );
        // Not knowing is not being fine.
        let unread = volume_row("Store", path, Err(std::io::Error::other("no")), 10);
        assert_eq!(unread["attention"], true);
        assert_eq!(unread["error"], "no");
    }

    #[test]
    fn a_backup_is_late_past_its_schedule_and_grace() {
        let day = 24 * HOUR;
        assert!(backup_late(None, Some(day)), "none at all");
        assert!(backup_late(None, None), "none at all, none scheduled");
        assert!(!backup_late(Some(day), Some(day)));
        assert!(!backup_late(Some(day + BACKUP_GRACE), Some(day)));
        assert!(backup_late(Some(day + BACKUP_GRACE + HOUR), Some(day)));
        assert!(!backup_late(Some(30 * day), None), "nothing promised");
    }

    #[test]
    fn the_store_lines_are_read_by_name() {
        let info = "backing: memory\nquads: 12\ncovered: true\n";
        assert_eq!(info_line(info, "quads"), Some("12"));
        assert_eq!(info_line(info, "backing"), Some("memory"));
        assert_eq!(info_line(info, "nothing"), None);
    }

    #[test]
    fn a_walk_adds_up_the_files_under_a_directory() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a"), [0; 10]).unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/b"), [0; 5]).unwrap();
        assert_eq!(size_on_disk(dir.path()), 15);
        assert_eq!(size_on_disk(&dir.path().join("missing")), 0);
    }

    #[test]
    fn a_graph_is_named_only_to_a_holder_who_may_read_it() {
        let reader = Capability::scoped(
            crate::grants::grants_for("sample", crate::grants::Authority::Read).unwrap(),
        );
        for graph in [
            "urn:iki:ledger:graph:sample",
            "urn:iki:ledger:graph:sample:deleted",
            "urn:iki:ledger:graph:sample:session",
        ] {
            assert!(may_see_graph(&reader, graph), "{graph}");
        }
        for graph in [
            "urn:iki:ledger:graph:other",
            "urn:iki:ledger:graph:other:deleted",
            "urn:iki:ledger:graph:other:session",
            "urn:iki:ledger:graph:sample:session:deleted",
            // Under the prefix and no ledger's: the sample's name does not open it.
            "urn:iki:ledger:graph:sample:other",
            "urn:iki:ledger:graph:sample:deleted:deleted",
            "urn:iki:browse:graph:sample",
            "",
        ] {
            assert!(!may_see_graph(&reader, graph), "{graph:?}");
        }

        // One of a ledger's two read tokens is not its read, as for every ledger list.
        let half = Capability::scoped([Ledger::parse("sample").unwrap().cap_read()]);
        assert!(!may_see_graph(&half, "urn:iki:ledger:graph:sample"));

        // A graph that is no ledger's goes by its own token, so "cannot read" stays true.
        let browse = "urn:iki:browse:graph:sample";
        let holder = Capability::scoped([ikigai_store::cap_read_graph(browse)]);
        assert!(may_see_graph(&holder, browse));
        assert!(may_see_graph(&Capability::root(), ""));
    }

    #[test]
    fn what_is_left_out_is_counted_and_no_record_stays_none() {
        let reader = Capability::scoped(
            crate::grants::grants_for("sample", crate::grants::Authority::Read).unwrap(),
        );
        let (seen, hidden) = seen_graphs(
            json!({
                "urn:iki:ledger:graph:sample": 3,
                "urn:iki:ledger:graph:other": 4,
                "urn:iki:browse:graph:sample": 5,
            }),
            &reader,
        );
        assert_eq!(seen, json!({ "urn:iki:ledger:graph:sample": 3 }));
        assert_eq!(hidden, 2);
        assert_eq!(seen_graphs(Value::Null, &reader), (Value::Null, 0));
    }

    #[test]
    fn this_binary_knows_what_it_links() {
        let lock = include_str!("../Cargo.lock");
        for (name, version) in [
            ("ikigai-ledger", env!("GONK_LINKS_LEDGER")),
            ("ikigai-browse", env!("GONK_LINKS_BROWSE")),
        ] {
            let wanted = format!("name = \"{name}\"\nversion = \"{version}\"");
            assert!(lock.contains(&wanted), "{name} {version}");
        }
        assert!(env!("GONK_BUILT_AT_SECONDS").parse::<u64>().unwrap() > 0);
    }
}
