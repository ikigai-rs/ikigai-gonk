//! The three doors onto the one kernel, and what each hands a caller.
//!
//! | door | transport | who can reach it | capability |
//! |---|---|---|---|
//! | HTTP | `ikigai-web`, loopback TCP | any local process | [`http_cap`]: the configured ledgers' narrow READ tokens (never write, ledger #1687), and the run and read of PUBLIC scripts ([`crate::script::ANONYMOUS`]), for an anonymous loopback caller, plus the grant of a signed-in passkey; the reads of the door's public files (each `gonk.face` directory and the toolbox build, [`HttpDoor::public`], ledger #3202) for both, from any peer; nothing for a non-loopback peer with no session; refused at the edge, before `OPTIONS`, `?description` or dispatch — `421 Misdirected Request` for a foreign `Host`, `403` for a cross-site write or a read another page LOADS ([`http_admit`]); only the read half of all that for a read another page NAVIGATES to ([`page_of`], ledger #880). And a NAME in the authority — the signed-in passkey's stable IRI, minted into the capability as `urn:cap:principal:<iri>` by [`http_cap`] (ledger #1077), and still stamped on every write as `principal` by [`http_principal`] |
//! | socket | `ikigai-ipc`, `0600` Unix socket, peer UID checked | this user only | root — the owner, who can read the dataset's files anyway — or whatever an owner process narrowed itself to (`cap seal`, `ikigai mcp --grant`), which the transport passes through. One admission rule: a narrowed capability may not write a ledger graph raw without the operator's raw grant ([`crate::admit::raw_write_refusal`], ledger #899) |
//! | QUIC | `ikigai-quic`, mutual TLS | a certificate this server trusts | the grant that certificate's fingerprint maps to in `clients.json`; refused when it maps to none. And a NAME in the authority — `urn:iki:host:gonk:client:<fingerprint>` (`urn:iki:gonk:client:<fingerprint>` before 2026-10-10, still recognized; ledger #1183), minted into the session capability ([`crate::quic::authority`], ledger #1077), which core's clamp keeps whatever capability the client carries: a write naming no `author` is attributed to it, and one naming another identity is refused ([`crate::admit`]) |
//!
//! # ★ One cache for the whole process
//!
//! `ikigai_ipc::serve` and `ikigai_quic::serve_with` each take a [`Kernel`] **by value**, and
//! a kernel owns its cache and its golden threads. Three kernels over one store would be
//! three caches, and a write through one door cuts threads in that kernel only — so the
//! other two would go on serving the read they cached before it, indefinitely, with nothing
//! wrong in any log.
//!
//! So there is one kernel, the **hub** ([`crate::compose`]), shared as `Arc<Kernel>`. Every
//! door gets a kernel whose space FORWARDS to the hub ([`HubSpace`]) under a cache policy that
//! admits nothing ([`NoCache`]). Every read and every write passes through the hub's cache
//! and the hub's threads, whichever door it came in by.
//!
//! The HTTP door's kernel ([`http_kernel`]) is the same shape with one more space in front of
//! the hub: gonk's own pages ([`crate::web`]). Its pages never cache — they are cheap to
//! render and a cached page is exactly the second cache this design exists to avoid — and
//! every ledger read a page makes is a hub read.
//!
//! ⚠ **Why not `ikigai_resolve::RemoteSpace` over the hub**, which is the mount machinery
//! and would have been the obvious reuse: its forwarding endpoint calls the synchronous
//! `Resolver::issue_as`, and `impl Resolver for Kernel` implements that with
//! `futures::executor::block_on`. The socket door already runs each call inside
//! `ikigai_resolve::issue_traced_as`'s own `block_on`, and futures' executor panics when
//! entered twice on one thread. [`HubSpace`] awaits the hub instead.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use async_trait::async_trait;
use ikigai_core::{
    Bindings, Body, BodyIssue, CachePolicy, Capability, Description, Endpoint, EndpointSpace,
    EntryFacts, Expiry, Fallback, Invocation, Iri, Kernel, Representation, Request, Resolution,
    Resolved, Result, Scope, Space, SpaceEntry, SpaceKind, SystemClock, Topology, Verb,
};
use ikigai_log::WaitTally;
use ikigai_vocab::TurtleRenderer;
use ikigai_web::{
    AdmitFn, CapFn, EdgeConfig, EndpointHeader, HttpRequest, PrincipalFn, ReadRedirect, Refusal,
    Route, RouteTable, SecurityHeaders,
};

use crate::access::AccessLog;
use crate::identity::{self, Passkeys};
use crate::spaces;

/// A space whose every binding is the hub's: it resolves what the hub binds, describes it
/// with the hub's own description, enumerates the hub's catalog, and forwards invocation to
/// the hub under the caller's capability.
///
/// # Identity and structure: the hub's, forwarded
///
/// This space claims no name of its own. It holds exactly the doors the hub's root space
/// holds — that is its whole definition — so under core's rule (*same name ⇒ same doors*)
/// the honest identity is the root's ([`crate::spaces::HUB`]), and the honest structure is
/// the root's tree: `urn:kernel:topology` from the socket or QUIC door renders the same
/// `ik:Fallback` under the same IRI the hub renders for itself, rather than an
/// `ik:OpaqueSpace` standing where the arrangement actually continues. An overlay that
/// encloses one space forwards, as [`Arc<dyn Space>`] does; the kernel boundary this space
/// crosses changes which cache answers and which capability check runs first, and neither
/// is structure.
///
/// ⚠ A [`Kernel`] hands out no root space, so both are read off the arrangement resource
/// ([`Kernel::topology`]): for the empty chain that is one `ik:Chain` node whose single
/// layer is the root (`hub_root`). The identity is read ONCE, at construction — a space's
/// structure is fixed once composed, and `id` is consulted on every hit.
pub struct HubSpace {
    hub: Arc<Kernel>,
    /// The hub's root space's own identity, read once.
    id: Option<Iri>,
    /// Whether answers leave this process over a WIRE (the socket and QUIC doors), where
    /// [`for_the_wire`] decides what a mounting client may cache.
    wire: bool,
    /// Whether this door names no principal, so a `principal` argument a caller sent must
    /// not reach the hub ([`HubSpace::naming_nobody`]).
    nobody: bool,
    /// HTTP may resolve saved ledger-page views from its own root.
    page_views: bool,
}

impl HubSpace {
    /// Forward to `hub`, handing answers back as the hub made them — for the HTTP door, whose
    /// transport turns an expiry into `Cache-Control` and an `ETag` a browser revalidates.
    pub fn new(hub: Arc<Kernel>) -> Self {
        let id = hub_root(&hub).id;
        HubSpace {
            hub,
            id,
            wire: false,
            nobody: false,
            page_views: false,
        }
    }

    /// Forward to `hub` for a door whose answers cross a wire to another KERNEL — the socket
    /// and QUIC doors. Every answer passes through [`for_the_wire`].
    pub fn over_wire(hub: Arc<Kernel>) -> Self {
        HubSpace {
            wire: true,
            ..HubSpace::new(hub)
        }
    }

    /// For a door that names no principal — the owner's socket: every request reaches the hub
    /// WITHOUT a `principal` argument, whatever the caller sent (ledger #775).
    ///
    /// ★ The other two doors OVERWRITE `principal` (the transports stamp it after removing
    /// a caller's), and the hub relies on that: the ledger's claim kind is stamped from it
    /// ([`crate::admit::claim_kind`]), so a passkey-shaped principal makes a claim a
    /// PERSON's. Nothing stamps one on the socket, so a value there would be the caller's own
    /// choice — and the socket's claims are a machine's (Brian, 2026-10-09).
    pub fn naming_nobody(self) -> Self {
        HubSpace {
            nobody: true,
            ..self
        }
    }
}

/// The hub's ROOT space's topology: what [`Kernel::topology`] answers, with the chain
/// unwrapped. The empty chain has exactly one layer, the root; any other shape is not one
/// this function is asked about, and it says nothing rather than guess.
fn hub_root(hub: &Kernel) -> Topology {
    let mut layers = hub.topology().children.into_iter();
    match (layers.next(), layers.next()) {
        (Some(root), None) => root,
        _ => Topology::opaque(None),
    }
}

/// The prefixes the hub binds and no door serves: `urn:shacl:`, linked as the plan doors'
/// validator (ledger #939, [`crate::script`]).
///
/// ★ **Why not served.** It is the plan doors' validator, not a service: they send it only the
/// vocabulary's own shapes and a plan the script library has bounded, as sub-requests inside
/// the hub, which never pass a door. Since ledger #1176 the installed binary links
/// ikigai-shacl without rudof, so it validates with the subset validator, which recurses over
/// neither graph and refuses every construct outside its subset. The rule stays anyway: a
/// caller's shapes are not the vocabulary's, and a build that compiles rudof (the test suite
/// does, through a dev-dependency) has a validator that walks a self-following shape one call
/// per link of the DATA, so a deep enough chain overflows its thread and aborts the process
/// that holds the store.
///
/// ```
/// use ikigai_gonk::doors::not_served;
/// assert!(not_served("urn:shacl:validate"));
/// assert!(!not_served("urn:plan:validate"));
/// assert!(!not_served("urn:script:catalog"));
/// ```
pub fn not_served(target: &str) -> bool {
    NOT_SERVED.iter().any(|prefix| target.starts_with(prefix))
}

const NOT_SERVED: [&str; 1] = ["urn:shacl:"];

impl Space for HubSpace {
    fn resolve(&self, request: &Request, scope: &Scope) -> Resolution {
        if self.page_views {
            let page_view = resolve_page_view(&self.hub, request, scope);
            if !matches!(page_view, Resolution::Miss) {
                return page_view;
            }
        }
        // ★ What the hub binds for its own sub-requests and serves to no caller (ledger #939):
        // a miss at every door, exactly as if it were not linked.
        if not_served(request.target.as_str()) {
            return Resolution::Miss;
        }
        // A miss when the hub binds nothing here, so the door reports the kernel's own
        // "no endpoint" rather than a forwarding endpoint that fails on invoke.
        match self.hub.describe(&request.target) {
            // The constructor, not a literal: `Resolved` gains public fields (0.1.64 added
            // `canonical`, 0.1.78 adds `answered_by`), and a literal is E0063 at each one.
            // Nothing is rewritten here — no `.with_canonical` — because the hub
            // canonicalizes, caches and cuts under its own names.
            Some(description) => {
                let resolved = Resolved::new(
                    Arc::new(Forward {
                        hub: Arc::clone(&self.hub),
                        description,
                        target: (request.verb != Verb::Meta).then(|| request.target.clone()),
                        wire: self.wire,
                        nobody: self.nobody,
                    }),
                    Bindings::new(),
                );
                // Answered by the hub, under the hub's name: which space INSIDE the hub
                // answers is decided on the hub's own issue path, out of sight of this one.
                Resolution::Hit(match &self.id {
                    Some(id) => resolved.with_answered_by(id.clone()),
                    None => resolved,
                })
            }
            None => Resolution::Miss,
        }
    }

    fn entries(&self) -> Option<Vec<SpaceEntry>> {
        // The hub's catalog, minus the hub's own `urn:kernel:*` operations: the door kernel
        // answers those itself, and listing both would name every one twice.
        self.hub.entries().map(|entries| {
            entries
                .into_iter()
                .filter(|entry| {
                    !entry.pattern.starts_with("urn:kernel:") && !not_served(&entry.pattern)
                })
                .collect()
        })
    }

    fn id(&self) -> Option<Iri> {
        self.id.clone()
    }

    fn topology(&self) -> Topology {
        // The root's tree, not a node enclosing it — see the type's doc. It already omits
        // `urn:kernel:*`, as `entries` does: the kernel's operations are composed in front of
        // the root for description only, and are no part of the root's structure.
        hub_root(&self.hub)
    }
}

/// The endpoint a [`HubSpace`] resolves to.
struct Forward {
    hub: Arc<Kernel>,
    target: Option<Iri>,
    description: Description,
    /// [`HubSpace::over_wire`]'s flag, carried to the one place an answer passes.
    wire: bool,
    /// [`HubSpace::naming_nobody`]'s flag.
    nobody: bool,
}

impl Forward {
    /// The request the hub is issued: the door's, with the CALLER's capability unchanged (the
    /// door kernel has already checked the declared floor against the same description, and
    /// the hub checks it again along with everything the endpoint enforces inside).
    ///
    /// ★ The one rewrite: an ANONYMOUS HTTP caller's SPARQL is stamped with the door's time
    /// budget (ledger #964/#979, [`crate::budget`]). Here because every request any door
    /// sends the hub passes through this line, and only those: the hub's own sub-requests
    /// (the ledger's queries) never do, so they are never stamped.
    fn request(&self, inv: &Invocation<'_>) -> Request {
        let mut request =
            crate::budget::stamp(inv.request.clone(), &self.description.id, inv.capability);
        // ★ And `urn:plan:eval` binds every further argument to a parameter of the plan, and
        // refuses one the plan does not declare, while no plan may declare `principal`
        // ([`ikigai_script::plan::RESERVED_PARAMETERS`]): the QUIC door's stamp refused every plan
        // (ledger #2896). A plan's steps run under the capability, which names who it is for.
        if self.nobody || self.description.id == crate::script::PLAN_EVAL_ID {
            request.args.remove(crate::admit::PRINCIPAL_ARG);
        }
        // The transports' own arguments (`received`, `client`, `principal`, `content-type`) pass
        // through to a script untouched: `ikigai-script` 0.3.0 ignores them on a run
        // (`ikigai_script::TRANSPORT_ARGUMENTS`, ledger #1173) and refuses a parameter declared
        // by one of their names, so nothing here strips them (ledger #1196). Who a run is for
        // is the CAPABILITY's principal, which the door minted.
        request
    }
}

