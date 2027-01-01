//! A tenant's whole graph as streamed N-Quads, under the tenant's own grant (ledger
//! [#3649](http://localhost:1062/l/default/item/3649)).
//!
//! A tenant reads its graph through the store's scoped doors (`urn:iki:store:graph-construct`
//! and its siblings), and every answer there is bounded: **100,000 rows and 16 MiB** for a
//! capability holding no `urn:cap:store:answer:*` grant, refused past either, never truncated.
//! A busy ledger is already past that, so a tenant could not take a complete copy of its own
//! graph. The store's `urn:iki:store:dump` streams, but it reads EVERY graph and so requires the
//! broad `urn:cap:store:read`, which no tenant may hold.
//!
//! [`EXPORT_GRAPH`] closes that gap the way the chunked backup ([`super::chunked`]) does: one
//! snapshot, read in key order, cut into bounded WINDOWS, each no larger than an answer the
//! caller could already have been given on its own (at most the caller's answer bound, and at
//! most [`WINDOW_ROWS`] quads and [`WINDOW_BYTES`] bytes), and each produced within the caller's
//! own time budget. The windows are not separate documents: the body is one N-Quads stream, a
//! chunk of at most [`CHUNK_BYTES`] held at a time, so the whole graph never sits in memory.
//!
//! - **Authority**: the caller holds `urn:cap:store:read:graph:<graph>` for exactly the graph it
//!   asks for (or the broad `urn:cap:store:read`). The grant is matched exactly, as the store
//!   matches it, so a grant over one graph exports nothing of another.
//! - **Refused, never truncated**: a quad too large for one window, a window past the time
//!   budget, or a read error ends the stream with an error item, and the chunks before it are
//!   not a complete export.
//! - **Time**: the budget counts the work of producing a window, not the time the consumer
//!   takes to read it, so a slow link does not refuse an export a fast one completes.
//! - **No total ceiling**: only each window is bounded, so the whole stream has no ceiling
//!   beyond them. A 5,000,000-quad ledger is about 928 MiB of N-Quads.
//! - **Concurrency**: at most [`EXPORTS_IN_FLIGHT`] exports read at once on this server, and at
//!   most [`ExportLimits::per_caller`] of them for one caller; one past either is refused
//!   `RetryAfter`, with the limit named and when a slot can be free. The export reads the store's
//!   snapshot directly, as the backup does, so the store's own evaluation slots do not count it.
//!
//! # A reader must read steadily (ledger [#4447](http://localhost:1062/l/default/item/4447))
//!
//! An export holds a slot and a store snapshot until its body is read to the end or dropped, and
//! the doors alone do not end a reader that reads a little at a time: the HTTP door's write
//! deadline fails only a write that makes NO progress for its span, and the QUIC door's idle
//! timeout only a connection that carries nothing at all (a client's pings keep it alive). So the
//! export has two limits of its own, each a config key ([`ExportLimits`]):
//!
//! - **Idle** (`gonk.export.idle`, [`DEFAULT_EXPORT_IDLE`]): the time from one chunk handed to
//!   the reader to its next read.
//! - **Total** (`gonk.export.total`, [`DEFAULT_EXPORT_TOTAL`]): the whole export, from the
//!   moment it was opened.
//!
//! A body nobody polls runs no code, so the limits are enforced from OUTSIDE the body: the
//! slot's table ([`Exports`]) holds each export's snapshot iterator, and a sweep takes back an
//! export past a limit by dropping that iterator (and with it the store's snapshot) and freeing
//! its slot. The next caller asking for an export sweeps first; a reaper thread sweeps on its own
//! when no caller comes. The reader of an ended export gets an error item naming the limit and
//! its value, never a clean end: the chunks before it are not a complete export, and the export
//! must be started again.
//!
//! **One caller** is the principal a door minted into the capability
//! ([`Capability::principal`]): a passkey's person over HTTP, a client certificate's name over
//! QUIC. A caller with none (the owner's socket, an anonymous loopback reader, a test) is not
//! counted against any other: it is held only to the server-wide slots and the two time limits.

