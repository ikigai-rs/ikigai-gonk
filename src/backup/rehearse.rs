//! Rehearse the restore of each scheduled backup, opt-in (ledger #4837).
//!
//! A backup that has never been restored is a hope. [`RESTORE`] verifies a dataset when someone
//! runs it, and nothing ran it: an operator found out whether a backup restores on the day it was
//! needed. With `gonk.backup.rehearse` set, the scheduled job restores the archive it has just
//! written, by name, into a fresh private directory, runs the restore's own verification, checks
//! the result against what the backup recorded, writes the outcome into the backup's own record,
//! and removes the directory.
//!
//! # Where it runs, and under what
//!
//! **Only in the scheduled job, never from a request.** [`BackupTimer`] calls
//! [`Rehearsal::after_backup`] in its own thread, after the tick that took the backup returns.
//! Nothing binds a resource that starts one, so no caller of any door can. It reads the rotation
//! directory the host's own backup job writes (the authority [`JOB_SCOPES`] holds for the job),
//! and it writes only its own directory ([`DIR_NAME`], inside the rotation directory) and the
//! record beside the archive.
//!
//! **It never touches the live store.** The single-file archive is loaded into a NEW store under
//! [`DIR_NAME`] through the restore's own staging, loader and verifier (`load_and_verify`); a
//! chunked snapshot goes through `chunked::restore`, and a scripts archive through
//! `write_and_verify_scripts`: the three restores an operator runs, minus the door.
//!
//! **Its directory is its own and fresh**, or it does not run: a target that is a symbolic link,
//! that cannot be created new, or that is the live store, the live scripts directory or inside
//! either, is refused and recorded as not run. It is removed whether the rehearsal passes or
//! fails (a guard's destructor), and the next start removes one left by a crash ([`sweep`]).
//!
//! **A rehearsal that cannot get the disk it needs is recorded as "not run"**, with the reason, and
//! does not fail the backup: the backup was written before it started, and the job's answer is
//! the backup's.
//!
//! **A backup that outlives the job's deadline is still rehearsed.** The job's call returns at
//! its 60-second deadline while the backup goes on in the job's own thread; the rehearsal waits
//! for a backup this process is still taking into the rotation, and rehearses what it publishes
//! ([`Rehearsal::after_tick`]). **A panic is contained**: one inside the restore is recorded as a
//! failure, and the timer catches any other, so the schedule goes on.
//!
//! # No overlap with the next backup
//!
//! The timer thread runs the backup and then its rehearsal, one after the other, so a rehearsal
//! still running when the next backup is due **delays that backup until it finishes**; the backup
//! then fires at once. The rotation lock (`lock_rotation`) is held for the whole rehearsal, so a
//! backup taken by hand over the socket meanwhile also waits to publish, and the archive being
//! rehearsed cannot be pruned under it.
//!
//! # The record
//!
//! A single-file archive's sidecar gains one key, `"rehearsal"`, an object [`Record`] spells; a
//! chunked snapshot's record is `rehearsal.json` beside its manifest (the manifest is digested,
//! so it is never rewritten). A sidecar or snapshot without one was never rehearsed: every
//! sidecar an older release wrote reads that way.
//!
//! The cadence and a failure no rehearsal has passed since are kept in [`STATE_FILE`], which
//! pruning never removes. The System face reads that failure for its attention, and shows a
//! record only through [`system_view`]: the result, the times and the [`Class`] in words, never
//! the sentence, which can name a graph its reader may not read and the host's paths.

use super::*;
use serde::{Deserialize, Serialize};

/// The config key: `off` (the default), `every`, `every N` or `once per <duration>`.
pub const KEY: &str = "gonk.backup.rehearse";

/// The rehearsal's own directory, inside the rotation directory. A dot name, so no listing of
/// archives (`archives`, `chunked::snapshots`) ever counts it.
pub const DIR_NAME: &str = ".rehearsal";

/// A chunked snapshot's rehearsal record, beside its manifest.
pub(super) const CHUNKED_RECORD: &str = "rehearsal.json";

/// The cadence's own record, in the rotation directory: what [`Cadence`] needs to know (when the
/// last rehearsal ran, its result, how many scheduled backups were taken since) and a failure no
/// rehearsal has passed since. Pruning never removes it (it is no archive), so the cadence holds
/// however few archives the rotation keeps. Written atomically, `0600`. A missing or unreadable
/// one means the next scheduled backup is rehearsed.
pub const STATE_FILE: &str = ".rehearsal-state.json";

/// What [`STATE_FILE`] holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// The archive the last rehearsal was of, and its record (passed, failed or not run).
    pub last: Option<(String, Record)>,
    /// Scheduled backups taken since `last` that the cadence did not rehearse.
    pub since: u64,
    /// The last failed rehearsal, until a later one passes: what keeps the System tab's
    /// attention. A `not run` record, or a backup never rehearsed, does not clear it.
    pub failing: Option<(String, Record)>,
}

/// [`STATE_FILE`] in `dir`, or `None`: missing or unreadable.
pub fn read_state(dir: &Path) -> Option<State> {
    let bytes = read_archive_bytes(&dir.join(STATE_FILE), 1 << 20).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_state(dir: &Path, state: &State) {
    let json = serde_json::to_string(state).expect("a state serializes");
    if let Err(e) = write_atomic(&dir.join(STATE_FILE), format!("{json}\n").as_bytes()) {
        eprintln!(
            "ikigai-gonk: backup rehearsal: its cadence could not be recorded in {}: {}; the \
             next scheduled backup is rehearsed",
            dir.join(STATE_FILE).display(),
            plain_words(e)
        );
    }
}

/// The disk a rehearsal asks for, as a multiple of the N-Quads bytes it restores. Measured
/// 2026-12-16 by `a_rehearsal_measures_its_cost`: the restored store (oxigraph's indexes on
/// RocksDB, before compaction) was 14.30 times the N-Quads at 30,000 quads and 13.87 times at
/// 300,000, so 16 leaves about an eighth of headroom.
pub const DISK_FACTOR: u64 = 16;

/// How often a scheduled backup is rehearsed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cadence {
    /// Every scheduled backup.
    Every,
    /// Every Nth scheduled backup (N is 2 or more): the first, then each Nth after the last one
    /// rehearsed, counted in [`STATE_FILE`], not over the archives the rotation still keeps.
    EveryNth(u32),
    /// At most once per period: a scheduled backup is rehearsed when the last rehearsal
    /// ([`STATE_FILE`]) started a period or more before it.
    OncePer(Duration),
}

impl Cadence {
    /// `gonk.backup.rehearse`'s value: `None` for `off`.
    pub fn parse(spelled: &str) -> std::result::Result<Option<Cadence>, String> {
        let words: Vec<String> = spelled
            .split_whitespace()
            .map(|w| w.to_ascii_lowercase())
            .collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let refused = || {
            format!(
                "{KEY}: `{spelled}` is not a rehearsal cadence. Say `off` (the default), `every` \
                 (every scheduled backup), `every 7` (every 7th) or `once per 7d` (at most once a \
                 week, a duration like `24h` or `7d`)"
            )
        };
        match words.as_slice() {
            ["off"] => Ok(None),
            ["every"] | ["every", "1"] => Ok(Some(Cadence::Every)),
            ["every", n] => match n.parse::<u32>() {
                Ok(n) if n >= 2 => Ok(Some(Cadence::EveryNth(n))),
                _ => Err(refused()),
            },
            ["once", "per", period] => {
                // Days are the natural unit here, and `ikigai-time` stops at hours.
                let interval = match period.strip_suffix('d').map(str::parse::<u64>) {
                    Some(Ok(days)) => Duration::from_secs(days.saturating_mul(86_400)),
                    Some(Err(_)) => return Err(refused()),
                    None => ikigai_time::parse_schedule(period)
                        .map_err(|_| refused())?
                        .interval(),
                };
                if interval < Duration::from_secs(60) {
                    return Err(refused());
                }
                Ok(Some(Cadence::OncePer(interval)))
            }
            _ => Err(refused()),
        }
    }
}

/// What kind of failure a rehearsal met, or why it did not run: the words the System tab and
/// `urn:iki:gonk:system:store` show. A class names no graph and no path, so it is safe for any
/// holder of system read; the full detail is in the record's sentence, which only
/// [`STATUS`] carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// The archive's bytes are not the ones its sidecar recorded.
    Changed,
    /// The archive could not be read, expanded or parsed.
    Unreadable,
    /// The archive's per-graph counts are not the ones its sidecar recorded.
    Counts,
    /// The restored dataset did not load or did not verify against the archive.
    Restore,
    /// One piece of a chunked snapshot did not restore.
    Piece,
    /// The scripts archive did not restore.
    Scripts,
    /// The rehearsal panicked.
    Internal,
    /// Not run: the volume lacked the room it asks for.
    Room,
    /// Not run: the volume's free space could not be read.
    Free,
    /// Not run: the rehearsal's own directory could not be made.
    Place,
    /// Not run: the disk filled during the rehearsal.
    Filled,
}

impl Class {
    const ALL: [Class; 11] = [
        Class::Changed,
        Class::Unreadable,
        Class::Counts,
        Class::Restore,
        Class::Piece,
        Class::Scripts,
        Class::Internal,
        Class::Room,
        Class::Free,
        Class::Place,
        Class::Filled,
    ];

    /// The record's `class` field.
    pub fn slug(self) -> &'static str {
        match self {
            Class::Changed => "changed",
            Class::Unreadable => "unreadable",
            Class::Counts => "counts",
            Class::Restore => "restore",
            Class::Piece => "piece",
            Class::Scripts => "scripts",
            Class::Internal => "internal",
            Class::Room => "room",
            Class::Free => "free space unknown",
            Class::Place => "directory",
            Class::Filled => "disk filled",
        }
    }

    /// The class in words, with no graph name and no path.
    pub fn words(self) -> &'static str {
        match self {
            Class::Changed => "the archive's bytes changed after it was written",
            Class::Unreadable => "the archive could not be read as a backup",
            Class::Counts => "the archive's counts did not match what the backup recorded",
            Class::Restore => "the restored dataset did not match the archive",
            Class::Piece => "a piece of the chunked snapshot did not restore",
            Class::Scripts => "the scripts archive did not restore",
            Class::Internal => "the rehearsal stopped on an internal error",
            Class::Room => "the backup volume did not have the room a rehearsal needs",
            Class::Free => "the free space on the backup volume could not be read",
            Class::Place => "the rehearsal's own directory could not be made",
            Class::Filled => "the disk filled during the rehearsal",
        }
    }

    /// The class a record's `class` field names.
    pub fn from_slug(slug: &str) -> Option<Class> {
        Class::ALL.into_iter().find(|class| class.slug() == slug)
    }
}

/// A rehearsal that did not pass: its class, and the detail for [`STATUS`].
#[derive(Debug)]
struct Failure {
    class: Class,
    detail: String,
}

impl Failure {
    fn new(class: Class, detail: impl Into<String>) -> Self {
        Failure {
            class,
            detail: detail.into(),
        }
    }