#[async_trait]
impl Endpoint for Forward {
    /// A store refusal's sentence names gonk's `config.toml` keys, not the store's Rust setters
    /// ([`crate::budget::error_in_gonk_keys`], ledger #5079): every door's answer passes here.
    ///
    /// ★ Issued TRACED when the door line this request writes takes a `wait=` (ledger #4721,
    /// #4729): a [`WaitTally`] collects the `wait` notes the store's evaluations make inside the
    /// hub, and its sum goes to the line's tally ([`crate::access::add_wait`]), answered or
    /// refused. With no tally open (the access log off) the hub is issued as before.
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        let request = self.request(inv);
        let answer = if crate::access::tallying() {
            let tally = Arc::new(WaitTally::new());
            let answer = self
                .hub
                .issue_traced(request, inv.capability, Arc::clone(&tally) as _)
                .await;
            crate::access::add_wait(tally.waited_ms());
            answer.map_err(crate::budget::error_in_gonk_keys)?
        } else {
            self.hub
                .issue(request, inv.capability)
                .await
                .map_err(crate::budget::error_in_gonk_keys)?
        };
        Ok(if self.wire {
            for_the_wire(answer)
        } else {
            answer
        })
    }

    /// The hub's answer as its endpoint produced it (ledger #2730): a body the door can
    /// stream (the backup archive's download, a file) reaches the door as that body, rather
    /// than being collected by the hub under its default stream budget first.
    async fn invoke_body(&self, inv: &Invocation<'_>) -> Result<Representation<Body>> {
        let request = self.request(inv);
        let answer = if crate::access::tallying() {
            let tally = Arc::new(WaitTally::new());
            let answer = self
                .hub
                .issue_body_with(
                    request,
                    inv.capability,
                    BodyIssue::new().traced(Arc::clone(&tally) as _),
                )
                .await;
            crate::access::add_wait(tally.waited_ms());
            answer.map_err(crate::budget::error_in_gonk_keys)?
        } else {
            self.hub
                .issue_body(request, inv.capability)
                .await
                .map_err(crate::budget::error_in_gonk_keys)?
        };
        Ok(if self.wire {
            for_the_wire(answer)
        } else {
            answer
        })
    }

    fn forwards(&self) -> Option<ikigai_core::Forward> {
        // Leave references and attached bodies to the hub's target contract. In particular,
        // the anonymous budget stamp must run before a caller's budget reference is read.
        // Meta already holds the hub's projected description. Do not project it again
        // through this door's own root, where the same target is this adapter again.
        self.target
            .as_ref()
            .map(|target| ikigai_core::Forward::new(self.description.id.clone(), target.clone()))
    }

    fn name(&self) -> &str {
        &self.description.id
    }

    fn describe(&self) -> Description {
        self.description.clone()
    }
}

/// An answer as a MOUNTING client may hold it: uncacheable whenever its freshness rests on a
/// golden thread, because the thread cannot go with it.
///
/// A representation's threads are kernel-local — `#[serde(skip)]` in core, with no reply
/// variant on the wire that carries them (ledger [#92](http://localhost:1060/l/default/item/92))
/// — while its expiry DOES cross. So a cacheable answer arrives at the client cacheable with an
/// EMPTY thread set: nothing there can ever cut it, and a long-lived client (`ikigai mcp`, the
/// daemon, `ikigai serve`, `ikigai-web`) serves the first answer it got until it restarts. Every
/// config-home `mount` line that names this server's socket builds exactly that client. Since
/// core 0.1.73 every cacheable `Source`/`Exists` answer carries at least its own target's
/// thread, so in practice nothing that leaves by the socket or QUIC door is cacheable at the
/// far end.
///
/// ★ **The hub still caches.** This rewrites what crosses the wire and nothing in the hub: the
/// hub's entry keeps its expiry and its threads, and a write or a watcher cut still reaches
/// it. What a mounted read costs is one round trip to a hub cache hit — never a recompute, and
/// never a stale answer. Measured before the change on plasma (2026-10-07): a watched
/// `urn:repo:{root}:tree` read through a `prefer` mount of the socket came back `[cached]` and
/// went on listing the tree as it was after a file was added under the root.
///
/// When the wire carries threads, this is the line to delete.
///
/// ```
/// use ikigai_core::{Expiry, ReprType, Representation};
/// use ikigai_gonk::doors::for_the_wire;
///
/// let watched = Representation::new(ReprType::new("text/plain"), "a\tfile\t1\n")
///     .cacheable()
///     .depends_on("urn:iki:gonk:browse:root:demo");
/// assert_eq!(for_the_wire(watched).expiry, Expiry::Always);
///
/// let live = Representation::new(ReprType::new("text/plain"), "now");
/// assert_eq!(for_the_wire(live).expiry, Expiry::Always);
///
/// // Cacheable and resting on nothing — no thread to lose, so nothing to correct.
/// let pure = Representation::new(ReprType::new("text/plain"), "42").cacheable();
/// assert_eq!(for_the_wire(pure).expiry, Expiry::Never);
/// ```
pub fn for_the_wire<B>(answer: Representation<B>) -> Representation<B> {
    if answer.threads().is_empty() {
        answer
    } else {
        answer.with_expiry(Expiry::Always)
    }
}

/// A cache policy that stores nothing — for the door kernels, whose caches could never be
/// invalidated (the hub is where writes cut threads).
pub struct NoCache;

impl CachePolicy for NoCache {
    fn admit(&self, _candidate: &EntryFacts<'_>) -> bool {
        false
    }

    fn victim(&self, _resident: &[EntryFacts<'_>]) -> Option<usize> {
        None
    }
}

/// The socket door's kernel, for a transport that takes one by value: a [`HubSpace`] over
/// `hub`, a Meta renderer (a mounting client reads contracts through this kernel's JSON Meta
/// face), [`NoCache`], and the socket's one admission rule ([`door_kernel_with`]).
pub fn door_kernel(hub: Arc<Kernel>) -> Kernel {
    door_kernel_with(hub, None)
}

/// [`door_kernel`], writing one access line per request when `access` is given — what `main`
/// builds for the socket door ([`crate::access`]).
///
/// The socket's caller is the owner, so its admission ([`crate::admit::Admitting`] for
/// [`crate::access::Door::Socket`]) runs ONE rule: a raw store write to a ledger graph is
/// refused unless the capability is root or carries the operator's raw grant for that graph
/// ([`crate::admit::raw_write_refusal`]). The owner at root passes it, so migrations and
/// repairs run as before; an owner process that NARROWED itself to a ledger grant (`cap seal`,
/// `ikigai mcp --grant` mounted here) is held to it exactly as a network door holds a client
/// (ledger [#899](http://localhost:1060/l/default/item/899)). Nothing else is refused here:
/// no refusal markers and no author rules, because the socket names no principal.
pub fn door_kernel_with(hub: Arc<Kernel>, access: Option<AccessLog>) -> Kernel {
    door_kernel_with_space(hub, access).0
}

/// [`door_kernel_with`], retaining the exact shared root for direct body conformance probes.
pub fn door_kernel_with_space(
    hub: Arc<Kernel>,
    access: Option<AccessLog>,
) -> (Kernel, Arc<dyn Space>) {
    over_with_space(
        Arc::new(HubSpace::over_wire(hub).naming_nobody()),
        Some(crate::access::Door::Socket),
        None,
        access,
    )
}

/// The QUIC door's kernel: [`door_kernel_with`] behind [`crate::admit::Admitting`], so a
/// write naming another identity as its `author` is refused before it runs (ledger #864, R4),
/// and every call that arrives is held to the client's authority as `layout`'s `clients.json`
/// and `grants.json` read NOW, not as they read when it connected (ledger
/// [#1710](http://localhost:1062/l/default/item/1710); [`crate::admit`], rule 5).
pub fn quic_kernel_with(
    hub: Arc<Kernel>,
    access: Option<AccessLog>,
    layout: crate::quic::Layout,
) -> Kernel {
    over(
        Arc::new(HubSpace::over_wire(hub)),
        Some(crate::access::Door::Quic),
        Some(layout),
        access,
    )
}

/// The kernel every door gets: a Meta renderer, the system clock, [`NoCache`], the door's
/// admission ([`crate::admit::Admitting`]; at the socket, the raw-write rule alone), and the
/// access log over that when one is on — outside the admission, so a refusal is a line too. Both are
/// overlays with no identity of their own, so the arrangement at `urn:kernel:topology` is the
/// same either way.
fn over(
    space: Arc<dyn Space>,
    door: Option<crate::access::Door>,
    grants: Option<crate::quic::Layout>,
    access: Option<AccessLog>,
) -> Kernel {
    over_with_space(space, door, grants, access).0
}

fn over_with_space(
    space: Arc<dyn Space>,
    door: Option<crate::access::Door>,
    grants: Option<crate::quic::Layout>,
    access: Option<AccessLog>,
) -> (Kernel, Arc<dyn Space>) {
    let space = match door {
        Some(door) => {
            Arc::new(crate::admit::Admitting::new(space, door).rechecking(grants)) as Arc<dyn Space>
        }
        None => space,
    };
    let space = match &access {
        Some(log) => Arc::new(log.over(space)) as Arc<dyn Space>,
        None => space,
    };
    // The hub's byte budget at every door too (ledger #3715): a root restore through the
    // socket expands its archive under this kernel's run.
    let kernel = crate::with_stream_budget(
        Kernel::with_meta_renderer(Arc::clone(&space), Arc::new(TurtleRenderer))
            .with_clock(Arc::new(SystemClock))
            .with_cache_policy(Arc::new(NoCache)),
    );
    // This kernel's capability floor refuses before dispatch, where the overlay above never
    // sees it: its denial trace writes that request's line, with `needs=` (ledger #3830,
    // `crate::access::AccessLog::refusals`).
    if let Some(log) = &access {
        kernel.set_tracer(log.refusals());
    }
    (kernel, space)
}

/// The HTTP door's kernel: gonk's pages ([`crate::web::space`]) in front of the hub — still
/// storing nothing, still one cache in the process.
///
/// # A name nothing binds is the library's 404
///
/// This chain used to end in a third space, `doors::NotFound`, that "resolved" every name to an
/// endpoint answering a typed `NotFound`. It existed only to route around `ikigai-web`'s status
/// mapping, which answered the kernel's `Unresolved` with `500` — so `GET /favicon.ico` read
/// `500 no endpoint resolved for urn:favicon.ico`. `ikigai-web` has mapped `Unresolved` to
/// `404` since ikigai-cli PR #333 (0.1.22), so the catch-all was a workaround for a defect this
/// binary no longer links, and it is gone (ledger
/// [#3](http://localhost:1060/l/default/item/3)). What it bought and cost, both stated:
///
/// - the status is the same `404`, now the LIBRARY's decision, and
///   `tests/web.rs::a_browser_gets_html_pages_and_a_readable_404` pins that it stays one;
/// - the body is the kernel's own sentence (`no endpoint resolved for urn:…`) rather than a
///   gonk-written pointer to `/` and `/iki/ledger/items` — both are plain text, because the
///   library writes every error response as plain text;
/// - the arrangement at `urn:kernel:topology` is two layers, not three. The catch-all
///   rendered as an `ik:Limit` over the empty family, which is what the end of a `Fallback`
///   already is to resolution: a name no layer binds is refused.
pub fn http_kernel(hub: Arc<Kernel>, pages: EndpointSpace) -> Kernel {
    http_kernel_with(hub, pages, None)
}

/// [`http_kernel`], writing one access line per request when `access` is given.
pub fn http_kernel_with(
    hub: Arc<Kernel>,
    pages: EndpointSpace,
    access: Option<AccessLog>,
) -> Kernel {
    http_kernel_serving(hub, pages, Vec::new(), access)
}

/// [`http_kernel_with`], with `faces` bound between gonk's pages and the hub: the HTML faces
/// this door serves and no other door does. Today that is the RDF Toolbox when
/// `gonk.toolbox.dist` is set ([`crate::toolbox::Toolbox::spaces`], ledger
/// [#1933](http://localhost:1062/l/default/item/1933)), and nothing otherwise, which is
/// [`http_kernel_with`] exactly.
///
/// In front of the hub, so a name a face binds is never the hub's to answer; behind the pages,
/// whose `urn:iki:gonk:` names no face claims. What a face reads through this kernel reaches the
/// hub as every page read does, under the caller's capability.
pub fn http_kernel_serving(
    hub: Arc<Kernel>,
    pages: EndpointSpace,
    faces: Vec<Arc<dyn Space>>,
    access: Option<AccessLog>,
) -> Kernel {
    http_kernel_serving_with_space(hub, pages, faces, access).0
}

/// [`http_kernel_serving`], retaining the exact shared root for direct body conformance probes.
pub fn http_kernel_serving_with_space(
    hub: Arc<Kernel>,
    pages: EndpointSpace,
    faces: Vec<Arc<dyn Space>>,
    access: Option<AccessLog>,
) -> (Kernel, Arc<dyn Space>) {
    // The shared UI artifacts (ledger #2834) answer this door only: the pages link them, and the
    // hub and the other doors have no page to link them from. Only the ones gonk's pages use
    // ([`UiShared`]).
    let mut layers: Vec<Arc<dyn Space>> =
        vec![Arc::new(pages), Arc::new(UiShared(ikigai_ui::space()))];
    layers.extend(faces);
    // The workspace page (ledger #4577): ikigai-ui's `Pages` family and what it draws with,
    // inside a level whose only public names are the routed ones (`workspace_page::DOOR`).
    layers.extend(crate::workspace_page::spaces());
    let mut forwarding = HubSpace::new(hub);
    forwarding.page_views = true;
    layers.push(Arc::new(forwarding));
    let space = Fallback::new(layers).named(spaces::iri(spaces::HTTP_DOOR));
    over_with_space(
        Arc::new(space),
        Some(crate::access::Door::Http),
        None,
        access,
    )
}

/// The ikigai-ui resources this door serves, by endpoint name: the ones gonk's pages link
/// (`/static/shell.js`, `/static/tokens.css`, htmx) or draw (the theme chooser, its templates and
/// palettes). `tests/conformance.rs::the_http_door_adds_exactly_its_pages` pins the set.
pub const UI_SERVED: [&str; 8] = [
    "ui-chooser",
    "ui-htmx",
    "ui-shell-js",
    "ui-template-shell",
    "ui-template-tokens",
    "ui-tokens-css",
    "ui-palette",
    "ui-theme-chooser",
];

/// `ikigai_ui::space()` narrowed to [`UI_SERVED`]. ★ ikigai-ui 0.5.1 (ledger #3811) binds 58 more
/// resources in the same space (screens, lenses, forms, and the `outline`, `sexpr` and `lisp`
/// compilers). This door maps a path to any name it can resolve, so binding the space whole would
/// have opened all of them to every caller of the HTTP door, anonymous ones included, in a pin
/// taken for the shell's retry. gonk's pages use none of them; anything else misses here and
/// falls through to the next layer, as it did under 0.5.0. Its entries and its topology (what
/// `urn:kernel:topology` reports of the door) list the same names, and nothing it does not serve.
struct UiShared(EndpointSpace);

impl Space for UiShared {
    fn resolve(&self, request: &Request, scope: &Scope) -> Resolution {
        match self.0.resolve(request, scope) {
            Resolution::Hit(hit) if UI_SERVED.contains(&hit.endpoint.name()) => {
                Resolution::Hit(hit)
            }
            _ => Resolution::Miss,
        }
    }