use super::*;
use std::pin::Pin;
use std::sync::{Mutex, MutexGuard, Once, TryLockError, Weak};
use std::task::{Context, Poll};

use ikigai_core::{MonotonicClock, MonotonicInstant};

use oxigraph::model::{GraphNameRef, NamedNodeRef};

/// Export one named graph as N-Quads: `Source urn:iki:gonk:export:graph` with `graph=<iri>`.
pub const EXPORT_GRAPH: &str = "urn:iki:gonk:export:graph";

/// The most quads one window holds: the store's base answer, so a tenant holding no answer
/// grant gets windows exactly as large as the answers it could already ask for.
pub const WINDOW_ROWS: u64 = 100_000;

/// The most N-Quads bytes one window holds: the store's base answer, for [`WINDOW_ROWS`]'s
/// reason. A larger answer grant cannot raise a window past it.
pub const WINDOW_BYTES: u64 = 16 << 20;

/// The most bytes one chunk of the body holds.
pub const CHUNK_BYTES: usize = 64 << 10;

/// How many exports may read at once on one server.
pub const EXPORTS_IN_FLIGHT: usize = 2;

/// `gonk.export.idle`: how long an export's reader may go without reading before the export is
/// ended.
pub const EXPORT_IDLE_KEY: &str = "gonk.export.idle";

/// `gonk.export.total`: how long one export may take, start to end.
pub const EXPORT_TOTAL_KEY: &str = "gonk.export.total";

/// `gonk.export.per_caller`: how many exports one caller may read at once.
pub const EXPORT_PER_CALLER_KEY: &str = "gonk.export.per_caller";

/// [`EXPORT_IDLE_KEY`]'s default: a minute with no bytes read.
pub const DEFAULT_EXPORT_IDLE: Duration = Duration::from_secs(60);

/// [`EXPORT_TOTAL_KEY`]'s default: an hour. A 928 MiB export (5,000,000 quads) finishes within it
/// at about 270 KB a second.
pub const DEFAULT_EXPORT_TOTAL: Duration = Duration::from_secs(60 * 60);

/// [`EXPORT_PER_CALLER_KEY`]'s default: one export at a time for one caller.
pub const DEFAULT_EXPORTS_PER_CALLER: usize = 1;

/// The longest the reaper waits between two sweeps.
const REAP_EVERY_MAX: Duration = Duration::from_secs(15);

const N_QUADS_MEDIA: &str = "application/n-quads";

/// A graph export's limits on its reader (ledger #4447), from `gonk.export.*`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportLimits {
    /// The most time from one chunk handed to the reader to its next read.
    pub idle: Duration,
    /// The most time one export may take, from the moment it was opened.
    pub total: Duration,
    /// How many exports one caller (one principal) may read at once.
    pub per_caller: usize,
}

impl Default for ExportLimits {
    fn default() -> ExportLimits {
        ExportLimits {
            idle: DEFAULT_EXPORT_IDLE,
            total: DEFAULT_EXPORT_TOTAL,
            per_caller: DEFAULT_EXPORTS_PER_CALLER,
        }
    }
}

pub(super) fn bind(space: EndpointSpace, backups: Backups) -> EndpointSpace {
    space.bind(
        Exact::new(EXPORT_GRAPH),
        ExportGraph {
            exports: Arc::clone(&backups.dataset.exports),
            dataset: backups.dataset,
        },
    )
}

struct ExportGraph {
    dataset: Dataset,
    exports: Arc<Exports>,
}

/// Why an export was ended from outside its reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ending {
    Idle(Duration),
    Total(Duration),
}

impl Ending {
    fn error(self) -> Error {
        let limit = match self {
            Ending::Idle(idle) => format!(
                "nothing was read from it for {} s, its idle limit ({EXPORT_IDLE_KEY})",
                idle.as_secs()
            ),
            Ending::Total(total) => format!(
                "it ran for {} s, its limit on a whole export ({EXPORT_TOTAL_KEY})",
                total.as_secs()
            ),
        };
        Error::Timeout(format!(
            "this graph export was ended because {limit}. The chunks before this error are not \
             a complete export: start the export again, and read it steadily"
        ))
    }
}