    /// `map_err(Failure::of(Class::…))`: an error, in its own words, under a class.
    fn of(class: Class) -> impl FnOnce(Error) -> Failure {
        move |error| Failure::new(class, plain_words(error))
    }
}

/// What an error says, without the class prefix a log line carries ("Invalid argument
/// `snapshot`:", "endpoint error:", "not found:", "over budget:"): an operator reads the
/// sentence, not the error's type.
fn plain_words(error: Error) -> String {
    match error {
        Error::Endpoint(detail)
        | Error::NotFound(detail)
        | Error::Gone(detail)
        | Error::Conflict(detail)
        | Error::Timeout(detail)
        | Error::Unavailable(detail)
        | Error::MissingArgument(detail) => detail,
        Error::InvalidArgument { detail, .. }
        | Error::OverBudget { detail }
        | Error::RetryAfter { detail, .. } => detail,
        other => other.to_string(),
    }
}

/// A record as `urn:iki:gonk:system:store` and the System tab carry it: the result, when, how
/// long, and its class in words. Never the sentence: a failure's detail can name a graph the
/// reader may not read, and an absolute path (ledger #4837's first review). `null` for none.
pub fn system_view(record: Option<&Record>) -> serde_json::Value {
    match record {
        None => serde_json::Value::Null,
        Some(record) => serde_json::json!({
            "result": record.result,
            "at": record.at,
            "at_ms": record.at_ms,
            "took_ms": record.took_ms,
            "cause": record
                .class
                .as_deref()
                .map(|slug| Class::from_slug(slug).map_or("the rehearsal did not pass", Class::words)),
        }),
    }
}

/// What a rehearsal recorded of one archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// `passed`, `failed` or `not run`.
    pub result: String,
    /// Unless it passed, the [`Class`] of what went wrong ([`Class::slug`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// When it started, `YYYY-MM-DDTHH:MM:SSZ`.
    pub at: String,
    /// When it started, in milliseconds since the epoch.
    pub at_ms: u64,
    /// How long it took, in milliseconds.
    pub took_ms: u64,
    /// The sentence: the archive, what happened and, unless it passed, what to do.
    pub sentence: String,
}

/// The result word of a rehearsal that restored and verified.
pub const PASSED: &str = "passed";
/// The result word of a rehearsal that ran and did not verify.
pub const FAILED: &str = "failed";
/// The result word of a rehearsal that could not start or could not finish for want of room.
pub const NOT_RUN: &str = "not run";

/// The record a single-file archive's sidecar carries, or `None`: never rehearsed (every
/// sidecar an older release wrote).
pub fn sidecar_record(meta: &str) -> Option<Record> {
    let value: serde_json::Value = serde_json::from_str(meta).ok()?;
    serde_json::from_value(value.get("rehearsal")?.clone()).ok()
}

/// The record beside a chunked snapshot's manifest, or `None`: never rehearsed.
pub(super) fn chunked_record(snapshot: &Path) -> Option<Record> {
    let bytes = read_archive_bytes(&snapshot.join(CHUNKED_RECORD), 1 << 20).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The status line for the newest archive's rehearsal.
pub fn status_line(record: Option<&Record>) -> String {
    match record {
        None => "    rehearsal      never rehearsed: no restore of this archive has been tried\n"
            .to_string(),
        Some(record) if record.result == FAILED => {
            format!("    ⚠ rehearsal    {}\n", record.sentence)
        }
        Some(record) => format!("    rehearsal      {}\n", record.sentence),
    }
}

/// A short form for a rotation line: `rehearsal passed 2026-…Z`, or `never rehearsed`.
pub fn rotation_word(record: Option<&Record>) -> String {
    match record {
        None => "never rehearsed".to_string(),
        Some(record) => format!("rehearsal {} {}", record.result, record.at),
    }
}

/// A failure no rehearsal has passed since ([`State::failing`]), while the key is on, or `None`.
/// With `gonk.backup.rehearse` off, a failure the file still holds asks nothing of anyone (no
/// rehearsal will run to clear it), so it is not a standing failure. The file is kept as it is:
/// turning the key back on rehearses the next scheduled backup, whatever the cadence says.
pub fn standing_failure(settings: &Settings) -> Option<(String, Record)> {
    settings.rehearse?;
    read_state(&settings.dir)?.failing
}

/// The status line for a failure no rehearsal has passed since ([`standing_failure`]), or
/// nothing. Its archive may be pruned since; the sentence stays here until a rehearsal passes.
/// With the key off, the last failure is history: when it was, of which archive and its class,
/// and none of the sentence's promises (they hold only while rehearsals run).
pub fn failing_line(settings: &Settings) -> String {
    if let Some((_, record)) = standing_failure(settings) {
        return format!(
            "  ⚠ rehearsal failing until one passes: {}\n",
            record.sentence
        );
    }
    if settings.rehearse.is_some() {
        return String::new();
    }
    match read_state(&settings.dir).and_then(|state| state.failing) {
        Some((archive, record)) => format!(
            "  rehearsal is off ({KEY} is unset or \"off\"); the last one failed {}: {archive} did not \
             restore: {}. Set the key again and the next scheduled backup is rehearsed\n",
            record.at,
            record
                .class
                .as_deref()
                .and_then(Class::from_slug)
                .map_or("the rehearsal did not pass", Class::words)
        ),
        None => String::new(),
    }
}

/// [`standing_failure`]'s record, for the status's JSON; `null` for none (and with the key off).
pub fn failing_json(settings: &Settings) -> serde_json::Value {
    standing_failure(settings).map_or(
        serde_json::Value::Null,
        |(archive, record)| serde_json::json!({"archive": archive, "record": record}),
    )
}

/// Remove a rehearsal directory a crash left in `dir`, the rotation directory. Returns whether
/// one was removed. Only a real directory under the rehearsal's own name is removed: a symbolic
/// link there is left alone (and every rehearsal is then refused until an operator removes it).
pub fn sweep(dir: &Path) -> bool {
    let path = dir.join(DIR_NAME);
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_dir() => std::fs::remove_dir_all(&path).is_ok(),
        _ => false,
    }
}

/// The rehearsal's own fresh directory, removed when dropped: on a pass, a failure or a panic.
struct Place {
    path: PathBuf,
}

impl Place {
    /// Make `<dir>/.rehearsal` new, `0700`, or refuse with the reason.
    fn fresh(settings: &Settings) -> std::result::Result<Place, String> {
        let path = settings.dir.join(DIR_NAME);
        // A leftover from a crash in this process's lifetime is removed as at start.
        sweep(&settings.dir);
        if let Ok(meta) = std::fs::symlink_metadata(&path) {
            return Err(format!(
                "{} exists and is not the rehearsal's own directory ({}); remove it",
                path.display(),
                if meta.file_type().is_symlink() {
                    "a symbolic link"
                } else {
                    "not a directory"
                }
            ));
        }
        let live: Vec<&Path> = std::iter::once(settings.store_path.as_path())
            .chain(settings.scripts.as_deref())
            .collect();
        let canonical_dir = std::fs::canonicalize(&settings.dir).unwrap_or(settings.dir.clone());
        for live in live {
            let live = std::fs::canonicalize(live).unwrap_or(live.to_path_buf());
            if canonical_dir.starts_with(&live) {
                return Err(format!(
                    "{} is inside {}, which this server holds live; a rehearsal never writes \
                     there. Set gonk.backup.dir to a directory of its own",
                    path.display(),
                    live.display()
                ));
            }
        }
        create_private_dir(&settings.dir)
            .map_err(|e| format!("creating {}: {e}", settings.dir.display()))?;
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        // `create`, not `recursive`: a name that already exists is not this rehearsal's.
        builder
            .create(&path)
            .map_err(|e| format!("creating {}: {e}", path.display()))?;
        Ok(Place { path })
    }

    fn store(&self) -> PathBuf {
        self.path.join("store")
    }

    fn scripts(&self) -> PathBuf {
        self.path.join("scripts")
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The newest archive in the rotation, either format.
#[derive(Debug, Clone)]
enum Newest {
    Single {
        name: String,
        meta: String,
        taken_at_ms: u64,
    },
    Chunked {
        name: String,
        path: PathBuf,
        taken_at_ms: u64,
    },
}

impl Newest {
    fn name(&self) -> &str {
        match self {
            Newest::Single { name, .. } | Newest::Chunked { name, .. } => name,
        }
    }
}

/// The names of the archives in the rotation before a tick ([`Rehearsal::seen`]), either
/// format: the archive a tick wrote is the newest one not among them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen(std::collections::BTreeSet<String>);

impl Seen {
    /// `names`, as if they were in the rotation before the tick.
    pub fn of<'a>(names: impl IntoIterator<Item = &'a str>) -> Seen {
        Seen(names.into_iter().map(str::to_string).collect())
    }
}

/// Why a rehearsal ended as it did, before it is put into words.
enum Outcome {
    Passed(String),
    Failed(Failure),
    NotRun(Failure),
}

/// The rehearsal a scheduled backup runs after itself.
pub struct Rehearsal {
    settings: Arc<Settings>,
    cadence: Cadence,
    clock: Arc<dyn ikigai_core::Clock>,
    free: FreeSpace,
}

/// Free bytes on the volume holding a path: `crate::system::volume`, or a test's stand-in.
pub type FreeSpace = Arc<dyn Fn(&Path) -> std::io::Result<u64> + Send + Sync>;

impl Rehearsal {
    /// A rehearsal of the backups in `settings.dir`, at `cadence`, stamped on `clock`.
    pub fn new(
        settings: Arc<Settings>,
        cadence: Cadence,
        clock: Arc<dyn ikigai_core::Clock>,
    ) -> Self {
        Rehearsal {
            settings,
            cadence,
            clock,
            free: Arc::new(|path: &Path| crate::system::volume(path).map(|(free, _)| free)),
        }
    }

    /// Measure free space with `free` instead of the volume's own figure (a test's full disk).
    pub fn with_free_space(mut self, free: FreeSpace) -> Self {
        self.free = free;
        self
    }

    /// The archives in the rotation now, either format: what [`BackupTimer`] reads before a
    /// tick, so that only an archive the tick wrote is rehearsed.
    pub fn seen(&self) -> Seen {
        let dir = &self.settings.dir;
        Seen(
            archives(dir)
                .into_iter()
                .map(|archive| archive.name)
                .chain(
                    chunked::snapshots(dir)
                        .iter()
                        .filter_map(|path| Some(path.file_name()?.to_str()?.to_string())),
                )
                .collect(),
        )
    }