    fn entries(&self) -> Option<Vec<SpaceEntry>> {
        let entries = self.0.entries()?;
        Some(
            entries
                .into_iter()
                .filter(|entry| UI_SERVED.contains(&entry.endpoint.as_str()))
                .collect(),
        )
    }

    fn id(&self) -> Option<Iri> {
        self.0.id()
    }

    fn topology(&self) -> Topology {
        let mut topology = self.0.topology();
        if let SpaceKind::EndpointSpace { doors } = &mut topology.kind {
            doors.retain(|door| UI_SERVED.contains(&door.endpoint.as_str()));
        }
        topology
    }
}

/// Resolve the live named views from the HTTP root too, where page targets live.
/// Core performs the rewrite, fixed-argument checks and contract projection. The door
/// caches nothing; each resolution uses the arrangement currently in force in the hub.
fn resolve_page_view(hub: &Kernel, request: &Request, scope: &Scope) -> Resolution {
    if !request
        .target
        .as_str()
        .starts_with(crate::views::VIEW_PREFIX)
    {
        return Resolution::Miss;
    }
    let Some(topology) = crate::views::in_force(hub) else {
        return Resolution::Miss;
    };
    let ikigai_core::SpaceKind::Alias { rules, max_hops } = topology.kind else {
        return Resolution::Miss;
    };
    let mut table = ikigai_core::AliasTable::new().with_max_hops(max_hops);
    for rule in rules {
        // HTTP adds only page views; other views retain the hub's resolution and cache.
        if !crate::views_page::saved_filter(&rule) {
            continue;
        }
        let Ok(next) = table.with_rule(rule) else {
            return Resolution::Miss;
        };
        table = next;
    }
    ikigai_core::Alias::new(Arc::new(table), Arc::new(EndpointSpace::new())).resolve(request, scope)
}

/// Whether `ip` is loopback, counting an IPv4-mapped IPv6 loopback (`::ffff:127.0.0.1`) —
/// the form a dual-stack listener reports an IPv4 client in.
pub fn is_loopback(ip: IpAddr) -> bool {
    ip.to_canonical().is_loopback()
}

/// What the HTTP door's capability is computed from.
#[derive(Clone)]
pub struct HttpDoor {
    /// What an ANONYMOUS loopback caller holds: READ on the ledgers in `gonk.http.ledger`
    /// ([`crate::grants::anonymous_http_grants`]; write too until ledger #1687).
    pub anonymous: Vec<String>,
    /// The read tokens for the door's PUBLIC files — every `gonk.face` directory
    /// ([`crate::face::Face::grants`]) and the toolbox build ([`crate::toolbox::Toolbox::grants`])
    /// — which the anonymous loopback caller AND every live passkey session hold, wherever its
    /// peer is (ledger [#3202](http://localhost:1062/l/default/item/3202)). Computed by gonk,
    /// never copied into a grant by hand. Only `urn:cap:fs:read:` on those files: what a face's
    /// page then fetches is judged under the caller's own grant. Empty for none.
    pub public: Vec<String>,
    /// The address the door is bound to, its port resolved (never the `0` a config may ask
    /// for), which the `Host` and `Origin` checks require: the loopback names, and this
    /// address's own IP, each with this port ([`http_refusal`], ledger
    /// [#1045](http://localhost:1060/l/default/item/1045)).
    pub bind: SocketAddr,
    /// The passkey sessions, when passkeys are on.
    pub passkeys: Option<Arc<Passkeys>>,
    /// The SPARQL time budget an ANONYMOUS caller's evaluations run under, in milliseconds
    /// (`gonk.http.anonymous_sparql_budget_ms`, default
    /// [`crate::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS`]): [`http_scopes`] marks a request
    /// that carries no live passkey session with it, and the hub's front door stamps it
    /// ([`crate::budget`]).
    pub anonymous_sparql_budget_ms: u64,
    /// The public origin this listener serves behind a TLS proxy (`gonk.http.public_origin`,
    /// ledger [#4367](http://localhost:1062/l/default/item/4367)), or `None` for the local
    /// listener. ★ Proxied traffic is told apart by the PORT it arrives on — this door is the
    /// second loopback listener only the proxy points at — never by its `Host` header: every
    /// peer behind a loopback proxy is loopback, so here nobody is anonymous-but-trusted. A
    /// caller holds only what its signed-in person holds; `Host` must be the origin's host, a
    /// write's `Origin` the origin, and a passkey signs in only if it was registered there.
    pub public_origin: Option<identity::Site>,
    /// The workspace store the page space binds (`<data home>/workspaces`, ledger #3960), the
    /// same one [`crate::web::Web::workspaces`] holds, or `None` when none is bound. The door
    /// asks it one thing: whether a person who can no longer write has saved anything, and so
    /// keeps the read of their own partition (`http_proven_identity`, ledger #4768).
    pub workspaces: Option<crate::workspace_store::Versions>,
}

/// The HTTP door's capability: a function of the REQUEST, not a constant.
///
/// ```text
/// Host not this server's loopback name?        → REFUSED  (DNS rebinding)
/// a write from another origin or site?         → REFUSED  (cross-site request forgery)
/// a read another page LOADS?                   → REFUSED  (ledger #880)
/// otherwise  (loopback peer ? anonymous : ∅)  ∪  (a live passkey session ? its grant : ∅)
///            ∪  (loopback peer or a live session ? the public files' reads : ∅) (ledger #3202),
///            and only its READ half when another page NAVIGATED here (ledger #880)
/// ```
///
/// ★ **REFUSED, not nothing** (ledger #864, R2, and PENDING item 2). Through 0.1.x both
/// browser checks computed an EMPTY capability, and an empty capability is still offered
/// every action that requires nothing — gonk's pages and the passkey ceremonies among them —
/// so a cross-site page could fill the passkey challenge table and lock sign-in out. A
/// refusal is a marker scope ([`crate::admit::REFUSED_FOREIGN_HOST`],
/// [`crate::admit::REFUSED_CROSS_SITE`]) that the door's admission overlay
/// ([`crate::admit::Admitting`]) answers with `Denied` — a `403` — before anything runs. Since
/// ledger #879 the edge refuses the same requests even earlier ([`http_admit`], one decision in
/// [`http_refusal`]), so on the served door the marker is a second line, not the first — and
/// the edge answers a foreign `Host` `421`, not `403` ([`refusal_status`], ledger #2).
///
/// ★ **An anonymous caller is strictly weaker than any identity**, because an identity's
/// capability is the anonymous one PLUS its grant, and `ikigai-gonk passkey invite` refuses a
/// grant that adds nothing. And the identity half reads the SAME `grants.json` the QUIC door
/// reads, through the same fail-closed [`crate::quic::scopes_for_grant`].
///
/// ⚠ **The two browser checks are new with the HTML face, and they close a hole the first arc
/// had.** A door that grants writes to whatever reaches loopback also grants them to any web
/// page open in a browser on the machine: a page on any site can send a form-encoded `POST`
/// to `http://127.0.0.1:1062/iki/ledger/append` without a preflight. A browser always labels
/// such a write with `Origin` (and `Sec-Fetch-Site`), which a local non-browser process —
/// `curl`, a script — does not send, so refusing a foreign one costs those callers nothing.
/// And a rebinding attack reaches loopback under a foreign `Host`, which is refused on every
/// method, reads included.
///
/// ★ **And the signed-in passkey's NAME is minted into it** ([`http_principal_of`], as core
/// 0.1.93's `urn:cap:principal:<iri>`; ledger [#1077](http://localhost:1060/l/default/item/1077)),
/// so every endpoint the request reaches, at every depth, can read who it serves from the
/// capability ([`crate::admit::principal`]) — on reads as well as writes. It is not authority:
/// no resource requires it, and an anonymous caller carries none. ⚠ The cost core states: a
/// principal partitions the cache, so a signed-in reader's pages are cached apart from the
/// anonymous ones and from every other person's.
pub fn http_cap(door: HttpDoor) -> CapFn {
    Arc::new(move |request: &HttpRequest| {
        let now = identity::now_seconds();
        let identity = http_proven_identity(&door, request, now);
        let capability = Capability::scoped(http_scopes_for(&door, request, identity.as_ref()));
        match identity.map(|who| who.enrolled.person) {
            // A person IRI is always an absolute IRI with no `*`, so this cannot fail; if it
            // ever did, the request keeps its authority and names nobody, which is the
            // anonymous reading, never a wider one.
            Some(who) => capability.with_principal(&who).unwrap_or(capability),
            None => capability,
        }
    })
}

/// The HTTP door's principal: WHO a request is from, as a function of the same cookie
/// [`http_cap`] reads — the identity twin of the capability, wired through
/// [`EdgeConfig::principal_fn`] by [`edge_config`].
///
/// A live passkey session names its passkey's PERSON ([`identity::person_iri`], ledger
/// [#4305](http://localhost:1062/l/default/item/4305)): every passkey of one person — a
/// laptop's, a phone's — is one principal, and a write signed by either is that person's. It
/// is a generated id, never the label, so a relabel keeps its history. Writes from before
/// people keep the passkey IRI they were stamped with ([`identity::passkey_iri`]), which the
/// faces read as the same person. An anonymous loopback
/// caller is nobody, exactly as before: `None`, and the transport stamps nothing. The
/// transport attaches it to WRITES only, as the argument `principal`, and drops a
/// `?principal=…` a submitter sends — so a value that reaches an endpoint under that name
/// was computed here or not at all.
///
/// ★ It is never authority. What a request may do is [`http_cap`]'s decision alone; this
/// only says who asked, and a resource that declares no argument for it (every ledger
/// action declares `author`, none declares `principal`) ignores it. The form adapter in
/// [`crate::web`] (`Act`) is what turns the one into the other, and only where the target's
/// contract declares `author`.
pub fn http_principal(door: HttpDoor) -> PrincipalFn {
    Arc::new(move |request: &HttpRequest| {
        http_principal_of(&door, request, identity::now_seconds())
    })
}

/// [`http_principal`], with the clock as an argument.
pub fn http_principal_of(door: &HttpDoor, request: &HttpRequest, now: u64) -> Option<String> {
    let identity = http_identity(door, request, now)?;
    Some(identity.enrolled.person)
}

/// ★ **A cookie alone only reads** (ledger #4543). A request — ANY method, `GET` and `HEAD`
/// included, since a read may compose a write below it (a script run, a view that sinks) —
/// keeps its session's write scopes only when it carries a
/// [`identity::PROOF_HEADER`] signed by the key the session bound at its sign-in, over this
/// method and path (the request target up to any `?`), a fresh timestamp and an unspent door-issued nonce
/// ([`identity::Passkeys::proven`]). Without one — no proof, a stale or replayed one, another
/// key's, or a session an older gonk opened with no key — it keeps the READ half, exactly as
/// past the write bound ([`identity::split_unproven`]), so a write is refused and the name it
/// carries still stands. A navigation reads exactly as before, and the page still offers its
/// forms from [`crate::admit::UNPROVEN_PREFIX`] markers: a stolen cookie value still reads, and
/// writes nothing, whatever the method.
///
/// Spent here, in the capability, which the edge computes once per request; never in
/// [`http_principal`], which only names who asked.
fn proof_gated(
    door: &HttpDoor,
    request: &HttpRequest,
    identity: Option<identity::Identity>,
    now: u64,
) -> Option<identity::Identity> {
    let mut identity = identity?;
    let proven = match (door.passkeys.as_ref(), session_token(request)) {
        (Some(passkeys), Some(token)) => passkeys.proven(
            &token,
            &request.method,
            request.raw_target.split('?').next().unwrap_or_default(),
            request.header(identity::PROOF_HEADER),
            now,
        ),
        _ => false,
    };
    if !proven {
        let (kept, writes) = identity::split_unproven(&identity.scopes);
        identity.scopes = kept;
        // What the page may still OFFER: a marker per scope held back, which no grant may name
        // (it is under the door prefix) and nothing dispatches on. The item page renders its
        // forms from it; the form's own POST signs and gets the scope back.
        identity.scopes.extend(
            writes
                .iter()
                .map(|w| format!("{}{w}", crate::admit::UNPROVEN_PREFIX)),
        );
        identity.restore.extend(writes);
    }
    Some(identity)
}

/// The session's identity as [`http_cap`] judges it: [`http_identity`], plus, when the session
/// can write ([`writes_somewhere`]), the person's
/// OWN workspace partition (ledger #3960, [`crate::grants::workspace_grants`]), then
/// [`proof_gated`]. A session that cannot write gets no workspace grant, except that a person
/// who has saved versions ([`has_saved`]), a writer since downgraded, keeps the READ of their
/// own partition alone: never the save, and never anyone else's (ledger #4768, Brian
/// 2026-12-06). Upgraded back to write, they hold both again and save on top of what they kept.
/// The read lasts the session; the save lapses with its write bound, as every other write a
/// session holds does, and then joins [`identity::Identity::restore`], the scopes a fresh
/// sign-in gives back, as the bound's other lapsed writes do.
///
/// ★ Both join the session's scopes BEFORE the proof gate, so a browser save to the workspace
/// store needs the same signed request ([`identity::PROOF_HEADER`], ledger #4543) as every
/// other write. The read needs it too: `urn:cap:ui:workspace:read:…` is not spelled as one of
/// the reads a bare cookie keeps ([`identity::split_unproven`]), so a copied cookie reads
/// nobody's workspace, as it opens no Cache tab. A cookie alone gets only the unproven
/// markers for them, never the scopes.
fn http_proven_identity(
    door: &HttpDoor,
    request: &HttpRequest,
    now: u64,
) -> Option<identity::Identity> {
    let identity = http_identity(door, request, now).map(|mut identity| {
        if !writes_somewhere(&identity) {
            // Writers only (Brian, 2026-12-05): a read-only session holds no workspace, unless
            // the person saved some while they could write (ledger #4768, Brian 2026-12-06).
            // Then they keep the READ of their own partition, and never the save.
            if has_saved(door, &identity.enrolled.person) {
                let read = format!(
                    "{}{}",
                    crate::workspace_store::READ,
                    identity.enrolled.person
                );
                if !identity.scopes.contains(&read) {
                    identity.scopes.push(read);
                }
            }
            return identity;
        }
        let lapsed = now >= identity.write_expires;
        for scope in crate::grants::workspace_grants(&identity.enrolled.person) {
            let held = if lapsed && scope.starts_with(crate::workspace_store::WRITE) {
                &mut identity.restore
            } else {
                &mut identity.scopes
            };
            if !held.contains(&scope) {
                held.push(scope);
            }
        }
        identity
    });
    proof_gated(door, request, identity, now)
}

/// Whether the session's WHOLE grant can change state somewhere: [`identity::Identity::scopes`]
/// together with [`identity::Identity::restore`], judged by [`identity::split_unproven`] ("is
/// anything here not a read?"). Only such a session is given its own workspace partition
/// (writers only, Brian 2026-12-05); a read-only invite gets no workspace grant at all, neither
/// the save nor the read of its own partition, unless it has saved versions ([`has_saved`],
/// ledger #4768), when it gets the read alone. A workspace shared with it would arrive through
/// a separate shared-read grant, which nothing mints yet.
///
/// ⚠ `restore` counts: past the write bound, [`identity::Passkeys::identity`] has already moved
/// a writer's writes there, and judging `scopes` alone would take that writer's own workspace
/// READ away with them. And ⚠ not [`identity::read_only`]: it wants `read` in the fourth
/// segment, so it counts read-last reads (`urn:cap:gonk:layers:read`) and kept families
/// (`urn:cap:net:`) as writes, which [`identity::split_unproven`] does not. The one scope
/// [`identity::split_unproven`] holds back that changes no state, `urn:cap:kernel:inspect`
/// (ledger #4731), is an operator's, and no read-only invite grants it.
fn writes_somewhere(identity: &identity::Identity) -> bool {
    let all: Vec<String> = identity
        .scopes
        .iter()
        .chain(&identity.restore)
        .cloned()
        .collect();
    !identity::split_unproven(&all).1.is_empty()
}

/// Whether `person` has saved at least one workspace version in the door's store (ledger
/// #4768). No store bound: `false`. A store that cannot be read answers `false` too, so a
/// broken disk takes away a downgraded person's read and never widens anyone's grant.
fn has_saved(door: &HttpDoor, person: &str) -> bool {
    door.workspaces
        .as_ref()
        .is_some_and(|versions| versions.has_saved(person).unwrap_or(false))
}

fn http_identity(door: &HttpDoor, request: &HttpRequest, now: u64) -> Option<identity::Identity> {
    // Static files need no grant. A principal would make even these identical
    // bytes private at the HTTP edge, so read them anonymously (#5273).
    if matches!(request.method.as_str(), "GET" | "HEAD") && request.path.starts_with("/static/") {
        return None;
    }
    let passkeys = door.passkeys.as_ref()?;
    let token = session_token(request)?;
    passkeys.identity(&token, now)
}

/// The refusal marker for a request this door does not answer at all, or `None` — THE one
/// decision behind both [`http_admit`] (the edge, ahead of every answer) and [`http_cap`]
/// (the capability, which [`crate::admit::Admitting`] answers with `Denied`).
///
/// ```text
/// Host not this server's loopback name?          → REFUSED_FOREIGN_HOST  (any method)
/// not GET or HEAD, from another origin or site?  → REFUSED_CROSS_SITE
/// GET or HEAD that another page LOADS?           → REFUSED_FOREIGN_LOAD  (ledger #880)
/// ```
///
/// ⚠ `OPTIONS` counts as a write here, and it did not until the edge hook (ledger #879): a
/// browser sends one cross-site only as the PREFLIGHT of a write it is about to make, and the
/// write would be refused, so the preflight is refused with it rather than answered with the
/// resource's declared verbs. A same-origin page never preflights, and a local process sends
/// no `Origin`, so neither is affected.
///
/// ★ **A GET from another page is admitted only as a NAVIGATION** ([`page_of`], ledger
/// [#880](http://localhost:1060/l/default/item/880)). Following a link to an item from another
/// site is the ordinary case and stays answered — under the read half of the caller's
/// authority ([`http_scopes`]), because a navigation can name a resource that spends. A read
/// another page LOADS (an image, a script, a `fetch`, a frame) has no ordinary case at all —
/// nothing gonk serves is meant to be embedded, and gonk grants no cross-origin read — and it is
/// how a page spends without anyone clicking anything, so it is refused here. Through `ed43af3`
/// both were answered under the whole grant: SameSite ignores the port, so a page on another
/// localhost port rode the signed-in session into `explain` and `review`.
pub fn http_refusal(door: &HttpDoor, request: &HttpRequest) -> Option<&'static str> {
    let host_ok = match &door.public_origin {
        Some(site) => host_is_public(request.header("host"), site),
        None => host_is_ours(request.header("host"), door.bind),
    };
    if !host_ok {
        return Some(crate::admit::REFUSED_FOREIGN_HOST);
    }
    if carries_token_in_url(request) {
        return Some(crate::admit::REFUSED_TOKEN_IN_URL);
    }
    let read = matches!(request.method.as_str(), "GET" | "HEAD");
    let same = match &door.public_origin {
        Some(site) => same_public_origin(request, site),
        None => same_origin(request, door.bind),
    };
    if !read && !same {
        return Some(crate::admit::REFUSED_CROSS_SITE);
    }
    if read && door_page(door, request) == Page::ForeignLoad {
        return Some(crate::admit::REFUSED_FOREIGN_LOAD);
    }
    None
}