/// One export's claim on a slot: held in [`Exports`]' table from the moment it opens until its
/// body ends, is dropped, or is ended by a sweep.
struct Live {
    caller: Option<String>,
    started: MonotonicInstant,
    state: Mutex<State>,
}

struct State {
    /// The snapshot's quads: `None` once read to the end, failed, or ended, which drops the
    /// store's snapshot.
    quads: Option<Quads>,
    /// When the reader last took a chunk (or the export opened).
    last_read: MonotonicInstant,
    /// An ending the reader has not yet been told of.
    ended: Option<Ending>,
    /// The body has yielded its last item.
    done: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The exports reading one dataset: the slots, the limits, and the clock the limits are read
/// on.
pub(super) struct Exports {
    limits: ExportLimits,
    clock: MonotonicClock,
    live: Mutex<Vec<Arc<Live>>>,
    reaper: Once,
}

impl Exports {
    pub(super) fn new(limits: ExportLimits, clock: MonotonicClock) -> Exports {
        Exports {
            limits,
            clock,
            live: Mutex::new(Vec::new()),
            reaper: Once::new(),
        }
    }

    pub(super) fn limits(&self) -> &ExportLimits {
        &self.limits
    }

    pub(super) fn clock(&self) -> &MonotonicClock {
        &self.clock
    }

    pub(super) fn reading(&self) -> usize {
        lock(&self.live).len()
    }

    /// The limit `live` is past at `now`, if any.
    fn past(&self, live: &Live, state: &State, now: &MonotonicInstant) -> Option<Ending> {
        let since =
            |then: &MonotonicInstant| now.saturating_duration_since(then).unwrap_or_default();
        if since(&live.started) >= self.limits.total {
            Some(Ending::Total(self.limits.total))
        } else if since(&state.last_read) >= self.limits.idle {
            Some(Ending::Idle(self.limits.idle))
        } else {
            None
        }
    }

    /// Give `live`'s slot back. Idempotent.
    fn release(&self, live: &Arc<Live>) {
        lock(&self.live).retain(|held| !Arc::ptr_eq(held, live));
    }

    /// End every export past a limit: its snapshot is dropped now, its slot freed, and its reader
    /// is told at its next read. An export whose reader is reading right now is not idle and is
    /// skipped; its own read checks the limits.
    pub(super) fn sweep(&self) -> usize {
        let now = self.clock.now();
        let live: Vec<Arc<Live>> = lock(&self.live).clone();
        let mut ended = Vec::new();
        for export in live {
            let mut state = match export.state.try_lock() {
                Ok(state) => state,
                Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
                Err(TryLockError::WouldBlock) => continue,
            };
            if state.done || state.ended.is_some() {
                continue;
            }
            if let Some(ending) = self.past(&export, &state, &now) {
                state.quads = None;
                state.ended = Some(ending);
                drop(state);
                ended.push(export);
            }
        }
        for export in &ended {
            self.release(export);
        }
        ended.len()
    }

    /// How long until the soonest of `held` reaches a limit: when a refused caller may retry.
    fn retry_in<'a>(&self, held: impl Iterator<Item = &'a Arc<Live>>) -> Duration {
        let now = self.clock.now();
        let left = |limit: Duration, then: &MonotonicInstant| {
            limit.saturating_sub(now.saturating_duration_since(then).unwrap_or_default())
        };
        let soonest = held
            .map(|live| {
                let total = left(self.limits.total, &live.started);
                match live.state.try_lock() {
                    Ok(state) => total.min(left(self.limits.idle, &state.last_read)),
                    Err(_) => total.min(self.limits.idle),
                }
            })
            .min()
            .unwrap_or_default();
        // Whole seconds, rounded up, and never zero.
        Duration::from_secs(soonest.as_millis().div_ceil(1000).max(1) as u64)
    }

