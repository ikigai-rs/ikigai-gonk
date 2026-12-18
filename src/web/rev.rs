//! `/l/{ledger}/rev`: a ledger's revision token (ledger #4682), the Queue's `data-rev`
//! generalized.
//!
//! ★ **"Has this changed" is this resource; "how the page hears about it" is a poll today.**
//! The ledger page and an item's page poll this small answer, and `web/gonk.js` redraws the
//! page part only when the token differs from the last one it saw, holding the redraw while a
//! person is mid-decision exactly as the Queue does. When push arrives (ledger #4405) the
//! token stays and only the transport changes.
//!
//! ★ **The token renders nothing, and reads nothing** (ledger #5080). It is `{epoch}.{counter}`
//! from [`Revisions`]: a counter in memory per ledger, moved by a root cut listener on the
//! hub whenever the ledger's graph thread is cut, under a random epoch chosen when the process
//! starts. A poll is a map read under one lock, at any size and any poll rate. It used to be
//! the ledger's `count` and its newest-modified item, which cost a listing on the first poll
//! after a write (`docs/design/ledger-revision.md`).
//!
//! Nothing is stored: a restart is a new epoch, so every token reads as changed once.

use async_trait::async_trait;
use ikigai_core::{Description, Endpoint, Error, Invocation, Representation, Result, Verb};
use ikigai_ledger::Ledger;
use serde_json::Value;

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use ikigai_core::{Capability, CutBatch, CutListener, Kernel, ListenSpec};

use super::{arg, binding, fetch, html, readable_ledgers, request, require_read, with, Web, HTML};

/// The resource, bound in [`super::space`] and routed at [`PATH`].
pub const TEMPLATE: &str = "urn:iki:gonk:fragment:rev:ledger:{ledger}";

/// Where the HTTP door routes it.
pub const PATH: &str = "/l/{ledger}/rev";

/// How often a ledger or item page asks, in seconds. Fifteen: a person filing or closing
/// elsewhere sees it on this page within the time it takes to switch windows and look, and an
/// idle ask is two kernel cache hits, so the cadence is bounded by the network, not the store.
pub const POLL_EVERY_SECS: u32 = 15;

/// A ledger's revision token, read from [`Revisions`].
pub struct LedgerRev {
    /// The face, for its [`Web::revisions`] and its hub.
    pub web: Arc<Web>,
}

/// The token: `{epoch}.{counter}` (ledger #5080, option A of `docs/design/ledger-revision.md`).
/// A map read under one lock: no store request and no listing, at any size and poll rate.
pub(crate) fn ledger_rev(web: &Web, ledger: &Ledger) -> String {
    web.revisions.token(&web.hub, ledger)
}

/// Per-ledger revision counters in this process's memory, under a random process epoch
/// (ledger #5080, option A of `docs/design/ledger-revision.md`).
///
/// ★ **What moves a counter.** A root cut listener on the hub ([`Kernel::listen`]) hears
/// every cut of a graph's own thread (`urn:iki:store:graph-written:{encoded graph}`,
/// [`ikigai_store::graph_thread`]) and moves that graph's counter; a cut of the store-wide
/// [`ikigai_store::UPDATE_THREAD`] or [`ikigai_store::LOAD_THREAD`] moves EVERY counter.
/// Every ledger write (a filing, a comment, a label, a claim, a lease renewal) cuts its
/// ledger's graph thread, so each one moves the token. Session summaries go to the
/// `{name}:session` graph and do not. A refused write still cuts, and so still moves it:
/// every error is toward "changed".
///
/// ★ **A drop is "everything changed".** The kernel's listener queue is bounded
/// (`LISTEN_CAPACITY`, 256 in ikigai-core 0.5.17) and counts a cut that finds it full in
/// `CutBatch::dropped` instead of queueing it. A batch with `dropped > 0` moves every
/// counter, so a lag can cost a redraw but never hide a change.
///
/// ★ **Deterministic after a write.** The cut is queued during the write itself, and every
/// read drains the queue under the same lock it reads under, so a poll issued after a write
/// returns always sees it. A background thread also drains between polls, so the queue does
/// not fill on a busy hub that nobody polls; it drains under the same lock.
///
/// ★ **Across a restart** the epoch is new, so every token differs once: an equality client
/// redraws once. Nothing is stored. A second process writing the same store would not be
/// heard; `DurableStore::open` admits one writer process, and that is what this rests on.
pub struct Revisions {
    epoch: u64,
    state: OnceLock<Option<Arc<Listening>>>,
}