/// Whether `request` is a passkey request (`/auth/…`) naming `content` in its query string:
/// refused as [`crate::admit::REFUSED_TOKEN_IN_URL`] whatever its method (ledger #3841).
///
/// ```
/// use ikigai_gonk::doors::carries_token_in_url;
/// use ikigai_web::HttpRequest;
/// let at = |method: &str, path: &str, query: &[(&str, &str)]| HttpRequest {
///     method: method.to_string(),
///     headers: Vec::new(),
///     path: path.to_string(),
///     raw_target: path.to_string(),
///     query: query.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
///     body: Vec::new(),
///     peer: None,
/// };
/// assert!(carries_token_in_url(&at("GET", "/auth/session", &[("content", "tok")])));
/// assert!(carries_token_in_url(&at("POST", "/auth/logout", &[("content", "")])));
/// assert!(!carries_token_in_url(&at("GET", "/auth/session", &[])));
/// assert!(!carries_token_in_url(&at("GET", "/l/default", &[("content", "x")])));
/// ```
pub fn carries_token_in_url(request: &HttpRequest) -> bool {
    (request.path == "/auth" || request.path.starts_with("/auth/"))
        && request.query.iter().any(|(k, _)| k == "content")
}

/// Which page a request came from, as the browser labels it — the second half of ledger
/// [#880](http://localhost:1060/l/default/item/880)'s line (the first is [`http_refusal`]'s
/// cross-site write).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// gonk's own page, an address a person typed (`Sec-Fetch-Site: none`), or a client with
    /// no browser at all (no fetch metadata): the caller's whole authority.
    Ours,
    /// Another page NAVIGATED here — a link, a `method=get` form, `location = …` — on another
    /// site or another localhost port: admitted, under the READ half of the caller's authority
    /// ([`crate::admit::foreign_page_scopes`]).
    ForeignNavigation,
    /// Another page LOADED this — an image, a script, a `fetch`, a frame: refused at the edge
    /// ([`crate::admit::REFUSED_FOREIGN_LOAD`]).
    ForeignLoad,
}

/// [`Page`] for `request`, read off `Sec-Fetch-Site`, `Origin` and — only when a browser sent
/// no `Sec-Fetch-Site` — `Referer`.
///
/// ★ **Why a page on another PORT counts, and why `SameSite=Strict` did not stop it.** A site is
/// a scheme and a registrable domain; the port is not part of it. So a page on
/// `http://localhost:8090` is SAME-SITE with gonk on `http://localhost:1062`, the browser sends
/// gonk's `Strict` session cookie with every request it makes, and it labels them
/// `Sec-Fetch-Site: same-site` — not `cross-site`. The line here is ORIGIN, which includes the
/// port: only `same-origin` and `none` are gonk's own.
///
/// ```
/// use ikigai_gonk::doors::{page_of, Page};
/// use ikigai_web::HttpRequest;
/// let get = |headers: &[(&str, &str)]| HttpRequest {
///     method: "GET".to_string(),
///     headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
///     path: "/".to_string(),
///     raw_target: "/".to_string(),
///     query: Vec::new(),
///     body: Vec::new(),
///     peer: None,
/// };
/// let door: std::net::SocketAddr = "127.0.0.1:1062".parse().unwrap();
/// assert_eq!(page_of(&get(&[]), door), Page::Ours);
/// assert_eq!(page_of(&get(&[("sec-fetch-site", "same-origin")]), door), Page::Ours);
/// assert_eq!(page_of(&get(&[("sec-fetch-site", "none")]), door), Page::Ours);
/// let other = |mode: &str, dest: &str| {
///     get(&[("sec-fetch-site", "same-site"), ("sec-fetch-mode", mode), ("sec-fetch-dest", dest)])
/// };
/// assert_eq!(page_of(&other("navigate", "document"), door), Page::ForeignNavigation);
/// assert_eq!(page_of(&other("no-cors", "image"), door), Page::ForeignLoad);
/// assert_eq!(page_of(&other("cors", "empty"), door), Page::ForeignLoad);
/// assert_eq!(page_of(&other("navigate", "iframe"), door), Page::ForeignLoad);
/// // A browser that sends no fetch metadata still sends a Referer.
/// let referred = |from: &str| get(&[("referer", from)]);
/// assert_eq!(page_of(&referred("http://localhost:8090/x"), door), Page::ForeignNavigation);
/// assert_eq!(page_of(&referred("http://localhost:1062/l/default"), door), Page::Ours);
/// // A door bound to another loopback IP counts that IP's origin as its own (ledger #1045);
/// // a door that is not bound there does not.
/// let own: std::net::SocketAddr = "127.0.0.2:1070".parse().unwrap();
/// let from_own = referred("http://127.0.0.2:1070/l/default");
/// assert_eq!(page_of(&from_own, own), Page::Ours);
/// assert_eq!(page_of(&from_own, door), Page::ForeignNavigation);
/// ```
pub fn page_of(request: &HttpRequest, bind: SocketAddr) -> Page {
    page_with(request, |origin| is_our_origin(origin, bind))
}

/// [`page_of`] at `door`: its public origin is its only own origin when it has one.
fn door_page(door: &HttpDoor, request: &HttpRequest) -> Page {
    match &door.public_origin {
        Some(site) => page_with(request, |origin| origin == site.origin),
        None => page_of(request, door.bind),
    }
}

fn page_with(request: &HttpRequest, is_ours: impl Fn(&str) -> bool) -> Page {
    let site = request.header("sec-fetch-site").map(str::trim);
    let ours = |origin: &str| is_ours(origin.trim().trim_end_matches('/'));
    let foreign = match site {
        Some(site) => !matches!(site, "same-origin" | "none"),
        // ⚠ Only without `Sec-Fetch-Site`: a `Referer` is the page a navigation LEFT, and a
        // same-origin request names gonk there anyway, so it adds nothing when the browser
        // says more; it is what an older browser leaves to go on.
        None => request
            .header("referer")
            .is_some_and(|referer| !ours(&origin_of(referer))),
    } || request
        .header("origin")
        .is_some_and(|origin| !own_form_post(origin, site) && !ours(origin));
    if !foreign {
        return Page::Ours;
    }
    let navigation = match request.header("sec-fetch-mode").map(str::trim) {
        // No mode: a browser too old to say, which is the Referer case above.
        None => true,
        Some(mode) => {
            mode == "navigate"
                && request
                    .header("sec-fetch-dest")
                    .is_none_or(|dest| dest.trim() == "document")
        }
    };
    if navigation {
        Page::ForeignNavigation
    } else {
        Page::ForeignLoad
    }
}

/// `scheme://host[:port]` of an absolute URL — the part of a `Referer` an origin compares.
fn origin_of(url: &str) -> String {
    let url = url.trim();
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_string();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    format!("{scheme}://{authority}")
}

/// The HTTP door's admission hook ([`EdgeConfig::admit_fn`], `ikigai-web` 0.1.41): a refusal
/// with [`crate::admit::refusal`]'s sentence for every request [`http_refusal`] refuses,
/// answered BEFORE the push stream, `OPTIONS`, the `?description` face and dispatch — with
/// the status [`refusal_status`] names: `421` for a foreign `Host`, `403` for the rest.
///
/// ★ Ledger [#879](http://localhost:1060/l/default/item/879), item 1. Until this hook the
/// refusal existed only as a capability, and the library answers `OPTIONS` (the declared
/// verbs) and `?description` (the contract of the capability-free actions) without
/// dispatching, so a request this door refused still learned what was behind it.
pub fn http_admit(door: HttpDoor) -> AdmitFn {
    http_admit_with(door, None)
}

/// [`http_admit`], writing an `outcome=denied` access line for every refusal when `access` is
/// given (ledger [#894](http://localhost:1062/l/default/item/894)).
///
/// ★ Since ledger #879 these refusals never reach a kernel, so the access log's overlay
/// ([`crate::access::Logged`]) cannot see them, and probing (a rebinding page, a cross-site
/// form) went unrecorded. The line is written HERE, from the request alone: its subject is the
/// IRI the route table WOULD have mapped the path to ([`edge_subject`]), its verb the method's
/// ([`edge_verb`]), its `q` the query, and nothing from the request's cookie or body.
pub fn http_admit_with(door: HttpDoor, access: Option<AccessLog>) -> AdmitFn {
    Arc::new(move |request: &HttpRequest| {
        let marker = http_refusal(&door, request)?;
        let capability = Capability::scoped([marker.to_string()]);
        let reason = crate::admit::refusal(&capability)
            .unwrap_or("this door refused the request")
            .to_string();
        if let Some(log) = &access {
            if let Some(refused) = edge_request(request) {
                log.refused_at_edge(&refused, &reason);
            }
        }
        Some(Refusal {
            status: refusal_status(marker),
            reason,
        })
    })
}

/// The kernel request an edge-refused HTTP request would have become: [`edge_verb`] on
/// [`edge_subject`], its query pairs as arguments. `None` only when the subject is not an IRI.
fn edge_request(request: &HttpRequest) -> Option<Request> {
    let target = Iri::parse(edge_subject(&request.path)).ok()?;
    Some(request.query.iter().fold(
        Request::new(edge_verb(&request.method), target),
        |r, (k, v)| {
            r.with_arg(
                k.as_str(),
                ikigai_core::ArgRef::Inline(v.as_bytes().to_vec()),
            )
        },
    ))
}