    /// The newest archive, either format, that is not in `before`: the one a tick wrote, found
    /// by what is new rather than by the newest name (an archive stamped later than this
    /// clock, which `prune` allows for, would otherwise stay the newest name forever).
    fn newest_since(&self, before: &Seen) -> Option<Newest> {
        let dir = &self.settings.dir;
        let new = |name: &str| !before.0.contains(name);
        let single = archives(dir)
            .into_iter()
            .rev()
            .find(|archive| new(&archive.name))
            .and_then(|archive| {
                let meta = archive.meta?;
                let taken_at_ms = field(&meta, "taken_at_ms")?.parse().ok()?;
                Some(Newest::Single {
                    name: archive.name,
                    meta,
                    taken_at_ms,
                })
            });
        let chunks = chunked::snapshots(dir).into_iter().rev().find_map(|path| {
            let name = path.file_name()?.to_str()?.to_string();
            if !new(&name) {
                return None;
            }
            let (taken_at_ms, _, _) = chunked::rehearsal_facts(&path)?;
            Some(Newest::Chunked {
                name,
                path,
                taken_at_ms,
            })
        });
        match (single, chunks) {
            (Some(single @ Newest::Single { taken_at_ms: s, .. }), Some(chunks)) => match chunks {
                Newest::Chunked { taken_at_ms: c, .. } if c >= s => Some(chunks),
                _ => Some(single),
            },
            (single, chunks) => single.or(chunks),
        }
    }

    /// Whether the cadence calls for rehearsing the scheduled backup just taken, at `now_ms`.
    /// After a failed or not-run rehearsal, and with no readable [`STATE_FILE`], always.
    fn due(&self, state: Option<&State>, now_ms: u64) -> bool {
        let Some((_, last)) = state.and_then(|state| state.last.as_ref()) else {
            return true;
        };
        if last.result != PASSED {
            return true;
        }
        let since = state.map_or(0, |state| state.since);
        match self.cadence {
            Cadence::Every => true,
            Cadence::EveryNth(n) => since.saturating_add(1) >= u64::from(n),
            Cadence::OncePer(period) => {
                let period = u64::try_from(period.as_millis()).unwrap_or(u64::MAX);
                now_ms.saturating_sub(last.at_ms) >= period
            }
        }
    }

    /// After a scheduled tick returns: first wait for a backup this process is still taking
    /// into the rotation (the job's call returns at its deadline while the backup goes on in its
    /// own thread), then [`Rehearsal::after_backup`]. The wait ends early, rehearsing nothing,
    /// when `canceled` is set (the schedule was stopped). Only when the tick published nothing
    /// yet: a tick whose archive is there already is rehearsed at once.
    pub fn after_tick(
        &self,
        before: Seen,
        canceled: &std::sync::atomic::AtomicBool,
    ) -> Option<Record> {
        if self.newest_since(&before).is_none() {
            while super::taking(&self.settings.dir) {
                if canceled.load(std::sync::atomic::Ordering::SeqCst) {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        self.after_backup(before)
    }

    /// After a scheduled tick: rehearse the archive it wrote, if it wrote one (the newest
    /// archive not in `before`), the archive has no record yet, and the cadence calls for it.
    /// Returns the record written, or `None` when nothing was rehearsed.
    pub fn after_backup(&self, before: Seen) -> Option<Record> {
        // Held for the whole rehearsal: the archive cannot be pruned under it, and a backup
        // taken by hand meanwhile waits to publish (the module comment says why).
        let rotation = match lock_rotation(&self.settings.dir) {
            Ok(rotation) => rotation,
            Err(e) => {
                eprintln!(
                    "ikigai-gonk: backup rehearsal: not run: the rotation lock in {} could not be \
                     opened: {}",
                    self.settings.dir.display(),
                    plain_words(e)
                );
                return None;
            }
        };
        // No new archive: the tick wrote none (a failed backup says so in its own status).
        let newest = self.newest_since(&before)?;
        if self.has_record(&newest) {
            return None;
        }
        let dir = &self.settings.dir;
        let state = read_state(dir);
        let started = self.clock.now().0;
        if !self.due(state.as_ref(), started) {
            let mut state = state.unwrap_or_default();
            state.since = state.since.saturating_add(1);
            write_state(dir, &state);
            return None;
        }
        // Contained: a panic in the parser or the store on a corrupt archive is this
        // rehearsal's failure, recorded, and never the end of the backup schedule.
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.run(&newest)))
            .unwrap_or_else(|panic| {
                let said = panic
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "no message".to_string());
                Outcome::Failed(Failure::new(
                    Class::Internal,
                    format!("the rehearsal panicked ({})", one_line(&said)),
                ))
            });
        let finished = self.clock.now().0;
        let record = self.record(&newest, outcome, started, finished);
        self.write(&newest, &record);
        eprintln!(
            "ikigai-gonk: backup rehearsal {}: {}",
            record.result, record.sentence
        );
        let name = newest.name().to_string();
        let failing = match record.result.as_str() {
            PASSED => None,
            FAILED => Some((name.clone(), record.clone())),
            _ => state.and_then(|state| state.failing),
        };
        write_state(
            dir,
            &State {
                last: Some((name, record.clone())),
                since: 0,
                failing,
            },
        );
        drop(rotation);
        Some(record)
    }

    fn has_record(&self, newest: &Newest) -> bool {
        match newest {
            Newest::Single { meta, .. } => sidecar_record(meta).is_some(),
            Newest::Chunked { path, .. } => chunked_record(path).is_some(),
        }
    }

    /// Room first, then the restore; whatever happens, the directory goes with `place`.
    fn run(&self, newest: &Newest) -> Outcome {
        let need = match newest {
            Newest::Single { meta, .. } => {
                let nquads = field(meta, "nquads_bytes").and_then(|v| v.parse::<u64>().ok());
                let scripts = field(meta, "scripts_json_bytes").and_then(|v| v.parse::<u64>().ok());
                nquads
                    .unwrap_or(0)
                    .saturating_mul(DISK_FACTOR)
                    .saturating_add(scripts.unwrap_or(0))
            }
            Newest::Chunked { path, .. } => chunked::rehearsal_facts(path)
                .map(|(_, nquads, _)| nquads.saturating_mul(DISK_FACTOR))
                .unwrap_or(0),
        };
        match (self.free)(&self.settings.dir) {
            Ok(free) if free < need => {
                return Outcome::NotRun(Failure::new(
                    Class::Room,
                    format!(
                        "the backup volume has {free} bytes free and rehearsing this archive \
                         needs about {need}"
                    ),
                ))
            }
            Ok(_) => {}
            Err(e) => {
                return Outcome::NotRun(Failure::new(
                    Class::Free,
                    format!("the free space on the backup volume could not be read ({e})"),
                ))
            }
        }
        let place = match Place::fresh(&self.settings) {
            Ok(place) => place,
            Err(reason) => return Outcome::NotRun(Failure::new(Class::Place, reason)),
        };
        let restored = match newest {
            Newest::Single { name, meta, .. } => self.single(&place, name, meta),
            Newest::Chunked { path, .. } => chunked_rehearsal(&place, path),
        };
        drop(place);
        match restored {
            Ok(detail) => Outcome::Passed(detail),
            Err(failure) => {
                let detail = one_line(&failure.detail);
                if out_of_room(&detail) {
                    Outcome::NotRun(Failure::new(
                        Class::Filled,
                        format!("the disk filled during the rehearsal ({detail})"),
                    ))
                } else {
                    Outcome::Failed(Failure::new(failure.class, detail))
                }
            }
        }
    }

    /// The single-file archive `name`: its recorded digest, then the restore's own checks
    /// (`check_restore_input`), the gzip decompressed directly here (bounded as the restore
    /// bounds it), counted, loaded and verified into the place, then the counts its sidecar
    /// recorded, then its scripts archive through the scripts restore.
    fn single(
        &self,
        place: &Place,
        name: &str,
        meta: &str,
    ) -> std::result::Result<String, Failure> {
        let dir = &self.settings.dir;
        let bytes = read_archive_bytes(&dir.join(name), ARCHIVE_MAX_BYTES)
            .map_err(Failure::of(Class::Unreadable))?;
        if let Some(recorded) = field(meta, "archive_sha256") {
            let on_disk = digest(&bytes);
            if on_disk != recorded {
                return Err(Failure::new(
                    Class::Changed,
                    format!("its sidecar recorded sha256 {recorded}, the file now has {on_disk}"),
                ));
            }
        }
        check_restore_input(&bytes).map_err(Failure::of(Class::Unreadable))?;
        let nquads = expand(bytes, RESTORE_MAX_BYTES).map_err(Failure::of(Class::Unreadable))?;
        let expected = blank_graphs_by_shape(
            counts_in_nquads(&nquads).map_err(Failure::of(Class::Unreadable))?,
        );
        let total: u64 = expected.values().sum();
        if let Some(recorded) = recorded_graphs(meta) {
            if recorded != expected {
                return Err(Failure::new(
                    Class::Counts,
                    format!(
                        "the archive holds {total} quads in {} graph(s), not the {} quads in {} \
                         graph(s) its sidecar recorded when the backup was taken",
                        expected.len(),
                        recorded.values().sum::<u64>(),
                        recorded.len()
                    ),
                ));
            }
        }
        let into = place.store();
        let restore = Failure::of(Class::Restore);
        let loaded = (|| {
            let staging = Staging::begin(&into)?;
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| Error::Endpoint(format!("starting the rehearsal's runtime: {e}")))?;
            runtime.block_on(load_and_verify(staging.path(), nquads, &expected, total))?;
            staging.finish(&into)
        })();
        loaded.map_err(restore)?;
        let mut detail = format!("{total} quads in {} graph(s)", expected.len());
        if let Some(scripts) = field(meta, "scripts_archive") {
            let archive = read_archive_bytes(&dir.join(&scripts), ARCHIVE_MAX_BYTES)
                .map_err(Failure::of(Class::Scripts))?;
            if let Some(recorded) = field(meta, "scripts_archive_sha256") {
                let on_disk = digest(&archive);
                if on_disk != recorded {
                    return Err(Failure::new(
                        Class::Scripts,
                        format!(
                            "the scripts archive {scripts} changed after it was written: its \
                             sidecar recorded sha256 {recorded}, the file now has {on_disk}"
                        ),
                    ));
                }
            }
            let restored = expand(archive, RESTORE_MAX_BYTES)
                .and_then(|json| write_and_verify_scripts(&json, &place.scripts(), false))
                .map_err(Failure::of(Class::Scripts))?;
            detail.push_str(&format!(
                ", and {} script(s) in {} file(s)",
                restored.heads, restored.files
            ));
        }
        Ok(detail)
    }

    fn record(&self, newest: &Newest, outcome: Outcome, started: u64, finished: u64) -> Record {
        let name = newest.name();
        let at = stamp_iso(started);
        let took_ms = finished.saturating_sub(started);
        let took = humanize(Duration::from_millis(took_ms));
        let (result, class, sentence) = match outcome {
            Outcome::Passed(detail) => (
                PASSED,
                None,
                format!(
                    "passed {at}: {name} restored into a fresh directory and verified in \
                     {took} ({detail} match what the backup recorded); the directory was removed"
                ),
            ),
            Outcome::Failed(failure) => (
                FAILED,
                Some(failure.class),
                format!(
                    "FAILED {at}: {name} did not restore: {}. {}. Do not count on this \
                     archive. The next scheduled backup is rehearsed whatever the cadence says, \
                     and the System tab shows this failure until a rehearsal passes. A backup \
                     taken by hand is never rehearsed: to check one sooner, take it (Source \
                     {BACKUP}) and restore it by name ({RESTORE}) into a directory of your own",
                    failure.class.words(),
                    capitalized(&failure.detail),
                ),
            ),
            Outcome::NotRun(failure) => (
                NOT_RUN,
                Some(failure.class),
                format!(
                    "not run {at}: {name} was not rehearsed because {}. The backup itself was \
                     written and kept; free the space or fix the cause, and the next scheduled \
                     backup is rehearsed whatever the cadence says",
                    failure.detail
                ),
            ),
        };
        Record {
            result: result.to_string(),
            class: class.map(|class| class.slug().to_string()),
            at,
            at_ms: started,
            took_ms,
            sentence,
        }
    }