struct Listening {
    listener: CutListener,
    counts: Mutex<Counts>,
}

#[derive(Default)]
struct Counts {
    /// Moves on every store-wide cut and every drop; added to every ledger's own count.
    all: u64,
    /// Each graph thread's own cuts, by thread.
    graphs: HashMap<String, u64>,
}

impl Default for Revisions {
    fn default() -> Self {
        Self::new()
    }
}

impl Revisions {
    /// Fresh counters under a new random epoch. The listener starts on the first read.
    pub fn new() -> Self {
        let mut bytes = [0u8; 8];
        // A failing system RNG leaves a clock-derived epoch: still new on every start.
        let epoch = match getrandom::fill(&mut bytes) {
            Ok(()) => u64::from_le_bytes(bytes),
            Err(_) => std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0),
        };
        Revisions {
            epoch,
            state: OnceLock::new(),
        }
    }

    /// This process's epoch, as the tokens print it (16 hex digits).
    pub fn epoch(&self) -> String {
        format!("{:016x}", self.epoch)
    }

    /// Start listening on `hub` now, if not yet. [`Self::token`] does it on the first read;
    /// `main` calls it at start so the first poll's token already counts from then.
    pub fn start(&self, hub: &Kernel) {
        self.listening(hub);
    }

    fn listening(&self, hub: &Kernel) -> Option<&Arc<Listening>> {
        self.state
            .get_or_init(|| {
                let spec = ListenSpec::new()
                    .prefix(GRAPH_THREAD_PREFIX)
                    .exact(ikigai_store::UPDATE_THREAD)
                    .exact(ikigai_store::LOAD_THREAD);
                match hub.listen(spec, &Capability::root()) {
                    Ok(listener) => {
                        let shared = Arc::new(Listening {
                            listener,
                            counts: Mutex::default(),
                        });
                        spawn_drain(Arc::downgrade(&shared));
                        Some(shared)
                    }
                    Err(e) => {
                        eprintln!(
                            "gonk: no cut listener for ledger revisions ({e}): every poll reads as a change"
                        );
                        None
                    }
                }
            })
            .as_ref()
    }

    /// `ledger`'s token: `{epoch}.{counter}`. Without a listener (the kernel refused one), the
    /// counter is a fresh number on every read: every poll is news, never a missed change.
    pub fn token(&self, hub: &Kernel, ledger: &Ledger) -> String {
        let counter = match self.listening(hub) {
            Some(shared) => shared.read(&ikigai_store::graph_thread(&ledger.graph())),
            None => {
                static UNHEARD: AtomicU64 = AtomicU64::new(0);
                UNHEARD.fetch_add(1, Ordering::Relaxed)
            }
        };
        format!("{}.{counter}", self.epoch())
    }
}

impl Listening {
    fn read(&self, thread: &str) -> u64 {
        let mut counts = self.counts.lock().unwrap_or_else(|e| e.into_inner());
        counts.apply(self.listener.drain());
        counts.all + counts.graphs.get(thread).copied().unwrap_or(0)
    }
}

impl Counts {
    fn apply(&mut self, batch: CutBatch) {
        if batch.dropped > 0 {
            // The history is a prefix: whatever came after is unknown, so all of it changed.
            self.all += 1;
        }
        for event in batch.events {
            let thread = event.thread.as_str();
            if thread.starts_with(GRAPH_THREAD_PREFIX) {
                *self.graphs.entry(thread.to_string()).or_insert(0) += 1;
            } else {
                self.all += 1;
            }
        }
    }
}

/// Where each graph's own thread lives in ikigai-store (`graph_thread("")` is the prefix).
const GRAPH_THREAD_PREFIX: &str = "urn:iki:store:graph-written:";

/// Drain `shared`'s queue whenever a cut arrives, under its counts' lock, until the
/// [`Revisions`] that owns it is dropped. Parked between cuts; it wakes on a cut and checks
/// every minute whether its owner is gone.
fn spawn_drain(shared: std::sync::Weak<Listening>) {
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let spawned = std::thread::Builder::new()
        .name("gonk-ledger-rev".to_string())
        .spawn(move || {
            let waker = std::task::Waker::from(Arc::new(Unpark(std::thread::current())));
            let mut cx = std::task::Context::from_waker(&waker);
            loop {
                let Some(listening) = shared.upgrade() else {
                    return;
                };
                {
                    let mut counts = listening.counts.lock().unwrap_or_else(|e| e.into_inner());
                    let mut wait = std::pin::pin!(listening.listener.wait());
                    if let std::task::Poll::Ready(batch) = wait.as_mut().poll(&mut cx) {
                        counts.apply(batch);
                        continue;
                    }
                }
                drop(listening);
                std::thread::park_timeout(std::time::Duration::from_secs(60));
            }
        });
    if let Err(e) = spawned {
        // Reads still drain; only a long quiet spell on a busy hub can then drop, and a drop
        // reads as "everything changed".
        eprintln!("gonk: no ledger revision drain thread ({e}); polls drain the cuts");
    }
}