    /// A slot for `caller`, holding the quads `open` reads, or the limit that refuses one.
    fn take(
        self: &Arc<Self>,
        caller: Option<String>,
        open: impl FnOnce() -> Quads,
    ) -> Result<Arc<Live>> {
        self.start_reaper();
        self.sweep();
        let mut live = lock(&self.live);
        if let Some(who) = caller.as_deref() {
            let mine = || {
                live.iter()
                    .filter(|held| held.caller.as_deref() == Some(who))
            };
            if mine().count() >= self.limits.per_caller {
                let delay = self.retry_in(mine());
                return Err(Error::RetryAfter {
                    detail: format!(
                        "one caller may read {} graph export(s) at a time on this server \
                         ({EXPORT_PER_CALLER_KEY}), and yours are reading; read or drop them, or \
                         try again in {} s",
                        self.limits.per_caller,
                        delay.as_secs()
                    ),
                    delay: Some(delay),
                });
            }
        }
        if live.len() >= EXPORTS_IN_FLIGHT {
            let delay = self.retry_in(live.iter());
            return Err(Error::RetryAfter {
                detail: format!(
                    "{EXPORTS_IN_FLIGHT} graph exports are already reading on this server; try \
                     again in {} s",
                    delay.as_secs()
                ),
                delay: Some(delay),
            });
        }
        let now = self.clock.now();
        let export = Arc::new(Live {
            caller,
            started: now.clone(),
            state: Mutex::new(State {
                // The snapshot is taken now, once the slot is held.
                quads: Some(open()),
                last_read: now,
                ended: None,
                done: false,
            }),
        });
        live.push(Arc::clone(&export));
        Ok(export)
    }

    /// The thread that sweeps when no caller comes: it holds the table weakly, and ends with it.
    fn start_reaper(self: &Arc<Self>) {
        self.reaper.call_once(|| {
            let every = (self.limits.idle.min(self.limits.total) / 2)
                .clamp(Duration::from_secs(1), REAP_EVERY_MAX);
            let exports: Weak<Exports> = Arc::downgrade(self);
            // Without a thread the next caller still sweeps; a refused spawn is not an error.
            let _ = std::thread::Builder::new()
                .name("gonk-export-reaper".to_string())
                .spawn(move || loop {
                    std::thread::sleep(every);
                    match exports.upgrade() {
                        Some(exports) => {
                            exports.sweep();
                        }
                        None => return,
                    }
                });
        });
    }
}

impl ExportGraph {
    /// The graph the caller asked for, once the caller is shown to hold its read token.
    fn graph(inv: &Invocation<'_>) -> Result<String> {
        if inv.request.verb != Verb::Source {
            return Err(unsupported("gonk-export-graph", inv.request.verb));
        }
        let graph = inv.inline_str("graph")?.to_string();
        NamedNodeRef::new(&graph).map_err(|e| Error::InvalidArgument {
            name: "graph".into(),
            detail: format!("not an IRI: {e}"),
        })?;
        let token = ikigai_store::cap_read_graph(&graph);
        if !(inv.capability.allows(&token) || inv.capability.allows(ikigai_store::CAP_READ)) {
            return Err(Error::Denied(
                format!("exporting {graph} needs {token}").into(),
            ));
        }
        Ok(graph)
    }

    fn open(&self, inv: &Invocation<'_>) -> Result<Export> {
        let graph = Self::graph(inv)?;
        let bounds = Bounds::for_caller(&self.dataset, inv.capability);
        let caller = inv.capability.principal().map(str::to_string);
        let live = self.exports.take(caller, || {
            let node = NamedNodeRef::new_unchecked(&graph);
            // The graph as it was when it was asked for.
            Box::new(self.dataset.handle.quads_for_pattern(
                None,
                None,
                None,
                Some(GraphNameRef::NamedNode(node)),
            ))
        })?;
        Ok(Export {
            live,
            exports: Arc::clone(&self.exports),
            window: Window::new(bounds),
        })
    }
}

