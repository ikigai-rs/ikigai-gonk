//! **ikigai-gonk** — a standalone work-ledger server, as a library the binary and its tests
//! share.
//!
//! [`compose`] builds the one kernel this process serves: `ikigai-store`'s durable dataset,
//! `ikigai-ledger`'s named ledgers beside it and — when roots are configured —
//! `ikigai-browse`'s repository family over the SAME dataset, with that family's explanation
//! and review layers when a peer serving `urn:llm:*` is mounted in front of them
//! ([`mount`]), behind a Meta renderer and a clock. The
//! binary opens the store, calls [`compose`], and puts the result behind three doors
//! ([`doors`]); `tests/conformance.rs` walks the same function rather than a re-creation of
//! it, because the composition is the only thing in this crate that is its own to get wrong.
//!
//! # Decision of record: gonk HOLDS the store
//!
//! RocksDB permits one writer per directory, and `ikigai-store` refuses a second open even
//! inside one process. So one process on a machine owns `~/.ikigai/store`, and on a machine
//! that runs gonk that process is gonk: every other ikigai process reaches the data by
//! mounting gonk's socket —
//!
//! ```toml
//! mount = "prefer urn:iki:store:=/Users/you/.ikigai/gonk.sock"
//! mount = "prefer urn:iki:ledger:=/Users/you/.ikigai/gonk.sock"
//! ```
//!
//! — never by opening the dataset. A mount claims one prefix, so the ledger takes its own
//! line.
//!
//! # ⚠ This library is internal
//!
//! The crate publishes a binary. What it versions is the set of resource names and the
//! doors behind the socket and ports; every Rust item here exists for `main` and the tests,
//! and changes with the composition without a deprecation.

#![forbid(unsafe_code)]

mod file_cache;
mod findings_pages;

pub mod access;
pub mod activity;
pub mod admit;
pub mod agents;
pub mod backfill;
pub mod backup;
pub mod batch;
pub mod bridge;
pub mod browse;
pub mod budget;
pub mod checkout;
pub mod config;
pub mod constraint;
pub mod dashboard;
pub mod decision;
pub mod dispatch;
pub mod display;
pub mod doors;
pub mod egress;
pub mod face;
pub mod face_frame;
pub mod feeds_join;
pub mod file_iris;
pub mod file_items;
pub mod findings;
pub mod findings_summary;
pub mod git_env;
pub mod git_object;
pub mod github;
pub mod grants;
pub mod harness;
pub mod headroom;
pub mod history;
pub mod holders;
pub mod identity;
mod inbound;
pub mod inquiry;
pub mod instance;
pub mod k;
pub mod kata;
pub mod keys;
pub mod lapse;
pub mod layer;
pub mod layer_kinds;
pub mod layers_view;
pub mod lenses;
pub mod logfile;
pub mod mirror;
pub mod mount;
pub mod nl;
pub mod onboard;
pub mod onboard_init;
pub mod operator;
pub mod packs;
pub mod page_assets;
pub mod participants;
pub mod person_claims;
pub mod practices;
pub mod projects;
pub mod queue;
pub mod quic;
pub mod refresh;
pub mod refusal;
pub mod render;
pub mod resolution;
pub mod roborev;
pub mod roots;
pub mod rows;
pub mod rules;
pub mod schedule;
pub mod script;
pub mod secret;
pub mod sensor;
pub mod shadow;
pub mod sparql;
pub mod stack;
pub mod system;
pub mod taker;
pub mod text_index;
pub mod toolbox;
pub mod trigger;
pub mod ui_retry;
pub mod upgrade;
pub mod verdict;
pub mod views;
pub mod views_page;
pub mod walk;
pub mod watch;
pub mod web;
pub mod workspace_page;
pub mod workspace_store;

use std::sync::Arc;

use ikigai_core::{Fallback, Kernel, Space, SystemClock};
use ikigai_store::DurableStore;
use ikigai_vocab::TurtleRenderer;