#[async_trait]
impl Endpoint for LedgerRev {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!(
                "a ledger's revision answers Source, not {:?}",
                inv.request.verb
            )));
        }
        let ledger = Ledger::parse(&binding(inv, "ledger")?)?;
        require_read(inv.capability, &ledger)?;
        let rev = ledger_rev(&self.web, &ledger);
        // The token is digits and a dot; escaped all the same.
        Ok(html(format!(
            "<span class=\"page-rev\" data-rev=\"{}\" data-every=\"{POLL_EVERY_SECS}\" hidden=\"\"></span>",
            ikigai_fn::html::attr(&rev)
        )))
    }

    fn name(&self) -> &str {
        "gonk-fragment-rev"
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("A ledger's revision token")
            .summary(
                "One token for the ledger's whole state, from its count and its newest-modified \
                 item under the viewer's grant, and how often a page should ask. A page redraws \
                 only when it changes.",
            )
            .verb(Verb::Source)
            .requires(ikigai_ledger::CAP_READ)
            .input(arg("ledger", "Which ledger.").binding())
            .output(HTML)
    }
}

// ------------------------------------------------- the ledgers index and the stalled claims

/// The ledgers index's token (`/l`), bound in [`super::space`] and routed at [`INDEX_PATH`].
pub const INDEX_TEMPLATE: &str = "urn:iki:gonk:fragment:rev:ledgers";
/// Where the HTTP door routes it.
pub const INDEX_PATH: &str = "/rev/ledgers";
/// The Dashboard's Stalled claims token, routed at [`STALLED_PATH`].
pub const STALLED_TEMPLATE: &str = "urn:iki:gonk:fragment:rev:stalled";
/// Where the HTTP door routes it.
pub const STALLED_PATH: &str = "/rev/stalled";

/// Every ledger the caller may read, each with its own [`ledger_rev`], joined: the token of
/// `/l` (ledger #4682, stage 3). ★ It is built over `readable_ledgers` under the CALLER's
/// capability, so a reader's token moves only for ledgers it may read, and a ledger gaining or
/// losing a reader (a grant) changes the join itself. A ledger whose token cannot be read just
/// now contributes `name=?`, so the failure and its recovery are each news.
async fn index_rev(inv: &Invocation<'_>, web: &Web) -> String {
    let mut parts = Vec::new();
    for ledger in readable_ledgers(web, inv.capability) {
        parts.push(format!("{}={}", ledger.name(), ledger_rev(web, &ledger)));
    }
    parts.sort();
    parts.join(";")
}

/// The stalled token: the index token, plus every stalled claim this caller may read. A lease
/// running out is NOT a write, so no ledger stamp moves for it; the ledger's own `stalled`
/// read (kernel-cached until the next running lease ends) is what changes, so it is in the
/// token. `ago` is left out: it moves with the clock, not with the claims.
async fn stalled_rev(inv: &Invocation<'_>, web: &Web) -> String {
    let mut out = index_rev(inv, web).await;
    for ledger in readable_ledgers(web, inv.capability) {
        let Ok(read) = request(Verb::Source, &format!("{}stalled", ledger.prefix())) else {
            continue;
        };
        let Ok(bytes) = fetch(inv, with(read, "as", "application/json")).await else {
            continue;
        };
        let Ok(doc) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        for row in crate::dashboard::stalled_rows(&ledger, &doc) {
            out.push_str(&format!(
                "|{}#{}:{}:{}:{}:{}",
                ledger.name(),
                row.number,
                row.holder,
                row.epoch.unwrap_or(-1),
                row.lapsed,
                row.recorded
            ));
        }
    }
    out
}

/// The answer every revision token gives: the token, and how often to ask.
pub(crate) fn token(rev: &str) -> Representation {
    token_html(rev)
}