/// The verb an HTTP method maps to, as `ikigai-web` maps it: `GET`/`HEAD` read, `DELETE`
/// deletes, `OPTIONS` asks for the contract, and every other method writes.
///
/// ```
/// use ikigai_core::Verb;
/// use ikigai_gonk::doors::edge_verb;
/// assert_eq!(edge_verb("GET"), Verb::Source);
/// assert_eq!(edge_verb("HEAD"), Verb::Source);
/// assert_eq!(edge_verb("POST"), Verb::Sink);
/// assert_eq!(edge_verb("PATCH"), Verb::Sink);
/// assert_eq!(edge_verb("DELETE"), Verb::Delete);
/// assert_eq!(edge_verb("OPTIONS"), Verb::Meta);
/// ```
pub fn edge_verb(method: &str) -> Verb {
    match method {
        "GET" | "HEAD" => Verb::Source,
        "DELETE" => Verb::Delete,
        "OPTIONS" => Verb::Meta,
        _ => Verb::Sink,
    }
}

/// The IRI this door's route table maps `path` to ([`edge_config`]'s rows, first match), or
/// the library's mechanical mapping (`/iki/ledger/append` → `urn:iki:ledger:append`) when no
/// row matches: the subject an edge-refused request's access line names, so it reads like the
/// line the same request writes when it is served.
///
/// A row's `{var}` (or raw `{+var}`) captures one path segment. ⚠ This mirrors the library's
/// matcher for the routes this door has. It names the subject of a log line, and it says whether
/// a request is a sign-out ([`sign_out_marker`]), so it must give a sign-out's resource for
/// every path the library routes there. It decides nothing else: a path the library would
/// refuse as a strict-variable `400` still gets a subject here.
///
/// ```
/// use ikigai_gonk::doors::edge_subject;
/// assert_eq!(edge_subject("/"), "urn:iki:gonk:page:home");
/// assert_eq!(edge_subject("/l"), "urn:iki:gonk:page:ledgers");
/// assert_eq!(edge_subject("/l/default"), "urn:iki:gonk:page:ledger:default");
/// assert_eq!(edge_subject("/l/default/item/12"), "urn:iki:gonk:page:item:default:12");
/// assert_eq!(edge_subject("/iki/ledger/append"), "urn:iki:ledger:append");
/// assert_eq!(edge_subject("/browse/urn:repo:x:file/src"), "urn:iki:gonk:page:browse:urn:repo:x:file/src");
/// // Every spelling of the passkey resource's sign-outs names the resource (ledger #5500).
/// for path in [
///     "/iki/gonk/passkey/logout",
///     "/iki/gonk/passkey/logout/",
///     "//iki/gonk/passkey/logout",
///     "/iki//gonk/passkey/logout",
///     "/iki/gonk/passkey:logout",
///     "/iki:gonk:passkey:logout",
///     "/auth/logout",
///     "/auth/logout/",
///     "/auth//logout",
///     "//auth/logout",
/// ] {
///     assert_eq!(edge_subject(path), "urn:iki:gonk:passkey:logout", "{path}");
/// }
/// for path in ["/auth/logout-all", "/auth//logout-all/", "//auth/logout-all"] {
///     assert_eq!(edge_subject(path), "urn:iki:gonk:passkey:logout-all", "{path}");
/// }
/// ```
pub fn edge_subject(path: &str) -> String {
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    for route in routes() {
        let pattern: Vec<&str> = route.pattern.split('/').filter(|s| !s.is_empty()).collect();
        if pattern.len() != segments.len() {
            continue;
        }
        let mut iri = route.iri_template.clone();
        let matched = pattern.iter().zip(&segments).all(|(p, seg)| {
            match p.strip_prefix('{').and_then(|v| v.strip_suffix('}')) {
                Some(var) => {
                    iri = iri.replace(&format!("{{{var}}}"), seg);
                    true
                }
                None => p == seg,
            }
        });
        if matched {
            return iri;
        }
    }
    format!("urn:{}", segments.join(":"))
}

/// The HTTP status [`http_admit`] answers a refusal marker with.
///
/// ★ **`421 Misdirected Request` for a foreign `Host`** (ledger
/// [#2](http://localhost:1060/l/default/item/2)), because that is what it is: the request
/// names a server this one is not (RFC 9110 §15.5.20), and a `403` would say this server is
/// the authority for that name and declines. A DNS-rebinding page learns nothing more from
/// either — the refusal comes before `OPTIONS`, `?description` and dispatch alike — but a
/// person reading a log or a status line can tell "wrong name" from "not allowed" without
/// opening the body. A passkey request with a token-shaped `content` in its URL is a `400`: the
/// request is malformed whoever sends it (ledger #3841). Everything else this door refuses is a `403`: the name was right and the
/// request was not allowed (a cross-site write, a read another page loads).
///
/// ```
/// use ikigai_gonk::{admit, doors::refusal_status};
/// assert_eq!(refusal_status(admit::REFUSED_FOREIGN_HOST), 421);
/// assert_eq!(refusal_status(admit::REFUSED_CROSS_SITE), 403);
/// assert_eq!(refusal_status(admit::REFUSED_FOREIGN_LOAD), 403);
/// assert_eq!(refusal_status(admit::REFUSED_TOKEN_IN_URL), 400);
/// ```
pub fn refusal_status(marker: &str) -> u16 {
    if marker == crate::admit::REFUSED_FOREIGN_HOST {
        421
    } else if marker == crate::admit::REFUSED_TOKEN_IN_URL {
        400
    } else {
        403
    }
}

/// [`http_cap`]'s scope list, with the clock as an argument.
pub fn http_scopes(door: &HttpDoor, request: &HttpRequest, now: u64) -> Vec<String> {
    if let Some(marker) = http_refusal(door, request) {
        return vec![marker.to_string()];
    }
    let identity = http_proven_identity(door, request, now);
    http_scopes_for(door, request, identity.as_ref())
}

fn http_scopes_for(
    door: &HttpDoor,
    request: &HttpRequest,
    identity: Option<&identity::Identity>,
) -> Vec<String> {
    if let Some(marker) = http_refusal(door, request) {
        return vec![marker.to_string()];
    }
    // ★ Ledger #4367: behind a loopback proxy every peer is loopback, so the public listener
    // trusts no peer — a proxied request never passes as a local process.
    let public_listener = door.public_origin.is_some();
    let loopback = !public_listener && request.peer.is_some_and(is_loopback);
    let mut scopes: Vec<String> = if loopback {
        door.anonymous.clone()
    } else {
        Vec::new()
    };
    let signed_in = identity.is_some();
    // ★ Ledger #3202: the door's public files (each face, the toolbox) are read by whoever the
    // door serves at all — the anonymous loopback caller and every live session, from any peer.
    // A non-loopback caller with no session still gets nothing.
    let public: &[String] = if loopback || signed_in {
        &door.public
    } else {
        &[]
    };
    // Preserve anonymous order (including duplicates), then first occurrence order from the
    // public files and the grant, while membership checks are expected constant time.
    let mut seen: std::collections::HashSet<&str> = scopes.iter().map(String::as_str).collect();
    let granted = identity
        .map(|identity| identity.scopes.as_slice())
        .unwrap_or(&[]);
    let added: Vec<String> = public
        .iter()
        .chain(granted)
        .filter(|scope| seen.insert(scope.as_str()))
        .cloned()
        .collect();
    scopes.extend(added);
    // ★ Ledger #880: another page's navigation carries the READ half, whatever it names — so
    // `<a href="/k?c=source urn:repo:R:explain:P">` on a page at another localhost port, which
    // rides the signed-in session, cannot spend inference or archive an answer.
    if door_page(door, request) == Page::ForeignNavigation {
        scopes = crate::admit::foreign_page_scopes(&scopes);
    }
    // ★ Ledger #5072: the agent lane is for the clients a host grants it on the QUIC door and
    // the owner's socket, never for a page read. A passkey grant that names it (a hand edit,
    // an invite against an existing grant name) still reaches this door through the session's
    // scopes, so the door drops it from every capability it computes, whatever the grant says.
    crate::budget::without_agent_lane(&mut scopes);
    // ★ Ledger #964/#979: a caller with no live passkey session is ANONYMOUS, and its SPARQL
    // runs under the door's small time budget. Added LAST, after the foreign-page filter (an
    // allowlist that would drop it), so every anonymous capability this door computes carries
    // it. A door marker, so no grant may name it, and an HTTP caller cannot narrow the
    // capability this function computes — it can neither forge it nor drop it.
    if !signed_in {
        scopes.push(crate::budget::anonymous_marker(
            door.anonymous_sparql_budget_ms,
        ));
    }
    // ★ Ledger #4363: the principal names a PERSON, which no longer says which session this
    // is, so a request to the passkey resource also carries its own session's key
    // ([`session_marker`]). Only there: on every other route it would split the cache per
    // session, and nothing else reads it. It is not authority: no resource is named by it.
    if signed_in && is_auth_path(request) {
        if let Some(token) = session_token(request) {
            scopes.push(session_marker(&identity::session_id(&token)));
        }
    }
    // ★ Ledger #5426: a SIGN-OUT whose cookie resolves to nobody (`gonk/clients.json`
    // unreadable, so neither the person nor the session could be resolved) still says which
    // session the cookie names, by its key ([`sign_out_marker`]), so the passkey resource
    // ends that session's passkey's sessions instead of ending nothing and answering
    // `signedOut`. Only a write to the resource's `logout`, by any path, or to its
    // `logout-all` through `/auth/` ([`is_sign_out`], ledger #5500), and only there: the
    // marker names no resource and is read by those sign-outs alone, so the cookie reads as
    // nobody on every other route, as it did. Never the token itself.
    if !signed_in && is_sign_out(request) {
        if let Some(token) = session_token(request) {
            scopes.push(sign_out_marker(&identity::session_id(&token)));
        }
        // ★ Ledger #5514: a sign-out that sent more than one session cookie names no session
        // ([`session_token`]), and the resource must not answer it `signedOut`.
        if session_cookies(request).count() > 1 {
            scopes.push(SEVERAL_COOKIES_MARKER.to_string());
        }
    }
    // ★ Ledger #4367: the passkey resource runs its ceremony at the listener's own site, so a
    // request to it through the public listener says so. A door marker: no caller can forge it.
    if public_listener && is_auth_path(request) {
        scopes.push(PUBLIC_SITE_MARKER.to_string());
    }
    // ★ Ledger #4543: every capability this door computes says it came over HTTP, so the
    // passkey resource refuses a session token named in a request BODY, by whatever route the
    // request reached it (`/auth/{op}`, `/iki/gonk/passkey/{op}`, a `/k` `source` command):
    // over HTTP the session is the `gonk_session` cookie alone, and a body token would be a
    // bearer credential that skips the cookie's proof of possession. One marker on every
    // request, so it splits no cache. No other route reaches that resource (ledger #4594): a
    // `/k` `sink` command reaches the annotation family and a finding only, and a script runs
    // in the hub, which binds no passkey resource (it is this door's own), so a plan naming one
    // is refused at publish and an ad hoc plan's step resolves nothing.
    // `tests/session_body_routes_4594.rs` holds all four.
    scopes.push(HTTP_DOOR_MARKER.to_string());
    scopes
}

/// The marker on every capability the HTTP door computes (ledger #4543): what the passkey
/// resource reads to refuse a session token in the body of an HTTP request, which only the
/// owner's Unix socket may name. Under [`crate::admit::DOOR_PREFIX`], so no grant may name it,
/// and no HTTP caller can drop it.
pub const HTTP_DOOR_MARKER: &str = "urn:iki:gonk:door:http";

/// Whether `capability` came through the HTTP door ([`HTTP_DOOR_MARKER`]).
///
/// ```
/// use ikigai_core::Capability;
/// use ikigai_gonk::doors::{over_http, HTTP_DOOR_MARKER};
/// assert!(over_http(&Capability::scoped([HTTP_DOOR_MARKER])));
/// assert!(!over_http(&Capability::scoped(["urn:cap:ledger:read:default"])));
/// assert!(!over_http(&Capability::root()));
/// ```
pub fn over_http(capability: &Capability) -> bool {
    capability
        .scopes()
        .is_some_and(|scopes| scopes.iter().any(|s| s == HTTP_DOOR_MARKER))
}

/// The marker the public listener adds to a request to the passkey resource (`/auth/…`):
/// its ceremonies run at [`identity::Passkeys::public_site`] (ledger #4367). Under
/// [`crate::admit::DOOR_PREFIX`], so no grant may name it.
pub const PUBLIC_SITE_MARKER: &str = "urn:iki:gonk:door:site:public";

/// Whether `capability` came through the public listener's passkey resource
/// ([`PUBLIC_SITE_MARKER`]).
///
/// ```
/// use ikigai_core::Capability;
/// use ikigai_gonk::doors::{at_public_site, PUBLIC_SITE_MARKER};
/// assert!(at_public_site(&Capability::scoped([PUBLIC_SITE_MARKER])));
/// assert!(!at_public_site(&Capability::scoped(["urn:cap:ledger:read:default"])));
/// assert!(!at_public_site(&Capability::root()));
/// ```
pub fn at_public_site(capability: &Capability) -> bool {
    capability
        .scopes()
        .is_some_and(|scopes| scopes.iter().any(|s| s == PUBLIC_SITE_MARKER))
}

/// Every session marker starts here: under [`crate::admit::DOOR_PREFIX`], so no grant may name
/// one, and a caller of the HTTP door cannot add one to the capability the door computes.
pub const SESSION_MARKER_PREFIX: &str = "urn:iki:gonk:door:session:";

/// The marker naming the session whose key ([`identity::session_id`], the SHA-256 of its
/// token) is `key`: what the HTTP door adds to a signed-in request to the passkey resource
/// (`/auth/…`), so that resource answers for the request's OWN session and not another
/// device's session of the same person (ledger #4363).
///
/// ```
/// use ikigai_core::Capability;
/// use ikigai_gonk::doors::{session_key, session_marker};
/// let cap = Capability::scoped([session_marker("ab12")]);
/// assert_eq!(session_key(&cap), Some("ab12"));
/// assert_eq!(session_key(&Capability::scoped(["urn:cap:ledger:read:default"])), None);
/// assert_eq!(session_key(&Capability::root()), None);
/// ```
pub fn session_marker(key: &str) -> String {
    format!("{SESSION_MARKER_PREFIX}{key}")
}

/// The session key [`session_marker`] put in `capability`, if any.
pub fn session_key(capability: &Capability) -> Option<&str> {
    capability
        .scopes()?
        .iter()
        .find_map(|scope| scope.strip_prefix(SESSION_MARKER_PREFIX))
}

/// Every sign-out marker starts here: under [`crate::admit::DOOR_PREFIX`], so no grant may
/// name one, and a caller of the HTTP door cannot add one to the capability the door computes.
pub const SIGN_OUT_MARKER_PREFIX: &str = "urn:iki:gonk:door:sign-out:";