#[async_trait]
impl Endpoint for ExportGraph {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb == Verb::Source {
            let body = self.invoke_body(inv).await?;
            return match inv.memory_budget() {
                Some(budget) => body.collect_within(budget).await,
                None => Err(Error::Endpoint(
                    "a graph export is read as a body; this invocation has no byte budget to \
                     collect it under"
                        .into(),
                )),
            };
        }
        Err(unsupported("gonk-export-graph", inv.request.verb))
    }

    async fn invoke_body(&self, inv: &Invocation<'_>) -> Result<Representation<Body>> {
        let export = self.open(inv)?;
        // Never cacheable: the body is one-shot, and an export is asked for once.
        Ok(Representation::from_body(
            ReprType::new(N_QUADS_MEDIA).with_param("charset", "utf-8"),
            Body::once(export),
        ))
    }

    fn name(&self) -> &str {
        "gonk-export-graph"
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("One named graph, whole, as streamed N-Quads")
            .summary(
                "Every quad of one named graph, from one snapshot, as N-Quads streamed a chunk \
                 at a time, so a graph past the 100,000-quad, 16 MiB bound of a scoped SPARQL \
                 answer can still be taken whole. Needs the read token for exactly that graph \
                 (`urn:cap:store:read:graph:<graph>`) or the broad store read. The stream is cut \
                 into windows of at most 100,000 quads and 16 MiB, further bounded by the \
                 caller's answer grants, and each window must be produced within the caller's \
                 time budget. A quad too large for a window, a window past the time budget, or \
                 a read error ends the stream with an error: the chunks before it are not a \
                 complete export. The streamed total has no ceiling beyond those per-window \
                 bounds: a 5,000,000-quad ledger is about 928 MiB. At most two exports read at \
                 once, and one per caller by default; another is refused RetryAfter. Read it \
                 steadily: an export whose reader reads nothing for 60 s, or that is still open \
                 after 60 minutes (by default; gonk.export.idle and gonk.export.total), is \
                 ended with an error naming the limit, and must be started again. Reading an \
                 export back is the operator's \
                 restore path, not the tenant's: no tenant grant holds a raw write of a ledger \
                 graph, and `urn:iki:store:load` with `format=application/n-quads` is bounded \
                 per call, so an operator loads a large export in pieces.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(ikigai_store::CAP_READ_ANY)
            .input(
                ArgSpec::new("graph")
                    .summary("the named graph's IRI; the caller holds its read token")
                    .class(XSD_STRING),
            )
            .output(N_QUADS_MEDIA)
    }
}

/// The current window's bounds and what it has used of them.
struct Window {
    rows_max: u64,
    bytes_max: u64,
    budget: Duration,
    rows: u64,
    bytes: u64,
    worked: Duration,
}

impl Window {
    fn new(bounds: Bounds) -> Window {
        Window {
            rows_max: bounds.rows.min(WINDOW_ROWS),
            bytes_max: bounds.bytes.min(WINDOW_BYTES),
            budget: bounds.time,
            rows: 0,
            bytes: 0,
            worked: Duration::ZERO,
        }
    }

    /// Whether a serialized quad of `len` bytes opens the next window: refused when it could
    /// fit no window at all.
    fn opens_next(&self, len: u64) -> Result<bool> {
        if len > self.bytes_max || self.rows_max == 0 {
            return Err(Error::OverBudget {
                detail: format!(
                    "a quad of {len} bytes does not fit this export's window of {} bytes; the \
                     stream failed, and the chunks before it are not a complete export",
                    self.bytes_max
                ),
            });
        }
        Ok(self.rows > 0 && (self.rows == self.rows_max || self.bytes + len > self.bytes_max))
    }

    fn open_next(&mut self) {
        self.rows = 0;
        self.bytes = 0;
        self.worked = Duration::ZERO;
    }

    fn count(&mut self, len: u64) {
        self.rows += 1;
        self.bytes += len;
    }