fn token_html(rev: &str) -> Representation {
    html(format!(
        "<span class=\"page-rev\" data-rev=\"{}\" data-every=\"{POLL_EVERY_SECS}\" hidden=\"\"></span>",
        ikigai_fn::html::attr(rev)
    ))
}

/// Which of the two aggregate tokens an endpoint answers.
#[derive(Clone, Copy)]
pub enum Aggregate {
    /// `/l`.
    Index,
    /// `/dashboard/stalled`.
    Stalled,
}

/// The aggregate token endpoint: the caller's readable ledgers, joined.
pub struct AggregateRev {
    /// The page's own state, for `readable_ledgers`.
    pub web: Arc<Web>,
    /// Which token.
    pub which: Aggregate,
}

#[async_trait]
impl Endpoint for AggregateRev {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!(
                "a revision answers Source, not {:?}",
                inv.request.verb
            )));
        }
        let rev = match self.which {
            Aggregate::Index => index_rev(inv, &self.web).await,
            Aggregate::Stalled => stalled_rev(inv, &self.web).await,
        };
        Ok(token_html(&rev))
    }

    fn name(&self) -> &str {
        match self.which {
            Aggregate::Index => "gonk-fragment-rev-ledgers",
            Aggregate::Stalled => "gonk-fragment-rev-stalled",
        }
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("A revision token over the ledgers this caller may read")
            .summary(
                "One token joining the revision of every ledger the viewer may read (and, for \
                 the stalled claims, each stalled claim), and how often a page should ask. A \
                 page redraws only when it changes.",
            )
            .verb(Verb::Source)
            .output(HTML)
    }
}

// ------------------------------------------------------------------------------ the harness

/// The Harness pages' token (`/harness` and its control, guide, incident, coverage and firing
/// pages), bound in [`super::space`] and routed at [`HARNESS_PATH`].
pub const HARNESS_TEMPLATE: &str = "urn:iki:gonk:fragment:rev:harness";
/// Where the HTTP door routes it.
pub const HARNESS_PATH: &str = "/rev/harness";

/// The Harness pages' token (ledger #4682, group 3): a digest of the very reads those pages are
/// built from, and nothing rendered. ★ Each read goes through the browse family under the
/// CALLER's capability, as [`crate::harness::Harness::load_with`] reads them, so a reader hashes
/// only what it may read:
///
/// - for `root=`, or each readable root in the order the page tries them: its
///   `.gonk/harness/harness.ttl` and its firing segment. Without packs the page stops at the
///   first root with a graph of its own, and so does the token; with packs a root with no graph
///   may still be the one shown, so every readable root is in it;
/// - each bound pack's file;
/// - each pack firing directory's `.log` files, by name, size and modification time (their
///   metadata, never their bytes: an appended firing moves both).
///
/// The graph's read is kernel-cached until its root's watch cuts it; the firing segment is
/// git-ignored, so it is read afresh, as the page reads it. ⚠ Not in it: the repository
/// description a pack's shape is matched against, and the ledgers' session summaries behind the
/// "refused on N items" sentence. Those pages catch up on the next change the token sees, or a
/// reload.
pub(crate) async fn harness_rev(
    inv: &Invocation<'_>,
    web: &Web,
    packs: &crate::packs::Config,
) -> Result<String> {
    use std::hash::{Hash, Hasher};
    let mut digest = std::collections::hash_map::DefaultHasher::new();
    let asked = inv
        .optional_str("root")?
        .map(str::trim)
        .filter(|r| !r.is_empty());
    let roots = match asked {
        // A root this caller may not read is not read: the page refuses it, and the token
        // stays the same.
        Some(root) if !crate::k::reads_root(inv.capability, root) => Vec::new(),
        Some(root) => vec![root.to_string()],
        None => crate::k::readable_roots(web, inv.capability),
    };
    let mut reads = 0usize;
    for root in &roots {
        let own = crate::harness::read_file(inv, root, crate::harness::GRAPH_FILE).await?;
        let segment = crate::harness::read_file(inv, root, crate::harness::FIRINGS_FILE).await?;
        (root, &own, &segment).hash(&mut digest);
        reads += 2;
        if packs.is_empty() && own.is_some() {
            break;
        }
    }
    for source in &packs.packs {
        let bytes = crate::harness::read_file(inv, &source.root, &source.path)
            .await
            .unwrap_or(None);
        (&source.name, &bytes).hash(&mut digest);
        reads += 1;
    }
    for (name, dir) in &packs.firings {
        name.hash(&mut digest);
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut seen: Vec<(String, u64, Option<std::time::SystemTime>)> = entries
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let file = e.file_name().to_str()?.to_string();
                let meta = std::fs::symlink_metadata(e.path()).ok()?;
                (meta.is_file() && file.ends_with(".log"))
                    .then(|| (file, meta.len(), meta.modified().ok()))
            })
            .collect();
        seen.sort();
        seen.hash(&mut digest);
    }
    Ok(format!("{reads}.{:016x}", digest.finish()))
}