/// The marker naming the session whose key ([`identity::session_id`], the SHA-256 of its
/// token) is `key`, which the HTTP door adds to a sign-out (a write to the passkey resource's
/// `logout`, or to its `logout-all` through `/auth/`) whose cookie resolves to no identity
/// (ledger #5426, #5500): with `gonk/clients.json` unreadable, the passkey resource ends the
/// sessions of that session's passkey by it. ★ It is not authority: no resource is named by
/// it, no step but the `logout` and `logout-all` sign-outs reads it, and all they do with it is
/// END sessions.
///
/// ```
/// use ikigai_core::Capability;
/// use ikigai_gonk::doors::{sign_out_key, sign_out_marker, session_marker};
/// assert_eq!(sign_out_key(&Capability::scoped([sign_out_marker("ab12")])), Some("ab12"));
/// assert_eq!(sign_out_key(&Capability::scoped([session_marker("ab12")])), None);
/// assert_eq!(sign_out_key(&Capability::root()), None);
/// ```
pub fn sign_out_marker(key: &str) -> String {
    format!("{SIGN_OUT_MARKER_PREFIX}{key}")
}

/// The session key [`sign_out_marker`] put in `capability`, if any.
pub fn sign_out_key(capability: &Capability) -> Option<&str> {
    capability
        .scopes()?
        .iter()
        .find_map(|scope| scope.strip_prefix(SIGN_OUT_MARKER_PREFIX))
}

/// The marker the HTTP door adds to a sign-out (`is_sign_out`) whose request sent more than
/// one [`identity::SESSION_COOKIE`] (ledger #5514): the door uses neither (`session_token`),
/// so the passkey resource ends nothing and says why instead of answering `signedOut`. Under
/// [`crate::admit::DOOR_PREFIX`], so no grant may name it.
pub const SEVERAL_COOKIES_MARKER: &str = "urn:iki:gonk:door:cookies:several";

/// Whether `capability` carries [`SEVERAL_COOKIES_MARKER`].
///
/// ```
/// use ikigai_core::Capability;
/// use ikigai_gonk::doors::{several_session_cookies, SEVERAL_COOKIES_MARKER};
/// assert!(several_session_cookies(&Capability::scoped([SEVERAL_COOKIES_MARKER])));
/// assert!(!several_session_cookies(&Capability::root()));
/// ```
pub fn several_session_cookies(capability: &Capability) -> bool {
    capability
        .scopes()
        .is_some_and(|scopes| scopes.iter().any(|s| s == SEVERAL_COOKIES_MARKER))
}

/// Whether `request` is a sign-out through the HTTP door: a write ([`edge_verb`]'s
/// [`Verb::Sink`], so `PUT` as well as `POST`) to the passkey resource's `logout`, by any
/// path the router maps to it (`/auth/logout`, `/iki/gonk/passkey/logout`, and their spellings
/// with doubled slashes, colons or a slash at the end), or to its `logout-all` through
/// `/auth/`.
///
/// ★ Ledger #5500: decided by the RESOURCE the request names ([`edge_subject`]), never by
/// the path's text: the first round compared the text and wanted `POST`, so `PUT` and the
/// other spellings reached the same `logout` without the marker and ended nothing.
///
/// ★ `logout-all` only at `/auth/` ([`is_auth_path`]): `/iki/gonk/passkey/logout-all`
/// names no session even when the cookie resolves (ledger #4363), so it is refused then, and
/// a cookie that resolves to nobody must not be able to do more there than one that resolves.
fn is_sign_out(request: &HttpRequest) -> bool {
    edge_verb(&request.method) == Verb::Sink
        && match edge_subject(&request.path).as_str() {
            "urn:iki:gonk:passkey:logout" => true,
            "urn:iki:gonk:passkey:logout-all" => is_auth_path(request),
            _ => false,
        }
}

fn is_auth_path(request: &HttpRequest) -> bool {
    request.path == "/auth" || request.path.starts_with("/auth/")
}

/// The names this door answers to: the three loopback names, and the bound address's own IP
/// in its `Host` spelling (`127.0.0.2`, `[::1]`) when it is not one of them.
///
/// ★ Ledger [#1045](http://localhost:1060/l/default/item/1045). [`crate::config::refuse_non_loopback`]
/// admits any loopback bind — `127.0.0.2:1070` among them — and through `716b34b` its own IP
/// literal was then answered `421` as a foreign `Host`, while `localhost` resolves to
/// `127.0.0.1`, where nothing listens: a server that started and could not be reached over HTTP
/// at all. The bound IP is ours for the same reason `127.0.0.1` is — no DNS answer names it, so
/// a rebinding page cannot arrive under it. Every other spelling stays foreign.
fn our_names(bind: SocketAddr) -> Vec<String> {
    let mut names: Vec<String> = ["localhost", "127.0.0.1", "[::1]"]
        .iter()
        .map(|name| name.to_string())
        .collect();
    let own = match bind.ip() {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    };
    if !names.contains(&own) {
        names.push(own);
    }
    names
}

/// The URL that reaches an HTTP door bound at `bind`, as the startup banner prints it.
///
/// `localhost` only for `127.0.0.1`, the one address `localhost` is sure to reach and the
/// one a passkey can be used at (WebAuthn refuses an IP address as a relying party). Any other
/// loopback bind — `127.0.0.2`, `[::1]` — gets its own IP literal, which is the name the door
/// answers to there ([`http_refusal`], ledger #1045): before this the banner printed `localhost`
/// for every bind, and for `127.0.0.2` that names an address where nothing listens.
///
/// ```
/// use ikigai_gonk::doors::http_url;
/// assert_eq!(http_url("127.0.0.1:1062".parse().unwrap()), "http://localhost:1062/");
/// assert_eq!(http_url("127.0.0.2:1070".parse().unwrap()), "http://127.0.0.2:1070/");
/// assert_eq!(http_url("[::1]:1062".parse().unwrap()), "http://[::1]:1062/");
/// ```
pub fn http_url(bind: SocketAddr) -> String {
    match bind.ip() {
        IpAddr::V4(ip) if ip == std::net::Ipv4Addr::LOCALHOST => {
            format!("http://localhost:{}/", bind.port())
        }
        IpAddr::V4(ip) => format!("http://{ip}:{}/", bind.port()),
        IpAddr::V6(ip) => format!("http://[{ip}]:{}/", bind.port()),
    }
}

/// Why passkeys cannot be used at [`http_url`]'s address, or `None` when they can.
///
/// The relying party is always `localhost` ([`crate::identity::Passkeys::new`]), because
/// WebAuthn refuses an IP address as one. So a door bound anywhere but `127.0.0.1` cannot use
/// a passkey from its own URL — and `localhost` reaches it only where the name resolves to
/// the bound address, which for `[::1]` depends on the client and for `127.0.0.2` never holds.
///
/// ```
/// use ikigai_gonk::doors::passkey_caveat;
/// assert_eq!(passkey_caveat("127.0.0.1:1062".parse().unwrap()), None);
/// assert!(passkey_caveat("127.0.0.2:1070".parse().unwrap())
///     .unwrap()
///     .starts_with("passkeys cannot work on this bind"));
/// assert!(passkey_caveat("[::1]:1062".parse().unwrap())
///     .unwrap()
///     .contains("http://localhost:1062/"));
/// ```
pub fn passkey_caveat(bind: SocketAddr) -> Option<String> {
    match bind.ip() {
        IpAddr::V4(ip) if ip == std::net::Ipv4Addr::LOCALHOST => None,
        IpAddr::V6(ip) if ip == std::net::Ipv6Addr::LOCALHOST => Some(format!(
            "passkeys need http://localhost:{}/ (WebAuthn refuses an IP address as a relying \
             party), which reaches this bind only where localhost resolves to ::1",
            bind.port()
        )),
        _ => Some(format!(
            "passkeys cannot work on this bind: WebAuthn refuses an IP address as a relying \
             party, and localhost names 127.0.0.1, not {}",
            bind.ip()
        )),
    }
}

/// Where a passkey invite for a door bound at `bind` is opened: the URL (always
/// `localhost`, the relying party) and a warning when that name may not reach the bind — or
/// the refusal when it cannot.
///
/// ★ Ledger [#1067](http://localhost:1060/l/default/item/1067). `passkey invite` used to print
/// `http://localhost:{port}/#invite=…` whatever `gonk.bind` said. Unlike the banner
/// ([`http_url`]), an invite cannot fall back to the bind's IP literal: enrolling is a
/// WebAuthn ceremony, and WebAuthn refuses an IP address as a relying party. So:
///
/// - `127.0.0.1` — `localhost` reaches it, no warning;
/// - `[::1]` — `localhost` reaches it only where the client resolves it to `::1`: the link,
///   with [`passkey_caveat`] as a warning;
/// - any other loopback address (`127.0.0.2`) — `localhost` never names it, so the link would
///   be dead: refused, so the command mints nothing.
///
/// ```
/// use ikigai_gonk::doors::invite_base;
/// assert_eq!(
///     invite_base("127.0.0.1:1062".parse().unwrap()),
///     Ok(("http://localhost:1062/".to_string(), None))
/// );
/// let (url, warning) = invite_base("[::1]:1062".parse().unwrap()).unwrap();
/// assert_eq!(url, "http://localhost:1062/");
/// assert!(warning.unwrap().contains("only where localhost resolves to ::1"));
/// assert!(invite_base("127.0.0.2:1070".parse().unwrap())
///     .unwrap_err()
///     .starts_with("a passkey invite cannot work on this bind"));
/// ```
pub fn invite_base(bind: SocketAddr) -> std::result::Result<(String, Option<String>), String> {
    let url = format!("http://localhost:{}/", bind.port());
    match bind.ip() {
        IpAddr::V4(ip) if ip == std::net::Ipv4Addr::LOCALHOST => Ok((url, None)),
        IpAddr::V6(ip) if ip == std::net::Ipv6Addr::LOCALHOST => Ok((url, passkey_caveat(bind))),
        ip => Err(format!(
            "a passkey invite cannot work on this bind ({bind}): the link would be {url}, \
             and localhost names 127.0.0.1, not {ip}, while WebAuthn refuses an IP address \
             as a relying party. Invite against a server bound at 127.0.0.1 \
             (`gonk.bind`, or `--bind 127.0.0.1:{}`)",
            bind.port()
        )),
    }
}

/// This door's names, with or without its port ([`our_names`]).
fn host_is_ours(host: Option<&str>, bind: SocketAddr) -> bool {
    let Some(host) = host else {
        return false;
    };
    let host = host.trim().to_ascii_lowercase();
    let port = bind.port();
    our_names(bind)
        .iter()
        .any(|name| host == *name || host == format!("{name}:{port}"))
}

/// `host` is exactly the public origin's host (and port, when the origin names one): the
/// public listener answers to no other name, `localhost` included (ledger #4367).
fn host_is_public(host: Option<&str>, site: &identity::Site) -> bool {
    let Some(host) = host else {
        return false;
    };
    let host = host.trim().to_ascii_lowercase();
    site.origin.strip_prefix("https://") == Some(host.as_str())
        || host == format!("{}:443", site.rp_id) && site.origin == format!("https://{}", site.rp_id)
}

/// A write at the public listener comes from its own origin: `Origin` equal to it (or the
/// `null` of this server's own form, [`own_form_post`]), and never with no `Origin` at all.
fn same_public_origin(request: &HttpRequest, site: &identity::Site) -> bool {
    let fetch = request.header("sec-fetch-site").map(str::trim);
    if fetch.is_some_and(|fetch| !matches!(fetch, "same-origin" | "none")) {
        return false;
    }
    match request.header("origin") {
        None => false,
        Some(origin) => {
            own_form_post(origin, fetch) || origin.trim().trim_end_matches('/') == site.origin
        }
    }
}

/// `origin` is `http://` one of this door's names with its port ([`our_names`]).
fn is_our_origin(origin: &str, bind: SocketAddr) -> bool {
    let origin = origin.trim();
    let port = bind.port();
    our_names(bind)
        .iter()
        .any(|name| origin == format!("http://{name}:{port}"))
}

/// ★ **`Origin: null` is this server's own form only when `Sec-Fetch-Site` says `same-origin`**
/// (ledger #1651). Under the door's `Referrer-Policy: no-referrer` a browser sends `Origin: null`
/// with a plain form's POST, so with no script every form on every page was refused as a
/// cross-site write. `null` alone proves nothing: a sandboxed frame and a cross-site redirect send
/// it too, but a browser labels those `cross-site`, and a page cannot set that header. With no
/// `Sec-Fetch-Site` to read (an older browser, a LAN address over plain `http://`) it stays foreign.
fn own_form_post(origin: &str, site: Option<&str>) -> bool {
    origin.trim() == "null" && site == Some("same-origin")
}

/// A browser's `Origin` and `Sec-Fetch-Site`, when present, name this server.
fn same_origin(request: &HttpRequest, bind: SocketAddr) -> bool {
    let site = request.header("sec-fetch-site").map(str::trim);
    if site.is_some_and(|site| !matches!(site, "same-origin" | "none")) {
        return false;
    }
    match request.header("origin") {
        None => true,
        Some(origin) => own_form_post(origin, site) || is_our_origin(origin, bind),
    }
}

/// The session token in the request's `Cookie` header, when it carries exactly ONE
/// [`identity::SESSION_COOKIE`]; with none, or more than one, the request has no session.
///
/// ★ Cookies ignore the port, so a page on another localhost port (ledger #880) can set a
/// second `gonk_session` cookie; with a longer `Path` the browser sends it FIRST, ahead of the
/// HttpOnly one gonk set. gonk sets only one, and nothing in the header says which of two is
/// gonk's, so the request used to run as whichever came first. Now neither is used: the page
/// reads as signed out rather than signed in as a passkey someone else chose. Every `Cookie`
/// header counts, not only the first.
fn session_token(request: &HttpRequest) -> Option<String> {
    let mut values = session_cookies(request);
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    (!value.is_empty()).then(|| value.to_string())
}

/// Every [`identity::SESSION_COOKIE`] value in the request's `Cookie` headers, in order.
fn session_cookies(request: &HttpRequest) -> impl Iterator<Item = &str> {
    request
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("cookie"))
        .flat_map(|(_, value)| value.split(';'))
        .filter_map(|pair| {
            let (name, value) = pair.trim().split_once('=')?;
            (name.trim() == identity::SESSION_COOKIE).then(|| value.trim())
        })
}