    /// Into the sidecar (one key added before its closing brace) or beside the manifest; only
    /// while the archive is still there.
    fn write(&self, newest: &Newest, record: &Record) {
        let json = serde_json::to_string(record).expect("a record serializes");
        match newest {
            Newest::Single { name, meta, .. } => {
                let dir = &self.settings.dir;
                if !dir.join(name).exists() {
                    eprintln!(
                        "ikigai-gonk: backup rehearsal: its record was not written: {name} is no \
                         longer in {}",
                        dir.display()
                    );
                    return;
                }
                let Some(open) = meta.trim_end().strip_suffix('}') else {
                    eprintln!(
                        "ikigai-gonk: backup rehearsal: its record was not written: the sidecar \
                         of {name} does not end in `}}`, so the record cannot be added to it"
                    );
                    return;
                };
                let text = format!("{open},\"rehearsal\":{json}}}\n");
                let path = dir.join(format!("{name}{META_SUFFIX}"));
                if let Err(e) = write_atomic(&path, text.as_bytes()) {
                    unrecorded(&path, e);
                }
            }
            Newest::Chunked { path, .. } => {
                if path.join("manifest.json").exists() {
                    let path = path.join(CHUNKED_RECORD);
                    if let Err(e) = write_atomic(&path, format!("{json}\n").as_bytes()) {
                        unrecorded(&path, e);
                    }
                }
            }
        }
    }
}

/// The stderr line for a record that could not be written.
fn unrecorded(path: &Path, error: Error) {
    eprintln!(
        "ikigai-gonk: backup rehearsal: its record could not be written to {}: {}",
        path.display(),
        plain_words(error)
    );
}

/// A chunked snapshot: `chunked::restore` into the place, then its scripts archive.
fn chunked_rehearsal(place: &Place, path: &Path) -> std::result::Result<String, Failure> {
    let report = chunked::restore(path, &place.store()).map_err(|error| {
        let detail = plain_words(error);
        let class = if detail.starts_with("piece ") {
            Class::Piece
        } else if detail.starts_with("restored graph set") {
            Class::Restore
        } else if detail.starts_with("scripts archive") {
            Class::Scripts
        } else {
            Class::Unreadable
        };
        Failure::new(class, detail)
    })?;
    let mut detail = report
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("restored "))
        .and_then(|rest| rest.split(" into ").next())
        .unwrap_or("every piece")
        .to_string();
    let scripts = path.join("scripts.json.gz");
    if scripts.exists() {
        let restored = read_archive_bytes(&scripts, ARCHIVE_MAX_BYTES)
            .and_then(|archive| expand(archive, RESTORE_MAX_BYTES))
            .and_then(|json| write_and_verify_scripts(&json, &place.scripts(), false))
            .map_err(Failure::of(Class::Scripts))?;
        detail.push_str(&format!(
            ", and {} script(s) in {} file(s)",
            restored.heads, restored.files
        ));
    }
    Ok(detail)
}

/// Gzip expanded (at most `max` bytes), or plain bytes as they are: the restore's own rule.
fn expand(bytes: Vec<u8>, max: u64) -> Result<Vec<u8>> {
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let decoder = flate2::read::MultiGzDecoder::new(bytes.as_slice());
        read_archive_input(decoder, max).map_err(|e| match e {
            Error::OverBudget { .. } => e,
            other => Error::Endpoint(format!("expanding the archive: {}", plain_words(other))),
        })
    } else {
        Ok(bytes)
    }
}

/// The per-graph counts a sidecar recorded, in the shape the restore compares.
fn recorded_graphs(meta: &str) -> Option<BTreeMap<String, u64>> {
    let value: serde_json::Value = serde_json::from_str(meta).ok()?;
    let graphs = value.get("graphs")?.as_object()?;
    let counts = graphs
        .iter()
        .map(|(graph, count)| Some((graph.clone(), count.as_u64()?)))
        .collect::<Option<BTreeMap<_, _>>>()?;
    Some(blank_graphs_by_shape(counts))
}

/// `text` with its first letter capitalized: a detail that starts a sentence.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn one_line(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let joined = joined.trim_end_matches('.').to_string();
    if joined.chars().count() > 400 {
        let cut: String = joined.chars().take(400).collect();
        format!("{cut}…")
    } else {
        joined
    }
}

fn out_of_room(text: &str) -> bool {
    text.contains("No space left on device") || text.contains("os error 28")
}

#[cfg(test)]
mod tests {
    use super::*;

    const NQUADS: &[u8] = b"<urn:a> <urn:p> \"x\" <urn:g:1> .\n<urn:b> <urn:p> \"y\" .\n";
    /// 2026-12-16T12:00:00Z.
    const TAKEN: u64 = 1_797_422_400_000;
    /// An hour later.
    const REHEARSED: u64 = TAKEN + 3_600_000;

    fn dataset() -> Dataset {
        let (store, handle) = ikigai_store::DurableStore::in_memory_shared().unwrap();
        handle.load_from_slice(RdfFormat::NQuads, NQUADS).unwrap();
        Dataset::new(&store, handle)
    }

    struct Host {
        _root: tempfile::TempDir,
        settings: Arc<Settings>,
    }

    fn host(scripts: bool) -> Host {
        let root = tempfile::tempdir().unwrap();
        let scripts = scripts.then(|| {
            let dir = root.path().join("scripts");
            std::fs::create_dir_all(&dir).unwrap();
            dir
        });
        let settings = Arc::new(Settings {
            dir: root.path().join("backups"),
            keep: 5,
            every: Some(Duration::from_secs(86_400)),
            store_path: root.path().join("store"),
            scripts,
            rehearse: Some(Cadence::Every),
        });
        Host {
            _root: root,
            settings,
        }
    }