/// A caller's byte budget for one run, without a grant: core's default,
/// [`ikigai_core::DEFAULT_STREAM_MEMORY`] (64 MiB). Unchanged by ledger #3715.
pub const STREAM_MEMORY_BASE: u64 = ikigai_core::DEFAULT_STREAM_MEMORY;

/// The most bytes one run may buffer, for root and for a grant
/// `urn:cap:stream:memory:<bytes>`: **1 GiB, the restore bound** (`backup::RESTORE_MAX_BYTES`).
/// A restore has `urn:decompress:gzip` expand the whole archive into the run, so the run's
/// ceiling has to hold every archive a backup can write (ledger
/// [#3715](http://localhost:1062/l/default/item/3715)). Without it the ceiling was core's
/// default, 64 MiB, and every backup past 64 MiB of N-Quads was refused by its own restore.
/// `src/backup.rs` asserts at compile time that this is at least the restore bound.
pub const STREAM_MEMORY_CEILING: u64 = 1024 * 1024 * 1024;

/// `kernel` with gonk's byte budget: [`STREAM_MEMORY_BASE`] for a caller,
/// [`STREAM_MEMORY_CEILING`] for root and the most a grant can raise it to. Every kernel gonk
/// serves a door from, and the hub, is built through this.
pub fn with_stream_budget(kernel: Kernel) -> Kernel {
    kernel.with_stream_memory(STREAM_MEMORY_BASE, STREAM_MEMORY_CEILING)
}