/// The HTTP door's edge policy: `ikigai-web`'s strict defaults, an explicit route table, and
/// the door's principal ([`http_principal`] over the same `door` its capability is computed
/// from — the two seams read one cookie, so a request's name and its authority cannot come
/// from different sessions).
///
/// The page routes are rows here, each onto one of gonk's own resources ([`crate::web`]);
/// every other path takes the mechanical mapping (`POST /iki/ledger/append` → `Sink
/// urn:iki:ledger:append`), exactly as before.
///
/// ★ **The headers are `ikigai-web`'s page preset, [`SecurityHeaders::html_door`]** (ledger
/// [#2137](http://localhost:1062/l/default/item/2137), #1958 point 3): `script-src 'self'` and
/// `style-src 'self'` with no `'unsafe-inline'`, `object-src 'none'`, no `<base>`, no framing,
/// forms to self, and `Cross-Origin-Opener-Policy: same-origin`. It needs no loosening: there
/// is no inline script or style anywhere in the face, and htmx is served from this origin with
/// its injected indicator `<style>` turned off (`tests/htmx_config_1958.rs`). That holds for
/// the browse family's faces too: `ikigai-browse` asserts in its own tests that it emits no
/// `style=` attribute, and its affordances are htmx attributes rather than script. A browser
/// pass over every page and the passkey ceremonies found no CSP violation under it. A row with
/// its own [`Route::csp`] (the layers file sandbox, the toolbox) replaces the preset's CSP on
/// that row alone; `tests/html_door_2137.rs` pins both.
///
/// The last two rows are the browse door ([`crate::k`]): `/k` for the adapter every browse
/// affordance targets, and `/browse/…` for the page they render inside. Neither takes a
/// per-route `cap`, deliberately — a route ceiling would REPLACE the per-request capability
/// [`http_cap`] computes, and with it the `Host` and cross-site checks that make a POST to
/// `/k` safe on a machine with a browser open.
pub fn edge_config(door: HttpDoor) -> EdgeConfig {
    edge_config_with(door, None)
}

/// [`edge_config`], writing an access line for every request the edge refuses when `access`
/// is given ([`http_admit_with`], ledger [#894](http://localhost:1062/l/default/item/894)) —
/// what `main` builds, with the HTTP door's own log.
pub fn edge_config_with(door: HttpDoor, access: Option<AccessLog>) -> EdgeConfig {
    EdgeConfig {
        routes: RouteTable::new(routes()),
        routes_only: false,
        // Ahead of every answer the edge gives (ledger #879): a foreign `Host` and a
        // cross-site write never reach the push stream, `OPTIONS`, `?description` or
        // dispatch. Over the same `door` as the two seams below, so the three agree.
        admit_fn: Some(http_admit_with(door.clone(), access)),
        principal_fn: Some(http_principal(door)),
        security: Some(SecurityHeaders::html_door()),
        // The defaults plus `Set-Cookie` (ledger #1591): the passkey sign-in sets the
        // HttpOnly session cookie itself. A `Set-Cookie` rides only a write's answer or an
        // uncacheable read's (ikigai-web), and only gonk's own passkey resource sets one.
        endpoint_headers: EndpointHeader::ALL.to_vec(),
        // The plural a person types for the decision page (ledger #5283): `308`, query kept.
        read_redirects: vec![ReadRedirect::exact(
            crate::decision::PLURAL_PATH,
            crate::decision::PAGE_PATH,
        )
        .expect("both are absolute paths without a query")],
        ..EdgeConfig::default()
    }
}

/// The patterns of [`edge_config`]'s route table, in order: what the HTTP door serves as its
/// own pages, for a test that must visit every one (ledger #1552's door sweep).
#[doc(hidden)]
pub fn route_patterns() -> Vec<String> {
    routes().into_iter().map(|r| r.pattern).collect()
}

/// [`edge_config`]'s route table, in order: the page routes, then the browse depths.
fn routes() -> Vec<Route> {
    let route = |pattern: &str, iri_template: &str| Route {
        pattern: pattern.to_string(),
        iri_template: iri_template.to_string(),
        redirect: None,
        cap: None,
        cors: None,
        csp: None,
    };
    vec![
        route("/", "urn:iki:gonk:page:home"),
        route("/l/{ledger}/dispatch", "urn:iki:gonk:dispatch:{ledger}"),
        route(
            "/l/{ledger}/item/{id}/dispatch",
            "urn:iki:gonk:dispatch:{ledger}:item:{id}",
        ),
        // Ledger #1888: every readable ledger, the header menu's "All ledgers".
        route(crate::web::LEDGERS_PATH, crate::web::LEDGERS_IRI),
        // Ledger #2542: a chart per readable ledger.
        route(crate::dashboard::PAGE_PATH, crate::dashboard::PAGE_IRI),
        // Ledger #5268: what waits for the reader's decision, across every readable ledger.
        route(crate::decision::PAGE_PATH, crate::decision::PAGE_IRI),
        // Ledger #5269: its body without the frame, and its change token.
        route(crate::decision::ROWS_PATH, crate::decision::ROWS_IRI),
        route(crate::decision::REV_PATH, crate::decision::REV_IRI),
        // Ledger #2971: a URL per tab, and the panel a switch fetches. Literal, and neither
        // `ledgers` nor `agents` is `agents/{ledger}`.
        route("/dashboard/ledgers", crate::dashboard::LEDGERS_PAGE_IRI),
        route("/dashboard/agents", crate::dashboard::AGENTS_PAGE_IRI),
        route(
            "/dashboard/panel/ledgers",
            crate::dashboard::LEDGERS_PANEL_IRI,
        ),
        route(
            "/dashboard/panel/agents",
            crate::dashboard::AGENTS_PANEL_IRI,
        ),
        // Ledger #3717: the stalled claims, a tab of their own.
        route("/dashboard/stalled", crate::dashboard::STALLED_PAGE_IRI),
        route(
            "/dashboard/panel/stalled",
            crate::dashboard::STALLED_PANEL_IRI,
        ),
        // Ledger #2972: the operator's two, each declaring what it requires, and their parts.
        route("/dashboard/cache", crate::dashboard::CACHE_PAGE_IRI),
        route("/dashboard/system", crate::dashboard::SYSTEM_PAGE_IRI),
        route("/dashboard/panel/cache", crate::dashboard::CACHE_PANEL_IRI),
        route(
            "/dashboard/panel/system",
            crate::dashboard::SYSTEM_PANEL_IRI,
        ),
        route(
            "/dashboard/part/entries",
            "urn:iki:gonk:fragment:dashboard-part:entries",
        ),
        route(
            "/dashboard/part/threads",
            "urn:iki:gonk:fragment:dashboard-part:threads",
        ),
        route(
            "/dashboard/part/uncached",
            "urn:iki:gonk:fragment:dashboard-part:uncached",
        ),
        route(
            "/dashboard/part/headroom",
            "urn:iki:gonk:fragment:dashboard-part:headroom",
        ),
        route(
            "/dashboard/part/disk",
            "urn:iki:gonk:fragment:dashboard-part:disk",
        ),
        route(
            "/dashboard/part/store",
            "urn:iki:gonk:fragment:dashboard-part:store",
        ),
        route(
            "/dashboard/part/gonk",
            "urn:iki:gonk:fragment:dashboard-part:gonk",
        ),
        route(
            "/dashboard/part/workers",
            "urn:iki:gonk:fragment:dashboard-part:workers",
        ),
        route(
            "/dashboard/part/claimed",
            "urn:iki:gonk:fragment:dashboard-part:claimed",
        ),
        // Ledger #2967: what an open Dashboard polls. No per-route `cap`, for the reason the
        // Queue's rows take none: each read is the viewer's own.
        route(
            crate::dashboard::CHART_ROUTE,
            crate::dashboard::CHART_TEMPLATE,
        ),
        route(
            crate::dashboard::AGENTS_ROUTE,
            crate::dashboard::AGENTS_TEMPLATE,
        ),
        route(crate::dashboard::NOTE_PATH, crate::dashboard::NOTE_IRI),
        route("/l/{ledger}", "urn:iki:gonk:page:ledger:{ledger}"),
        route("/l/{ledger}/items", "urn:iki:gonk:fragment:items:{ledger}"),
        route(crate::web::rev::PATH, crate::web::rev::TEMPLATE),
        route(crate::web::rev::INDEX_PATH, crate::web::rev::INDEX_TEMPLATE),
        route(
            crate::web::rev::STALLED_PATH,
            crate::web::rev::STALLED_TEMPLATE,
        ),
        route(
            crate::web::rev::HARNESS_PATH,
            crate::web::rev::HARNESS_TEMPLATE,
        ),
        route(crate::web::rev::VIEWS_PATH, crate::web::rev::VIEWS_TEMPLATE),
        route(
            crate::web::rev::BROWSE_PATH,
            crate::web::rev::BROWSE_TEMPLATE,
        ),
        route(
            crate::layers_view::FEEDS_REV_PATH,
            crate::layers_view::FEEDS_REV_IRI,
        ),
        route(crate::inquiry::REV_PATH, crate::inquiry::REV_IRI),
        route(
            "/l/{ledger}/facet",
            "urn:iki:gonk:fragment:facet:ledger:{ledger}",
        ),
        route(
            "/l/{ledger}/lifecycle",
            "urn:iki:gonk:page:lifecycle:{ledger}",
        ),
        // Ledger #775: the doctor, read-only (`web::DoctorView`).
        route("/l/{ledger}/doctor", "urn:iki:gonk:page:doctor:{ledger}"),
        route(
            "/l/{ledger}/item/{id}",
            "urn:iki:gonk:page:item:{ledger}:{id}",
        ),
        route(
            "/l/{ledger}/item/{id}/card",
            "urn:iki:gonk:fragment:item:{ledger}:{id}",
        ),
        route("/act", "urn:iki:gonk:act"),
        // Ledger #4577: a workspace as a page in ikigai-ui's shell (`crate::workspace_page`),
        // the shell's own artifacts by the paths its template links, and the screen's forms.
        route(
            crate::workspace_page::PAGE_PATH,
            crate::workspace_page::PAGE_TEMPLATE,
        ),
        route(
            crate::workspace_page::REGION_PATH,
            crate::workspace_page::REGION_TEMPLATE,
        ),
        route(
            crate::workspace_page::SINK_PATH,
            crate::workspace_page::SINK_TEMPLATE,
        ),
        route(
            crate::workspace_page::VIEW_PATH,
            crate::workspace_page::VIEW_TEMPLATE,
        ),
        route(
            crate::workspace_page::LENS_PATH,
            crate::workspace_page::LENS_TEMPLATE,
        ),
        route("/ui/tokens.css", ikigai_ui::TOKENS_CSS),
        route("/ui/shell.js", "urn:iki:ui:shell.js"),
        route("/ui/htmx", "urn:iki:ui:htmx"),
        route(
            "/ui/scene-renderer.js",
            "urn:iki:gonk:ui:door:artifact:scene-renderer.js",
        ),
        route("/ui/base.css", "urn:iki:gonk:ui:door:artifact:base.css"),
        route("/sparql", "urn:iki:gonk:sparql"),
        route("/sparql/results", "urn:iki:gonk:fragment:sparql"),
        route("/render-rules", "urn:iki:gonk:render-rules"),
        route("/display-rules", crate::display::IRI),
        route(
            "/l/{ledger}/group/label/{label}",
            "urn:iki:gonk:page:group:ledger:{ledger}:label:{label}",
        ),
        // Ledger #2006: a named view, answered by the hub's views space under the caller's
        // capability (`crate::views`). It answers what its target answers, page or not.
        route("/view/{name}", "urn:iki:gonk:view:{name}"),
        // Ledger #3238: one name's resolution, under the caller's capability. The name is ONE
        // raw segment (`{+iri}`, percent-encoded by `render::linkify`), because an IRI carries
        // `:` and `/`; the tail binding of `resolution::TEMPLATE` holds it whole.
        route(
            crate::resolution::PATH_TEMPLATE,
            crate::resolution::TEMPLATE,
        ),
        // Ledger #2099: the Views page and its one write, the form adapter. No per-route
        // `cap`, for the reason `/queue/decide` takes none.
        route(crate::views_page::PAGE_PATH, crate::views_page::PAGE_IRI),
        route(crate::views_page::SAVE_PATH, crate::views_page::SAVE_IRI),
        route("/auth/{op}", "urn:iki:gonk:passkey:{op}"),
        // The shared UI artifacts (ledger #2834), by their own names and listed before gonk's
        // own files: the first row that matches is the one that answers.
        route("/static/tokens.css", ikigai_ui::TOKENS_CSS),
        route("/static/shell.js", "urn:iki:ui:shell.js"),
        route("/static/htmx.min.js", "urn:iki:ui:htmx"),
        route("/static/{name}", "urn:iki:gonk:asset:{name}"),
        route("/k", crate::k::K_IRI),
        // The review queue (ledger #444): the page, the section it swaps, and the
        // one write a human makes on it. `/queue/decide` takes no per-route `cap`
        // for the reason the browse rows do not — a route ceiling would REPLACE the
        // per-request capability, and with it the `Host` and cross-site checks that
        // make a POST safe on a machine with a browser open.
        route("/queue", crate::queue::QUEUE_IRI),
        route("/queue/rows", crate::queue::ROWS_IRI),
        route("/queue/decide", crate::queue::DECIDE_IRI),
        // Ledger #506: one batch decline, fanned out to the same Sink per member — no
        // per-route `cap`, for the same reason as `/queue/decide`.
        route(crate::batch::BATCH_PATH, crate::batch::BATCH_IRI),
        // The header's depth badge, polled every `queue::BADGE_EVERY`. It is a GET
        // of a fragment like `/queue/rows`, and it is the trigger's only liveness
        // signal — see `queue::Badge`.
        route("/queue/depth", crate::queue::BADGE_IRI),
        // Ledger #375: this process's instance id, polled by every open page to tell
        // that the server has restarted since it loaded.
        route(
            crate::instance::INSTANCE_PATH,
            crate::instance::INSTANCE_IRI,
        ),
        // The browse family's landing page. ⚠ It must be listed BEFORE the
        // `/browse/{p1}…` arities below — not for precedence (the patterns cannot
        // both match: this one has no segment after `/browse`) but because reading
        // the table top to bottom should meet the door before its depths.
        route("/browse", crate::k::ROOTS_IRI),
        // The Layers page (ledger #1675). Its poll is a literal path listed first: `~` is
        // not a layer-name character, so it can never be a layer's page. No per-route `cap`,
        // for the reason the Queue's rows take none.
        route(crate::layers_view::WAIT_PATH, crate::layers_view::WAIT_IRI),
        // The header's unread count (ledger #1700), a literal path beside the page's poll.
        route(
            crate::layers_view::COUNT_PATH,
            crate::layers_view::COUNT_IRI,
        ),
        route(crate::layers_view::PAGE_PATH, crate::layers_view::PAGE_IRI),
        // Ledger #3883: one tab of the Layers page. Before `/layers/{layer}/say`, which a
        // two-segment path could also match.
        route(
            crate::layers_view::KIND_PAGE_PATH,
            crate::layers_view::KIND_PAGE_TEMPLATE,
        ),
        // Onboarding (ledger #2009): read-only; approval is the owner's socket alone.
        route(crate::onboard::PAGE_PATH, crate::onboard::PAGE_IRI),
        // Ledger #3285: the feeds, and what a person does there.
        route(
            crate::layers_view::FEEDS_PATH,
            crate::layers_view::FEEDS_IRI,
        ),
        route(
            crate::layers_view::SUBSCRIBE_PATH,
            crate::layers_view::SUBSCRIBE_IRI,
        ),
        route(crate::layers_view::ASK_PATH, crate::layers_view::ASK_IRI),
        // Ledger #3291: joining and leaving a host's public feeds; a passkey's grant needs
        // `urn:cap:gonk:feeds:join` for either.
        route(crate::feeds_join::JOIN_PATH, crate::feeds_join::JOIN_IRI),
        route(crate::feeds_join::LEAVE_PATH, crate::feeds_join::LEAVE_IRI),
        // Ledger #3695: the inquiry client's views, and each view's actions under its own base,
        // so an action returns to the page its button was on. No per-route `cap`, for the reason
        // `/queue/decide` takes none: the pages check the caller's inquiry tokens themselves.
        route(crate::inquiry::VIEW_PATH, crate::inquiry::VIEW_TEMPLATE),
        route(crate::inquiry::ACTION_PATH, crate::inquiry::ACTION_TEMPLATE),
        route("/layers/{layer}", crate::layers_view::LAYER_PAGE_TEMPLATE),
        route("/layers/{layer}/say", crate::layers_view::SAY_TEMPLATE),
        // ★ A layer file is someone else's bytes: served as `application/octet-stream`, and
        // SANDBOXED besides, so an HTML "file" opened by address runs no script as this origin.
        Route {
            csp: Some(crate::layers_view::FILE_CSP.to_string()),
            ..route(
                "/layers/{layer}/file/{id}",
                crate::layers_view::FILE_TEMPLATE,
            )
        },
    ]
    .into_iter()
    // Ledger #3721: a repository's harness, and each of its resources at a path of its own.
    .chain(
        crate::harness::ROUTES
            .iter()
            .map(|(path, iri)| route(path, iri)),
    )
    .chain(browse_routes())
    .collect()
}