/// The Harness pages' token endpoint: a digest of the reads the pages are built from.
pub struct HarnessRev {
    /// The page's own state, for the readable roots.
    pub web: Arc<Web>,
    /// The packs this server binds, as the Harness page reads them.
    pub packs: Arc<crate::packs::Config>,
}

#[async_trait]
impl Endpoint for HarnessRev {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!(
                "a revision answers Source, not {:?}",
                inv.request.verb
            )));
        }
        Ok(token_html(&harness_rev(inv, &self.web, &self.packs).await?))
    }

    fn name(&self) -> &str {
        "gonk-fragment-rev-harness"
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("The Harness pages' revision token")
            .summary(
                "One token over the reads the Harness pages are built from (the repository's \
                 harness graph and firing segment, the packs and their firings), under the \
                 viewer's grant, and how often a page should ask. A page redraws only when it \
                 changes.",
            )
            .verb(Verb::Source)
            .input(
                arg(
                    "root",
                    "The browse root whose harness the page reads, as the page's own `root=`.",
                )
                .optional(),
            )
            .output(HTML)
    }
}

// -------------------------------------------------------------------------------- the views

/// The Views page's token (`/views`), bound in [`super::space`] and routed at [`VIEWS_PATH`].
pub const VIEWS_TEMPLATE: &str = "urn:iki:gonk:fragment:rev:views";
/// Where the HTTP door routes it.
pub const VIEWS_PATH: &str = "/rev/views";

/// The Views page's token (ledger #4682, group 4): the two reads the page is drawn from that can
/// change while it is open, under the CALLER's capability, digested: the views status door
/// (what is in force, how many declarations have bound, the last refusal) and the stored
/// declaration. A save elsewhere moves the declaration at once and the status when the rebuild
/// has bound or refused it, so both are news. A read the caller is refused contributes `-`, so
/// a grant gained or lost is news too. Nothing is rendered.
pub(crate) async fn views_rev(inv: &Invocation<'_>) -> String {
    use std::hash::{Hash, Hasher};
    let mut digest = std::collections::hash_map::DefaultHasher::new();
    for (iri, face) in [
        (crate::views::STATUS, Some("text/plain")),
        (crate::views::DECLARATION, None),
    ] {
        let read = match request(Verb::Source, iri) {
            Ok(read) => match face {
                Some(face) => with(read, "as", face),
                None => read,
            },
            Err(_) => continue,
        };
        match fetch(inv, read).await {
            Ok(bytes) => (iri, Some(bytes)).hash(&mut digest),
            Err(_) => (iri, None::<Vec<u8>>).hash(&mut digest),
        }
    }
    format!("{:016x}", digest.finish())
}

/// The Views page's token endpoint: the status door and the stored declaration, digested.
pub struct ViewsRev;

#[async_trait]
impl Endpoint for ViewsRev {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!(
                "a revision answers Source, not {:?}",
                inv.request.verb
            )));
        }
        Ok(token_html(&views_rev(inv).await))
    }

    fn name(&self) -> &str {
        "gonk-fragment-rev-views"
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("The Views page's revision token")
            .summary(
                "One token over the views status door and the stored declaration, under the \
                 viewer's grant, and how often a page should ask. A page redraws only when it \
                 changes.",
            )
            .verb(Verb::Source)
            .output(HTML)
    }
}

// ------------------------------------------------------------------------------- the browse

/// The browse pages' token (`/browse` and `/browse/{+iri}`), bound in [`super::space`] and
/// routed at [`BROWSE_PATH`].
pub const BROWSE_TEMPLATE: &str = "urn:iki:gonk:fragment:rev:browse";
/// Where the HTTP door routes it.
pub const BROWSE_PATH: &str = "/rev/browse";