    /// A single-file backup as [`TakeBackup::take`] writes one: archive, scripts archive, sidecar.
    fn take_single(settings: &Settings, now: u64) -> String {
        let dataset = dataset();
        let dump = dump(&dataset, Bounds::for_caller(&dataset, &Capability::root())).unwrap();
        let stamp = stamp_compact(now);
        let name = format!("gonk-store-{stamp}{ARCHIVE_SUFFIX}");
        let scripts_name = format!("{SCRIPTS_PREFIX}{stamp}{SCRIPTS_SUFFIX}");
        let scripts = settings
            .scripts
            .as_deref()
            .map(|dir| snapshot_scripts(dir).unwrap());
        let scripts_archive = scripts.as_ref().map(|snapshot| {
            let mut encoder =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(GZIP_LEVEL));
            encoder.write_all(&snapshot.json).unwrap();
            encoder.finish().unwrap()
        });
        create_private_dir(&settings.dir).unwrap();
        let meta = meta_json(&MetaFields {
            archive: &name,
            taken_at: &stamp_iso(now),
            taken_at_ms: now,
            quads: dump.quads(),
            graphs: &dump.graphs,
            nquads_bytes: dump.nquads_bytes as usize,
            nquads_sha256: &dump.nquads_sha256,
            archive_bytes: dump.archive.len(),
            archive_sha256: &digest(&dump.archive),
            archive_content_id: &ContentId::of(&dump.archive).to_string(),
            store_quads_after_dump: dump.quads(),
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
        write_atomic(&settings.dir.join(&name), &dump.archive).unwrap();
        if let Some(archive) = &scripts_archive {
            write_atomic(&settings.dir.join(&scripts_name), archive).unwrap();
        }
        write_atomic(
            &settings.dir.join(format!("{name}{META_SUFFIX}")),
            meta.as_bytes(),
        )
        .unwrap();
        name
    }

    fn take_chunked(settings: &Settings, now: u64) -> String {
        let dataset = dataset();
        let bounds = Bounds {
            time: Duration::from_secs(120),
            rows: 1,
            bytes: 1024,
        };
        let report = chunked::take(&dataset, settings, bounds, now).unwrap();
        report
            .lines()
            .next()
            .unwrap()
            .strip_prefix("backup ")
            .unwrap()
            .to_string()
    }

    fn rehearsal(settings: &Arc<Settings>, cadence: Cadence, at: u64) -> Rehearsal {
        Rehearsal::new(
            Arc::clone(settings),
            cadence,
            Arc::new(ikigai_core::FixedClock::at(at)),
        )
        .with_free_space(Arc::new(|_: &Path| Ok(u64::MAX)))
    }

    fn sidecar(settings: &Settings, name: &str) -> String {
        std::fs::read_to_string(settings.dir.join(format!("{name}{META_SUFFIX}"))).unwrap()
    }

    /// What every failed sentence ends with.
    const ADVICE: &str = "Do not count on this archive. The next scheduled backup is rehearsed \
        whatever the cadence says, and the System tab shows this failure until a rehearsal \
        passes. A backup taken by hand is never rehearsed: to check one sooner, take it (Source \
        urn:iki:gonk:backup) and restore it by name (urn:iki:gonk:restore) into a directory of \
        your own";

    fn no_rehearsal_dir(settings: &Settings) {
        assert!(
            std::fs::symlink_metadata(settings.dir.join(DIR_NAME)).is_err(),
            "the rehearsal's directory is gone"
        );
    }

    #[test]
    fn a_rehearsal_that_passes_is_recorded_in_the_sidecar_byte_for_byte() {
        let host = host(true);
        let name = take_single(&host.settings, TAKEN);
        let before = sidecar(&host.settings, &name);
        let record = rehearsal(&host.settings, Cadence::Every, REHEARSED)
            .after_backup(Seen::default())
            .expect("the new archive is rehearsed");
        assert_eq!(record.result, PASSED);
        no_rehearsal_dir(&host.settings);
        let expected_record = "{\"result\":\"passed\",\"at\":\"2026-12-16T13:00:00Z\",\
             \"at_ms\":1797426000000,\"took_ms\":0,\"sentence\":\"passed 2026-12-16T13:00:00Z: \
             gonk-store-2026-12-16T120000Z.nq.gz restored into a fresh directory and verified in \
             less than a second (2 quads in 2 graph(s), and 0 script(s) in 0 file(s) match what \
             the backup recorded); the directory was removed\"}";
        let after = sidecar(&host.settings, &name);
        assert_eq!(
            after,
            format!(
                "{},\"rehearsal\":{expected_record}}}\n",
                before.trim_end().strip_suffix('}').unwrap()
            )
        );
        // The sidecar is still JSON, and every key the status reads still reads.
        let value: serde_json::Value = serde_json::from_str(&after).unwrap();
        assert_eq!(value["quads"], 2);
        assert_eq!(field(&after, "taken_at_ms").unwrap(), TAKEN.to_string());
        assert_eq!(sidecar_record(&after), Some(record.clone()));
        // The status says it in words, for the newest archive and in the rotation.
        assert_eq!(
            status_line(Some(&record)),
            format!("    rehearsal      {}\n", record.sentence)
        );
        assert_eq!(
            rotation_word(Some(&record)),
            "rehearsal passed 2026-12-16T13:00:00Z"
        );
        // It is rehearsed once: a second look finds the record and does nothing.
        assert_eq!(
            rehearsal(&host.settings, Cadence::Every, REHEARSED + 1).after_backup(Seen::default()),
            None
        );
    }

    #[test]
    fn the_status_says_the_rehearsal_in_text_and_json() {
        let host = host(false);
        let name = take_single(&host.settings, TAKEN);
        let status = Status {
            backups: Backups {
                settings: Arc::clone(&host.settings),
                jobs: None,
                next: NextRun::default(),
                dataset: dataset(),
            },
        };
        let never = status.text(false);
        assert!(
            never.contains(
                "    rehearsal      never rehearsed: no restore of this archive has been tried\n"
            ),
            "{never}"
        );
        assert!(
            never.contains(&format!("  {name} — never rehearsed\n")),
            "{never}"
        );
        let json: serde_json::Value = serde_json::from_str(&status.json(false)).unwrap();
        assert_eq!(json["rotation"][0]["rehearsal"], serde_json::Value::Null);
        assert_eq!(json["newest"]["rehearsal"], serde_json::Value::Null);

        let record = rehearsal(&host.settings, Cadence::Every, REHEARSED)
            .after_backup(Seen::default())
            .unwrap();
        let text = status.text(false);
        assert!(
            text.contains(&format!("    rehearsal      {}\n", record.sentence)),
            "{text}"
        );
        assert!(
            text.contains(&format!(
                "  {name} — rehearsal passed 2026-12-16T13:00:00Z\n"
            )),
            "{text}"
        );
        let raw = status.json(false);
        // The newest sidecar passes through verbatim, record and all.
        let newest = sidecar(&host.settings, &name);
        assert!(raw.contains(newest.trim_end()), "{raw}");
        let json: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let recorded = serde_json::to_value(&record).unwrap();
        assert_eq!(json["newest"]["rehearsal"], recorded);
        assert_eq!(json["rotation"][0]["rehearsal"], recorded);
    }

    #[test]
    fn an_archive_corrupted_after_writing_fails_with_the_sentence() {
        let host = host(false);
        let name = take_single(&host.settings, TAKEN);
        let path = host.settings.dir.join(&name);
        let mut bytes = std::fs::read(&path).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        std::fs::write(&path, &bytes).unwrap();
        let record = rehearsal(&host.settings, Cadence::Every, REHEARSED)
            .after_backup(Seen::default())
            .unwrap();
        assert_eq!(record.result, FAILED);
        assert_eq!(record.class.as_deref(), Some("changed"));
        assert!(
            record.sentence.starts_with(&format!(
                "FAILED 2026-12-16T13:00:00Z: {name} did not restore: the archive's bytes \
                 changed after it was written. Its sidecar recorded sha256 "
            )),
            "{}",
            record.sentence
        );
        assert!(record.sentence.ends_with(ADVICE), "{}", record.sentence);
        assert_eq!(
            status_line(Some(&record)),
            format!("    ⚠ rehearsal    {}\n", record.sentence)
        );
        no_rehearsal_dir(&host.settings);
    }

    #[test]
    fn an_archive_that_does_not_restore_fails_even_when_its_digest_was_not_recorded() {
        // A sidecar whose digest matches altered bytes (both rewritten) still fails on the
        // direct decompression and on the counts the backup recorded.
        let host = host(false);
        let name = take_single(&host.settings, TAKEN);
        let path = host.settings.dir.join(&name);
        let mut bytes = std::fs::read(&path).unwrap();
        let end = bytes.len() - 6;
        bytes[end] ^= 0xff; // the gzip trailer's CRC
        std::fs::write(&path, &bytes).unwrap();
        let meta = sidecar(&host.settings, &name);
        let recorded = field(&meta, "archive_sha256").unwrap();
        std::fs::write(
            host.settings.dir.join(format!("{name}{META_SUFFIX}")),
            meta.replace(&recorded, &digest(&bytes)),
        )
        .unwrap();
        let record = rehearsal(&host.settings, Cadence::Every, REHEARSED)
            .after_backup(Seen::default())
            .unwrap();
        assert_eq!(record.result, FAILED, "{}", record.sentence);
        assert_eq!(record.class.as_deref(), Some("unreadable"));
        assert!(
            record.sentence.starts_with(&format!(
                "FAILED 2026-12-16T13:00:00Z: {name} did not restore: the archive could not be \
                 read as a backup. Expanding the archive: "
            )),
            "{}",
            record.sentence
        );
        for class_word in [
            "Invalid argument",
            "endpoint error",
            "not found:",
            "over budget:",
        ] {
            assert!(!record.sentence.contains(class_word), "{}", record.sentence);
        }
        no_rehearsal_dir(&host.settings);
    }

    #[test]
    fn a_full_disk_records_not_run_and_writes_nothing_else() {
        let host = host(false);
        let name = take_single(&host.settings, TAKEN);
        let record = rehearsal(&host.settings, Cadence::Every, REHEARSED)
            .with_free_space(Arc::new(|_: &Path| Ok(0)))
            .after_backup(Seen::default())
            .unwrap();
        assert_eq!(record.result, NOT_RUN);
        let nquads = field(&sidecar(&host.settings, &name), "nquads_bytes").unwrap();
        let need = nquads.parse::<u64>().unwrap() * DISK_FACTOR;
        assert_eq!(
            record.sentence,
            format!(
                "not run 2026-12-16T13:00:00Z: {name} was not rehearsed because the backup \
                 volume has 0 bytes free and rehearsing this archive needs about {need}. The \
                 backup itself was written and kept; free the space or fix the cause, and the \
                 next scheduled backup is rehearsed whatever the cadence says"
            )
        );
        no_rehearsal_dir(&host.settings);
        // The archive is untouched.
        assert!(host.settings.dir.join(&name).exists());
    }

    #[test]
    fn a_leftover_from_a_crash_is_removed_and_a_planted_link_is_refused() {
        let host = host(false);
        take_single(&host.settings, TAKEN);
        // A crash mid-rehearsal leaves its directory, with a half-built store in it.
        let leftover = host.settings.dir.join(DIR_NAME).join("store.restoring-1-0");
        std::fs::create_dir_all(&leftover).unwrap();
        std::fs::write(leftover.join("000001.sst"), b"half").unwrap();
        assert!(sweep(&host.settings.dir), "the next start removes it");
        no_rehearsal_dir(&host.settings);
        assert!(
            !sweep(&host.settings.dir),
            "and there is nothing left to remove"
        );

        // A leftover the start did not see is removed before the next rehearsal, too.
        std::fs::create_dir_all(&leftover).unwrap();
        let record = rehearsal(&host.settings, Cadence::Every, REHEARSED)
            .after_backup(Seen::default())
            .unwrap();
        assert_eq!(record.result, PASSED, "{}", record.sentence);
        no_rehearsal_dir(&host.settings);

        // A symbolic link at the name is not its own directory: refused, and left alone.
        #[cfg(unix)]
        {
            let elsewhere = tempfile::tempdir().unwrap();
            std::os::unix::fs::symlink(elsewhere.path(), host.settings.dir.join(DIR_NAME)).unwrap();
            let name = take_single(&host.settings, TAKEN + 86_400_000);
            let record = rehearsal(&host.settings, Cadence::Every, REHEARSED + 86_400_000)
                .after_backup(Seen::default())
                .unwrap();
            assert_eq!(record.result, NOT_RUN);
            assert!(
                record.sentence.contains("a symbolic link"),
                "{}",
                record.sentence
            );
            assert!(record.sentence.contains(&name));
            assert!(
                !sweep(&host.settings.dir),
                "a link is never removed as ours"
            );
            assert!(elsewhere.path().exists());
        }
    }

    #[test]
    fn a_rehearsal_never_writes_inside_the_live_store() {
        let root = tempfile::tempdir().unwrap();
        let store = root.path().join("store");
        let settings = Arc::new(Settings {
            dir: store.join("backups"),
            keep: 5,
            every: None,
            store_path: store.clone(),
            scripts: None,
            rehearse: None,
        });
        take_single(&settings, TAKEN);
        let record = rehearsal(&settings, Cadence::Every, REHEARSED)
            .after_backup(Seen::default())
            .unwrap();
        assert_eq!(record.result, NOT_RUN);
        assert!(record.sentence.contains("which this server holds live"));
        no_rehearsal_dir(&settings);
    }

    #[test]
    fn a_crash_mid_rehearsal_leaves_nothing_once_unwound() {
        // A panic inside the restore unwinds through the place's guard.
        let host = host(false);
        let place = Place::fresh(&host.settings).unwrap();
        std::fs::create_dir_all(place.store()).unwrap();
        let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _place = place;
            panic!("mid-rehearsal");
        }));
        assert!(unwound.is_err());
        no_rehearsal_dir(&host.settings);
    }

    #[test]
    fn a_chunked_snapshot_is_rehearsed_with_its_scripts() {
        let host = host(true);
        let name = take_chunked(&host.settings, TAKEN);
        let record = rehearsal(&host.settings, Cadence::Every, REHEARSED)
            .after_backup(Seen::default())
            .unwrap();
        assert_eq!(record.result, PASSED, "{}", record.sentence);
        assert_eq!(
            record.sentence,
            format!(
                "passed 2026-12-16T13:00:00Z: {name} restored into a fresh directory and verified \
                 in less than a second (2 quads in 2 graph(s), and 0 script(s) in 0 file(s) match \
                 what the backup recorded); the directory was removed"
            )
        );
        no_rehearsal_dir(&host.settings);
        let snapshot = host.settings.dir.join(&name);
        assert_eq!(
            std::fs::read_to_string(snapshot.join(CHUNKED_RECORD)).unwrap(),
            format!("{}\n", serde_json::to_string(&record).unwrap())
        );
        let latest = chunked::newest(&host.settings.dir).unwrap();
        assert_eq!(
            latest.json["rehearsal"],
            serde_json::to_value(&record).unwrap()
        );
        assert!(latest
            .text
            .ends_with(&format!("    rehearsal      {}\n", record.sentence)));
    }

    #[test]
    fn a_corrupted_chunked_piece_fails() {
        let host = host(false);
        let name = take_chunked(&host.settings, TAKEN);
        let piece = host.settings.dir.join(&name).join("00000000.nq.gz");
        let mut bytes = std::fs::read(&piece).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        std::fs::write(&piece, &bytes).unwrap();
        let record = rehearsal(&host.settings, Cadence::Every, REHEARSED)
            .after_backup(Seen::default())
            .unwrap();
        assert_eq!(record.result, FAILED);
        assert_eq!(record.class.as_deref(), Some("piece"));
        // Compared whole: the piece is named, and no error-class words are left in.
        assert_eq!(
            record.sentence,
            format!(
                "FAILED 2026-12-16T13:00:00Z: {name} did not restore: a piece of the chunked \
                 snapshot did not restore. Piece 00000000.nq.gz: snapshot piece digest \
                 mismatch. {ADVICE}"
            )
        );
        no_rehearsal_dir(&host.settings);
    }

    /// A MISSING piece is a piece failure, named, like a corrupted one (ledger #4837's second
    /// review): `chunked::in_piece` names the piece for every kind of error, `NotFound`
    /// included.
    #[test]
    fn a_deleted_chunked_piece_fails_as_a_piece_by_name() {
        let host = host(false);
        let name = take_chunked(&host.settings, TAKEN);
        let piece = host.settings.dir.join(&name).join("00000000.nq.gz");
        std::fs::remove_file(&piece).unwrap();
        let record = rehearsal(&host.settings, Cadence::Every, REHEARSED)
            .after_backup(Seen::default())
            .unwrap();
        assert_eq!(record.result, FAILED);
        assert_eq!(record.class.as_deref(), Some("piece"));
        assert_eq!(
            record.sentence,
            format!(
                "FAILED 2026-12-16T13:00:00Z: {name} did not restore: a piece of the chunked \
                 snapshot did not restore. Piece 00000000.nq.gz: reading archive {}: No such \
                 file or directory (os error 2). {ADVICE}",
                piece.display()
            )
        );
        no_rehearsal_dir(&host.settings);
    }

    /// A scripts archive that does not verify, in a rehearsal: the sentence never says the
    /// files are in the rehearsal's directory, which is removed by the time anyone reads it
    /// (ledger #4837's second review). Compared whole.
    #[test]
    fn a_scripts_archive_that_does_not_verify_says_nothing_of_a_removed_directory() {
        let host = host(true);
        let name = take_single(&host.settings, TAKEN);
        let meta = sidecar(&host.settings, &name);
        let scripts = field(&meta, "scripts_archive").unwrap();
        let recorded = field(&meta, "scripts_archive_sha256").unwrap();
        // A version whose text is not the one its name's digest says.
        let zeros = "0".repeat(64);
        let document = format!(
            "{{\"format\":\"{SCRIPTS_FORMAT}\",\"files\":{{\"probe/versions/{zeros}.json\":\"{{}}\"}}}}\n"
        );
        let mut encoder =
            flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(GZIP_LEVEL));
        encoder.write_all(document.as_bytes()).unwrap();
        let archive = encoder.finish().unwrap();
        std::fs::write(host.settings.dir.join(&scripts), &archive).unwrap();
        std::fs::write(
            host.settings.dir.join(format!("{name}{META_SUFFIX}")),
            meta.replace(&recorded, &digest(&archive)),
        )
        .unwrap();
        let record = rehearsal(&host.settings, Cadence::Every, REHEARSED)
            .after_backup(Seen::default())
            .unwrap();
        assert_eq!(record.result, FAILED);
        assert_eq!(record.class.as_deref(), Some("scripts"));
        assert_eq!(
            record.sentence,
            format!(
                "FAILED 2026-12-16T13:00:00Z: {name} did not restore: the scripts archive did \
                 not restore. The restored scripts do not verify: probe: version {zeros}: \
                 probe/versions/{zeros}.json is not a record this crate wrote (edited out of \
                 band?): missing field `schema` at line 1 column 2. {ADVICE}"
            )
        );
        no_rehearsal_dir(&host.settings);
    }

    /// An archive stamped later than the clock (which `prune` allows for) stays the newest name.
    /// The tick's own archive is still the one rehearsed: it is found by what is new since the
    /// tick began, not by the newest name (ledger #4837's second review).
    #[test]
    fn a_later_stamped_archive_does_not_hide_the_ticks_own() {
        let host = host(false);
        let later = take_single(&host.settings, TAKEN + 10 * 86_400_000);
        let rehearse = rehearsal(&host.settings, Cadence::Every, REHEARSED);
        let before = rehearse.seen();
        let name = take_single(&host.settings, TAKEN);
        assert!(name < later, "the tick's archive is not the newest name");
        let record = rehearse
            .after_backup(before)
            .expect("the tick's archive is rehearsed");
        assert_eq!(record.result, PASSED, "{}", record.sentence);
        assert_eq!(
            sidecar_record(&sidecar(&host.settings, &name)),
            Some(record)
        );
        assert_eq!(sidecar_record(&sidecar(&host.settings, &later)), None);
        // A tick that writes nothing rehearses nothing, the later archive included.
        let rehearse = rehearsal(&host.settings, Cadence::Every, REHEARSED + 1);
        assert_eq!(rehearse.after_backup(rehearse.seen()), None);
        assert_eq!(sidecar_record(&sidecar(&host.settings, &later)), None);
    }

    #[test]
    fn the_cadence_parses_each_spelling_and_refuses_the_rest() {
        assert_eq!(Cadence::parse("off"), Ok(None));
        assert_eq!(Cadence::parse("every"), Ok(Some(Cadence::Every)));
        assert_eq!(Cadence::parse("every 1"), Ok(Some(Cadence::Every)));
        assert_eq!(Cadence::parse("every 7"), Ok(Some(Cadence::EveryNth(7))));
        assert_eq!(
            Cadence::parse("once per 7d"),
            Ok(Some(Cadence::OncePer(Duration::from_secs(7 * 86_400))))
        );
        for bad in ["", "on", "every 0", "every x", "once per 10s", "weekly"] {
            assert!(Cadence::parse(bad).is_err(), "{bad}");
        }
    }

    /// A scheduled backup on `day`, pruned as [`TakeBackup::take`] prunes (keep 5), then the
    /// timer's rehearsal after it: whether it rehearsed.
    fn scheduled_day(host: &Host, cadence: Cadence, day: u64) -> Option<Record> {
        let at = TAKEN + day * 86_400_000;
        let before = rehearsal(&host.settings, cadence, at).seen();
        let name = take_single(&host.settings, at);
        prune(&host.settings.dir, host.settings.keep, &name);
        rehearsal(&host.settings, cadence, at + 1).after_backup(before)
    }

    /// Takes a backup a day apart and rehearses after each; the results in order.
    fn run_days(cadence: Cadence, days: u64) -> Vec<bool> {
        let host = host(false);
        (0..days)
            .map(|day| scheduled_day(&host, cadence, day).is_some())
            .collect()
    }

    /// Ledger #4837, first review: with the defaults (keep 5, daily), `every 7` and `once per 7d`
    /// rehearsed every 5th backup, because the day-6 backup pruned the last rehearsed archive
    /// and `due` found no record left in the rotation. The cadence lives in its own file now.
    #[test]
    fn the_cadence_holds_across_pruning() {
        let expected: Vec<bool> = (0..16).map(|day| day % 7 == 0).collect();
        assert_eq!(run_days(Cadence::EveryNth(7), 16), expected);
        assert_eq!(
            run_days(Cadence::OncePer(Duration::from_secs(7 * 86_400)), 16),
            expected
        );
        // The file pruning never removes, private, holding the count.
        let host = host(false);
        for day in 0..3 {
            scheduled_day(&host, Cadence::EveryNth(7), day);
        }
        let path = host.settings.dir.join(STATE_FILE);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let state = read_state(&host.settings.dir).unwrap();
        assert_eq!(state.since, 2);
        assert_eq!(state.last.as_ref().unwrap().1.result, PASSED);
        // A missing or unreadable file: the next scheduled backup is rehearsed.
        std::fs::write(&path, b"not json").unwrap();
        assert!(scheduled_day(&host, Cadence::EveryNth(7), 3).is_some());
        std::fs::remove_file(&path).unwrap();
        assert!(scheduled_day(&host, Cadence::EveryNth(7), 4).is_some());
    }

    /// The archive `name` with one byte flipped: its rehearsal fails.
    fn corrupt(settings: &Settings, name: &str) {
        let path = settings.dir.join(name);
        let mut bytes = std::fs::read(&path).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        std::fs::write(&path, &bytes).unwrap();
    }

    /// After a failed or not-run rehearsal the next SCHEDULED backup is rehearsed whatever the
    /// cadence says (the failed and not-run sentences promise it).
    #[test]
    fn after_a_failure_or_not_run_the_next_scheduled_backup_is_rehearsed() {
        for cadence in [
            Cadence::EveryNth(7),
            Cadence::OncePer(Duration::from_secs(7 * 86_400)),
        ] {
            let host = host(false);
            // Day 0 is not run (no room); day 1 is rehearsed, and passes.
            let at = TAKEN;
            let before = rehearsal(&host.settings, cadence, at).seen();
            take_single(&host.settings, at);
            let not_run = rehearsal(&host.settings, cadence, at + 1)
                .with_free_space(Arc::new(|_: &Path| Ok(0)))
                .after_backup(before)
                .unwrap();
            assert_eq!(not_run.result, NOT_RUN);
            let day1 = scheduled_day(&host, cadence, 1)
                .unwrap_or_else(|| panic!("{cadence:?}: day 1 is rehearsed"));
            assert_eq!(day1.result, PASSED);
            // Day 2 is skipped by the cadence; day 3 fails; day 4 is rehearsed anyway.
            assert_eq!(scheduled_day(&host, cadence, 2), None, "{cadence:?}");
            let at = TAKEN + 3 * 86_400_000;
            let before = rehearsal(&host.settings, cadence, at).seen();
            let name = take_single(&host.settings, at);
            corrupt(&host.settings, &name);
            let before_rehearsal = before;
            // With a cadence that would skip day 3, it is skipped, failure or not.
            assert_eq!(
                rehearsal(&host.settings, cadence, at + 1).after_backup(before_rehearsal),
                None
            );
            // Force one to fail: `every` rehearses it.
            let failed = rehearsal(&host.settings, Cadence::Every, at + 2)
                .after_backup(Seen::default())
                .unwrap();
            assert_eq!(failed.result, FAILED);
            assert!(
                scheduled_day(&host, cadence, 4).is_some(),
                "{cadence:?}: after a failure the next scheduled backup is rehearsed"
            );
        }
    }

    /// "Needs attention" clears only when a later rehearsal PASSES: not by a newer backup taken
    /// by hand (never rehearsed), not by one the cadence skipped, not by a `not run`.
    #[test]
    fn a_failed_rehearsal_stays_until_a_rehearsal_passes() {
        let host = host(false);
        let dir = &host.settings.dir;
        let name = take_single(&host.settings, TAKEN);
        corrupt(&host.settings, &name);
        let failed = rehearsal(&host.settings, Cadence::EveryNth(3), REHEARSED)
            .after_backup(Seen::default())
            .unwrap();
        assert_eq!(failed.result, FAILED);
        let failing = || read_state(dir).and_then(|state| state.failing);
        assert_eq!(failing(), Some((name.clone(), failed.clone())));
        // A backup by hand: newer, never rehearsed. The failure stays, in the status too.
        take_single(&host.settings, TAKEN + 86_400_000);
        assert_eq!(failing(), Some((name.clone(), failed.clone())));
        assert_eq!(
            failing_line(&host.settings),
            format!(
                "  ⚠ rehearsal failing until one passes: {}\n",
                failed.sentence
            )
        );
        // The next scheduled one finds no room: not run, and the failure stays.
        let at = TAKEN + 2 * 86_400_000;
        let before = rehearsal(&host.settings, Cadence::EveryNth(3), at).seen();
        take_single(&host.settings, at);
        let not_run = rehearsal(&host.settings, Cadence::EveryNth(3), at + 1)
            .with_free_space(Arc::new(|_: &Path| Ok(0)))
            .after_backup(before)
            .unwrap();
        assert_eq!(not_run.result, NOT_RUN);
        assert_eq!(failing(), Some((name.clone(), failed.clone())));
        // Even its archive pruned away, the failure and its sentence stay in the status.
        std::fs::remove_file(dir.join(&name)).unwrap();
        std::fs::remove_file(dir.join(format!("{name}{META_SUFFIX}"))).unwrap();
        assert_eq!(
            failing_json(&host.settings)["record"]["sentence"],
            failed.sentence
        );
        // A scheduled backup whose rehearsal passes clears it.
        let passed = scheduled_day(&host, Cadence::EveryNth(3), 3).unwrap();
        assert_eq!(passed.result, PASSED);
        assert_eq!(failing(), None);
        assert_eq!(failing_line(&host.settings), "");
        assert_eq!(failing_json(&host.settings), serde_json::Value::Null);
    }

    /// With the key off (ledger #4837's second review), a failure the state file still holds
    /// stands for nothing: no rehearsal will run to clear it. The status says it as history,
    /// with none of the failed sentence's promises; the JSON carries no standing failure. The
    /// file is kept, so turning the key back on rehearses the next scheduled backup.
    #[test]
    fn with_the_key_off_a_failure_in_the_state_file_is_history() {
        let host = host(false);
        let dir = &host.settings.dir;
        let name = take_single(&host.settings, TAKEN);
        corrupt(&host.settings, &name);
        let failed = rehearsal(&host.settings, Cadence::Every, REHEARSED)
            .after_backup(Seen::default())
            .unwrap();
        assert_eq!(failed.result, FAILED);
        let off = Settings {
            rehearse: None,
            ..(*host.settings).clone()
        };
        assert_eq!(standing_failure(&off), None);
        assert_eq!(failing_json(&off), serde_json::Value::Null);
        assert_eq!(
            failing_line(&off),
            format!(
                "  rehearsal is off (gonk.backup.rehearse is unset or \"off\"); the last one failed \
                 2026-12-16T13:00:00Z: {name} did not restore: the archive's bytes changed after \
                 it was written. Set the key again and the next scheduled backup is rehearsed\n"
            )
        );
        // The file is kept as it was, and with the key on again the failure stands.
        assert_eq!(
            read_state(dir).and_then(|state| state.failing),
            Some((name.clone(), failed.clone()))
        );
        assert_eq!(standing_failure(&host.settings), Some((name, failed)));
    }

    #[test]
    fn the_cadence_chooses_which_backups_are_rehearsed() {
        assert_eq!(run_days(Cadence::Every, 4), [true, true, true, true]);
        assert_eq!(
            run_days(Cadence::EveryNth(3), 5),
            [true, false, false, true, false]
        );
        assert_eq!(
            run_days(Cadence::OncePer(Duration::from_secs(2 * 86_400)), 5),
            [true, false, true, false, true]
        );
    }

    /// The sidecar shapes every older release wrote (ledger #4837's upgrade fixtures), and the
    /// chunked manifest: each reads as never rehearsed, and a host that turns the key on does
    /// not rehearse it.
    const SIDECAR_2026_09_16: &str = "{\"archive\":\"gonk-store-2026-09-16T172813Z.nq.gz\",\
        \"taken_at\":\"2026-09-16T17:28:13Z\",\"taken_at_ms\":1789579693000,\"quads\":2,\
        \"graphs\":{\"\":1,\"urn:g:1\":1},\"nquads_bytes\":51,\"nquads_sha256\":\"00\",\
        \"archive_bytes\":60,\"archive_sha256\":\"00\",\"store_quads_after_dump\":2}\n";
    const SIDECAR_2026_10_10: &str = "{\"archive\":\"gonk-store-2026-10-10T120000Z.nq.gz\",\
        \"taken_at\":\"2026-10-10T12:00:00Z\",\"taken_at_ms\":1791633600000,\"quads\":2,\
        \"graphs\":{\"\":1,\"urn:g:1\":1},\"nquads_bytes\":51,\"nquads_sha256\":\"00\",\
        \"archive_bytes\":60,\"archive_sha256\":\"00\",\"store_quads_after_dump\":2,\
        \"scripts_archive\":\"gonk-scripts-2026-10-10T120000Z.json.gz\",\"scripts_names\":0,\
        \"scripts_files\":0,\"scripts_json_bytes\":2,\"scripts_json_sha256\":\"00\",\
        \"scripts_archive_bytes\":22,\"scripts_archive_sha256\":\"00\"}\n";
    const SIDECAR_2026_10_31: &str = "{\"archive\":\"gonk-store-2026-10-31T120000Z.nq.gz\",\
        \"taken_at\":\"2026-10-31T12:00:00Z\",\"taken_at_ms\":1793448000000,\"quads\":2,\
        \"graphs\":{\"\":1,\"urn:g:1\":1},\"nquads_bytes\":51,\"nquads_sha256\":\"00\",\
        \"archive_bytes\":60,\"archive_sha256\":\"00\",\"archive_content_id\":\"b3:00\",\
        \"store_quads_after_dump\":2,\
        \"scripts_archive\":\"gonk-scripts-2026-10-31T120000Z.json.gz\",\"scripts_names\":0,\
        \"scripts_files\":0,\"scripts_json_bytes\":2,\"scripts_json_sha256\":\"00\",\
        \"scripts_archive_bytes\":22,\"scripts_archive_sha256\":\"00\",\
        \"scripts_archive_content_id\":\"b3:00\"}\n";

    #[test]
    fn every_older_sidecar_shape_reads_as_never_rehearsed_and_is_not_rehearsed() {
        for (shape, meta) in [
            ("2026-09-16", SIDECAR_2026_09_16),
            ("2026-10-10", SIDECAR_2026_10_10),
            ("2026-10-31", SIDECAR_2026_10_31),
        ] {
            assert_eq!(sidecar_record(meta), None, "{shape}");
            let host = host(false);
            create_private_dir(&host.settings.dir).unwrap();
            let name = field(meta, "archive").unwrap();
            std::fs::write(host.settings.dir.join(&name), b"old").unwrap();
            std::fs::write(host.settings.dir.join(format!("{name}{META_SUFFIX}")), meta).unwrap();
            let status = Status {
                backups: Backups {
                    settings: Arc::clone(&host.settings),
                    jobs: None,
                    next: NextRun::default(),
                    dataset: dataset(),
                },
            };
            let text = status.text(false);
            assert!(
                text.contains("never rehearsed: no restore"),
                "{shape}: {text}"
            );
            assert!(!text.contains("FAILED"), "{shape}: {text}");
            // Turning the key on: the next tick that writes nothing rehearses nothing.
            let rehearse = rehearsal(&host.settings, Cadence::Every, REHEARSED);
            let before = rehearse.seen();
            assert_eq!(before, Seen::of([name.as_str()]), "{shape}");
            assert_eq!(rehearse.after_backup(before), None, "{shape}");
            assert_eq!(sidecar(&host.settings, &name), meta, "{shape}: untouched");
        }
        // A chunked snapshot as gonk-chunks/1 wrote it, with no record beside its manifest.
        let host = host(false);
        let name = take_chunked(&host.settings, TAKEN);
        let snapshot = host.settings.dir.join(&name);
        assert_eq!(chunked_record(&snapshot), None);
        let latest = chunked::newest(&host.settings.dir).unwrap();
        assert_eq!(latest.json["rehearsal"], serde_json::Value::Null);
        assert!(latest.text.contains("never rehearsed"));
        let rehearse = rehearsal(&host.settings, Cadence::Every, REHEARSED);
        assert_eq!(rehearse.after_backup(Seen::of([name.as_str()])), None);
        assert!(!snapshot.join(CHUNKED_RECORD).exists());
    }

    /// The scheduled job, end to end through [`BackupTimer`]: with a rehearsal, the archive a
    /// tick writes is rehearsed; without one (the key off), nothing is.
    #[test]
    fn the_timer_rehearses_what_its_tick_wrote_and_nothing_with_the_key_off() {
        use ikigai_time::TimerBackend;
        for on in [true, false] {
            let host = host(false);
            let settings = Arc::clone(&host.settings);
            let next = NextRun::with_clock(Arc::new(ikigai_core::FixedClock::at(REHEARSED)));
            let mut timer = BackupTimer::new(Duration::from_millis(10), next);
            if on {
                timer = timer.with_rehearsal(rehearsal(&settings, Cadence::Every, REHEARSED));
            }
            let (tx, rx) = std::sync::mpsc::channel();
            let written = Arc::clone(&settings);
            let handle = timer.start(
                Duration::from_secs(3_600),
                false,
                Arc::new(move || {
                    let _ = tx.send(take_single(&written, TAKEN));
                }),
            );
            let name = rx.recv_timeout(Duration::from_secs(10)).unwrap();
            let sidecar_has =
                |settings: &Settings| sidecar_record(&sidecar(settings, &name)).is_some();
            if on {
                let deadline = Instant::now() + Duration::from_secs(30);
                while !sidecar_has(&settings) {
                    assert!(
                        Instant::now() < deadline,
                        "the tick's archive was rehearsed"
                    );
                    std::thread::sleep(Duration::from_millis(20));
                }
            } else {
                std::thread::sleep(Duration::from_millis(300));
                assert!(
                    !sidecar_has(&settings),
                    "nothing is rehearsed with the key off"
                );
            }
            no_rehearsal_dir(&settings);
            handle.cancel();
        }
    }

    /// A real backup, through `urn:iki:gonk:backup`, holds the in-progress guard a rehearsal
    /// waits on (ledger #4837's second review): `taking` is true while it runs and false once
    /// it returns, on an error return too. The backup is held mid-way by a named pipe where a
    /// script's head belongs: it reads the head, and the test writes it when it has looked.
    #[cfg(unix)]
    #[test]
    fn a_backup_through_its_door_holds_the_in_progress_guard() {
        use ikigai_core::{Iri, Kernel, Request, Verb};
        for fails in [false, true] {
            let host = host(true);
            let dir = host.settings.dir.clone();
            let probe = host.settings.scripts.as_deref().unwrap().join("probe");
            std::fs::create_dir_all(&probe).unwrap();
            let head = probe.join("head.json");
            let made = std::process::Command::new("mkfifo")
                .arg(&head)
                .status()
                .unwrap();
            assert!(made.success(), "mkfifo");
            let (store, handle) = ikigai_store::DurableStore::in_memory_shared().unwrap();
            handle.load_from_slice(RdfFormat::NQuads, NQUADS).unwrap();
            let dataset = Dataset::new(&store, handle);
            let hub = Arc::new(crate::compose_with(
                store,
                None,
                Vec::new(),
                Vec::new(),
                Some(Backups {
                    settings: Arc::clone(&host.settings),
                    jobs: None,
                    next: NextRun::default(),
                    dataset,
                }),
                None,
                None,
            ));
            assert!(!taking(&dir), "nothing is in progress before");
            let issuing = std::thread::spawn({
                let hub = Arc::clone(&hub);
                move || {
                    futures::executor::block_on(Kernel::issue(
                        &hub,
                        Request::new(Verb::Source, Iri::parse(BACKUP).unwrap()),
                        &Capability::root(),
                    ))
                }
            });
            eventually("the backup holds the guard while it runs", || taking(&dir));
            // The backup is blocked reading the head: still in progress.
            std::thread::sleep(Duration::from_millis(100));
            assert!(taking(&dir), "still in progress");
            // Bytes that are not UTF-8 fail the backup; JSON lets it finish.
            let written: &[u8] = if fails { &[0xff, 0xfe, 0xfd] } else { b"{}" };
            std::fs::write(&head, written).unwrap();
            let answer = issuing.join().unwrap();
            assert_eq!(answer.is_err(), fails, "{:?}", answer.map(|r| r.bytes));
            assert!(
                !taking(&dir),
                "the guard is gone once it returns (fails: {fails})"
            );
        }
    }

    /// The registry the server's start builds (`main` calls [`registry`] with the config's
    /// `BackupPolicy`): with `gonk.backup.rehearse` set, its timer rehearses what a tick wrote;
    /// without it, it rehearses nothing; with nothing scheduled there is no registry at all.
    #[test]
    fn the_registry_main_builds_rehearses_at_the_configs_cadence() {
        use ikigai_time::TimerBackend;
        let policy =
            |every: Option<Duration>, rehearse: Option<Cadence>| crate::config::BackupPolicy {
                dir: PathBuf::from("/unused"),
                keep: 5,
                every,
                rehearse,
                export: Default::default(),
            };
        let day = Some(Duration::from_secs(86_400));
        let host = host(false);
        let next = NextRun::with_clock(Arc::new(ikigai_core::FixedClock::at(REHEARSED)));
        assert!(registry(&host.settings, &policy(None, None), &next).is_none());
        assert!(registry(&host.settings, &policy(day, Some(Cadence::Every)), &next).is_some());
        let (off, _) = timer_for(&host.settings, &policy(day, None), &next).unwrap();
        assert!(off.rehearsal.is_none(), "the key off rehearses nothing");
        let (timer, first) =
            timer_for(&host.settings, &policy(day, Some(Cadence::Every)), &next).unwrap();
        assert!(first >= Duration::from_secs(60));
        // Its first tick brought forward; the timer is the one the registry runs.
        let timer = BackupTimer {
            first: Duration::from_millis(10),
            ..timer
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let written = Arc::clone(&host.settings);
        let handle = timer.start(
            Duration::from_secs(3_600),
            false,
            Arc::new(move || {
                let _ = tx.send(take_single(&written, TAKEN));
            }),
        );
        let name = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        eventually("the registry's timer rehearsed its tick", || {
            sidecar_record(&sidecar(&host.settings, &name)).is_some()
        });
        handle.cancel();
    }

    /// Waits (bounded) until `done` holds.
    fn eventually(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Ledger #4837, first review: the job's call returns at its 60-second deadline while the
    /// backup goes on in its own thread. A tick that returns before its archive is written still
    /// has that archive rehearsed when it publishes.
    #[test]
    fn a_tick_that_returns_before_its_archive_is_written_is_rehearsed_when_it_publishes() {
        use ikigai_time::TimerBackend;
        let host = host(false);
        let settings = Arc::clone(&host.settings);
        let next = NextRun::with_clock(Arc::new(ikigai_core::FixedClock::at(REHEARSED)));
        let timer = BackupTimer::new(Duration::from_millis(10), next).with_rehearsal(rehearsal(
            &settings,
            Cadence::Every,
            REHEARSED,
        ));
        let (tx, rx) = std::sync::mpsc::channel();
        let written = Arc::clone(&settings);
        let handle = timer.start(
            Duration::from_secs(3_600),
            false,
            Arc::new(move || {
                // As `TakeBackup::take` does: in progress from the start, and still going when
                // the job's call gives up on it.
                let taking = Taking::begin(&written.dir);
                let (written, tx) = (Arc::clone(&written), tx.clone());
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(500));
                    let name = take_single(&written, TAKEN);
                    drop(taking);
                    let _ = tx.send(name);
                });
            }),
        );
        let name = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        eventually("the late archive was rehearsed", || {
            sidecar_record(&sidecar(&settings, &name)).is_some()
        });
        let record = sidecar_record(&sidecar(&settings, &name)).unwrap();
        assert_eq!(record.result, PASSED, "{}", record.sentence);
        no_rehearsal_dir(&settings);
        handle.cancel();
    }

    /// A panic inside a rehearsal is recorded as a failure with a sentence, and the backup
    /// schedule goes on: the next tick still fires and is rehearsed.
    #[test]
    fn a_panic_in_a_rehearsal_is_a_recorded_failure_and_the_schedule_goes_on() {
        use ikigai_time::TimerBackend;
        let host = host(false);
        let settings = Arc::clone(&host.settings);
        let next = NextRun::with_clock(Arc::new(ikigai_core::FixedClock::at(REHEARSED)));
        // The panic is injected where the rehearsal starts: reading the volume's free space.
        let timer = BackupTimer::new(Duration::from_millis(10), next).with_rehearsal(
            rehearsal(&settings, Cadence::Every, REHEARSED)
                .with_free_space(Arc::new(|_: &Path| panic!("injected for the test"))),
        );
        let ticks = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let (tx, rx) = std::sync::mpsc::channel();
        let (written, counted) = (Arc::clone(&settings), Arc::clone(&ticks));
        let handle = timer.start(
            Duration::from_millis(200),
            true,
            Arc::new(move || {
                let tick = counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = tx.send(take_single(&written, TAKEN + tick * 86_400_000));
            }),
        );
        let first = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let second = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        handle.cancel();
        assert_ne!(first, second, "the schedule went on after the panic");
        let record = sidecar_record(&sidecar(&settings, &first)).expect("the panic is recorded");
        assert_eq!(record.result, FAILED);
        assert_eq!(record.class.as_deref(), Some("internal"));
        assert_eq!(
            record.sentence,
            format!(
                "FAILED 2026-12-16T13:00:00Z: {first} did not restore: the rehearsal stopped on \
                 an internal error. The rehearsal panicked (injected for the test). {ADVICE}"
            )
        );
        no_rehearsal_dir(&settings);
    }

    /// The cost the README states, measured. The README's command, exactly:
    ///
    /// `REHEARSAL_QUADS=300000 REHEARSAL_RUNS=3 cargo test --release --lib
    /// a_rehearsal_measures_its_cost -- --ignored --nocapture`
    ///
    /// Each run rehearses the same archive into a fresh place. Memory is the rehearsal's own:
    /// the process's peak resident set is reset (`/proc/self/clear_refs`, `5`) just before the
    /// rehearsal, and the figure is that peak less the resident set at the reset, so the source
    /// dataset the test holds is not counted. Prints each run and the median.
    #[test]
    #[ignore = "a measurement, run by hand"]
    fn a_rehearsal_measures_its_cost() {
        let env = |name: &str, default: u64| {
            std::env::var(name)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(default)
        };
        let (quads, runs) = (env("REHEARSAL_QUADS", 300_000), env("REHEARSAL_RUNS", 3));
        let host = host(false);
        let (store, handle) = ikigai_store::DurableStore::in_memory_shared().unwrap();
        let mut text = String::new();
        for i in 0..quads {
            text.push_str(&format!(
                "<urn:s:{i}> <urn:p:{}> \"a literal of some length, number {i}\" <urn:g:{}> .\n",
                i % 17,
                i % 5
            ));
        }
        handle
            .load_from_slice(RdfFormat::NQuads, text.as_bytes())
            .unwrap();
        drop(text);
        let dataset = Dataset::new(&store, handle);
        let dump = dump(&dataset, Bounds::for_caller(&dataset, &Capability::root())).unwrap();
        let name = format!("gonk-store-{}{ARCHIVE_SUFFIX}", stamp_compact(TAKEN));
        create_private_dir(&host.settings.dir).unwrap();
        let meta = meta_json(&MetaFields {
            archive: &name,
            taken_at: &stamp_iso(TAKEN),
            taken_at_ms: TAKEN,
            quads: dump.quads(),
            graphs: &dump.graphs,
            nquads_bytes: dump.nquads_bytes as usize,
            nquads_sha256: &dump.nquads_sha256,
            archive_bytes: dump.archive.len(),
            archive_sha256: &digest(&dump.archive),
            archive_content_id: &ContentId::of(&dump.archive).to_string(),
            store_quads_after_dump: dump.quads(),
            scripts: None,
        });
        write_atomic(&host.settings.dir.join(&name), &dump.archive).unwrap();
        write_atomic(
            &host.settings.dir.join(format!("{name}{META_SUFFIX}")),
            meta.as_bytes(),
        )
        .unwrap();
        let kib = |key: &str| -> u64 {
            std::fs::read_to_string("/proc/self/status")
                .unwrap()
                .lines()
                .find_map(|line| line.strip_prefix(key))
                .and_then(|rest| rest.split_whitespace().next())
                .and_then(|n| n.parse().ok())
                .unwrap()
        };
        let rehearse = rehearsal(&host.settings, Cadence::Every, REHEARSED);
        let mut measured: Vec<(Duration, u64, u64)> = Vec::new();
        for run in 1..=runs {
            let place = Place::fresh(&host.settings).unwrap();
            std::fs::write("/proc/self/clear_refs", b"5").unwrap();
            let baseline = kib("VmRSS:");
            let started = Instant::now();
            rehearse.single(&place, &name, &meta).unwrap();
            let took = started.elapsed();
            let own = kib("VmHWM:").saturating_sub(baseline) * 1024;
            let size = walk_bytes(&place.path);
            drop(place);
            println!(
                "run {run}: {took:?}, restored store {size} bytes ({:.2} x the n-quads), the \
                 rehearsal's own peak memory {own} bytes",
                size as f64 / dump.nquads_bytes as f64
            );
            measured.push((took, size, own));
        }
        let median = |mut values: Vec<u64>| {
            values.sort_unstable();
            values[values.len() / 2]
        };
        println!(
            "quads {quads}, n-quads {} bytes, archive {} bytes, {runs} runs; median: {:?}, \
             restored store {} bytes, the rehearsal's own peak memory {} bytes",
            dump.nquads_bytes,
            dump.archive.len(),
            Duration::from_millis(median(
                measured.iter().map(|m| m.0.as_millis() as u64).collect()
            )),
            median(measured.iter().map(|m| m.1).collect()),
            median(measured.iter().map(|m| m.2).collect()),
        );
    }

    fn walk_bytes(path: &Path) -> u64 {
        std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| match entry.file_type() {
                Ok(t) if t.is_dir() => walk_bytes(&entry.path()),
                _ => entry.metadata().map(|m| m.len()).unwrap_or(0),
            })
            .sum()
    }
}