    fn check_time(&self, since: Instant) -> Result<()> {
        if self.worked + since.elapsed() >= self.budget {
            return Err(Error::Timeout(format!(
                "a window of this graph export ran past its time budget of {} ms and the \
                 stream was stopped; the chunks before it are not a complete export. A \
                 `urn:cap:store:budget:<ms>` grant raises it, up to the store's ceiling",
                self.budget.as_millis()
            )));
        }
        Ok(())
    }
}

type Quads = Box<dyn Iterator<Item = std::result::Result<Quad, ikigai_store::StorageError>> + Send>;

/// The body: the snapshot's quads, serialized a chunk at a time as the reader polls. The quads
/// live in the slot's table, so a sweep can drop them while the body is still held.
struct Export {
    live: Arc<Live>,
    exports: Arc<Exports>,
    window: Window,
}

/// The next chunk of `quads`, `None` at the end of the graph.
fn next_chunk(quads: &mut Option<Quads>, window: &mut Window) -> Result<Option<Bytes>> {
    let Some(read_from) = quads.as_mut() else {
        return Ok(None);
    };
    let mut since = Instant::now();
    let mut chunk = Vec::with_capacity(CHUNK_BYTES + 1024);
    let mut line = Vec::new();
    let mut read: u64 = 0;
    while chunk.len() < CHUNK_BYTES {
        let Some(quad) = read_from.next() else {
            *quads = None;
            break;
        };
        let quad = quad.map_err(|e| Error::Endpoint(format!("reading the snapshot: {e}")))?;
        line.clear();
        let mut writer = RdfSerializer::from_format(RdfFormat::NQuads).for_writer(&mut line);
        writer
            .serialize_quad(&quad)
            .map_err(|e| Error::Endpoint(format!("serializing a quad: {e}")))?;
        writer
            .finish()
            .map_err(|e| Error::Endpoint(format!("serializing a quad: {e}")))?;
        let len = line.len() as u64;
        if window.opens_next(len)? {
            // The window just completed is charged everything up to here.
            window.check_time(since)?;
            window.open_next();
            since = Instant::now();
        }
        window.count(len);
        chunk.extend_from_slice(&line);
        read += 1;
        if read.is_multiple_of(CLOCK_EVERY) {
            window.check_time(since)?;
        }
    }
    window.check_time(since)?;
    window.worked += since.elapsed();
    Ok((!chunk.is_empty()).then(|| Bytes::from(chunk)))
}

impl futures_core::Stream for Export {
    type Item = Result<Bytes>;

    fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        let now = this.exports.clock.now();
        let mut state = lock(&this.live.state);
        if state.done {
            return Poll::Ready(None);
        }
        if state.ended.is_none() {
            if let Some(ending) = this.exports.past(&this.live, &state, &now) {
                state.quads = None;
                state.ended = Some(ending);
            }
        }
        // Refused, never truncated: an ended export's last item is the error saying why.
        if let Some(ending) = state.ended.take() {
            state.done = true;
            drop(state);
            this.exports.release(&this.live);
            return Poll::Ready(Some(Err(ending.error())));
        }
        let next = next_chunk(&mut state.quads, &mut this.window);
        match next {
            Ok(Some(chunk)) => {
                state.last_read = this.exports.clock.now();
                Poll::Ready(Some(Ok(chunk)))
            }
            end => {
                // The end of the graph, or an error: nothing more is read after either.
                state.quads = None;
                state.done = true;
                drop(state);
                this.exports.release(&this.live);
                match end {
                    Err(error) => Poll::Ready(Some(Err(error))),
                    _ => Poll::Ready(None),
                }
            }
        }
    }
}

impl Drop for Export {
    fn drop(&mut self) {
        self.exports.release(&self.live);
    }
}

#[cfg(test)]
mod tests {
    //! The limits on an export's reader (ledger #4447), on a test clock: no test sleeps.