/// The paths this door answers as gonk's own: every row of [`edge_config`]'s route table, plus
/// the mechanical families gonk serves and documents (`/iki/…` for the ledger and the store,
/// `/script/…`, `/nl/…`). A path ending in `/` covers what lies UNDER it only; any other
/// covers itself and what lies under it; `/` is the home page alone.
///
/// It exists for [`crate::render::rehome`]: a stored link at gonk's old origin is rewritten only
/// when its path is one of these, so a link to anything else on that port is left alone. `tests/doors.rs` holds it to the route table, so a route added there and
/// forgotten here fails a test rather than leaving its old links pointing at the old port.
pub const GONK_PATHS: [&str; 34] = [
    "/",
    "/l",
    crate::dashboard::PAGE_PATH,
    crate::decision::PAGE_PATH,
    "/act",
    "/sparql",
    "/render-rules",
    "/display-rules",
    crate::instance::INSTANCE_PATH,
    "/view/",
    "/resolution/",
    crate::views_page::PAGE_PATH,
    crate::harness::PAGE_PATH,
    "/auth/",
    "/static/",
    "/k",
    "/rev/",
    "/queue",
    "/browse",
    "/layers",
    crate::layers_view::FEEDS_PATH,
    crate::inquiry::PATH,
    crate::onboard::PAGE_PATH,
    // The RDF Toolbox's rows ([`crate::toolbox::routes`]), when `gonk.toolbox.dist` adds them.
    crate::toolbox::PATH,
    // A deployment's own pages ([`crate::face::routes`]), when `gonk.face` adds them.
    "/face/",
    "/iki/",
    "/script/",
    "/nl/",
    crate::batch::BATCH_PATH,
    // The workspace page (ledger #4577, [`crate::workspace_page`]) and the shell's artifacts.
    "/workspace/",
    "/workspace-region/",
    "/workspace-sink/",
    "/lens/",
    "/ui/",
];

/// Whether `path` (no query, no fragment) is one of [`GONK_PATHS`].
///
/// ```
/// use ikigai_gonk::doors::is_gonk_path;
/// assert!(is_gonk_path("/l/default/item/739"));
/// assert!(is_gonk_path("/browse"));
/// assert!(is_gonk_path("/browse/urn:repo:x:tree"));
/// assert!(is_gonk_path("/"));
/// assert!(is_gonk_path("/l"));
/// assert!(!is_gonk_path("/lx"));
/// assert!(!is_gonk_path("/iki"));
/// assert!(!is_gonk_path("/browsex"));
/// assert!(!is_gonk_path("/other/service/page"));
/// ```
pub fn is_gonk_path(path: &str) -> bool {
    GONK_PATHS.iter().any(|p| match *p {
        "/" => path == "/",
        p if p.ends_with('/') => path.len() > p.len() && path.starts_with(p),
        p => path == p || (path.starts_with(p) && path.as_bytes().get(p.len()) == Some(&b'/')),
    })
}

/// How many path segments a `/browse/` URL may carry — see `browse_routes` below.
pub const BROWSE_DEPTH: usize = 16;

/// `/browse/{iri}` → `urn:iki:gonk:page:browse:{iri}`, enumerated once per path DEPTH.
///
/// ⚠ **A route pattern's `{var}` captures exactly ONE path segment**, and the browse family's
/// file IRIs carry slashes (`urn:repo:ikigai-core:file:crates/ikigai-vocab/src/lib.rs`), so
/// a single route cannot match them and `ikigai-web`'s table has no trailing-segment
/// capture. The arity is therefore written out — `{+p1}`, `{+p1}/{+p2}`, … — and the IRI
/// template rejoins the captures with `/`, which is lossless: an IRI has no spaces, so
/// unlike the `/k/` command (which is why [`crate::k`] carries its command as an argument)
/// it survives the trip through a decoded path.
///
/// ★ Every capture is the RAW spelling, `{+pN}`, and it has to be. Since `ikigai-web` 0.1.37 a
/// plain `{var}` is STRICT (ledger #740): it refuses a value carrying any of `: / ? # [ ] @`
/// with a final 400, because in an ordinary route a `:` in one segment addresses a deeper
/// resource than the route names. Here that IS the design — a capture is a piece of an IRI
/// (`urn:repo:ikigai-gonk:file:src`), so a strict `{pN}` would refuse every browse URL there
/// is. The same `captures` string feeds the pattern and the template, so both sides say
/// `{+pN}`, which is what the library requires before it treats a variable as raw (a pattern
/// and a template that disagree are strict). What the door reaches does not change: through
/// 0.1.36 every variable was raw, so `{+pN}` is the old behavior spelled explicitly, and the
/// expansion still lands under `urn:iki:gonk:page:browse:`, read under the caller's capability.
///
/// Since `ikigai-web` 0.1.30 an ENCODED slash (`%2F`) is data inside its segment rather than a
/// separator, so `/browse/urn:repo:x:file:src%2Flib.rs` is one segment and takes the depth-1
/// route — and reaches the same start IRI as the unencoded spelling, because the capture
/// carries the decoded `/`. A link that encodes a file path whole therefore never counts
/// against [`BROWSE_DEPTH`]. (`tests/browse.rs` pins the two spellings meet.)
///
/// Past [`BROWSE_DEPTH`] no route matches, the path takes the library's mechanical mapping
/// and the answer is a 404 — the bound REFUSES rather than serving a truncated name. Sixteen
/// against the four the deepest repository here needs; the ceiling is a report to the hub
/// (the library wants a trailing-segment capture), not a number worth tuning.
fn browse_routes() -> Vec<Route> {
    (1..=BROWSE_DEPTH)
        .map(|depth| {
            let captures = (1..=depth)
                .map(|n| format!("{{+p{n}}}"))
                .collect::<Vec<_>>()
                .join("/");
            Route {
                pattern: format!("/browse/{captures}"),
                iri_template: crate::k::BROWSE_PAGE_TEMPLATE.replace("{start}", &captures),
                redirect: None,
                cap: None,
                cors: None,
                csp: None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::{Arc, Mutex};

    use ikigai_core::{Space, SpaceKind};

    use super::{UiShared, UI_SERVED};

    /// The UI layer's topology describes the doors it answers, [`UI_SERVED`], and none of the
    /// other resources `ikigai_ui::space()` binds (ledger #3824).
    #[test]
    fn the_ui_layer_topology_lists_exactly_what_it_serves() {
        let ui = UiShared(ikigai_ui::space());
        let topology = ui.topology();
        assert_eq!(topology.id, ui.id());
        let SpaceKind::EndpointSpace { doors } = topology.kind else {
            panic!("the UI layer is an endpoint space: {:?}", topology.kind);
        };
        let names: Vec<&str> = doors.iter().map(|door| door.endpoint.as_str()).collect();
        assert_eq!(
            names.iter().copied().collect::<BTreeSet<_>>(),
            UI_SERVED.into_iter().collect::<BTreeSet<_>>(),
        );
        assert_eq!(names.len(), UI_SERVED.len(), "one door per name: {names:?}");
    }

    /// ★ Ledger #5072: the agent lane's token never rides a request on the HTTP door. A
    /// passkey grant that names it reaches the door through the session's scopes, and the
    /// door's anonymous and public lists are dropped too, on our own page and on another
    /// page's navigation alike. The same scopes off the door keep it (`Capability::scoped`).
    #[test]
    fn the_http_door_strips_the_agent_lane_from_every_capability() {
        use crate::budget::AGENT_LANE;
        use ikigai_core::Capability;

        let lane = AGENT_LANE.to_string();
        let read = "urn:cap:ledger:read:default".to_string();
        let bind: std::net::SocketAddr = "127.0.0.1:1062".parse().unwrap();
        let door = super::HttpDoor {
            anonymous: vec![read.clone(), lane.clone()],
            public: vec![lane.clone()],
            bind,
            passkeys: None,
            anonymous_sparql_budget_ms: 1_000,
            public_origin: None,
            workspaces: None,
        };
        let granted = vec![read.clone(), lane.clone()];
        assert!(Capability::scoped(granted.clone()).allows(AGENT_LANE));
        let identity = crate::identity::Identity {
            enrolled: crate::identity::Enrolled {
                credential_id: "bGFwdG9w".to_string(),
                person: "urn:iki:gonk:person:agent".to_string(),
                rp_id: "localhost".to_string(),
                grants: vec!["agent".to_string()],
                label: "agent".to_string(),
                public_key: "AAAA".to_string(),
                sign_count: 0,
            },
            scopes: granted,
            expires: u64::MAX,
            write_expires: u64::MAX,
            restore: Vec::new(),
            signed_out: 0,
        };
        let request = |site: &str, mode: &str| ikigai_web::HttpRequest {
            method: "GET".to_string(),
            headers: vec![
                ("host".to_string(), "127.0.0.1:1062".to_string()),
                ("sec-fetch-site".to_string(), site.to_string()),
                ("sec-fetch-mode".to_string(), mode.to_string()),
            ],
            path: "/l/default".to_string(),
            raw_target: "/l/default".to_string(),
            query: Vec::new(),
            body: Vec::new(),
            peer: Some("127.0.0.1".parse().unwrap()),
        };
        for (site, mode) in [("same-origin", "navigate"), ("same-site", "navigate")] {
            let request = request(site, mode);
            for who in [Some(&identity), None] {
                let scopes = super::http_scopes_for(&door, &request, who);
                assert!(
                    !scopes.iter().any(|s| s == AGENT_LANE),
                    "{site} {} carries the lane: {scopes:?}",
                    who.map_or("anonymous", |_| "signed in"),
                );
                assert!(!Capability::scoped(scopes.clone()).allows(AGENT_LANE));
                assert!(
                    scopes.iter().any(|s| s == super::HTTP_DOOR_MARKER),
                    "{scopes:?}"
                );
            }
        }
        // The rest of the grant is untouched: only the lane goes.
        let ours =
            super::http_scopes_for(&door, &request("same-origin", "navigate"), Some(&identity));
        assert!(ours.contains(&read), "{ours:?}");
    }

    /// ★ A GET of `/auth/session?content=<token>` is refused at the edge, and the access line
    /// the refusal writes carries neither the token nor the `content` name (ledger #3841).
    #[test]
    fn a_token_in_an_auth_url_is_refused_and_never_logged() {
        let token = "s3cr3t-session-token-0123456789";
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let into = Arc::clone(&lines);
        let log = crate::access::AccessLog::to(
            crate::access::Door::Http,
            Arc::new(move |l: &str| into.lock().unwrap().push(l.to_string())),
        );
        let bind: std::net::SocketAddr = "127.0.0.1:1062".parse().unwrap();
        let door = super::HttpDoor {
            anonymous: Vec::new(),
            public: Vec::new(),
            bind,
            passkeys: None,
            anonymous_sparql_budget_ms: 1_000,
            public_origin: None,
            workspaces: None,
        };
        let admit = super::http_admit_with(door, Some(log));
        for method in ["GET", "HEAD", "POST", "DELETE"] {
            let request = ikigai_web::HttpRequest {
                method: method.to_string(),
                headers: vec![
                    ("host".to_string(), "127.0.0.1:1062".to_string()),
                    ("sec-fetch-site".to_string(), "same-origin".to_string()),
                    ("origin".to_string(), "http://127.0.0.1:1062".to_string()),
                ],
                path: "/auth/session".to_string(),
                raw_target: format!("/auth/session?as=json&content={token}"),
                query: vec![
                    ("as".to_string(), "json".to_string()),
                    ("content".to_string(), token.to_string()),
                ],
                body: Vec::new(),
                peer: None,
            };
            let refused = admit(&request).expect("refused at the edge");
            assert_eq!(refused.status, 400, "{method}");
            assert!(!refused.reason.contains(token), "{method}");
        }
        let lines = lines.lock().unwrap();
        let access: Vec<&String> = lines
            .iter()
            .filter(|l| l.contains(" log:Access "))
            .collect();
        assert_eq!(access.len(), 4, "{lines:?}");
        for line in lines.iter() {
            assert!(!line.contains(token), "a token in the log: {line}");
            assert!(!line.contains("content"), "{line}");
        }
    }
}