/// The store's directory, made owner-only (`0700`) before the store opens it (ledger
/// [#2801](http://localhost:1062/l/default/item/2801)).
///
/// The dataset is every ledger and every collaborator's layer notes; RocksDB creates its
/// directory and files under the process umask, which on most machines leaves them readable
/// by every local account. The backup already writes its archives `0600` in a `0700`
/// directory; the live dataset it copies is held to the same. Directories this creates are
/// `0700` from the moment they exist, and the store's own directory is narrowed if it was
/// there already: the files in it keep their modes, and no one else can reach them.
///
/// # Errors
///
/// When the directory cannot be created or its mode cannot be set.
pub fn private_store_dir(path: &std::path::Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// The identities gonk's own spaces claim — what `urn:kernel:topology` names their nodes by
/// and what a hit through one reports as `Resolved::answered_by` (core 0.1.78, ledger
/// [#546](http://localhost:1060/l/default/item/546)).
///
/// ★ **A name is a claim: same name ⇒ same doors.** Core partitions its cache on the
/// answering space's identity, so two spaces named alike must hold the same doors, and one
/// space named consistently shares one entry however often the process rebuilds it. Every
/// name here is claimed by exactly one composition site, and each holds the doors its
/// module binds and no others — which is why the IRIs live in one place rather than beside
/// each `EndpointSpace::new()`: a second site reusing one by hand would be making the claim
/// for a different set of doors.
///
/// The IRIs follow the process's own convention (`urn:iki:gonk:…`, as `urn:iki:gonk:render`
/// and `urn:iki:gonk:backup` do) under a `space:` segment, so a node in the topology cannot
/// be mistaken for a resource: `urn:iki:gonk:space:hub` is the arrangement,
/// `urn:iki:gonk:render` is a door in it.
pub mod spaces {
    use ikigai_core::Iri;

    /// The hub — the [`Fallback`](ikigai_core::Fallback) [`compose_with`](super::compose_with)
    /// builds, and therefore what every door forwards to. The socket and QUIC doors' kernels
    /// have this as their root (through [`doors::HubSpace`](crate::doors::HubSpace), which
    /// forwards the name rather than claiming one of its own); the HTTP door has it as the
    /// second layer of [`HTTP_DOOR`].
    pub const HUB: &str = "urn:iki:gonk:space:hub";
    /// The HTTP door's root: `Fallback([PAGES, HUB])`. A name neither binds is the kernel's
    /// own `Unresolved`, which `ikigai-web` answers `404` (see [`doors::http_kernel`](crate::doors::http_kernel)).
    pub const HTTP_DOOR: &str = "urn:iki:gonk:space:door:http";
    /// gonk's HTML face ([`web::space`](crate::web::space)) — bound only in the HTTP door.
    pub const PAGES: &str = "urn:iki:gonk:space:pages";
    /// The page renderer's chunk transform ([`render::space`](crate::render::space)).
    pub const RENDER: &str = "urn:iki:gonk:space:render";
    /// Private acknowledged dispatcher views ([`dispatch::space`](crate::dispatch::space)).
    pub const DISPATCH: &str = "urn:iki:gonk:space:dispatch";
    /// The backup family ([`backup::space`](crate::backup::space)).
    pub const BACKUP: &str = "urn:iki:gonk:space:backup";
    /// The `urn:sparql:*` query face over the store ([`sparql::space`](crate::sparql::space)).
    pub const SPARQL: &str = "urn:iki:gonk:space:sparql";
    /// The repository browse family AS GONK COMPOSES IT — `ikigai-browse`'s doors with
    /// this server's cacheable overlay in front ([`browse::cached_reads`](crate::browse::cached_reads)).
    pub const BROWSE: &str = "urn:iki:gonk:space:browse";
    /// A browse root's git history as weekly series ([`history::space`](crate::history::space),
    /// ledger [#1631](http://localhost:1062/l/default/item/1631)) — bound beside the browse
    /// family, over the same roots.
    pub const HISTORY: &str = "urn:iki:gonk:space:history";
    /// A browse root's repository on GitHub and each view's page there
    /// ([`github::space`](crate::github::space), ledger
    /// [#1907](http://localhost:1062/l/default/item/1907)) — bound beside the browse family,
    /// over the same roots.
    pub const GITHUB: &str = "urn:iki:gonk:space:github";
    /// The views' declaration and check resources ([`views::Views::space`](crate::views::Views::space),
    /// ledger [#2006](http://localhost:1062/l/default/item/2006)). Not the views themselves:
    /// those are core's dynamic space, `urn:iki:space:dynamic:views`, last in the hub.
    pub const VIEWS: &str = "urn:iki:gonk:space:views";
    /// The onboarding controller's resources ([`onboard::Onboard::space`](crate::onboard::Onboard::space),
    /// ledger [#2009](http://localhost:1062/l/default/item/2009)), bound only when a
    /// `gonk.onboard` line configures it.
    pub const ONBOARD: &str = "urn:iki:gonk:space:onboard";
    /// The live browse roots ([`roots::LiveRoots::space`](crate::roots::LiveRoots::space),
    /// ledger [#2154](http://localhost:1062/l/default/item/2154)): the set in force and the
    /// owner's door onto `config.toml`'s lines.
    pub const ROOTS: &str = "urn:iki:gonk:space:roots";

    /// One of the constants above as an [`Iri`].
    pub fn iri(name: &str) -> Iri {
        Iri::parse(name).expect("a constant space IRI")
    }
}

/// The kernel this process serves — the **hub**, and the only kernel with a cache.
///
/// Store first, ledger second, behind a [`Fallback`]: the order `ikigai-ledger`'s own tests
/// and README compose in. The two grammars do not overlap, so the order decides nothing
/// today; agreeing with the crate that is bound is one fewer difference to reason about.
///
/// Three things are not optional here, and each fails silently rather than loudly:
///
/// - **How the store was OPENED, which this function cannot see and does not decide.**
///   `DurableStore::open` keeps the handle inside `ikigai-store` and every read is
///   cacheable under its write threads. When the handle must leave — the browse
///   composition below — `main` opens with `open_shared_declaring` and names the graphs
///   the sharer may write, and the store answers freshness per read from that promise.
///   Either way this function takes the store as it was handed over and wraps nothing:
///   there is exactly one place that decides what is fresh, and it is not here.
/// - **A clock.** The ledger stamps every item, comment and tombstone, and refuses to write
///   on a kernel that cannot say when.
/// - **The Meta renderer.** A client mounting gonk reads each endpoint's contract through
///   `Verb::Meta as=application/json`; without a renderer that answer degrades to an
///   anonymous row and named arguments stop routing, with no error anywhere.
pub fn compose(store: DurableStore) -> Kernel {
    compose_with(store, None, Vec::new(), Vec::new(), None, None, None)
}

/// [`compose`], plus the repository browse family when this server is configured for one.
///
/// `browse` is [`crate::browse::wire`]'s space — the family over the SAME dataset, with
/// gonk's cacheable overlay in front. It arrives with `ikigai-repo`'s facades, which are
/// bound **only** alongside it: browse's pull-request rows resolve `urn:repo:pr:*` through
/// the kernel, and without a browse face those facades would be process execution served
/// behind three doors for nothing.
///
/// `mounted` is [`crate::mount::space`] per configured peer — composed IN FRONT of
/// everything local, claiming exactly its prefix. It is what makes `urn:llm:{provider}:ask`
/// resolve, and therefore what the explanation families derive through; a gonk with no mount
/// binds none of them ([`crate::config::Settings::explains`]).
///
/// ★ **The store space is never wrapped FOR FRESHNESS, whichever way the store was opened.**
/// (Two overlays are in front of it, and neither decides freshness: one observes its writes
/// for the header badge, and one refuses a SPARQL text past [`sparql::admit`]'s bound before
/// the store parses it — see the body.) A shared
/// store used to make every `ikigai-store` read `Expiry::Always` — which propagates into
/// every ledger read — and this server recovered the scoped reads from outside, in a
/// `freshness` module that re-declared four IRIs it had transcribed by hand. `ikigai-store`
/// 0.2.4 takes the promise directly (`open_shared_declaring`, on the line in `main` where the
/// handle is handed out) and answers freshness per read, so the wrapper is gone and there is
/// ONE place that says what is fresh. Two would be the hazard, not the belt and braces: the
/// day this server gives browse a named graph of its own ([`crate::browse::Graph`]), a
/// wrapper here would go on declaring a graph the sharer writes as cacheable, silently.
///
/// `backups` is [`crate::backup::space`]'s family — `urn:iki:gonk:backup`, its status, its
/// archives and `urn:iki:gonk:restore` — together with the compression module they reach
/// gzip through. Bound TOGETHER, and only together, because `urn:compress:*` is linked for
/// them: a restore expands an archive by resolving `urn:decompress:gzip`, and the scripts
/// archive is gzipped by resolving `urn:compress:gzip`, through this kernel. (The store archive
/// is streamed into the same encoder since ledger #1699, and a test pins that its bytes are what
/// `urn:compress:gzip` writes.) A gonk composed without them serves exactly the catalog it served
/// before.
///
/// ⚠ **The timer's control plane is NOT bound, and that is a security decision rather than
/// an omission.** `ikigai-time` is linked and the backup job runs in a [`JobRegistry`]
/// ([`crate::backup::Backups`]) — but `urn:time:schedule` fires an ARBITRARY target under
/// the registry's own capability, so binding it would put "have this server issue any
/// request as itself" behind every door this binary opens. The target set is fixed at
/// startup by `main`, not chosen at call time by a caller.
///
/// [`JobRegistry`]: ikigai_time::JobRegistry
/// (continued) `trigger` is [`crate::trigger::space`]'s three — the review queue
/// (`urn:space:{name}`), the pass in front of it (`urn:iki:gonk:review:pass`) and the depth
/// behind it (`urn:iki:gonk:review:depth`) — bound only when a `gonk.review.space` line
/// configured one, the same switch shape as a mount.
///
/// ⚠ **Binding the queue is still not arming the trigger**, and composing it never was:
/// arming happens in `main`, after this function, and takes `gonk.review.arm = true` plus a
/// `gonk.review.grant` that `grants.json` can honor ([`crate::trigger::arm`]). What changed
/// on 2026-09-20 is that arming became safe rather than possible: `ikigai-browse` 0.5.0 made
/// a review pass produce PENDING findings and stop declaring `urn:cap:annotate`, so a
/// headless reviewer **cannot publish** — Brian's rule, *"Nothing gets published to Gonk
/// except by the human"*, is arithmetic now. See [`crate::trigger`] and ledger
/// [#466](http://localhost:1060/l/default/item/466).
///
/// `scripts` is [`crate::script::Scripts`]' family — `urn:script:*`, the plan doors and the
/// validator they compose (ledger [#939](http://localhost:1060/l/default/item/939)). `main`
/// always passes one; `None` is the composition every test before it pinned. The caller
/// [attaches](crate::script::Scripts::attach) the hub afterwards, so a publish re-describes
/// the catalog.
///
/// `nl` is [`crate::nl::Nl`]'s family — `urn:nl:*` and the vocabulary its grounding states
/// (ledger [#1138](http://localhost:1060/l/default/item/1138)). `main` always passes one;
/// `None` is the composition every test before it pinned.
pub fn compose_with(
    store: DurableStore,
    browse: Option<Arc<crate::browse::CachedReads>>,
    mounted: Vec<Arc<dyn Space>>,
    trigger: Vec<Arc<dyn Space>>,
    backups: Option<crate::backup::Backups>,
    scripts: Option<&crate::script::Scripts>,
    nl: Option<&crate::nl::Nl>,
) -> Kernel {
    compose_serving(store, browse, mounted, trigger, backups, scripts, nl, None)
}

/// [`compose_with`], plus the named views ([`crate::views`], ledger
/// [#2006](http://localhost:1062/l/default/item/2006)) when `views` is given — what `main`
/// builds. `None` is [`compose_with`] exactly.
///
/// ★ **The views space is the LAST member of the hub**, after every space this function binds,
/// so by precedence a view can never shadow a name gonk already serves: a name an earlier
/// member answers never reaches it. Its declaration and check resources sit beside the
/// scripts, where their `urn:iki:gonk:views:` names overlap nothing. The caller starts the
/// rebuild afterwards ([`crate::views::Views::start`]), as it attaches the scripts.
#[allow(clippy::too_many_arguments)] // One per optional family, as `compose_with`'s seven are.
pub fn compose_serving(
    store: DurableStore,
    browse: Option<Arc<crate::browse::CachedReads>>,
    mounted: Vec<Arc<dyn Space>>,
    trigger: Vec<Arc<dyn Space>>,
    backups: Option<crate::backup::Backups>,
    scripts: Option<&crate::script::Scripts>,
    nl: Option<&crate::nl::Nl>,
    views: Option<&crate::views::Views>,
) -> Kernel {
    compose_serving_with_space(store, browse, mounted, trigger, backups, scripts, nl, views).0
}

/// [`compose_serving`], retaining the exact shared root used by the kernel.
/// This lets conformance compare endpoint body methods without a forwarding kernel.
#[allow(clippy::too_many_arguments)]
pub fn compose_serving_with_space(
    store: DurableStore,
    browse: Option<Arc<crate::browse::CachedReads>>,
    mounted: Vec<Arc<dyn Space>>,
    trigger: Vec<Arc<dyn Space>>,
    backups: Option<crate::backup::Backups>,
    scripts: Option<&crate::script::Scripts>,
    nl: Option<&crate::nl::Nl>,
    views: Option<&crate::views::Views>,
) -> (Kernel, Arc<dyn Space>) {
    compose_serving_with_lifecycles(
        store,
        browse,
        mounted,
        trigger,
        backups,
        scripts,
        nl,
        views,
        ikigai_ledger::lifecycle::Lifecycles::default(),
    )
}

/// [`compose_serving_with_space`] with the host's validated per-ledger lifecycles.
#[allow(clippy::too_many_arguments)]
pub fn compose_serving_with_lifecycles(
    store: DurableStore,
    browse: Option<Arc<crate::browse::CachedReads>>,
    mounted: Vec<Arc<dyn Space>>,
    trigger: Vec<Arc<dyn Space>>,
    backups: Option<crate::backup::Backups>,
    scripts: Option<&crate::script::Scripts>,
    nl: Option<&crate::nl::Nl>,
    views: Option<&crate::views::Views>,
    lifecycles: ikigai_ledger::lifecycle::Lifecycles,
) -> (Kernel, Arc<dyn Space>) {
    compose_serving_with_ledger_routes(
        store,
        browse,
        mounted,
        trigger,
        backups,
        scripts,
        nl,
        views,
        lifecycles,
        &std::collections::BTreeMap::new(),
    )
}

/// [`compose_serving_with_lifecycles`] with each ledger's lapse label too (ledger #3717,
/// `gonk.ledger.lapse.label`, [`crate::lapse::labels`]): passed to
/// `ikigai_ledger::SpaceConfig::lapse_label`, so the lapse Sink labels the item whose lapse it
/// records. An empty map, the default, routes nothing.
#[allow(clippy::too_many_arguments)]
pub fn compose_serving_with_ledger_routes(
    store: DurableStore,
    browse: Option<Arc<crate::browse::CachedReads>>,
    mounted: Vec<Arc<dyn Space>>,
    trigger: Vec<Arc<dyn Space>>,
    backups: Option<crate::backup::Backups>,
    scripts: Option<&crate::script::Scripts>,
    nl: Option<&crate::nl::Nl>,
    views: Option<&crate::views::Views>,
    lifecycles: ikigai_ledger::lifecycle::Lifecycles,
    lapse_labels: &std::collections::BTreeMap<String, String>,
) -> (Kernel, Arc<dyn Space>) {
    compose_serving_with_cache(
        store,
        browse,
        mounted,
        trigger,
        backups,
        scripts,
        nl,
        views,
        lifecycles,
        lapse_labels,
        None,
    )
}

/// Compose the serving hub with a validated cache policy, leaving door caches unchanged.
#[allow(clippy::too_many_arguments)] // `compose_serving_with_space`'s families, plus the cache policy.
pub fn compose_serving_with_cache(
    store: DurableStore,
    browse: Option<Arc<crate::browse::CachedReads>>,
    mounted: Vec<Arc<dyn Space>>,
    trigger: Vec<Arc<dyn Space>>,
    backups: Option<crate::backup::Backups>,
    scripts: Option<&crate::script::Scripts>,
    nl: Option<&crate::nl::Nl>,
    views: Option<&crate::views::Views>,
    lifecycles: ikigai_ledger::lifecycle::Lifecycles,
    lapse_labels: &std::collections::BTreeMap<String, String>,
    cache_policy: Option<Arc<dyn ikigai_core::cache::CachePolicy>>,
) -> (Kernel, Arc<dyn Space>) {
    compose_serving_with_shadow(
        store,
        browse,
        mounted,
        trigger,
        backups,
        scripts,
        nl,
        views,
        lifecycles,
        lapse_labels,
        cache_policy,
        false,
    )
}

/// [`compose_serving_with_cache`], with core's consulted-prefix shadow on in the hub when
/// `prefix_shadow` is true (`gonk.kernel.prefix_shadow`, ledger #4986, [`crate::shadow`]): the
/// kernel every door issues into, built with `Kernel::with_prefix_shadow(true)` before it serves
/// anything, the verdict adoption below included. `false` builds exactly the hub
/// [`compose_serving_with_cache`] builds. A measurement only: no lookup, store or answer changes.
#[allow(clippy::too_many_arguments)] // `compose_serving_with_cache`'s, plus the shadow switch.
pub fn compose_serving_with_shadow(
    store: DurableStore,
    browse: Option<Arc<crate::browse::CachedReads>>,
    mounted: Vec<Arc<dyn Space>>,
    trigger: Vec<Arc<dyn Space>>,
    backups: Option<crate::backup::Backups>,
    scripts: Option<&crate::script::Scripts>,
    nl: Option<&crate::nl::Nl>,
    views: Option<&crate::views::Views>,
    lifecycles: ikigai_ledger::lifecycle::Lifecycles,
    lapse_labels: &std::collections::BTreeMap<String, String>,
    cache_policy: Option<Arc<dyn ikigai_core::cache::CachePolicy>>,
    prefix_shadow: bool,
) -> (Kernel, Arc<dyn Space>) {
    // ★ Bounded before anything parses caller SPARQL (ledger #915): a query nested or chained
    // deep enough overflows the parser's or the evaluator's stack, and that ABORTS the
    // process. In the hub, so it holds for every door: nesting at every depth, length for a
    // caller's own text only, at depth 0 (ledger #965, `crate::sparql::bounded`).
    let store = crate::sparql::bounded(
        Arc::new(ikigai_store::space(store)),
        crate::sparql::STORE_RULES,
    );
    // ★ Observed, not wrapped for freshness: a write through the store that can reach
    // browse's graph touches the header badge's epochs after it runs (ledger #667,
    // [`crate::browse::CachedReads::observe_store_writes`]). Every answer is the store's own.
    let store = match &browse {
        Some(browse) => browse.observe_store_writes(store),
        None => store,
    };
    // The mounts go FIRST — an override forwards its prefix unchanged, and precedence is
    // half of what makes it an override. Nothing local is shadowed by that: a `gonk.mount`
    // line that overlaps a prefix this server serves is refused at startup
    // (`crate::mount::OWN_PREFIXES`, ledger #3553).
    let mut spaces: Vec<Arc<dyn Space>> = mounted;
    spaces.push(store);
    // ★ Ledger #775 step 3: every claim's KIND is stamped from the door's principal
    // ([`crate::admit::claim_kind`]) — a passkey is a person, anything else a machine — never
    // from the caller. Sound because every door OVERWRITES `principal` before the hub sees it.
    // ★ And who may CLAIM an author (ledger #2836): `crate::participants` names the graph that
    // enrolls a delegate or an import principal. The committer itself is the ledger's to stamp,
    // from the capability's principal.
    // Each ledger's lapse label (ledger #3717), checked by `crate::lapse::labels` at start.
    let ledger_config = lapse_labels.iter().fold(
        ikigai_ledger::SpaceConfig::default()
            .claim_kind(crate::admit::claim_kind())
            .lifecycles(lifecycles)
            .participants(crate::participants::GRAPH),
        |config, (ledger, label)| config.lapse_label(ledger, label),
    );
    spaces.push(Arc::new(ikigai_ledger::space_with(ledger_config)));
    // ★ The page renderer's chunk resource (`urn:iki:gonk:render`, ledger #519) lives HERE
    // and not in the HTTP door's page space, because the hub holds the one cache in the
    // process (`crate::doors`): a chunk is a pure, cacheable function of its document, and
    // a cache the door kernels do not have would make it a transform that recomputes every
    // poll. It is the one `gonk-` id the socket and QUIC doors serve — a render of the
    // caller's own bytes, gated by nothing because it reads nothing.
    spaces.push(Arc::new(render::space()));
    // ★ `urn:sparql:*` (ledger #836): the query face clients already speak, as a mapping onto
    // the store's graph-scoped forms with the caller's readable graphs as the default dataset
    // (`crate::sparql`). Bound with the store, always — it reaches nothing the store's own
    // scoped doors do not, and it is what lets `web.mount` prefer this socket.
    spaces.push(Arc::new(sparql::space()));
    // Aliases are a deployment-wide authority with grants of their own, beside the ledgers
    // (`crate::grants::alias_grants`).
    spaces.push(Arc::new(ikigai_ledger::alias::space()));
    // ★ Scripts as resources (ledger #939, [`crate::script`]): `urn:script:*`, the plan doors
    // a plan script reaches and the validator they compose — every door reaches the first two,
    // and none reaches the validator (`crate::doors`). After the store, the ledger and
    // `urn:sparql:*`, whose grammars none of them overlaps.
    if let Some(scripts) = scripts {
        spaces.extend(scripts.spaces());
    }
    // ★ Natural language to a draft query (ledger #1138, [`crate::nl`]): `urn:nl:*` and
    // `urn:ikigai:vocab`, after the scripts it saves drafts through. No grammar here overlaps
    // another, so the order decides nothing.
    if let Some(nl) = nl {
        spaces.extend(nl.spaces());
    }
    if let Some(views) = views {
        spaces.push(Arc::new(views.space()));
    }
    // The root to read the verdict set through, kept before the family is moved in.
    let verdict_root = browse.as_ref().and_then(|b| b.first_root());
    if let Some(browse) = browse {
        // ★ The git-history series (ledger #1631, [`crate::history`]) ride with the family
        // whose roots, authority and `state` probe they compose over.
        if let Some(history) = browse.history() {
            spaces.push(history);
        }
        // ★ And "On GitHub" (ledger #1907, [`crate::github`]), which composes over the same
        // `state` probe under the same authority.
        if let Some(objects) = browse.git_objects() {
            spaces.push(objects);
        }
        if let Some(github) = browse.github() {
            spaces.push(github);
        }
        // The dev-tooling facades, confined to the browse roots (ledger #1712). Read before the
        // family is moved in.
        let repo = browse.repo();
        spaces.push(browse as Arc<dyn Space>);
        spaces.extend(repo);
    }
    // Production supplies this family with a private durable sidecar. Embedded kernels
    // get an in-memory cursor store unless their host supplied the family already.
    let has_dispatch = trigger.iter().any(|space| {
        space.entries().is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry.pattern == "urn:iki:gonk:dispatch:{ledger}:item:{id}")
        })
    });
    spaces.extend(trigger);
    if !has_dispatch {
        spaces.push(Arc::new(
            dispatch::space(None).expect("in-memory dispatcher cursors"),
        ));
    }
    if let Some(backups) = backups {
        spaces.push(Arc::new(backup::space(backups)));
        spaces.push(Arc::new(ikigai_compress::space()));
    }
    // ★ LAST, always (ledger #2006): the views can only answer what nothing above answers.
    if let Some(views) = views {
        spaces.push(views.dynamic());
    }
    // Named, so `urn:kernel:topology` renders the hub as `urn:iki:gonk:space:hub` from every
    // door (the door kernels forward this name) and a hit reports it as `answered_by` when
    // no space inside claims one — today none of the linked crates' spaces do.
    let hub = Fallback::new(spaces).named(self::spaces::iri(self::spaces::HUB));
    let space: Arc<dyn Space> = Arc::new(hub);
    // ★ The byte budget's ceiling is the restore bound (ledger #3715).
    let kernel = Kernel::with_meta_renderer(Arc::clone(&space), Arc::new(TurtleRenderer))
        .with_clock(Arc::new(SystemClock));
    let kernel = with_stream_budget(match cache_policy {
        Some(policy) => kernel.with_cache_policy(policy),
        None => kernel,
    });
    // `false` leaves the kernel exactly as core builds it by default: no shadow table at all.
    let kernel = kernel.with_prefix_shadow(prefix_shadow);
    // ★ The judge's verdict words, adopted from the browse family this hub composes (ledger
    // #702 item 1): the Queue orders, folds and hides by them, and spells none of them. An
    // error here is not swallowed so much as deferred — `main` adopts again at start and
    // stops on it, naming the browse floor; a hub that adopted nothing orders nothing.
    if let Some(root) = verdict_root {
        let _ = crate::verdict::adopt(&kernel, &root);
    }
    (kernel, space)
}