    use super::*;
    use futures::executor::block_on;
    use futures::StreamExt as _;
    use oxigraph::model::{Literal, NamedNode};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    /// Quads enough for many chunks, that say when they are dropped: the store's snapshot
    /// stands behind the iterator they replace, and goes when it goes.
    struct Snapshot {
        next: u64,
        dropped: Arc<AtomicBool>,
    }

    impl Iterator for Snapshot {
        type Item = std::result::Result<Quad, ikigai_store::StorageError>;

        fn next(&mut self) -> Option<Self::Item> {
            self.next += 1;
            (self.next <= 100_000).then(|| {
                Ok(Quad::new(
                    NamedNode::new_unchecked(format!("urn:item:{}", self.next)),
                    NamedNode::new_unchecked("urn:ik:title"),
                    Literal::new_simple_literal("x".repeat(100)),
                    NamedNode::new_unchecked("urn:iki:ledger:graph:acme"),
                ))
            })
        }
    }

    impl Drop for Snapshot {
        fn drop(&mut self) {
            self.dropped.store(true, Ordering::SeqCst);
        }
    }

    struct Rig {
        exports: Arc<Exports>,
        millis: Arc<AtomicU64>,
    }

    impl Rig {
        fn new(limits: ExportLimits) -> Rig {
            let millis = Arc::new(AtomicU64::new(0));
            let read = Arc::clone(&millis);
            let clock = MonotonicClock::from_host(move || {
                Duration::from_millis(read.load(Ordering::SeqCst))
            });
            Rig {
                exports: Arc::new(Exports::new(limits, clock)),
                millis,
            }
        }

        fn advance(&self, by: Duration) {
            self.millis
                .fetch_add(by.as_millis() as u64, Ordering::SeqCst);
        }