/// The browse pages' token (ledger #4682, group 5), answered from the root watch's epochs
/// ([`crate::watch::Epochs`]) with no read at all:
///
/// - with `root=` (a page under `/browse/urn:repo:{root}:…`): `{root}={epoch}`. The epoch rises
///   whenever the watch cuts the root's narrow thread (what a listing or a file read can see)
///   and after every browse write naming the root (an annotation), so it moves for everything
///   such a page shows; it also moves for a change elsewhere in the same root, and the page
///   then finds its part unchanged and redraws nothing (`web/gonk.js` compares).
///   A root this caller may not read answers `-`, the same as a server with no watch;
/// - without (`/browse`, the roots this caller may read): their names, joined, so a root
///   mounted or unmounted while gonk runs, or a grant gained or lost, is news.
pub(crate) fn browse_rev(inv: &Invocation<'_>, web: &Web) -> Result<String> {
    let asked = inv
        .optional_str("root")?
        .map(str::trim)
        .filter(|r| !r.is_empty());
    Ok(match asked {
        Some(root) if crate::k::reads_root(inv.capability, root) => {
            let epoch = web.epochs.as_ref().and_then(|e| e.stamp(root));
            match epoch {
                Some(n) => format!("{root}={n}"),
                None => format!("{root}=-"),
            }
        }
        Some(_) => "-".to_string(),
        None => crate::k::readable_roots(web, inv.capability).join(";"),
    })
}

/// The browse pages' token endpoint: the root watch's epoch, or the readable roots' names.
pub struct BrowseRev {
    /// The page's own state: the roots and the watch's epochs.
    pub web: Arc<Web>,
}

#[async_trait]
impl Endpoint for BrowseRev {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!(
                "a revision answers Source, not {:?}",
                inv.request.verb
            )));
        }
        Ok(token_html(&browse_rev(inv, &self.web)?))
    }

    fn name(&self) -> &str {
        "gonk-fragment-rev-browse"
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("The browse pages' revision token")
            .summary(
                "With a root, that root's watch epoch (it rises when a file a listing can see \
                 changes, or an annotation is written); without, the names of the roots the \
                 viewer may read. And how often a page should ask. A page redraws only when it \
                 changes.",
            )
            .verb(Verb::Source)
            .input(
                arg(
                    "root",
                    "The browse root the page shows, `urn:repo:{root}:…`.",
                )
                .optional(),
            )
            .output(HTML)
    }
}

#[cfg(test)]
mod revision_tests {
    use super::*;

    fn event_batch(hub: &Kernel, threads: &[&str]) -> CutBatch {
        let listener = hub
            .listen(
                ListenSpec::new().prefix("urn:").capacity(1),
                &Capability::root(),
            )
            .unwrap();
        for thread in threads {
            hub.cut(*thread);
        }
        listener.drain()
    }

    /// ★ Ledger #5080: a listener that dropped cuts (its bounded queue was full) moves EVERY
    /// counter, a ledger it never heard of included: a lag is "everything changed".
    #[test]
    fn a_dropped_cut_moves_every_counter() {
        let hub = Kernel::new(Arc::new(ikigai_core::EndpointSpace::new()));
        let a = ikigai_store::graph_thread("urn:g:a");
        let b = ikigai_store::graph_thread("urn:g:b");
        // A queue of one, three cuts: one heard, two dropped.
        let batch = event_batch(&hub, &[&a, &b, &b]);
        assert_eq!(batch.events.len(), 1);
        assert_eq!(batch.dropped, 2);
        let mut counts = Counts::default();
        counts.apply(batch);
        let read = |c: &Counts, t: &str| c.all + c.graphs.get(t).copied().unwrap_or(0);
        assert_eq!(read(&counts, &a), 2, "its own cut, and the drop");
        assert_eq!(read(&counts, &b), 1, "the drop alone moves it");
        assert_eq!(read(&counts, "urn:iki:store:graph-written:never"), 1);
    }

    #[test]
    fn a_graph_cut_moves_its_own_counter_and_a_store_wide_cut_moves_all() {
        let hub = Kernel::new(Arc::new(ikigai_core::EndpointSpace::new()));
        let a = ikigai_store::graph_thread("urn:g:a");
        let mut counts = Counts::default();
        let listener = hub
            .listen(ListenSpec::new().prefix("urn:"), &Capability::root())
            .unwrap();
        hub.cut(a.as_str());
        counts.apply(listener.drain());
        assert_eq!((counts.all, counts.graphs.get(&a).copied()), (0, Some(1)));
        hub.cut(ikigai_store::LOAD_THREAD);
        counts.apply(listener.drain());
        assert_eq!(counts.all, 1);
    }
}