        /// An export for `caller`, and the flag its snapshot sets when it is dropped.
        fn open(&self, caller: Option<&str>) -> Result<(Export, Arc<AtomicBool>)> {
            let dropped = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&dropped);
            let live = self.exports.take(caller.map(str::to_string), || {
                Box::new(Snapshot {
                    next: 0,
                    dropped: flag,
                })
            })?;
            let export = Export {
                live,
                exports: Arc::clone(&self.exports),
                window: Window::new(Bounds {
                    time: Duration::from_secs(3600),
                    rows: WINDOW_ROWS,
                    bytes: WINDOW_BYTES,
                }),
            };
            Ok((export, dropped))
        }
    }

    fn read(export: &mut Export) -> Option<Result<Bytes>> {
        block_on(export.next())
    }

    fn ended_by(item: Option<Result<Bytes>>) -> String {
        match item {
            Some(Err(Error::Timeout(why))) => why,
            other => panic!("not an ending error: {other:?}"),
        }
    }

    /// ★ A reader that stops is ended from OUTSIDE its body: the sweep drops the snapshot and
    /// frees the slot while the body is still held and never polled, and the reader's next read
    /// is an error naming the idle limit, then the end.
    #[test]
    fn a_stopped_reader_loses_its_snapshot_and_slot_to_a_sweep() {
        let rig = Rig::new(ExportLimits::default());
        let (mut export, dropped) = rig.open(Some("urn:iki:gonk:passkey:slow")).unwrap();
        assert!(read(&mut export).unwrap().is_ok());
        rig.advance(Duration::from_secs(59));
        assert_eq!(rig.exports.sweep(), 0, "not idle yet");
        assert!(!dropped.load(Ordering::SeqCst));
        rig.advance(Duration::from_secs(1));
        assert_eq!(rig.exports.sweep(), 1);
        assert!(
            dropped.load(Ordering::SeqCst),
            "the snapshot is dropped, not only the count"
        );
        assert_eq!(rig.exports.reading(), 0, "the slot is free");
        let why = ended_by(read(&mut export));
        assert!(
            why.contains("60 s") && why.contains(EXPORT_IDLE_KEY),
            "{why}"
        );
        assert!(why.contains("start the export again"), "{why}");
        assert!(read(&mut export).is_none(), "the error is the last item");
    }

    /// The next caller who finds no free slot takes back one past its limit, without the
    /// reaper: the sweep runs before the slots are counted.
    #[test]
    fn the_next_caller_takes_back_a_slot_past_its_limit() {
        let rig = Rig::new(ExportLimits::default());
        let (_a, a_dropped) = rig.open(Some("urn:a")).unwrap();
        let (_b, _) = rig.open(Some("urn:b")).unwrap();
        let refused = rig.open(Some("urn:c")).map(|_| ()).unwrap_err();
        match refused {
            Error::RetryAfter { detail, delay } => {
                assert_eq!(delay, Some(Duration::from_secs(60)), "{detail}");
                assert!(detail.contains("try again in 60 s"), "{detail}");
            }
            other => panic!("{other:?}"),
        }
        rig.advance(Duration::from_secs(60));
        let (_c, _) = rig
            .open(Some("urn:c"))
            .expect("a slot past its limit is taken back");
        assert!(a_dropped.load(Ordering::SeqCst));
    }

    /// A reader that reads steadily is still ended at the whole export's limit.
    #[test]
    fn a_steady_reader_is_ended_at_the_total_limit() {
        let rig = Rig::new(ExportLimits {
            total: Duration::from_secs(300),
            ..ExportLimits::default()
        });
        let (mut export, dropped) = rig.open(None).unwrap();
        for _ in 0..5 {
            assert!(read(&mut export).unwrap().is_ok());
            rig.advance(Duration::from_secs(59));
        }
        rig.advance(Duration::from_secs(5));
        let why = ended_by(read(&mut export));
        assert!(
            why.contains("300 s") && why.contains(EXPORT_TOTAL_KEY),
            "{why}"
        );
        assert!(dropped.load(Ordering::SeqCst));
        assert_eq!(rig.exports.reading(), 0);
    }

    /// A reader that comes back past the idle limit before any sweep is ended by its own read.
    #[test]
    fn a_late_read_is_ended_without_a_sweep() {
        let rig = Rig::new(ExportLimits::default());
        let (mut export, dropped) = rig.open(None).unwrap();
        assert!(read(&mut export).unwrap().is_ok());
        rig.advance(Duration::from_secs(61));
        let why = ended_by(read(&mut export));
        assert!(why.contains(EXPORT_IDLE_KEY), "{why}");
        assert!(dropped.load(Ordering::SeqCst));
    }

    /// One caller holds at most `per_caller`; callers the door names no one for are not
    /// counted together, so one of them cannot lock the others out.
    #[test]
    fn one_caller_holds_one_slot_and_unnamed_callers_do_not_share_one() {
        let rig = Rig::new(ExportLimits::default());
        let (_first, _) = rig.open(Some("urn:a")).unwrap();
        match rig.open(Some("urn:a")).map(|_| ()).unwrap_err() {
            Error::RetryAfter { detail, .. } => {
                assert!(detail.contains(EXPORT_PER_CALLER_KEY), "{detail}");
            }
            other => panic!("{other:?}"),
        }
        drop(_first);
        assert_eq!(
            rig.exports.reading(),
            0,
            "a dropped body gives its slot back"
        );
        let (_x, _) = rig.open(None).unwrap();
        let (_y, _) = rig
            .open(None)
            .expect("a second unnamed caller is not the first");
        match rig.open(None).map(|_| ()).unwrap_err() {
            Error::RetryAfter { detail, .. } => {
                assert!(
                    detail.contains("already reading on this server"),
                    "{detail}"
                );
            }
            other => panic!("{other:?}"),
        }
    }

    /// A body read to its end gives its slot back before it is dropped.
    #[test]
    fn a_finished_export_frees_its_slot() {
        let rig = Rig::new(ExportLimits::default());
        let (mut export, dropped) = rig.open(Some("urn:a")).unwrap();
        while let Some(chunk) = read(&mut export) {
            chunk.unwrap();
        }
        assert!(dropped.load(Ordering::SeqCst));
        assert_eq!(rig.exports.reading(), 0);
    }
}
