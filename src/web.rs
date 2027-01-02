//! gonk's HTML face: pages, htmx fragments, the form adapter, SPARQL, passkeys, assets.
//!
//! ```text
//! /                          urn:iki:gonk:page:home                 Source  the first readable ledger
//! /l                         urn:iki:gonk:page:ledgers              Source  every readable ledger, counted
//! /dashboard                 urn:iki:gonk:page:dashboard            Source  the first tab, as /dashboard/ledgers
//! /dashboard/ledgers         urn:iki:gonk:page:dashboard:ledgers    Source  a chart per readable ledger
//! /dashboard/agents          urn:iki:gonk:page:dashboard:agents     Source  an agent table per readable ledger
//! /dashboard/panel/{tab}     urn:iki:gonk:fragment:dashboard-panel:{tab}      Source  a tab's panel, fetched on a switch
//! /dashboard/cache           urn:iki:gonk:page:dashboard:cache      Source  the kernel's cache, for urn:cap:kernel:inspect
//! /dashboard/system          urn:iki:gonk:page:dashboard:system     Source  this server's health, for urn:cap:gonk:system:read
//! /dashboard/part/{part}     urn:iki:gonk:fragment:dashboard-part:{part}      Source  one part of those two, as polled
//! /dashboard/chart/{ledger}  urn:iki:gonk:fragment:dashboard-chart:{ledger}   Source  one chart, polled
//! /dashboard/agents/{ledger} urn:iki:gonk:fragment:dashboard-agents:{ledger}  Source  one agent table, polled
//! /dashboard/agents-note     urn:iki:gonk:fragment:dashboard-agents-note      Source  the minute the tables are as of, polled
//! /l/{ledger}                urn:iki:gonk:page:ledger:{ledger}      Source  a ledger, filtered
//! /l/{ledger}/lifecycle      urn:iki:gonk:page:lifecycle:{ledger}   Source  ordered states and item counts
//! /l/{ledger}/items          urn:iki:gonk:fragment:items:{ledger}   Source  the same, as a fragment
//! /l/{ledger}/rev            urn:iki:gonk:fragment:rev:ledger:{ledger}   Source  the ledger's revision token, polled
//! /decision                  urn:iki:gonk:page:decision             Source  what waits for the reader's decision, every readable ledger
//! /decision/rows             urn:iki:gonk:fragment:decision         Source  its body without the frame, for the live update
//! /rev/decision              urn:iki:gonk:fragment:rev:decision     Source  its change token, from memory
//! /rev/ledgers              urn:iki:gonk:fragment:rev:ledgers      Source  /l's token: every readable ledger's, joined
//! /rev/stalled              urn:iki:gonk:fragment:rev:stalled      Source  /dashboard/stalled's token
//! /l/{ledger}/facet          urn:iki:gonk:fragment:facet:ledger:{ledger} Source  whole-match label/priority counts, HTML or JSON
//! /l/{ledger}/item/{id}      urn:iki:gonk:page:item:{ledger}:{id}   Source  one item
//! /l/{ledger}/item/{id}/card urn:iki:gonk:fragment:item:{…}:{id}    Source  the same, as a fragment
//! /act                       urn:iki:gonk:act                       Sink    a form → one ledger action
//! /sparql                    urn:iki:gonk:sparql                    Source/Sink  editor, or the SPARQL 1.1 Protocol by conneg
//! /sparql/results            urn:iki:gonk:fragment:sparql           Source  results as a fragment
//! /auth/{op}                 urn:iki:gonk:passkey:{op}              Sink    passkey ceremonies, sessions
//! /static/tokens.css         urn:iki:ui:tokens.css                  Source  the shared tokens (ikigai-ui)
//! /static/shell.js           urn:iki:ui:shell.js                    Source  the shared shell script
//! /static/htmx.min.js        urn:iki:ui:htmx                        Source  the shared, pinned htmx
//! /static/{name}             urn:iki:gonk:asset:{name}              Source  gonk.css, gonk.js
//! /k?c={command}             urn:iki:gonk:k                         Source/Sink  the browse faces' adapter
//! /browse/{+iri}             urn:iki:gonk:page:browse:{+iri}        Source  the page they render inside (raw: colons and all)
//! ```
//!
//! The last two are [`crate::k`] — the door `ikigai-browse`'s HTML faces are authored
//! against. They are pages of this face and bound with the rest of it; what is different
//! about them, and why the command travels as an argument here, is that module's own doc.
//!
//! These are bound ONLY in the HTTP door's kernel ([`crate::doors::http_kernel`]): the socket
//! and QUIC doors serve exactly the hub's catalog, as before.
//!
//! # ★ Every page is a transform of a graph face
//!
//! A ledger page is `urn:iki:ledger:{ledger}:items as=text/turtle`; an item page is
//! `…:item:{id} as=text/turtle`. Both are issued under the CALLER's capability, re-serialized
//! as RDF/XML and rendered by one stylesheet keyed on `rdf:type` ([`crate::render`]). Nothing
//! here reads the store directly or builds a page from anything but those graphs and the
//! view triples added to them.
//!
//! # ★ Every form issues an action the manifold already offers
//!
//! htmx posts a form as `application/x-www-form-urlencoded`, and `ikigai-web` hands that body
//! to one resource as `content` — so a form cannot post straight to
//! `urn:iki:ledger:close`, whose `item` must arrive as an argument. `Act` is the adapter,
//! and it is deliberately unable to do anything the ledger does not already declare:
//!
//! - the target is always `urn:iki:ledger:{ledger}:{action}` (or `:item:{id}`), built by
//!   `ikigai-ledger`'s own naming, never a free IRI;
//! - the verb must be one the target DESCRIBES, and every argument a name that verb's
//!   `ActionSpec` DECLARES — checked against the hub's live `describe()`, so a form field the
//!   manifold does not know is refused rather than dropped;
//! - it runs under the caller's capability, so the ledger's own checks decide.
//!
//! That is the same contract a manifold-driven form renderer will need later; this adapter is
//! what it will post to.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use ikigai_core::{
    ActionSpec, ArgRef, ArgSpec, Capability, Description, Endpoint, EndpointSpace, Error, Exact,
    InputSource, Invocation, Iri, Kernel, ReprType, Representation, Request, Result, UriTemplate,
    Verb,
};
use ikigai_ledger::Ledger;
use oxigraph::model::NamedOrBlankNode;
use serde_json::{json, Value};

use crate::identity::{self, Passkeys, Purpose, SignedIn};
use crate::quic;
use crate::render::{self, element, envelope, Graph};
use crate::rows;
use crate::rules::{self, Rules};

mod facet;
pub use facet::{FacetDocument, LabelCount, PriorityCount, FACET_SCHEMA};
mod group;
pub mod rev;

const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";
const XSD_NON_NEGATIVE_INTEGER: &str = "http://www.w3.org/2001/XMLSchema#nonNegativeInteger";
const LEDGER_NS: &str = "https://ikigai-rs.dev/ns/ledger#";
const DCTERMS: &str = "http://purl.org/dc/terms/";
pub(crate) const HTML: &str = "text/html";

// The row bound — `ROWS`, `MAX_ROWS`, `rows_wanted` — is `crate::rows`, shared with the
// review queue so one `?limit` means one thing on both pages (ledger #480).

/// ★ **The listing reads only the rows it draws, and asks the ledger how many there are**
/// (ledger #419). It used to read up to 2000 items through the Turtle face and count the
/// graph, so a page of fifty paid for two thousand, and a set past that cap could only be
/// reported as a floor (`2000+`). Since ikigai-ledger 0.6.1 the ledger answers both halves
/// itself: `offset=` pages by ITEM, and its JSON face carries `total`, a COUNT query over the
/// same filter. So the page draws `limit` rows from `offset`, states the ledger's total, and
/// a set of any size is reachable a page at a time.
///
/// ★ Since ikigai-ledger 0.9.0 the total is its OWN resource, `urn:iki:ledger:{L}:count`
/// (ledger #1128, #1198): the same filter and the same COUNT, and nothing else. Reading it
/// through `items limit=1` as JSON also paid for that face's corpus check, two scans of the
/// whole graph for an `unreadable` list this page never reads: seven store queries for one
/// number on a cold render, where `count` runs one (`tests/ledger_count_1198.rs`).
const TOTAL_FACE: &str = "application/json";

/// The listing shell's slot for its rows — see [`render::chunk`].
const ITEMS_SLOT: &str = "items";

/// The listing shell's slot for its chart ([`crate::dashboard`]).
const CHART_SLOT: &str = "chart";

/// What the HTML face is built from.
pub struct Web {
    /// The hub — for `describe()` in `Act`. Every REQUEST goes through the invocation.
    pub hub: Arc<Kernel>,
    /// The ledgers listed first: `gonk.http.ledger`.
    pub ledgers: Vec<String>,
    /// The browse roots this server was configured with (`gonk.browse.root`), by NAME —
    /// the `{root}` in `urn:repo:{root}:tree`. Empty when no root is configured, in which
    /// case `main` wires no browse space at all and the header offers no way in.
    ///
    /// ⚠ The names only. The paths are the mount's business ([`crate::browse::wire`]);
    /// a page never needs one, and holding one here would put a filesystem path one
    /// rendering mistake away from a caller who may not read the root it belongs to.
    ///
    /// ★ LIVE since ledger [#2154](http://localhost:1062/l/default/item/2154): the set a root
    /// added or removed while gonk runs replaces ([`crate::roots::RootNames`]). A test hands
    /// a fixed one with `vec![…].into()`.
    pub browse_roots: crate::roots::RootNames,
    // ★ **No `review` field, and its absence is the shape of ledger
    // [#466](http://localhost:1060/l/default/item/466)'s fix.** This face used to hold the
    // trigger so the Queue page could count its inbox directly — the only way to reach a
    // number that lived behind `urn:cap:space:read`, a token this server mints for nobody
    // ([#464](http://localhost:1060/l/default/item/464)). The depth is a RESOURCE now
    // (`urn:iki:gonk:review:depth`) with a floor of its own, so the page reads it through
    // the kernel under the caller's capability like everything else, and this face holds no
    // process state about the queue at all.
    /// The passkey relying party.
    pub passkeys: Arc<Passkeys>,
    /// The render rules in effect, as Turtle — the TEXT, not a parsed table, because the
    /// text is what `urn:iki:gonk:render-rules` serves and what the renderer resolves back.
    /// [`crate::rules::DEFAULT_RULES`] unless this deployment named its own file.
    pub rules: Arc<str>,
    /// Validated deployment display rules and the exact Turtle served as a resource.
    pub display: crate::display::Rules,
    /// Which severities the Queue page asks a human about (`gonk.queue.serious`), and what
    /// the header badge counts as serious. Ledger
    /// [#496](http://localhost:1060/l/default/item/496).
    pub queue: crate::config::QueuePolicy,
    /// What tells the header badge a root's pending count may have moved
    /// ([`crate::watch::Epochs`], ledger [#667](http://localhost:1060/l/default/item/667)):
    /// the [`crate::watch::RootWatch`]'s, when the roots are watched. `None` and the badge
    /// re-reads every root's findings on every poll, as it did before — which is the only
    /// honest thing to do when nothing would say a count had changed.
    pub epochs: Option<Arc<crate::watch::Epochs>>,
    /// Whether this server serves the RDF Toolbox at [`crate::toolbox::PATH`] (a
    /// `gonk.toolbox.dist` line, ledger [#1933](http://localhost:1062/l/default/item/1933)), so
    /// the header offers it (ledger [#2021](http://localhost:1062/l/default/item/2021)). No key,
    /// no entry: a header link to a `/toolbox` that answers `404` is a door nobody should be
    /// shown, the rule ledger #442 set for Browse.
    pub toolbox: bool,
    /// The names of the deployment's own pages this server serves (`gonk.face`,
    /// [`crate::face`], ledger [#3199](http://localhost:1062/l/default/item/3199)), each offered
    /// in the add-on row under the header at `/face/name/{name}/`, in config order (ledger
    /// [#3279](http://localhost:1062/l/default/item/3279)). Empty for none, and no row.
    pub faces: Vec<String>,
    /// Which row each holder counts in on the Dashboard's Agents tab (`gonk.holder.alias`, ledger
    /// [#3034](http://localhost:1062/l/default/item/3034)).
    pub holder_aliases: crate::holders::HolderAliases,
    /// A deployment's own stylesheets and scripts (`gonk.page.style`, `gonk.page.script`,
    /// [`crate::page_assets`], ledger [#3379](http://localhost:1062/l/default/item/3379)), linked
    /// from every page drawn through the shared head unless the page is asked for in safe mode.
    /// Empty for none, and every page is as it was.
    pub page_assets: crate::page_assets::PageAssets,
    /// Named sets of ledgers declared with `gonk.project`.
    pub projects: crate::projects::Projects,
    /// The owner whose inquiry client this server mounts (`gonk.inquiry.owner`,
    /// [`crate::inquiry`], ledger [#3695](http://localhost:1062/l/default/item/3695)), so the
    /// header offers it to a caller holding that owner's read token. `None`: no client, no link.
    pub inquiry: Option<String>,
    /// The workspace store (ledger [#3960](http://localhost:1062/l/default/item/3960),
    /// [`crate::workspace_store`]): every version of every person's workspace atoms, kept under
    /// gonk's data directory (`<data home>/workspaces`). `None`: no workspace name is bound,
    /// and a read or a save of one answers `404` as before.
    pub workspaces: Option<crate::workspace_store::Versions>,
    /// The per-ledger revision counters and this process's epoch (ledger #5080, [`rev::Revs`]).
    pub revs: rev::Revs,
    /// What the decision page treats as needing a person (`gonk.decision.label`, ledger #5268,
    /// [`crate::decision`]).
    pub decision: crate::decision::Settings,
}

/// Bind the face.
pub fn space(web: Arc<Web>) -> EndpointSpace {
    space_with(web, Arc::default())
}

/// [`space`], its Harness page and resources reading the harness packs `packs` binds, and the
/// root descriptions they are matched against (ledger #3786, [`crate::packs`]).
pub fn space_with(web: Arc<Web>, packs: Arc<crate::packs::Config>) -> EndpointSpace {
    let operator_web = Arc::clone(&web);
    let template = |t: &str| UriTemplate::parse(t).expect("a constant template");
    let space = EndpointSpace::new()
        .bind(
            Exact::new("urn:iki:gonk:page:home"),
            LedgerView {
                web: Arc::clone(&web),
                shape: Shape::Home,
            },
        )
        .bind(
            Exact::new(LEDGERS_IRI),
            LedgersIndex {
                web: Arc::clone(&web),
            },
        )
        .bind(
            Exact::new(crate::dashboard::PAGE_IRI),
            crate::dashboard::DashboardPage {
                web: Arc::clone(&web),
                tab: crate::dashboard::Tab::Ledgers,
            },
        )
        // A URL per tab, and what a switch fetches (ledger #2971).
        .bind(
            Exact::new(crate::dashboard::LEDGERS_PAGE_IRI),
            crate::dashboard::DashboardPage {
                web: Arc::clone(&web),
                tab: crate::dashboard::Tab::Ledgers,
            },
        )
        .bind(
            Exact::new(crate::dashboard::AGENTS_PAGE_IRI),
            crate::dashboard::DashboardPage {
                web: Arc::clone(&web),
                tab: crate::dashboard::Tab::Agents,
            },
        )
        .bind(
            Exact::new(crate::dashboard::LEDGERS_PANEL_IRI),
            crate::dashboard::PanelFragment {
                web: Arc::clone(&web),
                tab: crate::dashboard::Tab::Ledgers,
            },
        )
        .bind(
            Exact::new(crate::dashboard::AGENTS_PANEL_IRI),
            crate::dashboard::PanelFragment {
                web: Arc::clone(&web),
                tab: crate::dashboard::Tab::Agents,
            },
        )
        // What an open Dashboard polls (ledger #2967).
        .bind(
            template(crate::dashboard::CHART_TEMPLATE),
            crate::dashboard::ChartFragment {
                web: Arc::clone(&web),
            },
        )
        .bind(
            template(crate::dashboard::AGENTS_TEMPLATE),
            crate::agents::AgentFragment {
                web: Arc::clone(&web),
            },
        )
        .bind(
            Exact::new(crate::dashboard::NOTE_IRI),
            crate::dashboard::NoteFragment,
        )
        // The agents' summaries (ledger #2820) — see [`crate::agents`].
        .bind(
            template(crate::agents::QUESTION_TEMPLATE),
            crate::agents::QuestionText,
        )
        .bind(
            Exact::new(crate::agents::AGENTS_IRI),
            crate::agents::Agents {
                web: Arc::clone(&web),
            },
        )
        // ⚠ The longer grammar first: a template's variable matches across colons, so the agent's
        // would take an answer's IRI as a holder, and it asks for its answers by that IRI.
        .bind(
            template(crate::agents::ANSWER_TEMPLATE),
            crate::agents::Answer {
                web: Arc::clone(&web),
            },
        )
        .bind(
            template(crate::agents::TOTAL_TEMPLATE),
            crate::agents::Total,
        )
        .bind(
            template(crate::agents::AGENT_TEMPLATE),
            crate::agents::Agent {
                web: Arc::clone(&web),
            },
        )
        .bind(
            Exact::new(crate::agents::VIEW_IRI),
            crate::agents::AgentView {
                web: Arc::clone(&web),
            },
        )
        // A repository's harness and its firings (ledger #3721) — see [`crate::harness`].
        .bind(
            template(crate::harness::CONTROL_TEMPLATE),
            crate::harness::Thing {
                web: Arc::clone(&web),
                packs: Arc::clone(&packs),
                kind: crate::harness::Kind::Control,
            },
        )
        .bind(
            template(crate::harness::GUIDE_TEMPLATE),
            crate::harness::Thing {
                web: Arc::clone(&web),
                packs: Arc::clone(&packs),
                kind: crate::harness::Kind::Guide,
            },
        )
        .bind(
            template(crate::harness::INCIDENT_TEMPLATE),
            crate::harness::Thing {
                web: Arc::clone(&web),
                packs: Arc::clone(&packs),
                kind: crate::harness::Kind::Incident,
            },
        )
        .bind(
            template(crate::harness::COVERAGE_TEMPLATE),
            crate::harness::Coverage {
                web: Arc::clone(&web),
                packs: Arc::clone(&packs),
            },
        )
        .bind(
            template(crate::harness::FIRING_TEMPLATE),
            crate::harness::FiringDay {
                web: Arc::clone(&web),
                packs: Arc::clone(&packs),
            },
        )
        .bind(
            crate::packs::DescriptionGrammar,
            crate::packs::DescriptionEndpoint {
                web: Arc::clone(&web),
                packs: Arc::clone(&packs),
            },
        )
        .bind(
            Exact::new(crate::harness::PAGE_IRI),
            crate::harness::HarnessPage {
                web: Arc::clone(&web),
                packs: Arc::clone(&packs),
            },
        )
        .bind(
            template("urn:iki:gonk:page:ledger:{ledger}"),
            LedgerView {
                web: Arc::clone(&web),
                shape: Shape::Page,
            },
        )
        .bind(
            template(facet::TEMPLATE),
            facet::Facet {
                web: Arc::clone(&web),
            },
        )
        .bind(
            template(rev::TEMPLATE),
            rev::LedgerRev {
                web: Arc::clone(&web),
            },
        )
        .bind(
            template(rev::INDEX_TEMPLATE),
            rev::AggregateRev {
                web: Arc::clone(&web),
                which: rev::Aggregate::Index,
            },
        )
        .bind(
            template(rev::HARNESS_TEMPLATE),
            rev::HarnessRev {
                web: Arc::clone(&web),
                packs: Arc::clone(&packs),
            },
        )
        .bind(template(rev::VIEWS_TEMPLATE), rev::ViewsRev)
        .bind(
            template(rev::BROWSE_TEMPLATE),
            rev::BrowseRev {
                web: Arc::clone(&web),
            },
        )
        .bind(
            template(rev::STALLED_TEMPLATE),
            rev::AggregateRev {
                web: Arc::clone(&web),
                which: rev::Aggregate::Stalled,
            },
        )
        .bind(
            template("urn:iki:gonk:fragment:items:{ledger}"),
            LedgerView {
                web: Arc::clone(&web),
                shape: Shape::Fragment,
            },
        )
        .bind(
            template("urn:iki:gonk:page:item:{ledger}:{id}"),
            ItemView {
                web: Arc::clone(&web),
                full: true,
            },
        )
        .bind(
            template("urn:iki:gonk:fragment:item:{ledger}:{id}"),
            ItemView {
                web: Arc::clone(&web),
                full: false,
            },
        )
        .bind(
            template("urn:iki:gonk:page:lifecycle:{ledger}"),
            LifecycleView {
                web: Arc::clone(&web),
            },
        )
        .bind(
            template("urn:iki:gonk:page:doctor:{ledger}"),
            DoctorView {
                web: Arc::clone(&web),
            },
        )
        .bind(
            Exact::new("urn:iki:gonk:act"),
            Act {
                web: Arc::clone(&web),
            },
        )
        .bind(
            Exact::new("urn:iki:gonk:sparql"),
            Sparql {
                web: Arc::clone(&web),
                fragment: false,
            },
        )
        .bind(
            Exact::new("urn:iki:gonk:fragment:sparql"),
            Sparql {
                web: Arc::clone(&web),
                fragment: true,
            },
        )
        .bind(
            template("urn:iki:gonk:passkey:{op}"),
            PasskeyDoor {
                passkeys: Arc::clone(&web.passkeys),
            },
        )
        .bind(
            Exact::new(rules::RULES_IRI),
            RenderRules {
                turtle: Arc::clone(&web.rules),
            },
        )
        .bind(
            Exact::new(crate::display::IRI),
            DisplayRules {
                turtle: Arc::clone(&web.display.turtle),
            },
        )
        .bind(
            template(group::TEMPLATE),
            group::Group {
                web: Arc::clone(&web),
            },
        )
        .bind(template("urn:iki:gonk:asset:{name}"), Asset)
        // Ledger #375: this process's instance id, which every full page also carries.
        .bind(
            Exact::new(crate::instance::INSTANCE_IRI),
            crate::instance::Instance,
        )
        // The browse family's door — see [`crate::k`]. Bound here because these are pages
        // of this face, reachable through the HTTP door and no other.
        .bind(
            Exact::new(crate::k::K_IRI),
            crate::k::KAdapter {
                web: Arc::clone(&web),
            },
        )
        .bind(
            Exact::new(crate::k::ROOTS_IRI),
            crate::k::BrowseRoots {
                web: Arc::clone(&web),
            },
        )
        .bind(
            template(crate::k::BROWSE_PAGE_TEMPLATE),
            crate::k::BrowseShell {
                web: Arc::clone(&web),
            },
        )
        // The review queue — see [`crate::queue`]. A page of this face like the others: it
        // reads `ikigai-browse`'s findings and writes its decisions under the CALLER's
        // capability, and binds nothing of its own behind the socket or QUIC.
        .bind(
            Exact::new(crate::queue::QUEUE_IRI),
            crate::queue::QueuePage {
                web: Arc::clone(&web),
                fragment: false,
            },
        )
        .bind(
            Exact::new(crate::queue::ROWS_IRI),
            crate::queue::QueuePage {
                web: Arc::clone(&web),
                fragment: true,
            },
        )
        .bind(
            Exact::new(crate::queue::DECIDE_IRI),
            crate::queue::Decide {
                web: Arc::clone(&web),
            },
        )
        // The batch decline (ledger #506) — see [`crate::batch`]. The same shape as the single
        // decision: a form adapter over the finding Sink, under the caller's capability.
        .bind(
            Exact::new(crate::batch::BATCH_IRI),
            crate::batch::Batch {
                web: Arc::clone(&web),
            },
        )
        // The header's live depth badge — see [`crate::queue::Badge`].
        .bind(
            Exact::new(crate::queue::BADGE_IRI),
            crate::queue::Badge::new(Arc::clone(&web)),
        )
        // The decision page (ledger #5268) — see [`crate::decision`]. Every read under the
        // CALLER's capability; it holds no state.
        .bind(
            Exact::new(crate::decision::PAGE_IRI),
            crate::decision::DecisionPage {
                web: Arc::clone(&web),
                data: false,
            },
        )
        .bind(
            Exact::new(crate::decision::DATA_IRI),
            crate::decision::DecisionPage {
                web: Arc::clone(&web),
                data: true,
            },
        )
        // Its body without the frame, and its change token (ledger #5269).
        .bind(
            Exact::new(crate::decision::ROWS_IRI),
            crate::decision::DecisionRows {
                web: Arc::clone(&web),
            },
        )
        .bind(
            Exact::new(crate::decision::REV_IRI),
            crate::decision::DecisionRev {
                web: Arc::clone(&web),
            },
        )
        // The Views page (ledger #2099) — see [`crate::views_page`]. It reads the views'
        // status and declaration and writes the declaration under the CALLER's capability.
        .bind(
            Exact::new(crate::views_page::PAGE_IRI),
            crate::views_page::ViewsPage {
                web: Arc::clone(&web),
            },
        )
        .bind(
            Exact::new(crate::views_page::SAVE_IRI),
            crate::views_page::SaveView {
                web: Arc::clone(&web),
            },
        );
    // The Dashboard's operator tabs (ledger #2972). Named after them: a bind clears a space's name,
    // which `tests/topology.rs` pins.
    // The item lens and the Dashboard lens (ledger #3959, [`crate::lenses`]): the data of the
    // item and Dashboard views above, so bound with them, in the pages and not the hub.
    let space = crate::lenses::bind(space);
    // The workspace store (ledger #3960): bound only when this server keeps one, under its
    // data directory. Each read and save is judged under the caller's own grant, and a person
    // holds one on their own partition alone ([`crate::grants::workspace_grants`]).
    let space = match &web.workspaces {
        Some(versions) => crate::workspace_store::bind(space, versions.clone()),
        None => space,
    };
    crate::dashboard::bind_operator(space, &operator_web)
        .named(crate::spaces::iri(crate::spaces::PAGES))
}

/// The page space the live HTTP door serves: [`space`], the layers pages, the inquiry client's
/// pages and `/onboard`.
///
/// `main` and `tests/topology.rs` both build it here, so the name the test reads is the name the
/// door has. It is named again after the last bind, because a bind clears a space's name
/// (ledger [#3038](http://localhost:1062/l/default/item/3038)): anonymous, the door's pages are
/// a skolem IRI in `urn:kernel:topology`, and a trace credits their hits to the door around them.
pub fn door_space(
    web: Arc<Web>,
    layers_view: impl Into<crate::layers_view::Views>,
    inquiry: Option<Arc<crate::inquiry::Inquiry>>,
) -> EndpointSpace {
    door_space_with(web, layers_view, Arc::default(), inquiry)
}

/// [`door_space`], the Harness reading the packs `packs` binds ([`space_with`]).
pub fn door_space_with(
    web: Arc<Web>,
    layers_view: impl Into<crate::layers_view::Views>,
    packs: Arc<crate::packs::Config>,
    inquiry: Option<Arc<crate::inquiry::Inquiry>>,
) -> EndpointSpace {
    let layers_view = layers_view.into().with_inquiry(inquiry.clone());
    let pages = crate::resolution::bind(
        space_with(Arc::clone(&web), packs),
        &web,
        layers_view.clone(),
    );
    let pages = crate::layers_view::bind(pages, &web, layers_view.clone());
    // The inquiry pages' revision token (ledger #4682), over the Layers page's copy.
    let pages = pages.bind(
        ikigai_core::Exact::new(crate::inquiry::REV_IRI),
        crate::inquiry::InquiryRev {
            views: layers_view.clone(),
        },
    );
    // The inquiry client's pages (ledger #3695): bound unconfigured too, to say so.
    let pages = crate::inquiry::bind(pages, &web, inquiry, layers_view);
    crate::onboard::bind_page(pages, &web).named(crate::spaces::iri(crate::spaces::PAGES))
}

// ------------------------------------------------------------------------------ shared

pub(crate) fn html(text: String) -> Representation {
    Representation::new(
        ReprType::new(HTML).with_param("charset", "utf-8"),
        text.into_bytes(),
    )
}

pub(crate) fn arg(name: &str, summary: &str) -> ArgSpec {
    ArgSpec::new(name).summary(summary).class(XSD_STRING)
}

pub(crate) fn theme_arg() -> ArgSpec {
    arg("theme", "the palette: auto follows the viewer's system").optional()
}

pub(crate) fn safe_arg() -> ArgSpec {
    arg(
        crate::page_assets::SAFE_ARG,
        "1 omits the deployment's stylesheets and scripts.",
    )
    .optional()
}

/// Page preferences are hints. Keep the existing fallbacks for unknown values.
fn page_inputs() -> [ArgSpec; 3] {
    [
        theme_arg().one_of(ikigai_ui::THEMES),
        safe_arg(),
        arg(
            "comments",
            "Show item comments newest first with `newest`, otherwise oldest first.",
        )
        .optional(),
    ]
}

/// Flat descriptions and explicit per-verb actions have separate input lists.
pub(crate) fn page_description(id: &str) -> Description {
    page_inputs()
        .into_iter()
        .fold(Description::new(id), Description::input)
}

pub(crate) fn page_action(verb: Verb) -> ActionSpec {
    page_inputs()
        .into_iter()
        .fold(ActionSpec::new(verb), ActionSpec::input)
}

pub(crate) fn as_html_arg() -> ArgSpec {
    arg("as", "The face: this resource serves HTML only.")
        .one_of([HTML])
        .default_value(HTML)
        .optional()
}

/// Refuse any `as` but HTML — a page is HTML, and a different answer is not a better one.
pub(crate) fn html_only(inv: &Invocation<'_>) -> Result<()> {
    match inv.optional_str("as")? {
        Some(asked) if bare(asked) != HTML => Err(Error::InvalidArgument {
            name: "as".to_string(),
            detail: format!("`{asked}` is not a face this page serves; it serves {HTML}"),
        }),
        _ => Ok(()),
    }
}

fn bare(media: &str) -> &str {
    media.split(';').next().unwrap_or(media).trim()
}

pub(crate) fn binding(inv: &Invocation<'_>, name: &str) -> Result<String> {
    inv.bindings
        .get(name)
        .map(str::to_string)
        .ok_or_else(|| Error::Endpoint(format!("no `{name}` captured by this resource's grammar")))
}

/// Read a text form field whose blank value clears the field. Decode before trimming so
/// a broken value never has the same meaning as a blank field.
pub(crate) fn optional_nonblank(inv: &Invocation<'_>, name: &str) -> Result<Option<String>> {
    Ok(inv
        .optional_str(name)?
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string))
}

/// Select a face for endpoints with a fixed set of representations.
pub(crate) fn response_face<'a>(
    inv: &Invocation<'_>,
    default: &'a str,
    served: &[&'a str],
) -> Result<&'a str> {
    let Some(asked) = inv.optional_str("as")?.map(bare) else {
        return Ok(default);
    };
    if let Some(face) = served.iter().copied().find(|face| bare(face) == asked) {
        Ok(face)
    } else {
        Err(Error::InvalidArgument {
            name: "as".to_string(),
            detail: format!(
                "`{asked}` is not a face this resource serves: {}",
                served.join(", ")
            ),
        })
    }
}

pub(crate) fn render_err(e: String) -> Error {
    Error::Endpoint(format!("rendering the page failed: {e}"))
}

/// The exact read grants for one ledger, checked up front so a page refuses with a typed
/// `Denied` naming the token rather than rendering an empty ledger.
pub(crate) fn require_read(capability: &Capability, ledger: &Ledger) -> Result<()> {
    for scope in [
        ledger.cap_read(),
        ikigai_store::cap_read_graph(&ledger.graph()),
    ] {
        if !capability.allows(&scope) {
            // Signed in is the request's principal: the door mints it into the capability on
            // reads as well as writes (`doors::http_cap`), so a refusal can say which of the
            // two it is (ledger #2021).
            let signed_in = capability.principal().is_some();
            return Err(Error::Denied(
                Lacking::ledger(ledger.name(), &scope)
                    .plain(signed_in)
                    .into(),
            ));
        }
    }
    Ok(())
}

/// The ledgers to list: the configured ones, then any the caller's grant names, keeping
/// only those with both read grants required by [`require_read`].
pub(crate) fn readable_ledgers(web: &Web, capability: &Capability) -> Vec<Ledger> {
    let mut names: Vec<String> = web.ledgers.clone();
    if let Ok(projects) = web.projects.snapshot() {
        for (_, members) in projects.iter() {
            for name in members {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
        }
    }
    if let Some(scopes) = capability.scopes() {
        for scope in scopes {
            if let Some(name) = scope.strip_prefix("urn:cap:ledger:read:") {
                if !names.iter().any(|n| n == name) {
                    names.push(name.to_string());
                }
            }
        }
    }
    names
        .iter()
        .filter_map(|n| Ledger::parse(n).ok())
        .filter(|l| require_read(capability, l).is_ok())
        .collect()
}

/// The header's navigation: one element per readable ledger, then the browse family's
/// entry point when this caller may read at least one root.
///
/// ★ The browse link is computed the same way the ledger links are — from what the caller
/// may READ, not from what the server has — so a caller is never offered a door that
/// answers it a 403. Ledger #442: before this, `/browse/{iri}` was reachable only by
/// typing an IRI, and a door nobody can find is most of the way to not having one.
pub(crate) fn nav(
    web: &Web,
    capability: &Capability,
    ledgers: &[Ledger],
    current: Option<&str>,
) -> String {
    nav_with(web, capability, ledgers, Here::from(current), None)
}

/// [`nav`] on a Layers page, whose header count polls with `count_query` (`quiet=1` on the
/// overview, `open={layer}` on a layer's page: see `crate::layers_view::Count`).
pub(crate) fn nav_on_layers(
    web: &Web,
    capability: &Capability,
    ledgers: &[Ledger],
    count_query: &str,
) -> String {
    nav_with(web, capability, ledgers, Here::Elsewhere, Some(count_query))
}

/// [`nav`] on the Views page, whose header link carries `aria-current`.
pub(crate) fn nav_on_views(web: &Web, capability: &Capability, ledgers: &[Ledger]) -> String {
    nav_with(web, capability, ledgers, Here::Views, None)
}

/// [`nav`] on the Feeds page, whose header link carries `aria-current`.
pub(crate) fn nav_on_feeds(web: &Web, capability: &Capability, ledgers: &[Ledger]) -> String {
    nav_with(web, capability, ledgers, Here::Feeds, None)
}

/// [`nav`] on an inquiry view, whose header link carries `aria-current`.
pub(crate) fn nav_on_inquiry(web: &Web, capability: &Capability, ledgers: &[Ledger]) -> String {
    nav_with(web, capability, ledgers, Here::Inquiry, None)
}

/// [`nav`] on the Dashboard, whose header link carries `aria-current`.
pub(crate) fn nav_on_dashboard(web: &Web, capability: &Capability, ledgers: &[Ledger]) -> String {
    nav_with(web, capability, ledgers, Here::Dashboard, None)
}

/// [`nav`] on the decision page, whose header link carries `aria-current`.
pub(crate) fn nav_on_decision(web: &Web, capability: &Capability, ledgers: &[Ledger]) -> String {
    nav_with(web, capability, ledgers, Here::Decision, None)
}

/// Where in the ledgers a page is, for the header's menu: one ledger's page (its link carries
/// `aria-current`), the `/l` index (its "All ledgers" link does), or anywhere else.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Here<'a> {
    Ledger(&'a str),
    /// The SPARQL editor selects a query ledger without navigating to its page.
    Sparql(&'a str),
    Index,
    /// The Views page: not in the ledgers, but its header link is the current page's.
    Views,
    /// The Dashboard: over the ledgers, and its header link is the current page's.
    Dashboard,
    /// The decision page: over the ledgers, and its header link is the current page's.
    Decision,
    /// The Feeds page: its header link is the current page's.
    Feeds,
    /// An inquiry view: its header link is the current page's.
    Inquiry,
    Elsewhere,
}

impl<'a> From<Option<&'a str>> for Here<'a> {
    fn from(current: Option<&'a str>) -> Here<'a> {
        current.map_or(Here::Elsewhere, Here::Ledger)
    }
}

#[derive(Clone, Copy)]
enum HeaderGate {
    Ledger,
    Decision,
    Root,
    Queue,
    Layers,
    Inquiry,
    Views,
    Onboard,
    Always,
    Toolbox,
}

/// Header link? Only if people open it on purpose from anywhere. Its group is whose it is:
/// gonk's work, someone else's, or a tool acting on gonk. At most six per group.
/// Deployment pages go in Add-ons; put the gate beside the link and count withheld grants.
const HEADER_LINKS: [(&str, &str, &str, &str, HeaderGate); 12] = [
    // Dashboard charts the ledgers the caller reads, so it needs at least one (#2542).
    (
        "dashboard-link",
        "work",
        "Dashboard",
        crate::dashboard::PAGE_PATH,
        HeaderGate::Ledger,
    ),
    // Offer Decisions only for work the caller may decide in a ledger or the Queue (#5283,
    // #444). Keep it on the page itself since cross-site arrivals can lack session scopes.
    // A count would cost another poll on every page.
    (
        "decision-link",
        "work",
        "Decisions",
        crate::decision::PAGE_PATH,
        HeaderGate::Decision,
    ),
    // Browse needs at least one repository the caller can read.
    (
        "browse",
        "work",
        "Browse",
        crate::k::ROOTS_PATH,
        HeaderGate::Root,
    ),
    // Harness reads a repository too, so it shares the Browse gate (#3721).
    (
        "harness-link",
        "work",
        "Harness",
        crate::harness::PAGE_PATH,
        HeaderGate::Root,
    ),
    // Reading a root alone cannot decide a finding. Queue also needs urn:cap:annotate
    // (#444). Poll here so a depth that stops falling can reveal a dead review watcher
    // even before someone opens the Queue (#466).
    (
        "queue",
        "work",
        "Queue",
        crate::queue::QUEUE_PATH,
        HeaderGate::Queue,
    ),
    // Only Layers readers should see the link (#1675). One poll covers unread counts
    // across all layers (#1700). Repeat even the first poll so a restart cannot silence
    // the badge before an answer schedules the next poll (#1705).
    (
        "layers-link",
        "outside",
        "Layers",
        crate::layers_view::PAGE_PATH,
        HeaderGate::Layers,
    ),
    // Feeds are subscribed layers and share their read scope (#3285).
    (
        "feeds-link",
        "outside",
        "Feeds",
        crate::layers_view::FEEDS_PATH,
        HeaderGate::Layers,
    ),
    // The mounted inquiry client requires the owner's read token (#3695).
    (
        "inquiry-link",
        "outside",
        "Inquiries",
        crate::inquiry::PENDING_PATH,
        HeaderGate::Inquiry,
    ),
    // Only readers of the views declaration can open this page without a 403 (#2099).
    (
        "views-link",
        "tool",
        "Views",
        crate::views_page::PAGE_PATH,
        HeaderGate::Views,
    ),
    // Only show Onboard where nodes can join and the caller can read pending requests (#2009).
    (
        "onboard-link",
        "tool",
        "Onboard",
        crate::onboard::PAGE_PATH,
        HeaderGate::Onboard,
    ),
    (
        "sparql-link",
        "tool",
        "SPARQL",
        "/sparql",
        HeaderGate::Always,
    ),
    // When configured, Toolbox files are public reads (#2021, #3202). Both anonymous
    // loopback callers and live passkey sessions have them, so no grant check is needed.
    (
        "toolbox-link",
        "tool",
        "Toolbox",
        crate::toolbox::PATH,
        HeaderGate::Toolbox,
    ),
];

fn nav_with(
    web: &Web,
    capability: &Capability,
    ledgers: &[Ledger],
    here: Here<'_>,
    count_query: Option<&str>,
) -> String {
    let current = match here {
        Here::Ledger(name) | Here::Sparql(name) => Some(name),
        _ => None,
    };
    // ★ The header's picker (ledger #1888), FIRST: the stylesheet draws it where the one link
    // per ledger used to be. The `view:ledger` elements below stay for the SPARQL page's
    // `<select>`, which is a form value and keeps its own order.
    let mut out = ledger_menu(ledgers, here, &web.projects);
    let offers_queue = crate::queue::offers_queue(web, capability);
    let reads_a_root = !crate::k::readable_roots(web, capability).is_empty();
    let may_decide = offers_queue
        || ledgers
            .iter()
            .any(|ledger| crate::decision::may_decide(capability, ledger));
    let reads_layers = capability.allows(crate::layers_view::CAP_READ);
    let reads_inquiry = web
        .inquiry
        .as_ref()
        .is_some_and(|owner| capability.allows(&crate::inquiry::Token::Read.iri(owner)));
    let count_url = match count_query {
        Some(query) => format!("{}?{query}", crate::layers_view::COUNT_PATH),
        None => crate::layers_view::COUNT_PATH.to_string(),
    };
    // Ledger elements are also used by the SPARQL form, independently of navigation.
    for ledger in ledgers {
        out.push_str(&element(
            "ledger",
            &[
                ("name", ledger.name()),
                ("href", &ledger_href(ledger)),
                (
                    "current",
                    if Some(ledger.name()) == current {
                        "true"
                    } else {
                        "false"
                    },
                ),
            ],
            "",
        ));
    }
    for group in ["work", "outside", "tool"] {
        let mut children = String::new();
        for (key, link_group, label, path, gate) in HEADER_LINKS {
            let allowed = match gate {
                HeaderGate::Ledger => !ledgers.is_empty(),
                HeaderGate::Decision => may_decide || here == Here::Decision,
                HeaderGate::Root => reads_a_root,
                HeaderGate::Queue => offers_queue,
                HeaderGate::Layers => reads_layers,
                HeaderGate::Inquiry => reads_inquiry,
                HeaderGate::Views => capability.allows(&crate::views::read_grant()),
                HeaderGate::Onboard => crate::onboard::offers_page(web, capability),
                HeaderGate::Always => true,
                HeaderGate::Toolbox => web.toolbox,
            };
            if group != link_group || !allowed {
                continue;
            }
            let mut attributes = vec![("href", path), ("label", label)];
            let current = match key {
                "dashboard-link" => here == Here::Dashboard,
                "decision-link" => here == Here::Decision,
                "layers-link" => count_query.is_some(),
                "feeds-link" => here == Here::Feeds,
                "inquiry-link" => here == Here::Inquiry,
                "views-link" => here == Here::Views,
                "sparql-link" => matches!(here, Here::Sparql(_)),
                _ => false,
            };
            if current {
                attributes.push(("current", "true"));
            }
            if key == "queue" {
                attributes.push(("depth-url", crate::queue::BADGE_PATH));
                attributes.push(("every", crate::queue::BADGE_EVERY));
            } else if key == "layers-link" {
                attributes.push(("count-url", &count_url));
                attributes.push(("every", crate::queue::BADGE_EVERY));
            }
            children.push_str(&element(key, &attributes, ""));
        }
        if !children.is_empty() {
            out.push_str(&crate::render::wrap(
                "nav-group",
                &[("name", group)],
                &children,
            ));
        }
    }
    // ★ A deployment's own pages (ledger [#3199](http://localhost:1062/l/default/item/3199)),
    // in the add-on row under the header (ledger #3279). Ungated on the toolbox's rule: each face's read is one of the
    // door's public reads (`main`, `Face::grants`, `HttpDoor::public`), and what the face's scripts then fetch is
    // judged under the viewer's own capability.
    for name in &web.faces {
        let href = format!("{}/{name}/", crate::face::PATH);
        out.push_str(&element(
            "face-link",
            &[("href", href.as_str()), ("name", name.as_str())],
            "",
        ));
    }
    // ★ A deployment's own stylesheets and scripts (ledger #3379): the shell links them last in
    // its head and says so in its footer, unless the page was asked for with `safe=1`.
    out.push_str(&web.page_assets.view());
    if withholds(web, capability, reads_a_root, offers_queue) {
        out.push_str(&element(
            "withheld",
            &[
                ("signed-out", WITHHELD_SIGNED_OUT),
                ("signed-in", WITHHELD_SIGNED_IN),
            ],
            "",
        ));
    }
    // ★ A sign-in that cannot succeed says so BEFORE it is pressed (ledger #1847). With no passkey
    // enrolled the system's dialog is all a person gets, and its failure (on WSL2 the Windows
    // dialog, then an iPhone QR) says nothing about gonk. The ledger in the command is one this
    // caller already reads, so the sentence tells a signed-out visitor nothing new.
    if web.passkeys.none_enrolled() {
        let ledger = ledgers.first().map_or("<ledger>", Ledger::name);
        out.push_str(&element(
            "first-passkey",
            &[(
                "command",
                &format!("ikigai-gonk passkey invite <name> --ledger {ledger}=write"),
            )],
            "",
        ));
    }
    out
}

/// [`nav`] for a page drawn OUTSIDE any invocation: the refusal page the HTTP door writes for
/// an error a browser navigated to (`crate::refusal`, ledger
/// [#2021](http://localhost:1062/l/default/item/2021)), with the request's own capability.
///
/// The header depends only on the caller's capability; no kernel invocation is needed.
pub(crate) fn nav_for(web: &Web, capability: &Capability) -> String {
    let ledgers = readable_ledgers(web, capability);
    nav_with(web, capability, &ledgers, Here::Elsewhere, None)
}

/// What the header says when `nav` has left out a section this server has (ledger
/// [#446](http://localhost:1062/l/default/item/446)) — signed out, and signed in under a grant
/// that does not reach it. Which of the two shows is `web/gonk.js`'s call, as for the sign-in
/// notices (`Lacking`).
///
/// ★ **An absence has no affordance to explain itself.** A section gated well is simply not
/// drawn, so a caller without the grant saw a complete-looking, smaller application and
/// concluded a feature was broken (Brian, signed out, looking for Browse). The header is the
/// one component present on every page that knows the caller's state, so it says so there.
///
/// ⚠ **Generic on purpose: it never says WHICH section.** Naming them would tell an
/// unauthenticated caller what this server offers, and a count says nearly as much. Nor does it
/// draw disabled links: that re-creates the door that answers a 403, which ledger #442 removed.
pub const WITHHELD_SIGNED_OUT: &str = "Some sections are hidden until you sign in.";

/// The signed-in half of [`WITHHELD_SIGNED_OUT`].
pub const WITHHELD_SIGNED_IN: &str = "Some sections are hidden: your grant does not include them.";

/// Whether [`nav`] left out a section this server HAS for want of this caller's grant: a
/// configured ledger it may not read, Browse when roots are configured and it reads none, or
/// the Queue when roots are configured and it is not offered one. A server with no roots has
/// no Browse or Queue to withhold, so their absence there says nothing.
fn withholds(web: &Web, capability: &Capability, reads_a_root: bool, offers_queue: bool) -> bool {
    let unread_ledger = web
        .ledgers
        .iter()
        .any(|name| Ledger::parse(name).is_ok_and(|ledger| !capability.allows(&ledger.cap_read())));
    let has_roots = !web.browse_roots.is_empty();
    unread_ledger || (has_roots && (!reads_a_root || !offers_queue))
}

// ------------------------------------------------------------------- the ledger picker

/// The ledgers index page, `/l` (ledger [#1888](http://localhost:1062/l/default/item/1888)).
pub const LEDGERS_IRI: &str = "urn:iki:gonk:page:ledgers";

/// [`LEDGERS_IRI`]'s path: the header menu's last link, "All ledgers".
pub const LEDGERS_PATH: &str = "/l";

/// Past this many readable ledgers the header's menu carries a filter box. Eight links read
/// at a glance; a ninth is where a person starts scanning.
pub const MENU_FILTER_PAST: usize = 8;

/// The header's ledger picker (ledger [#1888](http://localhost:1062/l/default/item/1888)):
/// one `view:ledger-menu` holding a `view:menu-ledger` per ledger in [`menu_order`], or nothing
/// at all when the caller may read no ledger.
///
/// ★ **A menu of LINKS, not a navigating `<select>`.** A select that navigates on change fails
/// WCAG 3.2.2 (On Input): arrowing through its options with the keyboard leaves the page on the
/// first press. The stylesheet draws a `<details>` that works with no script, and
/// `web/gonk.js` turns it into a disclosure button with `aria-expanded` and `aria-controls`.
///
/// ★ **The set is `ledgers`, which every caller passes from [`readable_ledgers`]**, the same
/// set the `/l` index lists, so nobody is offered a ledger the grant does not read.
///
/// ⚠ **No counts here, by measurement.** The menu first carried each ledger's open count, one
/// cacheable `urn:iki:ledger:{L}:count` read per ledger on every page. Measured warm over HTTP
/// on release builds (ledger #1888's PR, medians of 80): at 12 ledgers a ledger page took
/// 41 ms on main, 57 ms with the counted menu and 47 ms with this one; at 4 ledgers 38, 45 and
/// 42 ms. The counts were a cost every page paid per ledger, which is the thing that does not
/// scale, so they are on `/l` only. What remains (about half a millisecond per ledger) is the
/// stylesheet drawing the menu's markup.
fn ledger_menu(ledgers: &[Ledger], here: Here<'_>, projects: &crate::projects::Projects) -> String {
    let ordered = menu_order(ledgers);
    if ordered.is_empty() {
        return String::new();
    }
    let link = |ledger: &&Ledger| {
        element(
            "menu-ledger",
            &[
                ("name", ledger.name()),
                ("href", &ledger_href(ledger)),
                ("current", flag(here == Here::Ledger(ledger.name()))),
            ],
            "",
        )
    };
    let projects = projects.snapshot().unwrap_or_default();
    let mut grouped = HashSet::new();
    let mut groups = String::new();
    for (name, members) in projects.iter() {
        let readable: Vec<_> = ordered
            .iter()
            .filter(|l| members.iter().any(|m| m == l.name()))
            .collect();
        let Some(first) = readable.first() else {
            continue;
        };
        for ledger in &readable {
            grouped.insert(ledger.name());
        }
        let href = format!(
            "{}?projects={}",
            ledger_href(first),
            ikigai_fn::html::url_segment(name)
        );
        let links: String = readable.into_iter().map(link).collect();
        groups.push_str(&render::wrap(
            "menu-project",
            &[("name", name), ("href", &href)],
            &links,
        ));
    }
    let ungrouped: String = ordered
        .iter()
        .filter(|l| !grouped.contains(l.name()))
        .map(link)
        .collect();
    let has_projects = !groups.is_empty();
    let links = format!("{groups}{ungrouped}");
    let label = match here {
        Here::Ledger(name) | Here::Sparql(name) => format!("Ledger: {name}"),
        _ => "Ledgers".to_string(),
    };
    render::wrap(
        "ledger-menu",
        &[
            ("label", &label),
            ("single", flag(ordered.len() == 1 && !has_projects)),
            ("filter", flag(ordered.len() > MENU_FILTER_PAST)),
            ("all-href", LEDGERS_PATH),
            ("all-current", flag(here == Here::Index)),
        ],
        &links,
    )
}

/// The picker's order, and the `/l` index's: `default` first, then by name.
pub(crate) fn menu_order(ledgers: &[Ledger]) -> Vec<&Ledger> {
    let mut ordered: Vec<&Ledger> = ledgers.iter().collect();
    ordered.sort_by(|a, b| {
        b.is_default()
            .cmp(&a.is_default())
            .then_with(|| a.name().cmp(b.name()))
    });
    ordered.dedup_by(|a, b| a.name() == b.name());
    ordered
}

/// `/l/{ledger}`, through the shared encoder. A ledger name is already path-safe
/// (`Ledger::parse` admits `a-z 0-9 - _`), so this is the rule stated once rather than a
/// change in any URL. Every `/l/…` link this module builds starts here (UI conventions D5,
/// ledger [#1958](http://localhost:1062/l/default/item/1958)).
///
/// ```text
/// /l/default · /l/default/items · /l/default/item/12 · /l/default/doctor
/// ```
pub(crate) fn ledger_href(ledger: &Ledger) -> String {
    format!("/l/{}", ikigai_fn::html::url_segment(ledger.name()))
}

/// How many of `ledger`'s items have `status` (`open`, `closed`, `all`), by the ledger's own
/// COUNT under the caller's capability, or `None` when the caller may not read it.
async fn ledger_count(inv: &Invocation<'_>, ledger: &Ledger, status: &str) -> Option<usize> {
    let read = with(
        with(
            request(Verb::Source, &format!("{}count", ledger.prefix())).ok()?,
            "as",
            TOTAL_FACE,
        ),
        "status",
        status,
    );
    ledger_total(&fetch(inv, read).await.ok()?).ok()
}

/// `/l`: every ledger the caller may read, with its open and total counts, in the header
/// menu's order. Public like the home page: it lists only what [`readable_ledgers`] allows,
/// and a caller who may read none is told how to get one.
///
/// ⚠ No graph IRI column: no page this server renders names a ledger's own graph, so this one
/// does not start (the SPARQL page's cross-graph example names `default`'s, as text).
struct LedgersIndex {
    web: Arc<Web>,
}

#[async_trait]
impl Endpoint for LedgersIndex {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        html_only(inv)?;
        let ledgers = readable_ledgers(&self.web, inv.capability);
        let mut children = nav_with(&self.web, inv.capability, &ledgers, Here::Index, None);
        if ledgers.is_empty() {
            children.push_str(&Lacking::ledgers().element());
            let doc = envelope(
                "page",
                &[
                    ("view", "empty"),
                    ("full", "true"),
                    ("ui-theme", crate::render::theme_of(inv)),
                    (
                        "safe",
                        crate::page_assets::flag(crate::page_assets::safe_of(inv)),
                    ),
                    ("title", "No ledger to show"),
                ],
                &children,
            );
            return Ok(html(render::render(&doc, true).map_err(render_err)?));
        }
        let ordered = menu_order(&ledgers);
        for ledger in &ordered {
            let open = ledger_count(inv, ledger, "open")
                .await
                .map(|n| n.to_string());
            let total = ledger_count(inv, ledger, "all")
                .await
                .map(|n| n.to_string());
            let href = ledger_href(ledger);
            let mut attributes = vec![("name", ledger.name()), ("href", href.as_str())];
            if let Some(open) = open.as_deref() {
                attributes.push(("open", open));
            }
            if let Some(total) = total.as_deref() {
                attributes.push(("total", total));
            }
            children.push_str(&element("ledger-row", &attributes, ""));
        }
        let count = match ordered.len() {
            1 => "1 ledger you may read".to_string(),
            n => format!("{n} ledgers you may read"),
        };
        let doc = envelope(
            "page",
            &[
                ("view", "ledgers"),
                ("full", "true"),
                ("ui-theme", crate::render::theme_of(inv)),
                (
                    "safe",
                    crate::page_assets::flag(crate::page_assets::safe_of(inv)),
                ),
                ("title", "Ledgers"),
                ("count", &count),
            ],
            &children,
        );
        Ok(html(render::render(&doc, true).map_err(render_err)?))
    }

    fn name(&self) -> &str {
        "gonk-page-ledgers"
    }

    fn describe(&self) -> Description {
        page_description(self.name())
            .title("Every ledger, as a page")
            .summary(
                "Every ledger this caller may read, with its open and total counts, as an HTML \
                 page: the header menu's \"All ledgers\". A caller who may read none is told \
                 how to get one.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .input(as_html_arg())
            .output(HTML)
    }
}

/// What a page says when the caller's grant does not reach what it shows — ONE shape for
/// every page that can say it, so the pages cannot drift apart again (ledger
/// [#739](http://localhost:1060/l/default/item/739)).
///
/// Brian, 2026-10-05, on the sentence a signed-out visitor used to read first ("This
/// browser holds no grant naming a repository here. A grant names one root as
/// `urn:cap:browse:read:<root>` …"): *"kind of an obnoxious default error message."*
/// Capability IRIs are the wrong first thing to show somebody who simply has not signed in.
/// So there are two sentences and a footnote:
///
/// - **signed out**: one plain sentence and the way in — the page's notice carries its own
///   sign-in button — and no IRI anywhere visible;
/// - **signed in, and the grant does not cover this page**: one sentence naming what is
///   missing in words, with the exact grant behind a `<details>` for the operator who has to
///   fix it.
///
/// ★ **Which of the two shows is decided in the browser, and that is not a new heuristic.**
/// "Signed in" is [`crate::doors::http_principal`]: the session cookie through
/// [`Passkeys::identity`]. A page cannot ask it: `ikigai-web` hands the principal to WRITES
/// only (an argument is part of a read's cache key, so it never rides a read), and every page
/// here is a read. `web/gonk.js` already asks the same question of the same function on every
/// page — `/auth/session` is `Passkeys::identity` over the same cookie, and it is what draws
/// "Signed in as …" in the header — so the script picks the sentence from that answer. The
/// server renders both, signed-out visible: with scripting off there is no way to sign in
/// anyway, so the signed-out sentence is the right one to fall back to.
///
/// A typed refusal ([`Error::Denied`], written by `ikigai-web` as plain text with no page
/// around it) cannot carry a script or a control, so [`Lacking::plain`] says it in words. It
/// does know which of the two it is, though: the capability carries the request's principal
/// on reads too (`doors::http_cap`), so the refusal says ONE of the two sentences, never both
/// (ledger [#2021](http://localhost:1062/l/default/item/2021)).
pub(crate) struct Lacking {
    /// What a signed-out visitor reads, beside the sign-in button.
    pub signed_out: String,
    /// What a signed-in caller reads: what is missing, in words.
    pub signed_in: String,
    /// The exact grants, each with what it is for — secondary, for the operator.
    pub needs: Vec<(String, String)>,
}

impl Lacking {
    /// No repository is readable: the browse landing page and the browse shell.
    pub(crate) fn repositories() -> Lacking {
        Lacking {
            signed_out: "Sign in to browse the repositories.".to_string(),
            signed_in: "Your passkey's grant doesn't include any repository.".to_string(),
            needs: repository_grants(),
        }
    }

    /// This one repository is not readable: the browse shell opened on `urn:repo:{root}:…`.
    pub(crate) fn repository(root: &str) -> Lacking {
        Lacking {
            signed_out: format!("Sign in to browse the repository \"{root}\"."),
            signed_in: format!("Your passkey's grant doesn't include the repository \"{root}\"."),
            needs: vec![
                (
                    format!("{}{root}", ikigai_browse::CAP_PREFIX),
                    "to read this repository".to_string(),
                ),
                (
                    ikigai_browse::CAP_WILDCARD.to_string(),
                    "to read every repository".to_string(),
                ),
            ],
        }
    }

    /// No repository is readable, so no finding is: the review queue.
    pub(crate) fn findings() -> Lacking {
        Lacking {
            signed_out: "Sign in to review findings.".to_string(),
            signed_in: "Your passkey's grant doesn't include any repository, so there are no \
                        findings to show."
                .to_string(),
            needs: repository_grants(),
        }
    }

    /// No ledger is readable: the front page.
    pub(crate) fn ledgers() -> Lacking {
        Lacking {
            signed_out: "Sign in to read the ledgers.".to_string(),
            signed_in: "Your passkey's grant doesn't include any ledger.".to_string(),
            needs: vec![(
                "urn:cap:ledger:read:<ledger>".to_string(),
                "to read one ledger, with the store read token for its graph \
                     (`ikigai-gonk passkey invite <name> --ledger <ledger>=read` writes both)"
                    .to_string(),
            )],
        }
    }

    /// This ledger is not readable: a ledger or item page, refused by [`require_read`].
    pub(crate) fn ledger(name: &str, missing: &str) -> Lacking {
        Lacking {
            signed_out: format!("Sign in to read the ledger \"{name}\"."),
            signed_in: format!("Your passkey's grant doesn't include the ledger \"{name}\"."),
            needs: vec![(
                missing.to_string(),
                format!("to read the ledger \"{name}\""),
            )],
        }
    }

    /// The `view:signin` element the stylesheet renders: both sentences and the grants, the
    /// signed-in half hidden until `web/gonk.js` learns there is a session.
    pub(crate) fn element(&self) -> String {
        let needs: String = self
            .needs
            .iter()
            .map(|(iri, what)| element("need", &[("iri", iri), ("for", what)], ""))
            .collect();
        crate::render::wrap(
            "signin",
            &[
                ("signed-out", &self.signed_out),
                ("signed-in", &self.signed_in),
            ],
            &needs,
        )
    }

    /// The same words as plain text, for a refusal that has no page to stand in: the one
    /// sentence that fits the caller, then the grant on a line of its own, LAST, for the
    /// operator and for an agent reading the refusal (UI conventions D14).
    ///
    /// Signed out, it says where the sign-in is, because the refusal itself cannot carry the
    /// button. Signed in, it says only what the grant lacks: signing in again cures nothing.
    /// (Brian, 2026-10-20, on the single sentence that covered both: *"it's not an acceptable
    /// UX"*, ledger [#2021](http://localhost:1062/l/default/item/2021).)
    ///
    /// ```text
    /// Sign in to read the ledger "ventures". Sign in with passkey is in the header of every gonk page (the front page is /); then come back to this address.
    /// The grant it needs: urn:cap:ledger:read:ventures (to read the ledger "ventures")
    ///
    /// Your passkey's grant doesn't include the ledger "ventures".
    /// The grant it needs: urn:cap:ledger:read:ventures (to read the ledger "ventures")
    /// ```
    pub(crate) fn plain(&self, signed_in: bool) -> String {
        let needs: Vec<String> = self
            .needs
            .iter()
            .map(|(iri, what)| format!("{iri} ({what})"))
            .collect();
        let sentence = if signed_in {
            self.signed_in.clone()
        } else {
            format!("{} {SIGN_IN_WHERE}", self.signed_out)
        };
        format!("{sentence}\n{GRANT_LINE} {}", needs.join("; "))
    }
}

/// How `Lacking::plain` starts the line naming the grant, which comes last. The refusal
/// page (`crate::refusal`) reads the line back by it, so the two cannot drift apart.
pub const GRANT_LINE: &str = "The grant it needs:";

/// Where a signed-out reader of a typed refusal finds the sign-in: the refusal is plain text
/// and cannot carry the button itself (`Lacking::plain`).
pub const SIGN_IN_WHERE: &str = "Sign in with passkey is in the header of every gonk page \
                                 (the front page is /); then come back to this address.";

/// The two ways a grant reaches a repository, in `ikigai-browse`'s own spelling.
fn repository_grants() -> Vec<(String, String)> {
    vec![
        (
            format!("{}<root>", ikigai_browse::CAP_PREFIX),
            "to read one repository".to_string(),
        ),
        (
            ikigai_browse::CAP_WILDCARD.to_string(),
            "to read every repository".to_string(),
        ),
    ]
}

/// `2026-09-14T10:00:00.123Z` → `2026-09-14 10:00 UTC`.
/// Anything else is shown as written: the head is read with `get` and must be ASCII, so a
/// stored value with a wide character where the digits go cannot panic the page (ledger #1376).
pub(crate) fn when(iso: &str) -> String {
    match iso.get(..16).filter(|head| head.is_ascii()) {
        Some(head) if head.as_bytes()[10] == b'T' => {
            format!("{} {} UTC", &head[..10], &head[11..])
        }
        _ => iso.to_string(),
    }
}

fn flag(yes: bool) -> &'static str {
    if yes {
        "true"
    } else {
        "false"
    }
}

/// The "Close as" menu's words: `urn:iki:ledger:close`'s own `reason` set, read from the
/// contract this hub binds (ledger [#505](http://localhost:1062/l/default/item/505)), the way
/// the Queue reads its severity, decision and reason words (`crate::queue::one_of`). Before
/// this the stylesheet held a copy of `ikigai-ledger`'s close reasons that nothing guarded, so
/// a ledger release adding or renaming one left the page offering a word the ledger refuses.
///
/// ⚠ Each word is written as `view:closeReason "NN word"`, its place in the contract first:
/// [`Graph::rdfxml`] sorts a subject's values lexically, and xrust cannot sort by a sibling
/// (the module docs of `crate::render`), so a zero-padded position is what keeps the
/// contract's order, its default first. The stylesheet shows the part after the space.
/// A contract that declares no set adds nothing, and the form then sends no `reason` at all,
/// which the ledger reads as its own default.
fn enrich_close_reasons(graph: &mut Graph, hub: &Kernel, ledger: &Ledger) {
    let Some(words) = crate::queue::one_of(hub, &ledger.resource("close"), Verb::Sink, "reason")
    else {
        return;
    };
    for item in graph.subjects_of_type(&format!("{LEDGER_NS}Item")) {
        for (at, word) in words.iter().enumerate() {
            graph.view(&item, "closeReason", format!("{at:02} {word}"));
        }
    }
}

/// The view triples an item needs, added to `graph` in place.
///
/// Each item is enriched for the ledger its own IRI names, `ledger` only when it names none:
/// a union listing (ledger #3216) holds rows of several ledgers, and a row's link, actions
/// and grants are its own ledger's. `qualified` shows each row's number as `ledger#N`, which
/// a page of rows from several ledgers needs; one ledger's page shows `#N` (ledger #3215).
fn enrich_items(
    graph: &mut Graph,
    ledger: &Ledger,
    inv: &Invocation<'_>,
    list_status: &str,
    qualified: bool,
) {
    for item in graph.subjects_of_type(&format!("{LEDGER_NS}Item")) {
        let own = Ledger::item_iri(&item).map(|(own, _)| own);
        let ledger = own.as_ref().unwrap_or(ledger);
        let can_write = crate::admit::offers(inv.capability, &ledger.cap_write());
        let can_delete = crate::admit::offers(inv.capability, &ledger.cap_delete());
        let can_purge = crate::admit::offers(inv.capability, &ledger.cap_purge());
        let id = item
            .rsplit_once(":item:")
            .map(|(_, id)| id)
            .unwrap_or(&item)
            .to_string();
        let number = graph
            .value(&item, &format!("{LEDGER_NS}number"))
            .unwrap_or_default();
        let open = graph
            .value(&item, &format!("{LEDGER_NS}status"))
            .is_some_and(|s| s == format!("{LEDGER_NS}open"));
        let reason = graph
            .value(&item, &format!("{LEDGER_NS}closedReason"))
            .and_then(|iri| ikigai_ledger::vocabulary::close_reason_name(&iri).map(str::to_string));
        let priority = graph
            .value(&item, &format!("{LEDGER_NS}priority"))
            .map(|p| format!("p{p}"))
            .unwrap_or_else(|| "p-".to_string());
        let deferred = graph
            .value(&item, &format!("{LEDGER_NS}deferred"))
            .is_some_and(|d| d == "true");
        let kind = graph
            .values(&item, "http://www.w3.org/1999/02/22-rdf-syntax-ns#type")
            .into_iter()
            .find(|t| t != &format!("{LEDGER_NS}Item"));
        let title = graph
            .value(&item, &format!("{DCTERMS}title"))
            .unwrap_or_default();
        let body = graph
            .value(&item, &format!("{LEDGER_NS}body"))
            .unwrap_or_default();
        let created = graph
            .value(&item, &format!("{DCTERMS}created"))
            .unwrap_or_default();
        let modified = graph
            .value(&item, &format!("{DCTERMS}modified"))
            .unwrap_or_default();

        graph.view(&item, "iri", item.clone());
        graph.view(&item, "id", id.clone());
        // Each enrichment uses one ledger, including an outgoing-link partition. Keep
        // `short` qualified for action names; the visible number is local to that ledger.
        // A union qualifies both, the default ledger's rows too: `#12` alone is ambiguous.
        let (short, local) = if qualified {
            let both = format!("{}#{number}", ledger.name());
            (both.clone(), both)
        } else {
            (
                ledger.number(number.parse::<i64>().unwrap_or_default()),
                format!("#{number}"),
            )
        };
        graph.view(&item, "short", short);
        graph.view(&item, "localNumber", local);
        graph.view(&item, "href", format!("{}/item/{id}", ledger_href(ledger)));
        graph.view(&item, "ledger", ledger.name());
        graph.view(&item, "ledgerHref", ledger_href(ledger));
        graph.view(&item, "listStatus", list_status);
        graph.view(&item, "status", if open { "open" } else { "closed" });
        if let Some(reason) = reason {
            graph.view(&item, "reason", reason);
        }
        graph.view(&item, "priority", priority);
        graph.view(&item, "deferred", flag(deferred));
        if let Some(kind) = kind {
            graph.view(&item, "kind", kind);
        }
        graph.view(&item, "created", when(&created));
        graph.view(&item, "modified", when(&modified));
        graph.view(
            &item,
            "content",
            if body.is_empty() {
                title
            } else {
                format!("{title}\n\n{body}")
            },
        );
        // Ledger #5488: the item as this page draws it, sent back by every form that replaces
        // something (edit, close, reopen; close also the claim), so the ledger refuses a write
        // over a change the page never showed. Read from the same Turtle face the page draws.
        for (predicate, name) in [("digest", "ifDigest"), ("claimDigest", "ifClaimDigest")] {
            if let Some(value) = graph.value(&item, &format!("{LEDGER_NS}{predicate}")) {
                graph.view(&item, name, value);
            }
        }
        graph.view(&item, "canWrite", flag(can_write));
        graph.view(&item, "canDelete", flag(can_delete));
        graph.view(&item, "canPurge", flag(can_purge));
        // ★ Ledger #775 (ikigai-ledger 0.5.0): the lifecycle state, and the claim's kind and
        // lease, as words. The state is stored as its lifecycle's IRI
        // (`urn:iki:ledger:lifecycle:{lc}:{state}`); no state is the named state `filed`.
        let state = graph
            .value(&item, &format!("{LEDGER_NS}state"))
            .map(|iri| ikigai_ledger::lifecycle::state_name(&iri))
            .unwrap_or_else(|| ikigai_ledger::lifecycle::FILED.to_string());
        graph.view(&item, "state", state);
        if let Some(kind) = graph.value(&item, &format!("{LEDGER_NS}claimKind")) {
            graph.view(
                &item,
                "claimKind",
                kind.strip_prefix(LEDGER_NS).unwrap_or(&kind).to_string(),
            );
        }
        if let Some(expires) = graph.value(&item, &format!("{LEDGER_NS}leaseExpires")) {
            graph.view(&item, "leaseExpires", when(&expires));
        }
        if let Some(lease) = graph.value(&item, &format!("{LEDGER_NS}lease")) {
            graph.view(&item, "lease", lease);
        }
        // Ledger #3195: an expired lease is marked on the row, against the KERNEL clock the
        // ledger stamped the expiry from (`ikigai_ledger::claim`). Both sides are the ledger's
        // own `YYYY-MM-DDTHH:MM:SS.mmmZ`, so they compare as text. No clock, no mark: a page
        // that cannot tell says nothing rather than guess.
        if let (Some(expires), Some(now)) = (
            graph.value(&item, &format!("{LEDGER_NS}leaseExpires")),
            inv.now(),
        ) {
            let now = ikigai_ledger::sparql::iso8601(now.as_millis());
            graph.view(&item, "leaseExpired", flag(expires <= now));
        }
        // Who an open item waits on after a hand-back, in the ledger's own word for it.
        if let Some(awaiting) = graph.value(&item, &format!("{LEDGER_NS}awaiting")) {
            graph.view(
                &item,
                "awaiting",
                ikigai_ledger::model::awaiting_name(&awaiting).to_string(),
            );
        }

        // Links and about-targets become view nodes, because a repeated sub-element that needs
        // its item's IRI cannot reach it in xrust (no parent axis worth trusting, no variable).
        let mut order = 0;
        for (rel, removable) in [
            ("blocks", true),
            ("parent", true),
            ("related", true),
            ("about", false),
        ] {
            for target in graph.values(&item, &format!("{LEDGER_NS}{rel}")) {
                order += 1;
                let node = format!("urn:iki:gonk:view:link:{id}:{order}");
                graph.typed(&node, &format!("{}Link", render::VIEW_NS));
                graph.view(&node, "order", format!("{order:04}"));
                graph.view(&node, "rel", rel);
                graph.view(&node, "ledger", ledger.name());
                graph.view(&node, "id", id.clone());
                graph.view(&node, "item", item.clone());
                graph.view(&node, "target", target.clone());
                match Ledger::item_iri(&target) {
                    Some((other, _)) if removable => {
                        let target_id = target.rsplit_once(":item:").map(|(_, t)| t).unwrap_or("");
                        graph.view(
                            &node,
                            "href",
                            format!("{}/item/{target_id}", ledger_href(&other)),
                        );
                        graph.view(&node, "text", format!("{} {target_id}", other.name()));
                    }
                    _ => graph.view(&node, "text", target.clone()),
                }
                graph.view(&node, "canUnlink", flag(removable && can_write));
            }
        }
    }
    for comment in graph.subjects_of_type(&format!("{LEDGER_NS}Comment")) {
        let created = graph
            .value(&comment, &format!("{DCTERMS}created"))
            .unwrap_or_default();
        graph.view(&comment, "created", when(&created));
    }
}

/// A question's words on the item's page (ledger #5265, step 5 of the question design).
///
/// The Turtle face names a question (`ledger:question`) but not its state, so the item's JSON
/// face is read once, under the reader's own capability, and only when the page holds a
/// question: each question comment gets `view:questionState` (the ledger's own word),
/// `view:questionSays` (the sentence the page shows), and, only while it waits and the reader
/// may answer, `view:canAnswer` with the claim epoch the answer is sent at.
///
/// ★ The form is OFFERED by [`crate::admit::offers`], as every other form on the page: a
/// browser's navigation carries no proof of the passkey. The note itself is checked by the
/// ledger against the grant (`close:{ledger}` or `write:{ledger}`).
async fn enrich_questions(
    graph: &mut Graph,
    inv: &Invocation<'_>,
    passkeys: &Passkeys,
    ledger: &Ledger,
    id: &str,
) {
    let marked = graph
        .subjects_of_type(&format!("{LEDGER_NS}Comment"))
        .into_iter()
        .filter(|c| graph.value(c, &format!("{LEDGER_NS}question")).is_some())
        .count();
    if marked == 0 {
        return;
    }
    let Ok(read) = request(Verb::Source, &ledger.item(id)) else {
        return;
    };
    let Ok(bytes) = fetch(inv, with(read, "as", "application/json")).await else {
        return;
    };
    let Ok(document) = serde_json::from_slice::<ikigai_ledger::json::ItemDocument>(&bytes) else {
        return;
    };
    let may_answer = crate::decision::may_decide(inv.capability, ledger);
    // Who answered is named the way a comment's author is: a person's current label, read
    // from `clients.json` only when an answer names a passkey or a person.
    let labels = document
        .item
        .comments
        .iter()
        .filter_map(|c| c.answer.as_ref()?.by.as_deref())
        .any(|by| identity::passkey_credential(by).is_some() || identity::person_id(by).is_some())
        .then(|| passkeys.labels());
    for comment in &document.item.comments {
        if comment.kind != "question" {
            continue;
        }
        let state = comment.state.clone().unwrap_or_else(|| "ended".to_string());
        graph.view(&comment.id, "questionState", state.clone());
        graph.view(
            &comment.id,
            "questionSays",
            question_sentence(comment, |who| principal_label(who, labels.as_ref())),
        );
        if state == "waiting" && may_answer {
            graph.view(&comment.id, "canAnswer", "true");
            // The question's own IRI, which the form sends as `answers=` (ledger #5265 rework:
            // `@rdf:about` is empty where the form is drawn).
            graph.view(&comment.id, "iri", comment.id.clone());
            graph.view(&comment.id, "questionId", question_dom_id(&comment.id));
            if let Some(epoch) = comment.epoch {
                graph.view(&comment.id, "questionEpoch", epoch.to_string());
            }
            graph.view(&comment.id, "ledger", ledger.name());
            graph.view(&comment.id, "id", id.to_string());
            graph.view(&comment.id, "item", document.item.iri.clone());
        }
    }
}

/// A principal as the page names a comment's author: a passkey's or person's current label, a
/// QUIC client in its current spelling, and the IRI itself only when there is no label.
fn principal_label(who: &str, labels: Option<&BTreeMap<String, String>>) -> String {
    if let Some(label) = labels.and_then(|l| l.get(who)) {
        return label.clone();
    }
    match quic::client_fingerprint(who) {
        Some(fingerprint) => quic::client_iri(fingerprint),
        None => who.to_string(),
    }
}

/// A question's state in words, never by color or a sign alone. `name` says who answered, as
/// the page names a comment's author; the time is in the page's own format ([`when`]).
pub(crate) fn question_sentence(
    comment: &ikigai_ledger::json::Comment,
    name: impl Fn(&str) -> String,
) -> String {
    let from = comment
        .holder
        .as_deref()
        .map_or_else(String::new, |h| format!(" from {h}"));
    let epoch = comment
        .epoch
        .map_or_else(String::new, |e| format!(" at epoch {e}"));
    match comment.state.as_deref() {
        Some("waiting") => format!("Question{from}{epoch}, waiting for an answer."),
        Some("answered") => match &comment.answer {
            Some(answer) => format!(
                "Question{from}{epoch}, answered by {} at {}.",
                answer
                    .by
                    .as_deref()
                    .map_or_else(|| "an unnamed principal".to_string(), &name),
                when(&answer.at)
            ),
            None => format!("Question{from}{epoch}, answered."),
        },
        Some("withdrawn") => format!("Question{from}{epoch}, withdrawn, no longer waiting for an answer."),
        _ => format!(
            "Question{from}{epoch}, ended: the wait stopped with no answer, and the ledger cannot say why."
        ),
    }
}

/// An HTML id for a question's form, from its IRI: letters, digits and dashes only.
fn question_dom_id(iri: &str) -> String {
    let tail = iri.rsplit(':').next().unwrap_or(iri);
    let safe: String = tail
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("answer-{safe}")
}

/// `view:stateInFlight` for every item whose lifecycle state the lifecycle document declares
/// in flight, in place (ledger [#3195](http://localhost:1062/l/default/item/3195)).
///
/// The state's look is the lifecycle's, never a label's: the state IRI names its lifecycle
/// (`urn:iki:ledger:lifecycle:{lc}:{state}`), and that document is read once per lifecycle on
/// the page, through the hub, under the viewer's own capability, as the lifecycle page reads
/// it. An item with no state is `filed`, and no row is read for it. A document the viewer
/// cannot read, or one that does not parse, leaves the badge plain (its words still name the
/// state): the row is the item's, and a lifecycle read failing must not take the page down.
async fn enrich_states(graph: &mut Graph, inv: &Invocation<'_>) {
    let mut documents: BTreeMap<String, Option<ikigai_ledger::Lifecycle>> = BTreeMap::new();
    for item in graph.subjects_of_type(&format!("{LEDGER_NS}Item")) {
        let Some(state) = graph.value(&item, &format!("{LEDGER_NS}state")) else {
            continue;
        };
        let Some((lifecycle, _)) = state
            .strip_prefix(ikigai_ledger::lifecycle::PREFIX)
            .and_then(|rest| rest.rsplit_once(':'))
        else {
            continue;
        };
        let iri = format!("{}{lifecycle}", ikigai_ledger::lifecycle::PREFIX);
        if !documents.contains_key(&iri) {
            let read = match request(Verb::Source, &iri) {
                Ok(read) => with(read, "as", "text/turtle"),
                Err(_) => {
                    documents.insert(iri.clone(), None);
                    continue;
                }
            };
            let parsed = fetch(inv, read).await.ok().and_then(|bytes| {
                std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|text| ikigai_ledger::Lifecycle::parse(text).ok())
            });
            documents.insert(iri.clone(), parsed);
        }
        if let Some(Some(document)) = documents.get(&iri) {
            if document.state_by_iri(&state).is_some_and(|s| s.in_flight) {
                graph.view(&item, "stateInFlight", "true");
            }
        }
    }
}

/// `view:Child` nodes for every item's children, in place: the inbound `ledger:parent` edges
/// (ledger [#1501](http://localhost:1062/l/default/item/1501)).
///
/// Since ikigai-ledger 0.12.0 (ledger #1454) an item's Turtle face carries its children as the
/// triples that make them so, `<child> ledger:parent <item>`: the vocabulary has no inverse
/// property. [`enrich_items`] turns only OUTBOUND edges into [`render::VIEW_NS`] `Link` nodes,
/// so without this a page named its parent and never its children. The children cost no read
/// of their own: the ledger loads them with the item, in the query this page already pays
/// for (`tests/ledger_count_1198.rs`). Each child is named as the parent link names its
/// target, `{ledger} {id}`, because the item's face carries the child's IRI and nothing else
/// about it; a number or a title would be another read per child.
fn enrich_children(graph: &mut Graph) {
    let parent = format!("{LEDGER_NS}parent");
    for item in graph.subjects_of_type(&format!("{LEDGER_NS}Item")) {
        let id = item
            .rsplit_once(":item:")
            .map(|(_, id)| id)
            .unwrap_or(&item)
            .to_string();
        let mut children = graph.subjects_with(&parent, &item);
        children.retain(|child| child != &item);
        children.sort();
        for (order, child) in children.iter().enumerate() {
            let Some((other, _)) = Ledger::item_iri(child) else {
                continue;
            };
            let child_id = child.rsplit_once(":item:").map(|(_, t)| t).unwrap_or("");
            let node = format!("urn:iki:gonk:view:child:{id}:{}", order + 1);
            graph.typed(&node, &format!("{}Child", render::VIEW_NS));
            graph.view(&node, "order", format!("{:04}", order + 1));
            graph.view(&node, "item", item.clone());
            graph.view(&node, "target", child.clone());
            graph.view(
                &node,
                "href",
                format!("{}/item/{child_id}", ledger_href(&other)),
            );
            graph.view(&node, "text", format!("{} {child_id}", other.name()));
        }
    }
}

/// `view:browseRepo` for every `repo:<name>` label naming a root this caller may read, in place
/// (ledger [#2977](http://localhost:1062/l/default/item/2977)).
///
/// [`crate::k::readable_roots`] is the header's own test, `ikigai-browse`'s two exact ones, so a
/// label naming no root and a root this grant does not read add nothing: a link into a refusal
/// is worse than no link. The label itself stays a plain badge either way.
///
/// The value is `{href} {name}`, the same one-value shape as `view:closeReason`, because the
/// stylesheet cannot pair two repeated properties. A root's name may hold a space and its
/// href, encoded, never does, so the first space is the seam.
fn enrich_repo_labels(graph: &mut Graph, web: &Web, capability: &Capability) {
    let readable = crate::k::readable_roots(web, capability);
    for item in graph.subjects_of_type(&format!("{LEDGER_NS}Item")) {
        for label in graph.values(&item, &format!("{LEDGER_NS}label")) {
            let Some(root) = label.strip_prefix("repo:") else {
                continue;
            };
            if readable.iter().any(|name| name == root) {
                let tree = crate::k::tree_iri(&ikigai_fn::html::url_segment(root));
                graph.view(
                    &item,
                    "browseRepo",
                    format!("{}/{tree} {root}", crate::k::ROOTS_PATH),
                );
            }
        }
    }
}

/// `view:author` for every item and comment that carries `ledger:author`, in place.
///
/// An author that is a passkey IRI ([`identity::passkey_iri`] — what the door stamps on a
/// signed-in write, forwarded by [`Act`]) or a person IRI ([`identity::person_iri`], ledger
/// #4305) renders as its PERSON's CURRENT label, read
/// from `clients.json` the way the header's "Signed in as" is; a passkey since deleted
/// renders as the IRI's tail, so the attribution never vanishes. A QUIC client's name renders
/// in its CURRENT spelling ([`quic::client_iri`]) whichever one the store holds, so a machine
/// that wrote as `urn:iki:gonk:client:<fp>` before 2026-10-10 and as
/// `urn:iki:host:gonk:client:<fp>` after reads as one actor (ledger
/// [#1183](http://localhost:1060/l/default/item/1183)). Any other author — a plain name typed
/// at the cli — renders as itself. ★ The IRI stays in the store; only the face
/// translates, so a relabeled passkey keeps its history and the store never learns a
/// display name. The file is read at most once per render, and not at all when no author
/// on the page is a passkey.
///
/// ★ An author that is not its committer is a CLAIM (ledger #2836): `view:authorStatus` says so,
/// in `ikigai-ledger`'s own words, and `view:committer` names who wrote it down. A verified
/// author is the committer, so it adds nothing. Legacy free text carries no committer and stays
/// as it reads.
fn enrich_authors(graph: &mut Graph, passkeys: &Passkeys) {
    let author = format!("{LEDGER_NS}author");
    let committer = format!("{LEDGER_NS}committer");
    let source = format!("{LEDGER_NS}authorSource");
    let mut attributed: Vec<(String, String)> = Vec::new();
    for class in ["Item", "Comment"] {
        for subject in graph.subjects_of_type(&format!("{LEDGER_NS}{class}")) {
            if let Some(who) = graph.value(&subject, &author) {
                attributed.push((subject, who));
            }
        }
    }
    let labels = attributed
        .iter()
        .any(|(_, who)| {
            identity::passkey_credential(who).is_some() || identity::person_id(who).is_some()
        })
        .then(|| passkeys.labels());
    let tail = |who: &str| {
        identity::passkey_credential(who)
            .or_else(|| identity::person_id(who))
            .map(str::to_string)
    };
    // `stamped`: the write carries a committer, so a door stamped it. ★ A person IRI with no
    // committer can only be text someone typed before admission refused it as principal-shaped
    // (ledger #4305: every write since a door first stamped a person carries its committer),
    // so it reads as the text it is, never as that person's label.
    let shown = |who: String, stamped: bool| match (tail(&who), &labels) {
        (Some(_), _) if !stamped && identity::person_id(&who).is_some() => who,
        (Some(id), Some(labels)) => labels.get(&who).cloned().unwrap_or(id),
        _ => match quic::client_fingerprint(&who) {
            Some(fingerprint) => quic::client_iri(fingerprint),
            None => who,
        },
    };
    for (subject, who) in attributed {
        let stamped = graph.value(&subject, &committer).is_some();
        graph.view(&subject, "author", shown(who, stamped));
        let Some(words) = graph.value(&subject, &source).filter(|s| s != "committer") else {
            continue;
        };
        graph.view(
            &subject,
            "authorStatus",
            ikigai_ledger::attribution::author_status(Some(&words)).to_string(),
        );
        if let Some(by) = graph.value(&subject, &committer) {
            graph.view(&subject, "committer", shown(by, true));
        }
    }
}

/// Issue `request` and return its bytes.
pub(crate) async fn fetch(inv: &Invocation<'_>, request: Request) -> Result<Vec<u8>> {
    Ok(inv.issue(request).await?.bytes)
}

pub(crate) fn request(verb: Verb, iri: &str) -> Result<Request> {
    Ok(Request::new(
        verb,
        Iri::parse(iri).map_err(|e| Error::Endpoint(format!("`{iri}`: {e}")))?,
    ))
}

pub(crate) fn with(request: Request, name: &str, value: &str) -> Request {
    request.with_arg(name, ArgRef::Inline(value.as_bytes().to_vec()))
}

// ------------------------------------------------------------------------ ledger pages

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Home,
    Page,
    Fragment,
}

struct LedgerView {
    web: Arc<Web>,
    shape: Shape,
}

/// Render one ledger's listing — the page, the fragment, and the view `Act` returns.
/// What a listing request asks for: which items, and how much of the answer to draw.
struct Listing<'a> {
    /// `open`, `closed` or `all`.
    status: &'a str,
    /// A case-insensitive substring of the title.
    text: Option<&'a str>,
    labels: Option<&'a str>,
    without: Option<&'a str>,
    /// How many rows to render — see [`rows::rows_wanted`]. The filter above is what gets
    /// COUNTED; this is only what gets drawn.
    limit: Option<&'a str>,
    /// How many matching items to skip — see [`rows::offset_wanted`].
    offset: Option<&'a str>,
    /// `ledgers=`, as the viewer wrote it: the ledger's own union of these ledgers instead
    /// of the page's one (ikigai-ledger 0.20, ledger #3216). Passed through, never parsed for
    /// a decision here: the ledger chooses which of them the viewer may read.
    ledgers: Option<&'a str>,
    projects: Option<&'a str>,
    priority: Option<&'a str>,
    sort: Option<&'a str>,
    /// `phrase=`: words that must appear in order, next to each other, in one field
    /// (ikigai-ledger 0.26, ledger #4130).
    phrase: Option<&'a str>,
    /// The row whose close was refused, by its item's IRI, and what going ahead will do, in
    /// words for its button (ledger #5488).
    refused: Option<(&'a str, &'a str)>,
}

/// URL and presentation state only. Matching stays in the ledger and `facet::pattern`.
struct LabelFilters<'a> {
    labels: Option<&'a str>,
    without: Option<&'a str>,
    /// Not a label filter, but every link a label filter builds keeps it (ledger #3216).
    ledgers: Option<&'a str>,
    projects: Option<&'a str>,
    priority: Option<&'a str>,
    sort: Option<&'a str>,
    /// Not a label filter either; kept like `sort` (ledger #4130).
    phrase: Option<&'a str>,
}

enum LabelChange<'a> {
    Keep,
    Clear,
    Require(&'a str),
    Exclude(&'a str),
    RemoveRequired(&'a str),
    RemoveExcluded(&'a str),
}

impl LabelFilters<'_> {
    fn append(&self, mut query: String) -> String {
        for (name, value) in [
            ("labels", self.labels),
            ("without", self.without),
            ("ledgers", self.ledgers),
            ("projects", self.projects),
            ("priority", self.priority),
            ("sort", self.sort),
            ("phrase", self.phrase),
        ] {
            if let Some(value) = value.filter(|v| !v.is_empty()) {
                query.push_str(&format!("&{name}={}", ikigai_fn::html::url_segment(value)));
            }
        }
        query
    }

    // This splits terms for the controls, never to decide which items match.
    fn terms(value: Option<&str>) -> Vec<&str> {
        let mut terms = Vec::new();
        for term in value
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            if !terms.contains(&term) {
                terms.push(term);
            }
        }
        terms
    }

    fn url(&self, listing: &Listing<'_>, page: &str, change: LabelChange<'_>) -> String {
        let mut labels = Self::terms(self.labels);
        let mut without = Self::terms(self.without);
        match change {
            LabelChange::Keep => {}
            LabelChange::Clear => {
                labels.clear();
                without.clear();
            }
            LabelChange::Require(term) => {
                without.retain(|t| *t != term);
                if !labels.contains(&term) {
                    labels.push(term);
                }
            }
            LabelChange::Exclude(term) => {
                labels.retain(|t| *t != term);
                if !without.contains(&term) {
                    without.push(term);
                }
            }
            LabelChange::RemoveRequired(term) => labels.retain(|t| *t != term),
            LabelChange::RemoveExcluded(term) => without.retain(|t| *t != term),
        }
        let labels = labels.join(",");
        let without = without.join(",");
        let filter = LabelFilters {
            labels: Some(&labels),
            without: Some(&without),
            ledgers: self.ledgers,
            projects: self.projects,
            priority: self.priority,
            sort: self.sort,
            phrase: self.phrase,
        };
        let mut query = format!("?status={}", listing.status);
        if let Some(limit) = listing.limit {
            query.push_str(&format!("&limit={}", ikigai_fn::html::url_segment(limit)));
        }
        if let Some(text) = listing.text.filter(|t| !t.is_empty()) {
            query.push_str(&format!("&text={}", ikigai_fn::html::url_segment(text)));
        }
        format!("{page}{}", filter.append(query))
    }

    /// `chart` says whether the page draws one, so the note names it only then.
    fn active(&self, listing: &Listing<'_>, page: &str, chart: bool) -> String {
        let mut terms = String::new();
        for (side, value, description, action) in [
            (true, self.labels, "Must have label", "Exclude"),
            (false, self.without, "Must not have label", "Require"),
        ] {
            for term in Self::terms(value) {
                terms.push_str(&element(
                    "filter-term",
                    &[
                        ("description", description),
                        ("term", term),
                        ("action", action),
                        (
                            "remove",
                            &self.url(
                                listing,
                                page,
                                if side {
                                    LabelChange::RemoveRequired(term)
                                } else {
                                    LabelChange::RemoveExcluded(term)
                                },
                            ),
                        ),
                        (
                            "move",
                            &self.url(
                                listing,
                                page,
                                if side {
                                    LabelChange::Exclude(term)
                                } else {
                                    LabelChange::Require(term)
                                },
                            ),
                        ),
                    ],
                    "",
                ));
            }
        }
        if terms.is_empty() {
            return String::new();
        }
        render::wrap(
            "label-filters",
            &[
                ("clear", &self.url(listing, page, LabelChange::Clear)),
                ("chart", flag(chart)),
            ],
            &terms,
        )
    }

    /// A label outside a listing opens its item's ledger with just that label required.
    fn link_chips(graph: &Graph, item: &str, ledger: &Ledger) -> String {
        graph
            .values(item, &format!("{LEDGER_NS}label"))
            .iter()
            .map(|term| {
                element(
                    "label-chip",
                    &[
                        ("term", term),
                        ("ledger", ledger.name()),
                        (
                            "include",
                            &format!(
                                "{}?labels={}",
                                ledger_href(ledger),
                                ikigai_fn::html::url_segment(term)
                            ),
                        ),
                    ],
                    "",
                )
            })
            .collect()
    }

    fn chips(&self, graph: &Graph, item: &str, listing: &Listing<'_>, page: &str) -> String {
        graph
            .values(item, &format!("{LEDGER_NS}label"))
            .iter()
            .map(|term| {
                element(
                    "label-chip",
                    &[
                        ("term", term),
                        (
                            "include",
                            &self.url(listing, page, LabelChange::Require(term)),
                        ),
                        (
                            "exclude",
                            &self.url(listing, page, LabelChange::Exclude(term)),
                        ),
                    ],
                    "",
                )
            })
            .collect()
    }
}

/// Add row-local presentation elements to the render projection, leaving the RDF untouched.
/// Chunk rendering can then read each row independently, including its encoded filter links.
fn listing_chips(
    graph: &Graph,
    filters: &LabelFilters<'_>,
    listing: &Listing<'_>,
    page: &str,
    display: &crate::display::Rules,
) -> Result<String> {
    item_chips(graph, display, |item| {
        filters.chips(graph, item, listing, page)
    })
}

/// Keep chip metadata local to each projected item, for cards and chunked rows alike.
fn item_chips(
    graph: &Graph,
    display: &crate::display::Rules,
    chips: impl Fn(&str) -> String,
) -> Result<String> {
    use quick_xml::events::Event;
    let xml = graph.view_xml().map_err(render_err)?;
    let mut reader = quick_xml::Reader::from_str(&xml);
    let mut writer = quick_xml::Writer::new(Vec::new());
    loop {
        let event = reader.read_event().map_err(|e| render_err(e.to_string()))?;
        if matches!(event, Event::Eof) {
            break;
        }
        writer
            .write_event(event.borrow())
            .map_err(|e| render_err(e.to_string()))?;
        if let Event::Start(tag) = &event {
            if tag.name().as_ref() == b"ledger:Item" {
                for attribute in tag.attributes() {
                    let attribute = attribute.map_err(|e| render_err(e.to_string()))?;
                    if attribute.key.as_ref() == b"about" {
                        let item = attribute
                            .unescape_value()
                            .map_err(|e| render_err(e.to_string()))?;
                        writer.get_mut().extend_from_slice(
                            display.chips(graph, &item, &chips(&item)).as_bytes(),
                        );
                    }
                }
            }
        }
    }
    String::from_utf8(writer.into_inner()).map_err(|e| render_err(e.to_string()))
}

#[allow(clippy::too_many_arguments)] // `readable` spares the home page a second read (#4140).
async fn ledger_listing(
    web: &Web,
    inv: &Invocation<'_>,
    ledger: &Ledger,
    listing: &Listing<'_>,
    full: bool,
    flash: Option<(&str, &str)>,
    said: Option<&str>,
    readable: Option<Vec<Ledger>>,
) -> Result<Representation> {
    let Listing {
        status,
        text,
        labels,
        without,
        limit,
        offset,
        ledgers: explicit,
        projects,
        priority,
        sort,
        phrase,
        refused: refused_row,
    } = *listing;
    let phrase = phrase.filter(|p| !p.trim().is_empty());
    let relevance = sort.is_some_and(|sort| sort.trim() == "relevance");
    // The page is still this ledger's (its header, its filing form), so it reads this
    // ledger even when `ledgers=` lists others; the union's own grants are the ledger's call.
    require_read(inv.capability, ledger)?;
    if !matches!(status, "open" | "closed" | "all") {
        return Err(Error::InvalidArgument {
            name: "status".to_string(),
            detail: format!("`{status}` is not one of open, closed, all"),
        });
    }
    let expanded = web.projects.resolve(projects, explicit)?;
    let union = expanded.as_deref();
    let empty_project = union == Some("") && projects.is_some_and(|p| !p.trim().is_empty());
    let wanted = rows::rows_wanted(limit)?;
    let offset = rows::offset_wanted(offset)?;
    // `count` and `items` take the same filter, so the number is the listing's for the same
    // arguments; only the listing takes a page (`limit`, `offset`).
    let filtered = |name: &str, face: &str| -> Result<Request> {
        let mut read = with(
            with(
                request(Verb::Source, &format!("{}{name}", ledger.prefix()))?,
                "as",
                face,
            ),
            "status",
            status,
        );
        if let Some(text) = text {
            read = with(read, "text", text);
        }
        if let Some(phrase) = phrase {
            read = with(read, "phrase", phrase);
        }
        for (name, value) in [
            ("labels", labels),
            ("without", without),
            ("priority", priority),
            ("ledgers", union),
        ] {
            if let Some(value) = value {
                read = with(read, name, value);
            }
        }
        if name == "items" {
            if let Some(sort) = sort {
                read = with(read, "sort", sort);
            }
        }
        Ok(read)
    };
    // The total first: an offset past it is refused before anything is drawn.
    // The ledger's comma-list grammar cannot spell an empty set. An empty project
    // therefore has no graph reads, rather than falling back to the page's base ledger.
    let (total, read_names) = if empty_project {
        (0, Vec::new())
    } else {
        let counted = ledger_count_document(&fetch(inv, filtered("count", TOTAL_FACE)?).await?)?;
        (counted.total, counted.ledgers.unwrap_or_default())
    };
    // ★ The ledgers the union READ, as the ledger says (ledger #3216): the viewer's grants
    // decided, under the viewer's capability, and an unreadable one was never queried.
    let selected = union.map(|_| read_names);
    if offset > 0 && offset >= total {
        return Err(Error::InvalidArgument {
            name: "offset".to_string(),
            detail: format!(
                "offset={offset} is past the last of the {total} matching item(s); the last \
                 page starts at offset={}",
                total.saturating_sub(1) / wanted * wanted
            ),
        });
    }
    let rows_read = with(
        with(
            filtered("items", "text/turtle")?,
            "limit",
            &wanted.to_string(),
        ),
        "offset",
        &offset.to_string(),
    );
    // ★ "Most relevant first" is the ledger's to refuse (ledger #4130): with no search, or
    // when a listed ledger's word index is missing or still rebuilding. The page then says so
    // in the ledger's own sentence and lists nothing, never the same rows in another order
    // under a heading that claims relevance.
    let mut refused = None;
    let bytes = if empty_project {
        Vec::new()
    } else {
        match fetch(inv, rows_read.clone()).await {
            Ok(bytes) => bytes,
            Err(refusal) if relevance => {
                refused = Some(relevance_refusal(&refusal));
                Vec::new()
            }
            Err(e) => return Err(e),
        }
    };
    let mut graph = Graph::from_turtle(&bytes).map_err(render_err)?;
    let (shown, mut order) = newest_rows(&mut graph, wanted);
    if sort.is_some() && !empty_project && refused.is_none() {
        let ordered = fetch(inv, with(rows_read, "as", "application/json")).await?;
        let ordered: ikigai_ledger::json::ItemsDocument =
            serde_json::from_slice(&ordered).map_err(|e| render_err(e.to_string()))?;
        order = ordered.items.into_iter().map(|item| item.iri).collect();
        for (rank, item) in order.iter().enumerate() {
            graph.view(item, "landing", format!("{rank:020}"));
        }
    }
    let count = Count {
        shown,
        total,
        offset,
    };
    enrich_items(&mut graph, ledger, inv, status, union.is_some());
    if let Some((item, go_ahead)) = refused_row {
        if graph.value(item, &format!("{LEDGER_NS}number")).is_some() {
            graph.view(item, "goAhead", go_ahead);
        }
    }
    enrich_states(&mut graph, inv).await;
    enrich_blocked(vec![&mut graph], inv).await;
    for item in &order {
        for (name, value) in [
            ("listLedger", Some(ledger.name())),
            ("listLedgers", explicit),
            ("listProjects", projects),
            ("listPriority", priority),
            ("listSort", sort),
            ("listLabels", labels),
            ("listWithout", without),
            ("listText", text),
            ("listLimit", limit),
        ] {
            graph.view(item, name, value.unwrap_or(""));
        }
    }
    enrich_authors(&mut graph, &web.passkeys);
    // The home page has already read them to pick its ledger (ledger #4140): once a request.
    let ledgers = readable.unwrap_or_else(|| readable_ledgers(web, inv.capability));
    let mut children = nav(web, inv.capability, &ledgers, Some(ledger.name()));
    if let Some((kind, message)) = flash {
        children.push_str(&element("flash", &[("kind", kind)], message));
    }
    if let Some(names) = projects.filter(|p| !p.trim().is_empty()) {
        children.push_str(&element("union", &[], &format!("Projects: {names}.")));
    }
    if let Some(selected) = &selected {
        children.push_str(&union_note(union.unwrap_or_default(), selected));
    }
    let group_ledgers = match &selected {
        Some(names) => names
            .iter()
            .map(|name| Ledger::parse(name))
            .collect::<Result<Vec<_>>>()?,
        None => vec![ledger.clone()],
    };
    children.push_str(&group::elements(web, inv, &group_ledgers, None).await?);
    // The chart over the list (ledger #2542): one more cached read and one more keyed render.
    // ⚠ It is one ledger's, so a union page draws none rather than one that is not the list's.
    children.push_str(&render::slot(CHART_SLOT));
    let chart: Vec<_> = if selected.is_none() && priority.is_none() {
        let lines = crate::dashboard::Lines::for_status(status);
        crate::dashboard::chart_chunk(inv, ledger, lines, None)
            .await
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    // ★ The rows go into the shell's slot in chunks of `render::CHUNK_ROWS` items (ledger
    // #443, #519): each window is its own RDF/XML document in the listing's order, so the
    // stylesheet's per-chunk `xsl:sort` and this order agree, and the spliced page is the
    // one a single transform produced. `render::chunk` has the numbers.
    children.push_str(&render::slot(ITEMS_SLOT));
    let filters = LabelFilters {
        labels,
        without,
        ledgers: explicit,
        projects,
        priority,
        sort,
        phrase,
    };
    let page_url = ledger_href(ledger);
    let mut chunks: Vec<String> = Vec::new();
    for window in graph.windows(&order, render::CHUNK_ROWS) {
        let xml = listing_chips(&window, &filters, listing, &page_url, &web.display)?;
        chunks.push(render::chunk(&xml));
    }
    let title = match &selected {
        Some(names) if names.is_empty() => "Ledgers: none readable".to_string(),
        Some(names) => format!("Ledgers {}", names.join(", ")),
        None if ledger.is_default() => "Ledger".to_string(),
        None => format!("Ledger {}", ledger.name()),
    };
    children.push_str(
        &crate::views_page::listing_elements(
            web,
            inv,
            ledger.name(),
            &[
                ("projects", projects.unwrap_or("")),
                ("ledgers", explicit.unwrap_or("")),
                ("labels", labels.unwrap_or("")),
                ("without", without.unwrap_or("")),
                ("priority", priority.unwrap_or("")),
                ("status", status),
                ("text", text.unwrap_or("")),
                ("sort", sort.unwrap_or("")),
            ],
        )
        .await?,
    );
    let searching = text.is_some_and(|t| !t.trim().is_empty()) || phrase.is_some();
    if searching && !relevance && !empty_project {
        children
            .push_str(&relevance_offer(inv, ledger, &selected, &filters, listing, &page_url).await);
    }
    let page_url = ledger_href(ledger);
    let items_url = format!("{}/items", ledger_href(ledger));
    let query = count.more_query(status, text).map(|q| filters.append(q));
    let next = count.next_query(status, text).map(|q| filters.append(q));
    children.push_str(&filters.active(
        listing,
        &page_url,
        selected.is_none() && priority.is_none(),
    ));
    let facet_url = format!(
        "{page_url}/facet{}",
        filters.url(listing, "", LabelChange::Keep)
    );
    let status_tail = filters.append(String::new());
    let status_tail = if let Some(text) = text.filter(|t| !t.is_empty()) {
        format!("{status_tail}&text={}", ikigai_fn::html::url_segment(text))
    } else {
        status_tail
    };
    let status_tail = if let Some(limit) = limit {
        format!(
            "{status_tail}&limit={}",
            ikigai_fn::html::url_segment(limit)
        )
    } else {
        status_tail
    };
    let doc = envelope(
        "page",
        &[
            ("view", "ledger"),
            ("full", flag(full)),
            ("ui-theme", crate::render::theme_of(inv)),
            (
                "safe",
                crate::page_assets::flag(crate::page_assets::safe_of(inv)),
            ),
            ("title", &title),
            ("ledger", ledger.name()),
            ("status", status),
            ("text", text.unwrap_or("")),
            ("labels", labels.unwrap_or("")),
            ("without", without.unwrap_or("")),
            ("ledgers", explicit.unwrap_or("")),
            ("projects", projects.unwrap_or("")),
            ("priority", priority.unwrap_or("")),
            ("sort", sort.unwrap_or("")),
            ("phrase", phrase.unwrap_or("")),
            ("limit", &wanted.to_string()),
            ("status-tail", &status_tail),
            ("page-url", &page_url),
            ("items-url", &items_url),
            ("facet-url", &facet_url),
            (
                "count",
                &if let Some(refusal) = &refused {
                    format!(
                        "{} {status} items match; none are listed. {refusal}",
                        count.total
                    )
                } else if relevance {
                    format!(
                        "Showing {} of {} {status} items. Most relevant items first.",
                        count.shown, count.total
                    )
                } else if let Some(sort) = sort {
                    format!(
                        "Showing {} of {} {status} items. Sort: {sort}.",
                        count.shown, count.total
                    )
                } else {
                    count.sentence(status)
                },
            ),
            ("more", flag(query.is_some())),
            ("more-label", &count.more_label()),
            (
                "more-url",
                &query
                    .as_ref()
                    .map(|q| format!("{page_url}{q}"))
                    .unwrap_or_default(),
            ),
            (
                "more-items-url",
                &query
                    .as_ref()
                    .map(|q| format!("{items_url}{q}"))
                    .unwrap_or_default(),
            ),
            ("next", flag(next.is_some())),
            ("next-label", &count.next_label()),
            (
                "next-url",
                &next
                    .as_ref()
                    .map(|q| format!("{page_url}{q}"))
                    .unwrap_or_default(),
            ),
            (
                "next-items-url",
                &next
                    .as_ref()
                    .map(|q| format!("{items_url}{q}"))
                    .unwrap_or_default(),
            ),
            (
                "can-write",
                flag(crate::admit::offers(inv.capability, &ledger.cap_write())),
            ),
            // ⚠ The shell holds no rows, so it cannot count them: this is what decides
            // "No items match." against the list, evaluated once here.
            ("has-rows", flag(count.shown > 0)),
            // A number search this ledger holds no item for (ledger #4051), in #status and
            // said once on load by web/gonk.js (a live region does not speak what it was
            // parsed with).
            ("page-status", said.or(refused.as_deref()).unwrap_or("")),
            (
                "page-status-announce",
                flag(said.is_some() || refused.is_some()),
            ),
            ("refused", refused.as_deref().unwrap_or("")),
        ],
        &children,
    );
    let shell = render::render(&doc, full).map_err(render_err)?;
    let items = render::rendered_chunks(inv, &chunks).await?;
    let chart = crate::dashboard::drawn_charts(inv, chart).await?;
    Ok(html(
        render::splice(
            shell,
            &[
                (CHART_SLOT.to_string(), chart),
                (ITEMS_SLOT.to_string(), items),
            ],
        )
        .map_err(render_err)?,
    ))
}

/// The item number a ledger search names (ledger #4051): exactly `N` or `#N`, whitespace
/// trimmed. Anything else, digits among other text included, is a title search.
fn item_number(text: &str) -> Option<u64> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|n| *n > 0)
}

/// Item `number`'s title in `ledger`, or `None` when the ledger holds no such item.
async fn item_title(inv: &Invocation<'_>, ledger: &Ledger, number: u64) -> Result<Option<String>> {
    let read = with(
        request(Verb::Source, &ledger.item(&number.to_string()))?,
        "as",
        "text/turtle",
    );
    let bytes = match fetch(inv, read).await {
        Ok(bytes) => bytes,
        Err(Error::NotFound(_)) => return Ok(None),
        Err(e) => return Err(e),
    };
    let graph = Graph::from_turtle(&bytes).map_err(render_err)?;
    let item = graph
        .subjects_of_type(&format!("{LEDGER_NS}Item"))
        .into_iter()
        .next();
    Ok(item.map(|item| {
        graph
            .value(&item, &format!("{DCTERMS}title"))
            .unwrap_or_default()
    }))
}

/// The answer to a search for an item this ledger holds: `200`, an instant refresh to the
/// item's page (WCAG H76; an ikigai-web read cannot redirect) and a visible link to it, never
/// stored by a shared cache (whether the item is readable is the viewer's).
fn item_jump(
    web: &Web,
    inv: &Invocation<'_>,
    ledger: &Ledger,
    number: u64,
    title: &str,
) -> Result<Representation> {
    let target = format!("{}/item/{number}", ledger_href(ledger));
    let ledgers = readable_ledgers(web, inv.capability);
    let children = format!(
        "{}{}",
        nav(web, inv.capability, &ledgers, Some(ledger.name())),
        element(
            "jump",
            &[
                ("number", &number.to_string()),
                ("ledger", ledger.name()),
                ("target", &target),
                ("item-title", title),
            ],
            ""
        )
    );
    let doc = envelope(
        "page",
        &[
            ("view", "jump"),
            ("full", "true"),
            ("title", &format!("Item #{number}")),
            ("refresh", &target),
            ("ui-theme", render::theme_of(inv)),
            (
                "safe",
                crate::page_assets::flag(crate::page_assets::safe_of(inv)),
            ),
        ],
        &children,
    );
    let page = html(render::render(&doc, true).map_err(render_err)?);
    ikigai_web::with_headers(page, &[("Cache-Control", "private, no-store")])
        .map_err(|e| Error::Endpoint(format!("the item jump's headers: {}", e.why)))
}

/// What a listing rendered, and out of what.
struct Count {
    /// Rows left in the graph.
    shown: usize,
    /// Items the filter matches: the ledger's own COUNT (its JSON face's `total`), never the
    /// length of a read.
    total: usize,
    /// How many matching items come before this page.
    offset: usize,
}

impl Count {
    /// The sentence over the list. `status` is the filter in force, so "411 open items"
    /// and "411 items" (for `all`) both read as English.
    fn sentence(&self, status: &str) -> String {
        let kind = match status {
            "all" => "items".to_string(),
            other => format!("{other} items"),
        };
        let total = self.total;
        let sentence = if self.offset == 0 && self.shown >= total {
            return format!("{total} {kind}");
        } else if self.offset == 0 {
            format!(
                "showing the {} most recently updated of {total} {kind}",
                self.shown
            )
        } else {
            format!(
                "showing {}–{} of {total} {kind}, most recently updated first",
                self.offset + 1,
                self.offset + self.shown
            )
        };
        match rows::cap_clause(self.shown, self.remaining()) {
            Some(clause) => format!("{sentence} ({clause})"),
            None => sentence,
        }
    }

    /// The matching items from this page's first row on.
    fn remaining(&self) -> usize {
        self.total.saturating_sub(self.offset)
    }

    fn more_label(&self) -> String {
        format!("Show {}", self.remaining().min(rows::MAX_ROWS))
    }

    /// The query string of the "show more" link — the same page start, more rows — or `None`
    /// when this page cannot draw more than it already has.
    fn more_query(&self, status: &str, text: Option<&str>) -> Option<String> {
        let next = rows::more(self.shown, self.remaining())?;
        Some(self.query(status, text, self.offset, next))
    }

    /// How many rows the "next" link asks for: as many as this page drew.
    fn next_label(&self) -> String {
        let after = self.total.saturating_sub(self.offset + self.shown);
        format!("Next {}", after.min(self.shown))
    }

    /// The query string of the "next" link — the rows after this page — or `None` while the
    /// page can still grow ("show more" is the way on) or when nothing follows it.
    fn next_query(&self, status: &str, text: Option<&str>) -> Option<String> {
        if rows::more(self.shown, self.remaining()).is_some() {
            return None;
        }
        let after = self.offset + self.shown;
        (self.shown > 0 && after < self.total).then(|| self.query(status, text, after, self.shown))
    }

    fn query(&self, status: &str, text: Option<&str>, offset: usize, limit: usize) -> String {
        let mut query = format!("?status={status}&limit={limit}");
        if offset > 0 {
            query.push_str(&format!("&offset={offset}"));
        }
        if let Some(text) = text.filter(|t| !t.is_empty()) {
            query.push_str(&format!("&text={}", ikigai_fn::html::url_segment(text)));
        }
        query
    }
}

/// The `total` of a ledger's `count` JSON face (`ikigai_ledger::json::CountDocument`): how
/// many items its filter matches, counted by the ledger. A face without one is an error, never
/// a guess.
fn ledger_total(json: &[u8]) -> Result<usize> {
    ledger_count_document(json).map(|doc| doc.total)
}

/// A ledger's whole `count` JSON face: the total, and under `ledgers=` the ledgers it read.
fn ledger_count_document(json: &[u8]) -> Result<ikigai_ledger::json::CountDocument> {
    serde_json::from_slice::<ikigai_ledger::json::CountDocument>(json)
        .map_err(|e| Error::Endpoint(format!("the ledger's count: {e}")))
}

/// What a union page says over its rows (ledger #3216): which ledgers they are from, and
/// which of those the viewer asked for were left out because this grant cannot read them.
/// `asked` is the viewer's own `ledgers=`, already accepted by the ledger; `read` is the
/// ledger's answer. The page decides nothing from this; it only says it.
/// The sentence a page shows when the ledger refused `sort=relevance` (ledger #4130): the
/// ledger's own words, which name the ledger and say that nothing was listed.
fn relevance_refusal(refusal: &Error) -> String {
    let said = match refusal {
        Error::Unavailable(said) => said.clone(),
        Error::InvalidArgument { detail, .. } => detail.clone(),
        other => other.to_string(),
    };
    let said = said.trim().trim_end_matches('.');
    format!("Most relevant ordering is not available: {said}.")
}

/// Whether the store's word index of `ledger`'s own graph answers now: its status resource
/// (`urn:iki:store:text-index:graph:{graph}`, read under the viewer's own grant) says
/// `state: ready`. Missing, stale, building, not enrolled or unreadable are all "no".
async fn index_ready(inv: &Invocation<'_>, ledger: &Ledger) -> bool {
    let thread = ikigai_store::graph_thread(&ledger.graph());
    let Some(encoded) = thread.strip_prefix("urn:iki:store:graph-written:") else {
        return false;
    };
    let Ok(iri) = Iri::parse(format!("urn:iki:store:text-index:graph:{encoded}")) else {
        return false;
    };
    match inv.source(&iri).await {
        Ok(status) => String::from_utf8_lossy(&status.bytes)
            .lines()
            .any(|line| line.trim() == "state: ready"),
        Err(_) => false,
    }
}

/// Under a search, the page offers "most relevant first" when every listed ledger's index
/// answers, and says plainly which ones cannot (ledger #4130). Never offered without a search:
/// the ledger refuses relevance then.
async fn relevance_offer(
    inv: &Invocation<'_>,
    ledger: &Ledger,
    selected: &Option<Vec<String>>,
    filters: &LabelFilters<'_>,
    listing: &Listing<'_>,
    page_url: &str,
) -> String {
    let names: Vec<String> = match selected {
        Some(names) => names.clone(),
        None => vec![ledger.name().to_string()],
    };
    let mut not_ready = Vec::new();
    for name in &names {
        let ready = match Ledger::parse(name) {
            Ok(listed) => index_ready(inv, &listed).await,
            Err(_) => false,
        };
        if !ready {
            not_ready.push(name.as_str());
        }
    }
    if names.is_empty() {
        return String::new();
    }
    if !not_ready.is_empty() {
        let which = if not_ready.len() == 1 {
            format!("ledger {}", not_ready[0])
        } else {
            format!("ledgers {}", not_ready.join(", "))
        };
        return element(
            "relevance-off",
            &[],
            &format!(
                "Most relevant ordering is not available: the search index for {which} is not \
                 ready. It may still be rebuilding, or this server runs without one. The \
                 results below are in the Sort field's order (by default, most recently \
                 modified first)."
            ),
        );
    }
    let ranked = LabelFilters {
        labels: filters.labels,
        without: filters.without,
        ledgers: filters.ledgers,
        projects: filters.projects,
        priority: filters.priority,
        sort: Some("relevance"),
        phrase: filters.phrase,
    };
    element(
        "relevance",
        &[
            ("href", &ranked.url(listing, page_url, LabelChange::Keep)),
            (
                "items-url",
                &ranked.url(listing, &format!("{page_url}/items"), LabelChange::Keep),
            ),
        ],
        "Show the most relevant items first",
    )
}

fn union_note(asked: &str, read: &[String]) -> String {
    let mut left_out: Vec<&str> = Vec::new();
    for name in asked.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        if !read.iter().any(|r| r == name) && !left_out.contains(&name) {
            left_out.push(name);
        }
    }
    let noun = |n: usize| if n == 1 { "ledger" } else { "ledgers" };
    let shown = if read.is_empty() {
        "None of the ledgers asked for can be read with this grant.".to_string()
    } else {
        format!(
            "Items from {} {}: {}.",
            read.len(),
            noun(read.len()),
            read.join(", ")
        )
    };
    let note = if left_out.is_empty() || read.is_empty() {
        shown
    } else {
        format!(
            "{shown} Left out, because this grant cannot read {}: {}.",
            if left_out.len() == 1 { "it" } else { "them" },
            left_out.join(", ")
        )
    };
    element("union", &[], &note)
}

/// Cut `graph` down to the `rows` most recently updated items, and say how many it kept and
/// in what order.
///
/// ★ **The order is the STYLESHEET's order**, `dcterms:modified` descending — an ISO-8601
/// instant sorts lexically, which is why `xsl:sort` and this agree without a date type.
/// A truncation that kept a different set would render a page whose rows are not the ones
/// the banner describes.
///
/// It also drops every subject that is not a kept item: a listing renders rows, and a
/// comment or a link node is input the row templates never look at.
fn newest_rows(graph: &mut Graph, rows: usize) -> (usize, Vec<String>) {
    let mut items: Vec<(String, String)> = graph
        .subjects_of_type(&format!("{LEDGER_NS}Item"))
        .into_iter()
        .map(|iri| {
            let modified = graph
                .value(&iri, &format!("{DCTERMS}modified"))
                .unwrap_or_default();
            (modified, iri)
        })
        .collect();
    // Newest first; a tie keeps the RDF/XML's own order (subject ascending), which is what
    // the stylesheet's stable sort kept when one document held every row.
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let order: Vec<String> = items.into_iter().take(rows).map(|(_, iri)| iri).collect();
    let keep: HashSet<&str> = order.iter().map(String::as_str).collect();
    let shown = keep.len();
    graph.retain(
        |t| matches!(&t.subject, NamedOrBlankNode::NamedNode(s) if keep.contains(s.as_str())),
    );
    (shown, order)
}

#[async_trait]
impl Endpoint for LedgerView {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        html_only(inv)?;
        let status = optional_nonblank(inv, "status")?.unwrap_or_else(|| "open".to_string());
        let text = optional_nonblank(inv, "text")?;
        let labels = optional_nonblank(inv, "labels")?;
        let without = optional_nonblank(inv, "without")?;
        let limit = optional_nonblank(inv, "limit")?;
        let offset = optional_nonblank(inv, "offset")?;
        let ledgers = optional_nonblank(inv, "ledgers")?;
        let projects = optional_nonblank(inv, "projects")?;
        let priority = optional_nonblank(inv, "priority")?;
        let sort = optional_nonblank(inv, "sort")?;
        let phrase = optional_nonblank(inv, "phrase")?;
        let mut readable = None;
        let ledger = match self.shape {
            Shape::Home => match readable
                .insert(readable_ledgers(&self.web, inv.capability))
                .first()
            {
                Some(ledger) => ledger.clone(),
                None => {
                    // ⚠ The nav still renders: a grant may carry browse roots and no
                    // ledger at all, and such a caller used to land here with a header
                    // that offered nothing and a page that said the server was empty.
                    let doc = envelope(
                        "page",
                        &[
                            ("view", "empty"),
                            ("full", "true"),
                            ("ui-theme", crate::render::theme_of(inv)),
                            (
                                "safe",
                                crate::page_assets::flag(crate::page_assets::safe_of(inv)),
                            ),
                            ("title", "No ledger to show"),
                        ],
                        &format!(
                            "{}{}",
                            nav(&self.web, inv.capability, &[], None),
                            Lacking::ledgers().element()
                        ),
                    );
                    return Ok(html(render::render(&doc, true).map_err(render_err)?));
                }
            },
            _ => Ledger::parse(&binding(inv, "ledger")?)?,
        };
        // ★ A search that is an item's number goes to that item (ledger #4051), whatever its
        // status; one this ledger does not hold is said in the status region, over the list
        // the search would otherwise have emptied. The htmx fragment keeps the title search:
        // web/gonk.js sends a number search as a navigation, so it never reaches the fragment.
        let mut missing = None;
        let mut text = text;
        if self.shape != Shape::Fragment {
            if let Some(number) = text.as_deref().and_then(item_number) {
                match item_title(inv, &ledger, number).await? {
                    Some(title) => return item_jump(&self.web, inv, &ledger, number, &title),
                    None => {
                        missing = Some(format!("No item #{number} in ledger {}.", ledger.name()));
                        text = None;
                    }
                }
            }
        }
        ledger_listing(
            &self.web,
            inv,
            &ledger,
            &Listing {
                status: &status,
                text: text.as_deref(),
                labels: labels.as_deref(),
                without: without.as_deref(),
                limit: limit.as_deref(),
                offset: offset.as_deref(),
                ledgers: ledgers.as_deref(),
                projects: projects.as_deref(),
                priority: priority.as_deref(),
                sort: sort.as_deref(),
                phrase: phrase.as_deref(),
                refused: None,
            },
            self.shape != Shape::Fragment,
            None,
            missing.as_deref(),
            readable,
        )
        .await
    }

    fn name(&self) -> &str {
        match self.shape {
            Shape::Home => "gonk-page-home",
            Shape::Page => "gonk-page-ledger",
            Shape::Fragment => "gonk-fragment-items",
        }
    }

    fn describe(&self) -> Description {
        let (title, summary) = match self.shape {
            Shape::Home => (
                "The front page",
                "The first ledger this caller may read, as an HTML page — or a sign-in page \
                 when it may read none.",
            ),
            Shape::Page => (
                "A ledger, as a page",
                "One ledger's items as an HTML page: the ledger's Turtle face rendered through \
                 gonk's stylesheet, with the forms this caller's grant allows.",
            ),
            Shape::Fragment => (
                "A ledger, as an htmx fragment",
                "The same listing as the ledger page, without the page around it.",
            ),
        };
        let mut desc = page_description(self.name())
            .title(title)
            .summary(summary)
            .verb(Verb::Source)
            .verb(Verb::Meta);
        if self.shape != Shape::Home {
            // The home page is public — it is where a caller with no grant is told how to get
            // one. A ledger page reads the ledger, and declares exactly what that needs.
            desc = desc
                .requires(ikigai_ledger::CAP_READ)
                .requires(ikigai_store::CAP_READ_GRAPH)
                .input(
                    arg("ledger", "Which ledger.")
                        .binding()
                        .default_value("default")
                        .optional(),
                );
        }
        desc.input(
            arg("status", "Which items: open (the default), closed, or all.")
                .one_of(["open", "closed", "all"])
                .default_value("open")
                .optional(),
        )
        .input(
            arg(
                "projects",
                "Comma-separated project names; their ledgers plus ledgers= form the selection.",
            )
            .optional(),
        )
        .input(arg("priority", "Comma-separated 0, 1, 2, 3, 4 or none; any may match.").optional())
        .input(arg("sort", "Comma-separated priority, created, modified, number or landing; prefix - for descending. Or relevance by itself, with text or phrase, for the most relevant items first.").optional())
        .input(arg("text", "A case-insensitive substring of the title.").optional())
        .input(arg("phrase", "Words that must appear in the title in this order, next to each other, ignoring case.").optional())
        .input(arg("labels", "Comma-separated labels: every label must match.").optional())
        .input(arg("without", "Comma-separated labels: none may match.").optional())
        .input(
            arg(
                "ledgers",
                "Comma-separated ledger names: list the ledger's own union of these ledgers \
                 instead of this one, each read under the caller's own grants (a ledger the \
                 caller cannot read is left out). Kept by paging, status, search and label \
                 links.",
            )
            .optional(),
        )
        .input(
            arg("limit", &rows::limit_summary())
                .default_value(rows::ROWS.to_string())
                .optional(),
        )
        .input(
            arg(
                "offset",
                "How many matching items to skip, most recently updated first: the page \
                 starts at the next one. Default 0; an offset past the last match is refused.",
            )
            .class(XSD_NON_NEGATIVE_INTEGER)
            .default_value("0")
            .optional(),
        )
        .input(as_html_arg())
        .output(HTML)
    }
}

// --------------------------------------------------------------------- lifecycle page

/// A read-only view of the ledger's configured lifecycle. Both the definition and the
/// grouped item counts are read through the hub under the viewer's capability.
struct LifecycleView {
    web: Arc<Web>,
}

#[async_trait]
impl Endpoint for LifecycleView {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        html_only(inv)?;
        let ledger = Ledger::parse(&binding(inv, "ledger")?)?;
        require_read(inv.capability, &ledger)?;
        let doctor: ikigai_ledger::json::DoctorDocument = serde_json::from_slice(
            &fetch(
                inv,
                with(
                    request(Verb::Source, &format!("{}doctor", ledger.prefix()))?,
                    "as",
                    "application/json",
                ),
            )
            .await?,
        )
        .map_err(|e| {
            Error::Endpoint(format!(
                "the ledger's doctor answered no DoctorDocument: {e}"
            ))
        })?;
        let definition = fetch(
            inv,
            with(
                request(
                    Verb::Source,
                    &format!("urn:iki:ledger:lifecycle:{}", doctor.lifecycle),
                )?,
                "as",
                "text/turtle",
            ),
        )
        .await?;
        let definition = std::str::from_utf8(&definition)
            .map_err(|e| Error::Endpoint(format!("the lifecycle is not UTF-8: {e}")))?;
        let lifecycle = ikigai_ledger::Lifecycle::parse(definition)?;
        // No listing limit: count all items, including closed ones. An absent state is
        // filed, just as it is in the ledger's state resource. DISTINCT avoids duplicate
        // base-class assertions affecting the count. Bad states remain the doctor's job.
        let query = format!(
            "SELECT ?state (COUNT(DISTINCT ?item) AS ?count) WHERE {{ \
             ?item a <{LEDGER_NS}Item> . OPTIONAL {{ ?item <{LEDGER_NS}state> ?state }} \
             }} GROUP BY ?state"
        );
        let read = with(
            with(
                with(request(Verb::Source, "urn:sparql:select")?, "query", &query),
                "graph",
                &ledger.graph(),
            ),
            "as",
            "application/sparql-results+json",
        );
        let results: Value = serde_json::from_slice(&fetch(inv, read).await?).map_err(|e| {
            Error::Endpoint(format!("the lifecycle counts are not SPARQL JSON: {e}"))
        })?;
        let bindings = results["results"]["bindings"]
            .as_array()
            .ok_or_else(|| Error::Endpoint("the lifecycle counts have no bindings".into()))?;
        let mut counts = BTreeMap::<String, u64>::new();
        let filed = lifecycle
            .state(ikigai_ledger::lifecycle::FILED)
            .expect("validated lifecycle has filed");
        for row in bindings {
            let state = row["state"]["value"].as_str().unwrap_or(&filed.iri);
            let count = row["count"]["value"]
                .as_str()
                .and_then(|n| n.parse::<u64>().ok())
                .ok_or_else(|| Error::Endpoint("the lifecycle count is not an integer".into()))?;
            *counts.entry(state.to_string()).or_default() += count;
        }
        let mut states = String::new();
        for state in lifecycle.states() {
            states.push_str(&element(
                "lifecycle-state",
                &[
                    ("name", &state.name),
                    ("in-flight", if state.in_flight { "Yes" } else { "No" }),
                    (
                        "drain",
                        state.drain.as_deref().unwrap_or("None (held by a claim)"),
                    ),
                    (
                        "count",
                        &counts.get(&state.iri).copied().unwrap_or(0).to_string(),
                    ),
                ],
                "",
            ));
        }
        let mut children = nav(
            &self.web,
            inv.capability,
            &readable_ledgers(&self.web, inv.capability),
            Some(ledger.name()),
        );
        children.push_str(&render::wrap(
            "lifecycle",
            &[
                ("name", lifecycle.name()),
                ("ledger", ledger.name()),
                ("ledger-href", &ledger_href(&ledger)),
                ("doctor-href", &format!("{}/doctor", ledger_href(&ledger))),
            ],
            &format!(
                "{}{}",
                element("summary", &[], lifecycle.summary().unwrap_or("")),
                states
            ),
        ));
        let page = envelope(
            "page",
            &[
                ("view", "lifecycle"),
                ("full", flag(true)),
                ("ui-theme", crate::render::theme_of(inv)),
                (
                    "safe",
                    crate::page_assets::flag(crate::page_assets::safe_of(inv)),
                ),
                ("title", &format!("lifecycle · {}", ledger.name())),
                ("ledger", ledger.name()),
                ("page-url", &format!("{}/lifecycle", ledger_href(&ledger))),
            ],
            &children,
        );
        Ok(html(render::render(&page, true).map_err(render_err)?))
    }

    fn name(&self) -> &str {
        "gonk-page-lifecycle"
    }

    fn describe(&self) -> Description {
        page_description(self.name())
            .title("A ledger's lifecycle, as a page")
            .summary("The states in order, whether each is in flight, its drain, and its item count, including closed items. Read-only.")
            .verb(Verb::Source).verb(Verb::Meta)
            .requires(ikigai_ledger::CAP_READ)
            .requires(ikigai_store::CAP_READ_GRAPH)
            .input(arg("ledger", "Which ledger.").binding().default_value("default").optional())
            .input(as_html_arg()).output(HTML)
    }
}

// ------------------------------------------------------------------------ the doctor

/// `/l/{ledger}/doctor`: the ledger's doctor (ikigai-ledger 0.5.0, ledger #775) as a page —
/// the checks it ran, listed as its document names them (orphaned, abandoned, lease-expired,
/// unknown-state, two-states, awaiting-closed, and awaiting-stale since ikigai-ledger 0.13.1), every
/// problem with the remedy the ledger names, and nothing repaired. It is a READ of
/// `urn:iki:ledger:{ledger}:doctor` under the caller's own capability, rendered from its JSON
/// face (`ikigai_ledger::json::DoctorDocument`); the page offers no action, because the doctor
/// never repairs and a remedy is a judgment for whoever reads it.
struct DoctorView {
    web: Arc<Web>,
}

#[async_trait]
impl Endpoint for DoctorView {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        html_only(inv)?;
        let ledger = Ledger::parse(&binding(inv, "ledger")?)?;
        require_read(inv.capability, &ledger)?;
        let read = with(
            request(Verb::Source, &format!("{}doctor", ledger.prefix()))?,
            "as",
            "application/json",
        );
        let doc: ikigai_ledger::json::DoctorDocument =
            serde_json::from_slice(&fetch(inv, read).await?).map_err(|e| {
                Error::Endpoint(format!(
                    "the ledger's doctor answered no DoctorDocument: {e}"
                ))
            })?;
        let mut children = nav(
            &self.web,
            inv.capability,
            &readable_ledgers(&self.web, inv.capability),
            Some(ledger.name()),
        );
        let mut problems = String::new();
        let mut stuck = String::new();
        for problem in &doc.problems {
            let number = problem.item.display.clone().unwrap_or_default();
            let id = problem
                .item
                .iri
                .rsplit_once(":item:")
                .map(|(_, id)| id.to_string())
                .unwrap_or_default();
            let list = if problem.check == "condition-stuck" {
                &mut stuck
            } else {
                &mut problems
            };
            list.push_str(&render::wrap(
                "problem",
                &[
                    ("check", &problem.check),
                    ("item", &number),
                    ("href", &format!("{}/item/{id}", ledger_href(&ledger))),
                ],
                &format!(
                    "{}{}",
                    element("detail", &[], &problem.detail),
                    element("remedy", &[], &problem.remedy)
                ),
            ));
        }
        if !stuck.is_empty() {
            problems.push_str(&render::wrap("stuck", &[], &stuck));
        }
        children.push_str(&render::wrap(
            "doctor",
            &[
                ("ledger", ledger.name()),
                ("lifecycle", &doc.lifecycle),
                // Ledger #1617: the same lifecycle in gonk's browser face.
                (
                    "lifecycle-href",
                    &format!("{}/lifecycle", ledger_href(&ledger)),
                ),
                ("checked", &when(&doc.checked_at)),
                ("checked-at", &doc.checked_at),
                ("checks", &doc.checks.join(", ")),
                ("count", &doc.problems.len().to_string()),
                ("ledger-href", &ledger_href(&ledger)),
            ],
            &problems,
        ));
        let page = envelope(
            "page",
            &[
                ("view", "doctor"),
                ("full", flag(true)),
                ("ui-theme", crate::render::theme_of(inv)),
                (
                    "safe",
                    crate::page_assets::flag(crate::page_assets::safe_of(inv)),
                ),
                ("title", &format!("doctor · {}", ledger.name())),
                ("ledger", ledger.name()),
                ("page-url", &format!("{}/doctor", ledger_href(&ledger))),
            ],
            &children,
        );
        Ok(html(render::render(&page, true).map_err(render_err)?))
    }

    fn name(&self) -> &str {
        "gonk-page-doctor"
    }

    fn describe(&self) -> Description {
        page_description(self.name())
            .title("A ledger's doctor, as a page")
            .summary(
                "Everything wrong with a ledger at once — an orphaned machine claim, an \
                 abandoned in-flight item, an expired lease, a state outside the lifecycle, two \
                 states — with the remedy for each. Read-only: the doctor never repairs.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(ikigai_ledger::CAP_READ)
            .requires(ikigai_store::CAP_READ_GRAPH)
            .input(
                arg("ledger", "Which ledger.")
                    .binding()
                    .default_value("default")
                    .optional(),
            )
            .input(as_html_arg())
            .output(HTML)
    }
}

// -------------------------------------------------------------------------- item pages

struct ItemView {
    web: Arc<Web>,
    full: bool,
}

struct LinkedRow {
    short: String,
    number: i64,
    target: String,
    graph: Graph,
}

/// One ledger's own landing order (#3226): its open items' short numbers, each blocker before
/// what it blocks, as `items sort=landing` answers under the page's capability. The plain face
/// is the ledger's fixed, greppable line (`#12  open  priority 1  title`), so only the first word of
/// each line before the footer is read. A refusal, such as a blocks cycle naming its items, is
/// the ledger's own sentence.
async fn landing_order(
    inv: &Invocation<'_>,
    ledger: &Ledger,
) -> std::result::Result<Vec<String>, String> {
    let read = request(Verb::Source, &format!("{}items", ledger.prefix()))
        .map_err(|_| "the ledger did not answer its landing order".to_string())?;
    let read = [
        ("sort", "landing"),
        ("status", "open"),
        ("limit", &usize::MAX.to_string()),
        ("as", "text/plain"),
    ]
    .iter()
    .fold(read, |read, (name, value)| with(read, name, value));
    match fetch(inv, read).await {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes)
            .lines()
            .take_while(|line| !line.trim().is_empty())
            .filter_map(|line| line.split_whitespace().next().map(str::to_string))
            .collect()),
        Err(Error::InvalidArgument { detail, .. }) => Err(detail),
        Err(_) => Err("the ledger did not answer its landing order".to_string()),
    }
}

async fn linked_row(inv: &Invocation<'_>, ledger: &Ledger, target: &str) -> Option<Graph> {
    if !inv.capability.allows(&ledger.cap_read()) {
        return None;
    }
    let read = with(request(Verb::Source, target).ok()?, "as", "text/turtle");
    let mut row = Graph::from_turtle(&fetch(inv, read).await.ok()?).ok()?;
    // An item face includes its body, comments and outgoing edges; the listing row needs
    // only these fields. In particular, a large body must not be duplicated into
    // view:content and spend the bounded row chunk's byte budget (#3197).
    row.retain(|t| {
        let predicate = t.predicate.as_str();
        let displayed = matches!(
            predicate,
            "http://www.w3.org/1999/02/22-rdf-syntax-ns#type"
                | "http://purl.org/dc/terms/title"
                | "http://purl.org/dc/terms/created"
                | "http://purl.org/dc/terms/modified"
        ) || predicate.strip_prefix(LEDGER_NS).is_some_and(|local| {
            matches!(
                local,
                "number"
                    | "status"
                    | "closedReason"
                    | "priority"
                    | "deferred"
                    | "state"
                    | "claimedBy"
                    | "claimKind"
                    | "lease"
                    | "leaseExpires"
                    | "awaiting"
                    | "label"
            )
        });
        displayed
            && matches!(&t.subject,
            NamedOrBlankNode::NamedNode(s) if s.as_str() == target)
    });
    if !row
        .subjects_of_type(&format!("{LEDGER_NS}Item"))
        .iter()
        .any(|item| item == target)
    {
        return None;
    }
    enrich_items(&mut row, ledger, inv, "all", false);
    enrich_states(&mut row, inv).await;
    Some(row)
}

/// Outgoing flight-plan rows (#3197), partitioned by relation and ledger. Reads use the
/// page's invocation, including its capability; failures disclose only the stored target IRI.
/// Separate row graphs keep self-links and target comments/actions out of the source card.
struct LinkedItems {
    xml: String,
    slots: Vec<(String, String)>,
}

async fn outgoing_links(
    display: &crate::display::Rules,
    graph: &Graph,
    inv: &Invocation<'_>,
    kind: &str,
) -> Result<LinkedItems> {
    let mut cache: BTreeMap<String, Option<Graph>> = BTreeMap::new();
    let links = graph.subjects_of_type(&format!("{}Link", render::VIEW_NS));
    for link in &links {
        let target = graph
            .value(link, &format!("{}target", render::VIEW_NS))
            .unwrap_or_default();
        if let Some((ledger, canonical)) = Ledger::item_iri(&target).as_ref() {
            if !cache.contains_key(canonical) {
                cache.insert(canonical.clone(), linked_row(inv, ledger, canonical).await);
            }
        }
    }
    // One reverse read per target ledger for the rows' blocked badges (#3217), never one per row.
    enrich_blocked(cache.values_mut().flatten().collect(), inv).await;
    let mut groups: BTreeMap<(String, String), Vec<LinkedRow>> = BTreeMap::new();
    let mut unavailable = String::new();
    for link in links {
        let target = graph
            .value(&link, &format!("{}target", render::VIEW_NS))
            .unwrap_or_default();
        if let Some((ledger, canonical)) = Ledger::item_iri(&target).as_ref() {
            if let Some(Some(cached)) = cache.get(canonical) {
                let mut row = cached.windows(std::slice::from_ref(canonical), 1).remove(0);
                row.view(canonical, "linked", "true");
                for (from, to) in [
                    ("ledger", "sourceLedger"),
                    ("id", "sourceId"),
                    ("item", "sourceItem"),
                    ("target", "target"),
                    ("rel", "rel"),
                    ("canUnlink", "canUnlink"),
                ] {
                    if let Some(value) = graph.value(&link, &format!("{}{from}", render::VIEW_NS)) {
                        row.view(canonical, to, value);
                    }
                }
                let rel = graph
                    .value(&link, &format!("{}rel", render::VIEW_NS))
                    .unwrap_or_default();
                let number = row
                    .value(canonical, &format!("{LEDGER_NS}number"))
                    .and_then(|n| n.parse::<i64>().ok())
                    .unwrap_or_default();
                groups
                    .entry((rel, ledger.name().to_string()))
                    .or_default()
                    .push(LinkedRow {
                        short: ledger.number(number),
                        number,
                        target: canonical.clone(),
                        graph: row,
                    });
                continue;
            }
        }
        let mut fallback = graph.windows(std::slice::from_ref(&link), 1).remove(0);
        let href = format!("{}href", render::VIEW_NS);
        let text = format!("{}text", render::VIEW_NS);
        if crate::git_object::git_iri(&target).is_none() && repo_file(&target).is_none() {
            fallback.retain(|t| t.predicate.as_str() != href && t.predicate.as_str() != text);
        }
        if fallback.value(&link, &text).is_none() {
            fallback.view(&link, "text", target);
        }
        unavailable.push_str(&render::wrap(
            "unavailable-link",
            &[],
            &fallback.view_xml().map_err(render_err)?,
        ));
    }
    // One landing read per target ledger, shared by its relation groups.
    let mut landings: BTreeMap<String, std::result::Result<BTreeMap<String, usize>, String>> =
        BTreeMap::new();
    for (_, ledger) in groups.keys() {
        if landings.contains_key(ledger) {
            continue;
        }
        let order = match Ledger::parse(ledger) {
            Ok(parsed) => landing_order(inv, &parsed).await,
            Err(_) => Err("the ledger did not answer its landing order".to_string()),
        };
        let ranks = order.map(|shorts| {
            shorts
                .into_iter()
                .enumerate()
                .map(|(rank, short)| (short, rank))
                .collect()
        });
        landings.insert(ledger.clone(), ranks);
    }
    let mut output = String::new();
    let mut slots = Vec::new();
    for ((rel, ledger), mut members) in groups {
        // What must land first comes first: a closed member has already landed, then the
        // open ones in the ledger's landing order. A refused order falls back to numbers.
        let order = match &landings[&ledger] {
            Ok(ranks) => {
                members.sort_by_key(|m| (ranks.get(&m.short).copied(), m.number));
                "in landing order, closed items first, then each blocker before what it blocks."
                    .to_string()
            }
            Err(refusal) => {
                members.sort_by_key(|m| m.number);
                format!(
                    "in number order, because the ledger refused its landing order: {}.",
                    refusal.trim_end_matches('.')
                )
            }
        };
        let mut states: BTreeMap<String, usize> = BTreeMap::new();
        let mut row_xml = Vec::new();
        let row_ledger = Ledger::parse(&ledger)?;
        for (rank, member) in members.iter_mut().enumerate() {
            // The chunk stylesheet sorts its rows; this key keeps them in the order above.
            member
                .graph
                .view(&member.target, "landing", format!("{rank:06}"));
            let state = member
                .graph
                .value(&member.target, &format!("{}state", render::VIEW_NS))
                .unwrap_or_default();
            *states.entry(state).or_default() += 1;
            row_xml.push(item_chips(&member.graph, display, |item| {
                LabelFilters::link_chips(&member.graph, item, &row_ledger)
            })?);
        }
        let counts = states
            .iter()
            .map(|(state, count)| format!("{state}: {count}"))
            .collect::<Vec<_>>()
            .join("; ");
        let noun = if members.len() == 1 { "item" } else { "items" };
        let summary = format!(
            "{} linked {noun}. {counts}. As of this page load; {order}",
            members.len()
        );
        // Keep the same bounded, content-keyed row transforms as the ledger listing.
        let chunks: Vec<_> = row_xml
            .chunks(render::CHUNK_ROWS)
            .map(|window| render::chunk(&window.concat()))
            .collect();
        let key = format!("{kind}-row:{rel}:{ledger}");
        slots.push((key.clone(), render::rendered_chunks(inv, &chunks).await?));
        output.push_str(&render::wrap(
            "link-group",
            &[("relation", &rel), ("ledger", &ledger)],
            &format!("{}{}", element("rollup", &[], &summary), render::slot(&key)),
        ));
    }
    output.push_str(&unavailable);
    Ok(LinkedItems { xml: output, slots })
}

/// The root and path of a working-tree file IRI, `urn:repo:file:{root}/{path}` (ledger #3238):
/// a valid root name and a non-empty relative path with no empty, `.` or `..` segment.
pub(crate) fn repo_file(target: &str) -> Option<(&str, &str)> {
    let (root, path) = target.strip_prefix("urn:repo:file:")?.split_once('/')?;
    (crate::browse::check_root_name(root).is_ok()
        && !path.is_empty()
        && path.split('/').all(|s| !matches!(s, "" | "." | ".."))
        && !path.chars().any(|c| c.is_whitespace() || c.is_control()))
    .then_some((root, path))
}

/// Browse's page for a working-tree file, when the caller may read its root (ledger #3238).
/// A capability check only: whether the file exists is browse's to answer when it is followed.
pub(crate) fn repo_file_href(target: &str, capability: &Capability) -> Option<String> {
    let (root, path) = repo_file(target)?;
    if !(capability.allows(&format!("{}{root}", ikigai_browse::CAP_PREFIX))
        || capability.allows(ikigai_browse::CAP_WILDCARD))
    {
        return None;
    }
    let path = path
        .split('/')
        .map(ikigai_fn::html::url_segment)
        .collect::<Vec<_>>()
        .join("/");
    let href = format!(
        "/browse/urn:repo:{}:file:{path}",
        ikigai_fn::html::url_segment(root)
    );
    ikigai_fn::html::safe_href(&href).map(str::to_string)
}

/// The code link of a full Git object, searched in the configured map and then the browse map
/// under the viewer's own capability; `None` when no readable repository holds it.
pub(crate) async fn git_href(inv: &Invocation<'_>, kind: &str, sha: &str) -> Option<String> {
    for map in ["configured", "browse"] {
        let Ok(read) = request(Verb::Source, &crate::git_object::link_iri(map, kind, sha)) else {
            continue;
        };
        if let Ok(bytes) = fetch(inv, read).await {
            if let Ok(text) = std::str::from_utf8(&bytes) {
                if let Some(safe) = ikigai_fn::html::safe_href(text).filter(|s| !s.is_empty()) {
                    return Some(safe.to_string());
                }
            }
        }
    }
    None
}

/// `view:blockedBy` for every open item an open item blocks, in place (ledger
/// [#3217](http://localhost:1062/l/default/item/3217)): its open blockers, named, in one value,
/// because the stylesheet cannot order a repeated property. A row knows what it blocks, not
/// what blocks it, so [`crate::inbound`] reads the reverse from each item's own ledger graph,
/// one read per ledger across all of `graphs`, under the viewer's capability. A closed
/// blocker blocks nothing, and an item nothing open blocks carries nothing.
async fn enrich_blocked(mut graphs: Vec<&mut Graph>, inv: &Invocation<'_>) {
    let open = format!("{LEDGER_NS}open");
    let mut by_ledger: BTreeMap<String, (Ledger, Vec<String>)> = BTreeMap::new();
    for graph in &graphs {
        for item in graph.subjects_of_type(&format!("{LEDGER_NS}Item")) {
            if graph.value(&item, &format!("{LEDGER_NS}status")).as_deref() != Some(open.as_str()) {
                continue;
            }
            if let Some((ledger, canonical)) = Ledger::item_iri(&item) {
                if canonical == item {
                    by_ledger
                        .entry(ledger.name().to_string())
                        .or_insert_with(|| (ledger, Vec::new()))
                        .1
                        .push(item);
                }
            }
        }
    }
    let mut named = BTreeMap::new();
    for (ledger, items) in by_ledger.values() {
        named.extend(crate::inbound::blockers(inv, ledger, items).await);
    }
    for graph in graphs.iter_mut() {
        for item in graph.subjects_of_type(&format!("{LEDGER_NS}Item")) {
            if let Some(blockers) = named.get(&item) {
                graph.view(&item, "blockedBy", blockers.join(", "));
            }
        }
    }
}

/// The words a group of inbound links is headed with: the relation, read from the linker.
fn inbound_phrase(rel: &str) -> &'static str {
    match rel {
        "blocks" => "blocks this",
        "parent" => "part of this",
        _ => "related to this",
    }
}

/// What links TO the item (ledger [#3217](http://localhost:1062/l/default/item/3217)), in any
/// ledger, as its ledger's graph and mirrors hold it ([`crate::inbound`]), rendered as
/// [`outgoing_links`] renders what it links to: live rows grouped by relation and ledger, each
/// read under the viewer's capability, and a linker the viewer cannot read shown only as its
/// IRI. A `parent` edge from this ledger is left to the Children panel, which already lists it
/// ([`enrich_children`]). Nothing here unlinks: an edge belongs to the item that holds it.
async fn inbound_links(
    web: &Web,
    graph: &Graph,
    inv: &Invocation<'_>,
    ledger: &Ledger,
) -> Result<LinkedItems> {
    let mut links = Graph::default();
    for item in graph.subjects_of_type(&format!("{LEDGER_NS}Item")) {
        let id = item
            .rsplit_once(":item:")
            .map(|(_, id)| id.to_string())
            .unwrap_or_default();
        let edges = crate::inbound::read(
            inv,
            ledger,
            std::slice::from_ref(&item),
            &crate::inbound::RELATIONS,
        )
        .await;
        for (order, edge) in edges.iter().enumerate() {
            let here =
                Ledger::item_iri(&edge.subject).is_some_and(|(of, _)| of.name() == ledger.name());
            if edge.rel == "parent" && here {
                continue;
            }
            let node = format!("urn:iki:gonk:view:inbound:{id}:{}", order + 1);
            links.typed(&node, &format!("{}Link", render::VIEW_NS));
            links.view(&node, "order", format!("{:04}", order + 1));
            links.view(&node, "rel", inbound_phrase(&edge.rel));
            links.view(&node, "ledger", ledger.name());
            links.view(&node, "id", id.clone());
            links.view(&node, "item", item.clone());
            links.view(&node, "target", edge.subject.clone());
            links.view(&node, "canUnlink", "false");
        }
    }
    if links.triples().is_empty() {
        return Ok(LinkedItems {
            xml: String::new(),
            slots: Vec::new(),
        });
    }
    outgoing_links(&web.display, &links, inv, "inbound").await
}

/// Resolve only recognized Git IRIs and working-tree file IRIs, through the viewer's own
/// invocation.
async fn enrich_git_links(graph: &mut Graph, inv: &Invocation<'_>) {
    // The ordinary item face omits events. History is the ledger's own read boundary.
    for item in graph.subjects_of_type(&format!("{LEDGER_NS}Item")) {
        let Ok(read) = request(Verb::Source, &format!("{item}:history")) else {
            continue;
        };
        let Ok(bytes) = fetch(inv, with(read, "as", "application/json")).await else {
            continue;
        };
        let Ok(history) = serde_json::from_slice::<ikigai_ledger::json::HistoryDocument>(&bytes)
        else {
            continue;
        };
        for event in history.events {
            for (index, target) in event.evidence.into_iter().enumerate() {
                let node = format!(
                    "urn:iki:gonk:view:close-evidence:event:{}:target:{index}",
                    ikigai_fn::html::url_segment(&event.iri)
                );
                graph.typed(&node, &format!("{}Link", render::VIEW_NS));
                graph.view(&node, "rel", "close evidence");
                graph.view(&node, "target", target.clone());
                graph.view(&node, "text", target);
            }
        }
    }
    let mut resolved = BTreeMap::new();
    for link in graph.subjects_of_type(&format!("{}Link", render::VIEW_NS)) {
        let Some(target) = graph.value(&link, &format!("{}target", render::VIEW_NS)) else {
            continue;
        };
        if let Some(href) = repo_file_href(&target, inv.capability) {
            graph.view(&link, "href", href);
            continue;
        }
        let Some((kind, sha)) = crate::git_object::git_iri(&target) else {
            continue;
        };
        if !resolved.contains_key(&target) {
            let href = git_href(inv, kind, &sha).await;
            resolved.insert(target.clone(), href);
        }
        if let Some(Some(href)) = resolved.get(&target) {
            graph.view(&link, "href", href.clone());
        }
    }
}

/// What a session summary shows for a field its harness did not report (ledger #3024): never 0.
const NOT_REPORTED: &str = "not reported";

/// A whole number with a comma every three digits, as written; anything else as it came.
fn grouped(raw: &str) -> String {
    let (sign, digits) = raw.strip_prefix('-').map_or(("", raw), |d| ("-", d));
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return raw.to_string();
    }
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{sign}{out}")
}

/// A wall-clock time in milliseconds, in words a screen reader reads as time: `30 min 30 s`,
/// `1 h 0 min 5 s`, `850 ms`. Anything that is not a whole number is shown as it came.
fn wall_clock(raw: &str) -> String {
    let Ok(ms) = raw.parse::<u64>() else {
        return raw.to_string();
    };
    if ms < 1000 {
        return format!("{ms} ms");
    }
    let seconds = ms / 1000;
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (h, m) {
        (0, 0) => format!("{s} s"),
        (0, _) => format!("{m} min {s} s"),
        _ => format!("{h} h {m} min {s} s"),
    }
}

/// One item's agent sessions (ledger #3024): the ledger's own `item:{id}:sessions` face, read in
/// JSON under the viewer's capability, as raw as the ledger holds them, newest first in the
/// ledger's order. A session posted with no summary is not in that face, so it is not here; a
/// field the harness did not report reads [`NOT_REPORTED`]. Nothing is totaled, priced or
/// fetched from anywhere else. Empty when the item has no summary; a refusal is a sentence.
async fn item_sessions(inv: &Invocation<'_>, ledger: &Ledger, id: &str) -> String {
    let read = match request(Verb::Source, &format!("{}:sessions", ledger.item(id))) {
        Ok(read) => with(read, "as", "application/json"),
        Err(_) => return String::new(),
    };
    let document = match fetch(inv, read).await {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes).ok(),
        Err(Error::Denied(why)) => {
            return element(
                "sessions",
                &[(
                    "refused",
                    &format!("The ledger did not show this item's agent sessions: {why}"),
                )],
                "",
            );
        }
        Err(_) => None,
    };
    let Some(document) = document else {
        return element(
            "sessions",
            &[(
                "refused",
                "The ledger did not answer this item's agent sessions.",
            )],
            "",
        );
    };
    let sessions = document
        .get("sessions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if sessions.is_empty() {
        return String::new();
    }
    let field = |session: &Value, key: &str| -> Option<String> {
        match session.get(key)? {
            Value::Null => None,
            Value::String(s) if s.is_empty() => None,
            Value::String(s) => Some(s.clone()),
            other => Some(other.to_string()),
        }
    };
    let mut rows = String::new();
    for session in &sessions {
        let shown = |key: &str, shape: fn(&str) -> String| {
            field(session, key).map_or_else(|| NOT_REPORTED.to_string(), |v| shape(&v))
        };
        let same = |v: &str| v.to_string();
        let recorded = shown("recorded", |v| {
            // `2026-11-26T19:26:22.123Z` → `2026-11-26 19:26`; the full instant is the datetime.
            v.get(..16)
                .map_or_else(|| v.to_string(), |d| d.replacen('T', " ", 1))
        });
        rows.push_str(&element(
            "session",
            &[
                ("id", &shown("session", same)),
                ("recorded", &recorded),
                ("datetime", &field(session, "recorded").unwrap_or_default()),
                ("machine", &shown("machineName", same)),
                ("harness", &shown("harness", same)),
                ("model", &shown("model", same)),
                ("exit", &shown("exitStatus", same)),
                ("wall-clock", &shown("wallClockMs", wall_clock)),
                ("turns", &shown("turns", grouped)),
                ("input", &shown("inputTokens", grouped)),
                ("cached-input", &shown("cachedInputTokens", grouped)),
                ("cache-creation", &shown("cacheCreationTokens", grouped)),
                ("output", &shown("outputTokens", grouped)),
            ],
            "",
        ));
    }
    let noun = if sessions.len() == 1 {
        "session"
    } else {
        "sessions"
    };
    render::wrap(
        "sessions",
        &[("count", &format!("{} {noun}", sessions.len()))],
        &rows,
    )
}

async fn item_card(
    web: &Web,
    inv: &Invocation<'_>,
    ledger: &Ledger,
    id: &str,
    full: bool,
    flash: Option<(&str, &str)>,
) -> Result<Representation> {
    item_card_with(web, inv, ledger, id, full, flash, None).await
}

/// The item's Turtle face carries ready conditions only. Read the close state and gaps
/// together from the ledger's condition resource, under this same viewer.
async fn enrich_close_condition(graph: &mut Graph, inv: &Invocation<'_>, iri: &str) -> Vec<String> {
    let Some(item) = graph
        .subjects_of_type(&format!("{LEDGER_NS}Item"))
        .into_iter()
        .next()
    else {
        return Vec::new();
    };
    let read = async {
        let request = with(
            request(Verb::Source, &format!("{iri}:condition"))?,
            "as",
            "application/json",
        );
        serde_json::from_slice::<serde_json::Value>(&fetch(inv, request).await?)
            .map_err(|e| Error::Endpoint(e.to_string()))
    };
    let doc = match read.await {
        Ok(doc) => doc,
        Err(Error::Conflict(reason)) => {
            graph.view(&item, "closeCondition", reason);
            return Vec::new();
        }
        Err(_) => {
            graph.view(
                &item,
                "closeCondition",
                "Close condition could not be read.",
            );
            return Vec::new();
        }
    };
    let close = &doc["close"];
    if close.is_null() {
        return Vec::new();
    }
    let words = match close["state"].as_str() {
        Some("met") => "Close condition is met.",
        Some("waiting") => "Close condition is waiting.",
        Some("stuck") => "Close condition cannot be met as things stand.",
        _ => "Close condition could not be read.",
    };
    graph.view(&item, "closeCondition", words);
    let mut rows = Vec::new();
    if let Some(gaps) = close["missing"].as_array() {
        for gap in gaps {
            let requirement = close["requirements"]
                .as_array()
                .and_then(|rows| rows.iter().find(|row| row["iri"] == gap["requirement"]));
            let label = requirement.and_then(|row| row["label"].as_str());
            let party_iri = gap["party"].as_str();
            let display = party_iri.map(|iri| {
                requirement
                    .and_then(|row| row["parties"].as_array())
                    .and_then(|rows| rows.iter().find(|row| row["party"] == iri))
                    .and_then(|row| row["display"].as_str())
                    .unwrap_or(iri)
            });
            let mut href = None;
            let mut unreadable = false;
            let party = party_iri.map(|iri| match Ledger::item_iri(iri) {
                Some((ledger, canonical)) if require_read(inv.capability, &ledger).is_ok() => {
                    if let Some((_, id)) = canonical.rsplit_once(":item:") {
                        href = Some(format!(
                            "{}/item/{}",
                            ledger_href(&ledger),
                            ikigai_fn::html::url_segment(id)
                        ));
                    }
                    display.unwrap_or(iri)
                }
                Some(_) => {
                    unreadable = true;
                    iri
                }
                None => display.unwrap_or(iri),
            });
            if unreadable {
                graph.view(&item, "closeMissingUnreadable", "true");
            }
            let before = label
                .map(|label| {
                    if party.is_some() {
                        format!("{label} — ")
                    } else {
                        label.to_string()
                    }
                })
                .unwrap_or_default();
            let suffix = [gap["why"].as_str(), gap["kind"].as_str()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" — ");
            let after = if suffix.is_empty() {
                String::new()
            } else if before.is_empty() && party.is_none() {
                suffix
            } else {
                format!(" — {suffix}")
            };
            let mut fields = element("before", &[], &before);
            if let Some(party) = party {
                fields.push_str(&element("party", &[], party));
                if let Some(href) = href {
                    fields.push_str(&element("href", &[], &href));
                }
            }
            fields.push_str(&element("after", &[], &after));
            // Padded, because the graph writes its values in text order.
            let marker = format!("gonk-close-missing-{:05}", rows.len());
            graph.view(&item, "closeMissing", &marker);
            rows.push(render::wrap("closeMissing", &[], &fields));
        }
    }
    rows
}

/// [`item_card`], drawing back a write the ledger refused because the item changed since its
/// page was drawn (ledger #5488): see [`Refused`].
async fn item_card_with(
    web: &Web,
    inv: &Invocation<'_>,
    ledger: &Ledger,
    id: &str,
    full: bool,
    flash: Option<(&str, &str)>,
    refused: Option<&Refused>,
) -> Result<Representation> {
    require_read(inv.capability, ledger)?;
    // The ledger's change token, taken BEFORE the reads (ledger #5265): the card carries it as
    // `data-rev-at`, so `web/gonk.js` polls `/l/{ledger}/rev` from it and a write that lands
    // between these reads and the first poll is not lost.
    let rev_at = rev::ledger_rev(web, ledger).await.unwrap_or_default();
    let read = with(
        request(Verb::Source, &ledger.item(id))?,
        "as",
        "text/turtle",
    );
    let mut graph = Graph::from_turtle(&fetch(inv, read).await?).map_err(render_err)?;
    enrich_items(&mut graph, ledger, inv, "open", false);
    let missing_rows = enrich_close_condition(&mut graph, inv, &ledger.item(id)).await;
    enrich_states(&mut graph, inv).await;
    enrich_questions(&mut graph, inv, &web.passkeys, ledger, id).await;
    enrich_blocked(vec![&mut graph], inv).await;
    enrich_close_reasons(&mut graph, &web.hub, ledger);
    enrich_git_links(&mut graph, inv).await;
    enrich_children(&mut graph);
    enrich_repo_labels(&mut graph, web, inv.capability);
    enrich_authors(&mut graph, &web.passkeys);
    if let Some(refused) = refused {
        refused.draw(&mut graph, web, inv).await;
    }
    // How the body's and the comments' references link (`render::linkify`, ledgers #989 and
    // #3344): a bare `ledger #N` into this ledger, a qualified `crew#3` into a ledger this gonk holds that the viewer may read.
    // The held set is the header's own list, computed once here for both: no store read.
    let readable = readable_ledgers(web, inv.capability);
    let held: Vec<&str> = readable.iter().map(Ledger::name).collect();
    let refs = render::ledger_refs(ledger.name(), &held);
    // The body and each comment as Markdown (ledger #3345), as a layer entry's body is: the
    // fragment goes in as a `view:rendered` holding a placeholder, swapped for the fragment in
    // the XML below. A body with no Markdown in it has none and shows as written.
    let mut rendered: Vec<(String, String)> = Vec::new();
    for (kind, heading_offset) in [("Item", 1), ("Comment", 2)] {
        for subject in graph.subjects_of_type(&format!("{LEDGER_NS}{kind}")) {
            graph.view(&subject, "linkify", refs.clone());
            let fragment = graph
                .value(&subject, &format!("{LEDGER_NS}body"))
                .and_then(|body| render::item_markdown(&body, &refs, heading_offset));
            if let Some(fragment) = fragment {
                let placeholder = format!("gonk-markdown-{}", rendered.len());
                graph.view(&subject, "rendered", placeholder.clone());
                rendered.push((placeholder, fragment));
            }
        }
    }
    let title = graph
        .subjects_of_type(&format!("{LEDGER_NS}Item"))
        .first()
        .and_then(|item| graph.value(item, &format!("{DCTERMS}title")))
        .unwrap_or_else(|| id.to_string());
    let mut children = nav(web, inv.capability, &readable, Some(ledger.name()));
    if let Some((kind, message)) = flash {
        children.push_str(&element("flash", &[("kind", kind)], message));
    }
    let mut xml = item_chips(&graph, &web.display, |item| {
        LabelFilters::link_chips(&graph, item, ledger)
    })?;
    for (index, row) in missing_rows.iter().enumerate() {
        let marker =
            format!("<view:closeMissing>gonk-close-missing-{index:05}</view:closeMissing>");
        if !xml.contains(&marker) {
            return Err(render_err(format!("the item's XML holds no `{marker}`")));
        }
        xml = xml.replacen(&marker, row, 1);
    }
    for (placeholder, fragment) in &rendered {
        // A literal's text is escaped in the XML, so this element can only be the one the
        // graph wrote: a body that spells it out arrives as `&lt;view:rendered&gt;`.
        let element = format!("<view:rendered>{placeholder}</view:rendered>");
        if !xml.contains(&element) {
            return Err(render_err(format!(
                "the item's XML holds no `{element}` for its rendered body"
            )));
        }
        xml = xml.replacen(
            &element,
            &format!("<view:rendered>{fragment}</view:rendered>"),
            1,
        );
    }
    children.push_str(&xml);
    let mut linked = outgoing_links(&web.display, &graph, inv, "link").await?;
    children.push_str(&linked.xml);
    let inbound = inbound_links(web, &graph, inv, ledger).await?;
    if !inbound.xml.is_empty() {
        children.push_str(&render::wrap("inbound", &[], &inbound.xml));
    }
    linked.slots.extend(inbound.slots);
    children.push_str(&item_sessions(inv, ledger, id).await);
    let doc = envelope(
        "page",
        &[
            ("view", "item"),
            ("full", flag(full)),
            ("comments", comment_order(inv)),
            ("ui-theme", crate::render::theme_of(inv)),
            (
                "safe",
                crate::page_assets::flag(crate::page_assets::safe_of(inv)),
            ),
            ("title", &title),
            ("ledger", ledger.name()),
            ("page-url", &ledger_href(ledger)),
            ("rev-at", &rev_at),
            ("digest", CARD_DIGEST),
        ],
        &children,
    );
    let shell = render::render(&doc, full).map_err(render_err)?;
    let page = render::splice(shell, &linked.slots).map_err(render_err)?;
    Ok(html(with_card_digest(page)))
}

/// A guarded write the ledger refused because the item changed since its page was drawn
/// (ledger #5488). The card is drawn as the item is NOW, with one sentence saying what changed
/// and who did it, the form drawn back holding what its person sent, and that form carrying the
/// new digests under a button naming what it will do. There is no way to send it unguarded: the
/// form always carries the digests of the card it is on.
pub(crate) struct Refused {
    /// `close`, `reopen` or `item` (the edit).
    action: String,
    /// The digests the refused form carried, from the page it was sent from.
    sent_digest: Option<String>,
    sent_claim: Option<String>,
    /// What its person sent: `content`, `priority`, `reason`.
    kept: BTreeMap<String, String>,
    /// The item's IRI as a listing row's close names it (`item`); a card names it by `_id`.
    item: Option<String>,
}

/// The form fields a refused form keeps, and the view property each is drawn back as.
const KEPT: [(&str, &str); 3] = [
    ("content", "keptContent"),
    ("priority", "keptPriority"),
    ("reason", "keptReason"),
];

impl Refused {
    /// A guarded form's refusal, when `action` is one that replaces something and the form
    /// carried a digest. A form from an older gonk carries none, and its write was unguarded.
    fn of(action: &str, fields: &BTreeMap<String, String>) -> Option<Refused> {
        if !matches!(action, "close" | "reopen" | "item") {
            return None;
        }
        let field = |name: &str| fields.get(name).filter(|v| !v.trim().is_empty()).cloned();
        let sent_digest = field("if_digest");
        let sent_claim = field("if_claim_digest");
        if sent_digest.is_none() && sent_claim.is_none() {
            return None;
        }
        let kept = KEPT
            .iter()
            .filter_map(|(name, _)| field(name).map(|v| (name.to_string(), v)))
            .collect();
        Some(Refused {
            action: action.to_string(),
            sent_digest,
            sent_claim,
            kept,
            item: field("item"),
        })
    }

    /// The item as read now, when its digests differ from those the form sent. A conflict
    /// with both still matching was refused for another reason (a close condition, a fence),
    /// and is answered as before: `None`.
    async fn stale(&self, inv: &Invocation<'_>, item: &str) -> Option<Graph> {
        let read = request(Verb::Source, item).ok()?;
        let bytes = fetch(inv, with(read, "as", "text/turtle")).await.ok()?;
        let graph = Graph::from_turtle(&bytes).ok()?;
        let now = |predicate: &str| graph.value(item, &format!("{LEDGER_NS}{predicate}"));
        let differs = |sent: &Option<String>, held: Option<String>| {
            sent.as_ref()
                .is_some_and(|sent| Some(sent.to_ascii_lowercase()) != held)
        };
        (differs(&self.sent_digest, now("digest")) || differs(&self.sent_claim, now("claimDigest")))
            .then_some(graph)
    }

    /// Whether the edit this form sent is already what the item holds: the second of two clicks
    /// on Save, or a save sent again after its answer was lost. Nothing is left to write, and
    /// "Nothing was saved" would be false.
    fn already_saved(&self, graph: &Graph, item: &str) -> bool {
        if self.action != "item" {
            return false;
        }
        let Some(sent) = self.kept.get("content") else {
            return false;
        };
        let title = graph
            .value(item, &format!("{DCTERMS}title"))
            .unwrap_or_default();
        let body = graph
            .value(item, &format!("{LEDGER_NS}body"))
            .unwrap_or_default();
        let priority = graph.value(item, &format!("{LEDGER_NS}priority"));
        sent.replace("\r\n", "\n").trim() == format!("{title}\n\n{body}").trim()
            && self
                .kept
                .get("priority")
                .is_none_or(|sent| Some(sent) == priority.as_ref())
    }

    /// What going ahead will do, for the button of the form drawn back.
    fn go_ahead(&self, graph: &Graph, item: &str) -> String {
        let value = |predicate: &str| graph.value(item, &format!("{LEDGER_NS}{predicate}"));
        // A hand-back keeps its holder, whose work is over; a question does not end the claim.
        let handed_back = value("awaiting")
            .is_some_and(|a| a == ikigai_ledger::vocabulary::iri::AWAITING_DISPATCHER);
        match self.action.as_str() {
            "close" => match value("claimedBy") {
                Some(holder) if !handed_back => {
                    format!("Close anyway and end {holder}'s claim")
                }
                _ => "Close anyway".to_string(),
            },
            "reopen" => "Reopen anyway".to_string(),
            _ => "Save over the newer text".to_string(),
        }
    }

    /// The sentence for `item`, read again now as `graph`. `it` names the item: "this" on its
    /// own card, its number on a listing.
    async fn say(
        &self,
        graph: &Graph,
        item: &str,
        it: &str,
        web: &Web,
        inv: &Invocation<'_>,
    ) -> String {
        let history = item_history(inv, item).await;
        let now = inv.now().map(|t| t.as_millis());
        self.sentence(graph, item, it, &history, now, &web.passkeys)
    }

    /// Mark the item in `graph`, the card as read again now, with the refusal.
    async fn draw(&self, graph: &mut Graph, web: &Web, inv: &Invocation<'_>) {
        let Some(item) = graph
            .subjects_of_type(&format!("{LEDGER_NS}Item"))
            .into_iter()
            .next()
        else {
            return;
        };
        let sentence = self.say(graph, &item, "this", web, inv).await;
        let go_ahead = self.go_ahead(graph, &item);
        graph.view(&item, "refusedAction", self.action.clone());
        graph.view(&item, "refusal", sentence);
        graph.view(&item, "goAhead", go_ahead);
        for (name, property) in KEPT {
            if let Some(value) = self.kept.get(name) {
                graph.view(&item, property, value.clone());
            }
        }
        // The close reason sent, drawn back chosen: the stylesheet cannot compare two values
        // (no xsl:variable), so the chosen word moves to `view:closeReasonKept`.
        if let Some(reason) = self.kept.get("reason") {
            let property = format!("{}closeReason", render::VIEW_NS);
            let chosen = graph.values(&item, &property).into_iter().find(|value| {
                value
                    .split_once(' ')
                    .is_some_and(|(_, word)| word == reason)
            });
            if let Some(chosen) = chosen {
                graph.retain(|t| {
                    !(t.predicate.as_str() == property
                        && matches!(&t.object, oxigraph::model::Term::Literal(l) if l.value() == chosen))
                });
                graph.view(&item, "closeReasonKept", chosen);
            }
        }
    }

    /// One plain sentence: what changed since the page was drawn, who did it and when, and
    /// that nothing was written.
    fn sentence(
        &self,
        graph: &Graph,
        item: &str,
        it: &str,
        history: &[ikigai_ledger::json::HistoryEvent],
        now: Option<u64>,
        passkeys: &Passkeys,
    ) -> String {
        let value = |predicate: &str| graph.value(item, &format!("{LEDGER_NS}{predicate}"));
        let nothing = match self.action.as_str() {
            "close" => "Nothing was closed.",
            "reopen" => "Nothing was reopened.",
            _ => "Nothing was saved.",
        };
        let latest = |kinds: &[&str]| {
            history
                .iter()
                .rev()
                .find(|e| !e.imported && kinds.contains(&e.kind.as_str()))
        };
        let who = |event: &ikigai_ledger::json::HistoryEvent| {
            event
                .committer
                .as_deref()
                .or(event.author.as_deref())
                .map(|who| principal_words(who, passkeys))
                .unwrap_or_else(|| "Somebody".to_string())
        };
        let when = |at: Option<&str>| {
            at.and_then(|at| ago_words(at, now?))
                .map(|ago| format!(" {ago}"))
                .unwrap_or_default()
        };
        let moved = |sent: &Option<String>, predicate: &str| {
            sent.as_ref()
                .is_some_and(|sent| Some(sent.to_ascii_lowercase()) != value(predicate))
        };
        let claim_moved = moved(&self.sent_claim, "claimDigest");
        let text_moved = moved(&self.sent_digest, "digest");
        let open = value("status").is_some_and(|s| s == format!("{LEDGER_NS}open"));
        // The latest event that moves the item's digest, and what it did.
        let changed = || {
            latest(&["edit", "close", "closed", "reopened"]).map(|e| {
                let did = match e.kind.as_str() {
                    "closed" => "closed",
                    "reopened" => "reopened",
                    _ => "changed",
                };
                (who(e), did, when(e.at.as_deref()))
            })
        };
        // The change that made what was asked moot: the close or the reopen itself, whatever
        // was edited after it. ★ Before the claim: a close ends the claim, so it moves the
        // claim digest too, and "the claim was released" would leave out what happened.
        let moot = match (self.action.as_str(), open) {
            ("close", false) => latest(&["closed"]).map(|e| (e, "closed")),
            ("reopen", true) => latest(&["reopened"]).map(|e| (e, "reopened")),
            _ => None,
        };
        let what = if let Some((e, did)) = moot {
            format!("{} {did} {it}{}.", who(e), when(e.at.as_deref()))
        } else if claim_moved {
            let mut what = self.claim_words(graph, item, it, &latest, &when);
            // Both moved: going ahead would also close over words the page never showed.
            if text_moved {
                what.push_str(&match changed() {
                    Some((who, "changed", when)) => {
                        format!(" {who} also changed its text or priority{when}.")
                    }
                    Some((who, did, when)) => format!(" {who} also {did} it{when}."),
                    None => " Its text or priority changed too.".to_string(),
                });
            }
            what
        } else {
            match changed() {
                Some((who, did, when)) => format!("{who} {did} {it}{when}."),
                None => format!("{it} changed since the page was drawn.").replacen(
                    "this",
                    "This item",
                    1,
                ),
            }
        };
        format!("{what} {nothing}")
    }

    /// What happened to the claim. The claim digest covers the holder, its principal, the epoch
    /// and what the item awaits, and says only that one of them moved. The digest sent is
    /// recomputed with this claim and each wait there is: when one matches, the claim is the one
    /// the page showed, and only the wait changed.
    fn claim_words<'e>(
        &self,
        graph: &Graph,
        item: &str,
        it: &str,
        latest: &dyn Fn(&[&str]) -> Option<&'e ikigai_ledger::json::HistoryEvent>,
        when: &dyn Fn(Option<&str>) -> String,
    ) -> String {
        use ikigai_ledger::vocabulary::iri::{AWAITING_DISPATCHER, AWAITING_PERSON};
        let value = |predicate: &str| graph.value(item, &format!("{LEDGER_NS}{predicate}"));
        let (holder, principal, epoch) = (
            value("claimedBy"),
            value("claimPrincipal"),
            value("claimEpoch"),
        );
        let awaiting = value("awaiting");
        let sent = self.sent_claim.as_deref().map(str::to_ascii_lowercase);
        let shown_waiting = |on: Option<&str>| {
            sent.as_deref()
                == Some(
                    ikigai_ledger::model::claim_digest_of(&[
                        holder.as_deref(),
                        principal.as_deref(),
                        epoch.as_deref(),
                        on,
                    ])
                    .as_str(),
                )
        };
        // The Turtle face says when no wait began or ended, but each came with a comment: the
        // latest one carrying `mark`, or, for a hand-back, which leaves no mark on its comment
        // there, the latest comment.
        let since = |mark: Option<&str>| {
            let at = graph
                .subjects_with(&format!("{LEDGER_NS}onItem"), item)
                .into_iter()
                .filter(|c| {
                    mark.is_none_or(|mark| graph.value(c, &format!("{LEDGER_NS}{mark}")).is_some())
                })
                .filter_map(|c| graph.value(&c, &format!("{DCTERMS}created")))
                .max();
            when(at.as_deref())
        };
        // On its own card the item needs no naming; in a list it does.
        let on = if it == "this" {
            String::new()
        } else {
            format!(" on {it}")
        };
        let whose = |what: &str| match &holder {
            Some(holder) => format!("{holder}'s {what}{on}"),
            None => format!("The {what}{on}"),
        };
        match awaiting.as_deref() {
            Some(AWAITING_DISPATCHER) => match &holder {
                Some(holder) => format!("{holder} handed {it} back{}.", since(None)),
                None => format!("{it} was handed back{}.", since(None)).replacen("this", "This", 1),
            },
            Some(AWAITING_PERSON) => match &holder {
                Some(holder) => format!(
                    "{holder} asked a question about {it}{}.",
                    since(Some("question"))
                ),
                None => format!(
                    "A question about {it} was asked{}.",
                    since(Some("question"))
                ),
            },
            _ if shown_waiting(Some(AWAITING_DISPATCHER)) => {
                format!(
                    "{} was answered{}.",
                    whose("hand-back"),
                    since(Some("rejects"))
                )
            }
            _ if shown_waiting(Some(AWAITING_PERSON)) => {
                format!(
                    "{} was answered{}.",
                    whose("question"),
                    since(Some("answers"))
                )
            }
            _ => match &holder {
                Some(holder) => {
                    let at = latest(&["claim"]).and_then(|e| e.at.clone());
                    format!("{holder} claimed {it}{}.", when(at.as_deref()))
                }
                None => match latest(&["release"]) {
                    Some(e) => match &e.holder {
                        Some(holder) => {
                            format!(
                                "{holder}'s claim{on} was released{}.",
                                when(e.at.as_deref())
                            )
                        }
                        None => format!("Its claim{on} was released{}.", when(e.at.as_deref())),
                    },
                    None => format!("Its claim{on} was released."),
                },
            },
        }
    }
}

/// Every event on `item`, oldest first, from the ledger's history read; none when it cannot
/// be read.
async fn item_history(inv: &Invocation<'_>, item: &str) -> Vec<ikigai_ledger::json::HistoryEvent> {
    let Ok(read) = request(Verb::Source, &format!("{item}:history")) else {
        return Vec::new();
    };
    fetch(inv, with(read, "as", "application/json"))
        .await
        .ok()
        .and_then(|bytes| {
            serde_json::from_slice::<ikigai_ledger::json::HistoryDocument>(&bytes).ok()
        })
        .map(|doc| doc.events)
        .unwrap_or_default()
}

/// A principal as the page names it: a passkey's or a person's label, a QUIC client's IRI,
/// or the text itself.
fn principal_words(who: &str, passkeys: &Passkeys) -> String {
    match identity::passkey_credential(who).or_else(|| identity::person_id(who)) {
        Some(id) => passkeys
            .labels()
            .get(who)
            .cloned()
            .unwrap_or_else(|| id.to_string()),
        None => match quic::client_fingerprint(who) {
            Some(fingerprint) => quic::client_iri(fingerprint),
            None => who.to_string(),
        },
    }
}

/// How long before `now` (kernel milliseconds) the ledger's `at` was, in words: "just now",
/// "4 minutes ago", "2 hours ago", "3 days ago". `None` when `at` is not a time.
fn ago_words(at: &str, now: u64) -> Option<String> {
    let at = chrono::DateTime::parse_from_rfc3339(at).ok()?;
    let minutes = (now as i64 - at.timestamp_millis()).max(0) / 60_000;
    let plural = |n: i64, unit: &str| {
        if n == 1 {
            format!("1 {unit} ago")
        } else {
            format!("{n} {unit}s ago")
        }
    };
    Some(if minutes < 1 {
        "just now".to_string()
    } else if minutes < 60 {
        plural(minutes, "minute")
    } else if minutes < 48 * 60 {
        plural(minutes / 60, "hour")
    } else {
        plural(minutes / (24 * 60), "day")
    })
}

/// The item's card (`<article id="item">`) as the page and its `/card` fragment draw it, with
/// `data-digest`: what the card shows, hashed, without its change token (rework 2 of ledger
/// #5265). The token covers the whole ledger, so it moves for a write to any item; the digest
/// moves only when what this card shows moves, including what it shows from elsewhere (a
/// blocking item's state, a linked pull request, a question's state), because it is taken over
/// the drawn markup itself. `web/gonk.js` fetches the card on a new token and redraws, or says
/// anything, only when the digest differs. The card holds nothing that changes by itself: no
/// "minutes ago", no nonce.
fn with_card_digest(mut page: String) -> String {
    let Some(mark) = page.find(CARD_DIGEST) else {
        return page;
    };
    let Some(start) = page[..mark].rfind("<article") else {
        return page;
    };
    // The card's end: its own `</article>`, past any article nested inside it.
    let mut depth = 0usize;
    let mut at = start;
    let mut end = page.len();
    loop {
        let open = page[at..].find("<article").map(|i| at + i);
        let Some(close) = page[at..].find("</article>").map(|i| at + i) else {
            break;
        };
        match open {
            Some(open) if open < close => {
                depth += 1;
                at = open + "<article".len();
            }
            _ => {
                depth = depth.saturating_sub(1);
                at = close + "</article>".len();
                if depth == 0 {
                    end = at;
                    break;
                }
            }
        }
    }
    // What the card says: its markup, without the token and without the digest's own mark.
    let mut said = page[start..end].replacen(CARD_DIGEST, "", 1);
    let tag_end = said.find('>').unwrap_or(said.len());
    if let Some(from) = said[..tag_end].find(" data-rev-at=") {
        let value = from + " data-rev-at=".len();
        let quote = &said[value..value + 1];
        if let Some(len) = said[value + 1..].find(quote) {
            said.replace_range(from..value + 1 + len + 1, "");
        }
    }
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(said.as_bytes());
    let digest: String = hash.iter().take(12).map(|b| format!("{b:02x}")).collect();
    page.replace_range(mark..mark + CARD_DIGEST.len(), &digest);
    page
}

/// The placeholder `web/gonk.xsl` writes as the card's `data-digest`, replaced by
/// [`with_card_digest`].
const CARD_DIGEST: &str = "gonk-card-digest-placeholder";

#[async_trait]
impl Endpoint for ItemView {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        html_only(inv)?;
        let ledger = Ledger::parse(&binding(inv, "ledger")?)?;
        let id = binding(inv, "id")?;
        item_card(&self.web, inv, &ledger, &id, self.full, None).await
    }

    fn name(&self) -> &str {
        if self.full {
            "gonk-page-item"
        } else {
            "gonk-fragment-item"
        }
    }

    fn describe(&self) -> Description {
        page_description(self.name())
            .title(if self.full {
                "An item, as a page"
            } else {
                "An item, as an htmx fragment"
            })
            .summary(
                "One ledger item with its comments and links — the item's Turtle face rendered \
                 through gonk's stylesheet — and the forms this caller's grant allows: comment, \
                 edit, close or reopen, claim, defer, label, link, and (separately) delete and \
                 purge.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(ikigai_ledger::CAP_READ)
            .requires(ikigai_store::CAP_READ_GRAPH)
            .input(
                arg("ledger", "Which ledger.")
                    .binding()
                    .default_value("default")
                    .optional(),
            )
            .input(arg("id", "The item's opaque id or its number.").binding())
            .input(as_html_arg())
            .output(HTML)
    }
}

// --------------------------------------------------------------------------------- act

/// The ledger actions a form may name. Everything else is refused before the manifold is
/// even consulted — the adapter reaches the ledger and nothing else.
const ACTIONS: [&str; 11] = [
    "append", "comment", "close", "reopen", "claim", "defer", "link", "label", "purge", "item",
    "note",
];

struct Act {
    web: Arc<Web>,
}

/// A form that is missing a field it needs is a malformed `content`, not a missing ARGUMENT:
/// the fields live inside the body, and the contract declares the body.
fn bad_form(detail: String) -> Error {
    Error::InvalidArgument {
        name: "content".to_string(),
        detail: format!("the form is missing {detail}"),
    }
}

/// `application/x-www-form-urlencoded` → ordered pairs. A repeated name keeps its LAST value.
pub(crate) fn form(body: &str) -> BTreeMap<String, String> {
    form_pairs(body).into_iter().collect()
}

/// The same body as EVERY pair, in order, repeats kept — for a form whose checkboxes share
/// one name (`member=a&member=b`), which [`form`]'s map would collapse to the last box ticked.
pub(crate) fn form_pairs(body: &str) -> Vec<(String, String)> {
    let decode = |s: &str| {
        let bytes = s.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'+' => out.push(b' '),
                // ⚠ The two digits are read from the BYTES: slicing the `&str` at `i + 1`
                // would panic when a multibyte character follows the `%`, and this body is
                // whatever any client sent.
                b'%' if i + 2 < bytes.len() => {
                    match std::str::from_utf8(&bytes[i + 1..i + 3])
                        .ok()
                        .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                    {
                        Some(b) => {
                            out.push(b);
                            i += 2;
                        }
                        None => out.push(b'%'),
                    }
                }
                c => out.push(c),
            }
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    body.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => (decode(k), decode(v)),
            None => (decode(pair), String::new()),
        })
        .collect()
}

#[async_trait]
impl Endpoint for Act {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Sink {
            return Err(Error::Endpoint(
                "`urn:iki:gonk:act` answers Sink only".to_string(),
            ));
        }
        let mut fields = form(inv.inline_str("content")?);
        let mut take = |name: &str| fields.remove(name).filter(|v| !v.trim().is_empty());
        let ledger = Ledger::parse(
            &take("_ledger")
                .ok_or_else(|| bad_form("_ledger (the form names no ledger)".to_string()))?,
        )?;
        let action = take("_action")
            .ok_or_else(|| bad_form("_action (the form names no action)".to_string()))?;
        if !ACTIONS.contains(&action.as_str()) {
            return Err(Error::InvalidArgument {
                name: "_action".to_string(),
                detail: format!(
                    "`{action}` is not a ledger action a form may take; one of {}",
                    ACTIONS.join(", ")
                ),
            });
        }
        let verb = match take("_verb").as_deref() {
            None | Some("Sink") => Verb::Sink,
            Some("Delete") => Verb::Delete,
            Some(other) => {
                return Err(Error::InvalidArgument {
                    name: "_verb".to_string(),
                    detail: format!("`{other}` is not Sink or Delete"),
                })
            }
        };
        let id = take("_id");
        let then = take("_then").unwrap_or_else(|| "items".to_string());
        let list_status = take("_status").unwrap_or_else(|| "open".to_string());
        let list_labels = take("_labels");
        let list_without = take("_without");
        let list_text = take("_text");
        let list_limit = take("_limit");
        let list_ledgers = take("_ledgers");
        let list_projects = take("_projects");
        let list_priority = take("_priority");
        let list_sort = take("_sort");
        let list_phrase = take("_phrase");
        // A union page's row names its OWN ledger in `_ledger`, the action's target; the page
        // it re-renders is the listing's (ledger #3216).
        let list_ledger = take("_listLedger")
            .map(|name| Ledger::parse(&name))
            .transpose()?;
        let target = if action == "item" {
            ledger.item(
                id.as_deref()
                    .ok_or_else(|| bad_form("_id (an item action names no item)".to_string()))?,
            )
        } else {
            format!("{}{action}", ledger.prefix())
        };
        let target_iri =
            Iri::parse(&target).map_err(|e| Error::Endpoint(format!("`{target}`: {e}")))?;

        // ★ The manifold decides what a form may send. An empty field is "not given", which
        // is what an optional form control left blank means.
        let description =
            self.web.hub.describe(&target_iri).ok_or_else(|| {
                Error::NotFound(format!("the ledger binds nothing at `{target}`"))
            })?;
        let spec = description
            .action_specs()
            .into_iter()
            .find(|spec| spec.verb == verb)
            .ok_or_else(|| Error::InvalidArgument {
                name: "_verb".to_string(),
                detail: format!("`{target}` does not declare {verb:?}"),
            })?;
        // ★ The door names the author; a form may not. The door mints the signed-in passkey's
        // IRI into the request's capability (`doors::http_cap`, from the session cookie and
        // never from a body or a query string), and the ledger stamps it as committer and
        // verified author. A form field of that name is refused outright, before the contract
        // is even consulted: a browser is no delegate's tool, and the same rule the transport
        // applies to `client` and `principal` applies here.
        if fields.remove("author").is_some() {
            return Err(Error::InvalidArgument {
                name: "author".to_string(),
                detail: "the door names the author; a form may not".to_string(),
            });
        }
        // Ledger #5488: a guarded form (edit, close, reopen) refused because the item changed
        // since its page was drawn comes back as the card as it is now, holding what was sent;
        // a listing row's close comes back as the listing, saying what changed.
        let guarded = if then != "gone" && verb == Verb::Sink {
            Refused::of(&action, &fields)
        } else {
            None
        };
        let mut request = Request::new(verb, target_iri);
        // ★ And the door's principal itself, unchanged, on every action (ledger #775): the
        // ledger stamps a claim's KIND from it ([`crate::admit::claim_kind`]), so a signed-in
        // person's claim through this form is a person's. It is the transport's value — a form
        // field of that name is refused below as undeclared — and the ledger ignores it
        // everywhere else.
        if let Some(principal) = inv.optional_str(crate::admit::PRINCIPAL_ARG)? {
            request = with(request, crate::admit::PRINCIPAL_ARG, principal);
        }
        for (name, value) in fields {
            if name.starts_with('_') || value.trim().is_empty() {
                continue;
            }
            // A binding is part of the IRI the adapter built, never a form field.
            let declared = spec
                .inputs
                .iter()
                .any(|input| input.name == name && input.source != InputSource::Binding);
            if !declared {
                return Err(Error::InvalidArgument {
                    name,
                    detail: format!(
                        "`{target}` does not declare this input for {verb:?}; a form may send \
                         only what the resource's own contract names"
                    ),
                });
            }
            request = with(request, &name, value.replace("\r\n", "\n").as_str());
        }

        let mut refused_row = None;
        let (kind, said) = match inv.issue(request).await {
            Ok(answer) => (
                "ok",
                String::from_utf8_lossy(&answer.bytes).trim().to_string(),
            ),
            Err(Error::Conflict(message)) => {
                let Some(refused) = guarded else {
                    return Err(Error::Conflict(message));
                };
                let item = match (then.as_str(), id.as_deref()) {
                    ("card", Some(id)) => Some(ledger.item(id)),
                    ("card", None) => None,
                    _ => refused.item.clone(),
                };
                let Some(item) = item else {
                    return Err(Error::Conflict(message));
                };
                let Some(now) = refused.stale(inv, &item).await else {
                    return Err(Error::Conflict(message));
                };
                if refused.already_saved(&now, &item) {
                    ("ok", "This text is already saved.".to_string())
                } else if let ("card", Some(id)) = (then.as_str(), id.as_deref()) {
                    return item_card_with(
                        &self.web,
                        inv,
                        &ledger,
                        id,
                        false,
                        None,
                        Some(&refused),
                    )
                    .await;
                } else {
                    // The row's own number: "this" says nothing at the top of a list.
                    let number = now
                        .value(&item, &format!("{LEDGER_NS}number"))
                        .and_then(|n| n.parse().ok())
                        .unwrap_or_default();
                    let short = ledger.number(number);
                    refused_row = Some((item.clone(), refused.go_ahead(&now, &item)));
                    (
                        "error",
                        refused.say(&now, &item, &short, &self.web, inv).await,
                    )
                }
            }
            Err(other) => return Err(other),
        };
        let flash = Some((kind, said.as_str()));
        match then.as_str() {
            "card" => {
                let id = id.ok_or_else(|| {
                    bad_form("_id (a card to render after the action)".to_string())
                })?;
                item_card(&self.web, inv, &ledger, &id, false, flash).await
            }
            "gone" => {
                let ledgers = readable_ledgers(&self.web, inv.capability);
                let doc = envelope(
                    "page",
                    &[
                        ("view", "gone"),
                        ("full", "false"),
                        ("ledger", ledger.name()),
                        ("page-url", &ledger_href(&ledger)),
                    ],
                    &format!(
                        "{}{}",
                        nav(&self.web, inv.capability, &ledgers, Some(ledger.name())),
                        element("flash", &[("kind", "ok")], &said)
                    ),
                );
                Ok(html(render::render(&doc, false).map_err(render_err)?))
            }
            _ => {
                let listing = Listing {
                    status: &list_status,
                    text: list_text.as_deref(),
                    labels: list_labels.as_deref(),
                    without: list_without.as_deref(),
                    limit: list_limit.as_deref(),
                    offset: None,
                    ledgers: list_ledgers.as_deref(),
                    projects: list_projects.as_deref(),
                    priority: list_priority.as_deref(),
                    sort: list_sort.as_deref(),
                    phrase: list_phrase.as_deref(),
                    refused: refused_row
                        .as_ref()
                        .map(|(item, words)| (item.as_str(), words.as_str())),
                };
                let page = list_ledger.as_ref().unwrap_or(&ledger);
                ledger_listing(&self.web, inv, page, &listing, false, flash, None, None).await
            }
        }
    }

    fn name(&self) -> &str {
        "gonk-act"
    }

    fn describe(&self) -> Description {
        page_description("gonk-act")
            .title("Take a ledger action from a form")
            .summary(
                "The form adapter: an urlencoded form naming `_ledger`, `_action` and `_verb` \
                 becomes ONE request to that ledger resource, carrying only the inputs its \
                 contract declares, under the caller's capability — then re-renders the view \
                 named by `_then` (items, card, gone). It holds no authority of its own: the \
                 ledger resource it reaches enforces its own grant. The write's committer is \
                 the door's `principal` (a signed-in passkey's IRI), which the ledger stamps; \
                 a form field named `author` is refused.",
            )
            .verb(Verb::Sink)
            .verb(Verb::Meta)
            // ★ The floor EVERY reachable action shares, and nothing more: each ledger
            // mutation declares both of the store's per-graph families. The ledger family
            // (write, delete or purge) depends on which action the form names, and a
            // description has no way to declare "one of these" — so that part is enforced by
            // the target, one hop in, exactly as a mount's forward is.
            .requires(ikigai_store::CAP_READ_GRAPH)
            .requires(ikigai_store::CAP_WRITE_GRAPH)
            .input(arg(
                "content",
                "The form body, application/x-www-form-urlencoded — where a pipe's value lands.",
            ))
            .output(HTML)
    }
}

// ------------------------------------------------------------------------------ sparql

const DEFAULT_QUERY: &str = "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>

SELECT ?number ?title ?status WHERE {
  ?item a ledger:Item ;
        ledger:number ?number ;
        dcterms:title ?title ;
        ledger:status ?status .
}
ORDER BY DESC(?number)
LIMIT 50";

/// The sample queries offered above the editor: `(id, label, query)`. Public so the test
/// that runs every one of them can be the same list the page renders.
///
/// ★ **Every one is RUN, not merely written.**
/// `tests/web.rs::every_sample_query_returns_rows` seeds a corpus in the shape
/// `ikigai-ledger` writes and asserts each sample comes back with at least one row and no
/// `view:error` — a sample query that errors is worse than no sample query. They are held to
/// the ledger's real predicates: `ledger:Item`, `ledger:number`, `ledger:priority`,
/// `ledger:status` (the IRIs `ledger:open`/`ledger:closed`), `ledger:label`, `ledger:body`,
/// `ledger:closedReason`, `ledger:Comment` + `ledger:onItem`, `dcterms:title`,
/// `dcterms:created`, `dcterms:modified`.
///
/// ⚠ **There is deliberately no "oldest p1" sample**, though that is the question that was
/// asked. `dcterms:created` is when an item was FILED, and a bulk migration files hundreds
/// within a minute of each other — ordering by it sorts by migration order, not by how long
/// the work has waited. The real age of most claims lives in prose inside `ledger:body`. The
/// page says so next to these buttons — that sentence is [`CREATED_IS_FILING_TIME`].
pub const SAMPLES: [(&str, &str, &str); 9] = [
    (
        "sample-ledger",
        "One named ledger",
        // ★ The partition, taught by a query. Each named ledger is its OWN graph — gated by
        // `urn:cap:ledger:read:{name}` and `urn:cap:store:read:graph:<iri>` — and nothing
        // else on this page shows that, because every other sample leans on the graph the
        // editor already scopes to. Measured 2026-09-16: `urn:iki:ledger:graph:default`
        // holds every ledger quad, so naming the graph is how a query says which ledger it
        // is about, even while there is one.
        //
        // ⚠ browse's quads are NOT reachable from this page. They live in
        // `urn:iki:browse:graph:default` (`crate::browse::Graph`), and this editor scopes to
        // a LEDGER — the box above picks a ledger name, not a graph — so an annotation or an
        // archived explanation is invisible here whatever token the caller holds. A graph
        // selector rather than a ledger selector is what that would take. ★ The DOOR can do
        // it since `ikigai-store` 0.2.5 (a scoped read takes a SET of graphs, and a caller
        // holding both read tokens runs the ledger↔browse join through
        // `urn:iki:store:graph-select` directly); it is this PAGE that names one graph. The
        // page says so itself now, and shows that join without offering to run it —
        // [`CROSS_GRAPH`], #401.
        //
        // ⚠ `GRAPH <other>` is REFUSED by name (ikigai-store confines the query's available
        // named graphs to the set it was issued for, and this page always issues one; since
        // store 0.2.22, ledger #388, a constant `GRAPH <iri>` outside that set is refused rather
        // than answered empty), so editing this to another ledger's graph without also choosing
        // that ledger above is an error naming the graph, not zero rows.
        "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>

# Each named ledger lives in its own graph. Name it, and the query says which
# ledger it is about — change `default` here AND in the Ledger box above.
SELECT ?number ?status ?title WHERE {
  GRAPH <urn:iki:ledger:graph:default> {
    ?item a ledger:Item ;
          ledger:number ?number ;
          ledger:status ?status ;
          dcterms:title ?title .
  }
}
ORDER BY DESC(?number)
LIMIT 50",
    ),
    (
        "sample-priority",
        "Open by priority",
        "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>

SELECT ?number ?priority ?title WHERE {
  ?item a ledger:Item ;
        ledger:status ledger:open ;
        ledger:number ?number ;
        dcterms:title ?title .
  OPTIONAL { ?item ledger:priority ?priority }
}
ORDER BY COALESCE(?priority, 9) ?number
LIMIT 50",
    ),
    (
        "sample-p1",
        "p1 only",
        "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>

SELECT ?number ?title WHERE {
  ?item a ledger:Item ;
        ledger:priority 1 ;
        ledger:status ledger:open ;
        ledger:number ?number ;
        dcterms:title ?title .
}
ORDER BY ?number",
    ),
    (
        "sample-repos",
        "Count by repo",
        "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>

SELECT ?repo (COUNT(?item) AS ?open) WHERE {
  ?item a ledger:Item ;
        ledger:status ledger:open ;
        ledger:label ?repo .
  FILTER(STRSTARTS(?repo, \"repo:\"))
}
GROUP BY ?repo
ORDER BY DESC(?open) ?repo",
    ),
    (
        "sample-security",
        "Security",
        "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>

SELECT ?number ?priority ?status ?title WHERE {
  ?item a ledger:Item ;
        ledger:label \"security\" ;
        ledger:number ?number ;
        ledger:status ?status ;
        dcterms:title ?title .
  OPTIONAL { ?item ledger:priority ?priority }
}
ORDER BY ?number",
    ),
    (
        "sample-recent",
        "Recently updated",
        "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>

SELECT ?modified ?number ?status ?title WHERE {
  ?item a ledger:Item ;
        ledger:number ?number ;
        ledger:status ?status ;
        dcterms:title ?title ;
        dcterms:modified ?modified .
}
ORDER BY DESC(?modified)
LIMIT 25",
    ),
    (
        "sample-comments",
        "Items with comments",
        "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>

SELECT ?number ?title (COUNT(?comment) AS ?comments) WHERE {
  ?comment a ledger:Comment ;
           ledger:onItem ?item .
  ?item ledger:number ?number ;
        dcterms:title ?title .
}
GROUP BY ?number ?title
ORDER BY DESC(?comments) ?number",
    ),
    (
        "sample-closed",
        "Closed, with their reasons",
        "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>

SELECT ?number ?reason ?modified ?title WHERE {
  ?item a ledger:Item ;
        ledger:status ledger:closed ;
        ledger:number ?number ;
        dcterms:title ?title ;
        dcterms:modified ?modified .
  OPTIONAL { ?item ledger:closedReason ?reason }
}
ORDER BY DESC(?modified)
LIMIT 50",
    ),
    (
        "sample-text",
        "Search the body text",
        "PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>

SELECT ?number ?title ?body WHERE {
  ?item a ledger:Item ;
        ledger:number ?number ;
        dcterms:title ?title ;
        ledger:body ?body .
  # Change the word in quotes — that is the whole search.
  FILTER(CONTAINS(LCASE(?body), \"passkey\"))
}
ORDER BY ?number",
    ),
];

/// The sentence that sits with the buttons, because the ledger cannot answer the question
/// everyone asks first. See [`SAMPLES`].
pub const CREATED_IS_FILING_TIME: &str =
    "A sample replaces the query in the box; nothing runs until you press Run. There is no \
     \"oldest\" sample on purpose: dcterms:created is when an item was FILED, and items \
     migrated in bulk share a filing minute, so it does not say how long the work has waited.";

/// The sample buttons and the sentence that goes with them, as view elements.
fn samples() -> String {
    let buttons: String = SAMPLES
        .iter()
        .map(|(id, label, query)| element("sample", &[("id", id), ("label", label)], query))
        .collect();
    format!("{buttons}{}", element("hint", &[], CREATED_IS_FILING_TIME))
}

/// Why the cross-graph example is SHOWN and not offered as a button. See [`CROSS_GRAPH`].
pub const CROSS_GRAPH_WHY: &str =
    "This one is shown, not loadable: the box above sends a single ledger's graph, so this \
     query pressed into it would be refused for naming the browse graph, and make a working \
     capability look broken. \
     Run it where the graphs are named — from ikigai -c, or any caller holding a read token \
     for each graph. Within the set you were issued, GRAPH <…> picks one; outside it, GRAPH <…> \
     is refused, naming the graph.";

/// ★ The join, SHOWN rather than offered — the widened capability made visible without
/// pretending this page has it.
///
/// `sparql_results` sends `ledger.graph()` and nothing else, so loading this into the editor
/// would be refused for naming a graph outside that set (ikigai-store 0.2.22, ledger #388; it
/// answered zero rows before): a real feature presented as a broken one. It therefore travels as
/// a `view:cross-graph` element with no `id` and no `label`, is rendered outside
/// `#sample-queries`, and carries no `data-query` — so `web/gonk.js`, which loads a sample by
/// looking up `data-query` as an element id, cannot reach it.
///
/// ⚠ Verified live 2026-09-17 against plasma's store (39 rows, one explanation). Three traps
/// it is shaped around, and each of the three returns **zero rows with no error** when got
/// wrong — which reads exactly like "the join does not work":
///
/// 1. ★ the `FILTER` sits at the TOP level of the `WHERE`, not inside the ledger's `GRAPH`
///    block. Inside it, `?repo` is bound only in the sibling group, so the filter sees it
///    unbound and is false everywhere. Measured both ways. Re-run the query if this is ever
///    restructured for readability;
/// 2. `ledger:status` is an IRI (`ledger:open`), not the string `"open"`;
/// 3. the title is `dcterms:title`, not `ledger:title`.
pub const CROSS_GRAPH: &str = "# Two graphs in ONE read — at the endpoint, not in the box above:
#
#   ikigai -c 'source urn:iki:store:graph-select
#     graph=\"urn:iki:ledger:graph:default urn:iki:browse:graph:default\"
#     query=\"…\" as=text/csv'
#
# `graph=` is whitespace-separated BARE IRIs, no angle brackets, and the caller
# holds urn:cap:store:read:graph:<that graph> for EACH of them.

PREFIX ik: <https://ikigai-rs.dev/ns#>
PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>

SELECT ?number ?title ?file WHERE {
  GRAPH <urn:iki:browse:graph:default> {
    ?ex a ik:Explanation ; ik:repo ?repo ; ik:about ?file .
  }
  GRAPH <urn:iki:ledger:graph:default> {
    ?item a ledger:Item ; ledger:number ?number ; dcterms:title ?title ;
          ledger:label ?label ; ledger:status ledger:open .
  }
  # The join key is a STRING bridge — ik:repo is \"gonk\", the label is
  # \"repo:ikigai-gonk\" — because nothing yet links an item to a repo file.
  # ★ The FILTER stays HERE, at the top level of the WHERE: inside either GRAPH
  # block the other group's variable is unbound and this returns zero rows in
  # silence.
  FILTER(?label = CONCAT(\"repo:ikigai-\", ?repo))
}
ORDER BY ?number";

/// The cross-graph example and its explanation, as one view element. See [`CROSS_GRAPH`].
fn cross_graph() -> String {
    element("cross-graph", &[("why", CROSS_GRAPH_WHY)], CROSS_GRAPH)
}

struct Sparql {
    web: Arc<Web>,
    fragment: bool,
}

/// The query form — `select`, `ask`, `construct` or `describe` — of `query`, as the store's
/// own parser reads it (`spargebra`, the crate `oxigraph` runs). The protocol face and the
/// editor page both route on it.
///
/// ★ **The parser, because the hand-rolled reader was wrong about valid SPARQL** (ledger
/// #864, R3). It skipped `PREFIX` by consuming two whitespace-separated words and matched the
/// form as a whole word, and SPARQL needs no whitespace between a prefix and its IRI
/// (`PREFIX ex:<urn:x#>`) or after the form (`SELECT*{…}`): the store ran both and this face
/// answered 400.
///
/// A query that does not parse is read LEXICALLY instead (`lexical_form`), so that it still
/// reaches the store and the caller is shown the store's own syntax error rather than "not a
/// query" — a wrong guess costs nothing, because the store refuses a query of the wrong shape
/// at the wrong IRI and says which IRI to use.
///
/// ```
/// use ikigai_gonk::web::query_form;
/// assert_eq!(query_form("PREFIX ex:<urn:x#> SELECT ?s WHERE { ?s ?p ?o }"), Some("select"));
/// assert_eq!(query_form("SELECT*{ ?s ?p ?o }"), Some("select"));
/// assert_eq!(query_form("ASK{}"), Some("ask"));
/// assert_eq!(query_form("SELECT ?s WHERE { ?s ?p"), Some("select"), "unparseable: lexical");
/// assert_eq!(query_form("INSERT DATA { <a:b> <a:b> <a:b> }"), None);
/// // Past the bound (ledger #915): never handed to the parser, read lexically.
/// let deep = format!("SELECT * WHERE {{ FILTER({}1{}) }}", "(".repeat(3000), ")".repeat(3000));
/// assert_eq!(query_form(&deep), Some("select"));
/// ```
///
/// ⚠ The parser recurses on nesting, and a stack overflow aborts the process, so a text past
/// [`crate::sparql::admit`]'s bound is read lexically and never parsed here — the callers in
/// this module refuse it first anyway; this keeps the function safe for any other.
pub fn query_form(query: &str) -> Option<&'static str> {
    if crate::sparql::admit("query", query.as_bytes(), crate::sparql::Text::Query).is_err() {
        return lexical_form(query);
    }
    match spargebra::SparqlParser::new().parse_query(query) {
        Ok(spargebra::Query::Select { .. }) => Some("select"),
        Ok(spargebra::Query::Ask { .. }) => Some("ask"),
        Ok(spargebra::Query::Construct { .. }) => Some("construct"),
        Ok(spargebra::Query::Describe { .. }) => Some("describe"),
        Err(_) => lexical_form(query),
    }
}

/// The form keyword after the prologue, read without a grammar — for a query the parser
/// refused. Skips comments, and `BASE`/`PREFIX` up to the `>` that closes their IRI, then
/// takes the next run of letters, so neither `PREFIX ex:<urn:x#>SELECT` nor `SELECT*` needs
/// whitespace the language does not require.
fn lexical_form(query: &str) -> Option<&'static str> {
    let mut rest = query;
    loop {
        rest = rest.trim_start();
        if let Some(comment) = rest.strip_prefix('#') {
            rest = comment.split_once('\n').map_or("", |(_, after)| after);
            continue;
        }
        let word: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
        match word.to_ascii_lowercase().as_str() {
            "prefix" | "base" => {
                rest = rest.split_once('>').map_or("", |(_, after)| after);
            }
            "select" => return Some("select"),
            "ask" => return Some("ask"),
            "construct" => return Some("construct"),
            "describe" => return Some("describe"),
            _ => return None,
        }
    }
}

/// One result cell, ready to render.
struct Cell {
    /// `uri`, `literal`, `bnode`, as the store reported it.
    kind: &'static str,
    /// What the cell reads as.
    display: String,
    /// The full IRI, when [`display`](Cell::display) shortened it.
    full: Option<String>,
    /// The value as the store returned it — what a rule matches on, never the display.
    lexical: String,
}

fn cell(term: &Value) -> Cell {
    let kind = term
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("literal");
    let value = term
        .get("value")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let lexical = value.to_string();
    match kind {
        "uri" => Cell {
            kind: "uri",
            display: lexical.clone(),
            full: None,
            lexical,
        },
        "bnode" => Cell {
            kind: "bnode",
            display: format!("_:{value}"),
            full: None,
            lexical,
        },
        _ => {
            let suffix = term
                .get("xml:lang")
                .and_then(Value::as_str)
                .map(|lang| format!(" @{lang}"))
                .unwrap_or_default();
            Cell {
                kind: "literal",
                display: format!("{value}{suffix}"),
                full: None,
                lexical,
            }
        }
    }
}

/// The rule table in effect, RESOLVED — `urn:iki:gonk:render-rules`, through the kernel,
/// like every other thing this face is built from.
///
/// A failure here falls back to the shipped table rather than failing the page: `main`
/// already refused to start on a table it could not parse, so the only way to arrive here
/// with a bad one is a defect, and a results page with no links beats no results page.
async fn rules_in_effect(inv: &Invocation<'_>) -> Rules {
    let answer = match request(Verb::Source, rules::RULES_IRI) {
        Ok(r) => inv.issue(with(r, "as", "text/turtle")).await,
        Err(e) => Err(e),
    };
    answer
        .ok()
        .and_then(|repr| Rules::parse(&String::from_utf8_lossy(&repr.bytes)).ok())
        .unwrap_or_default()
}

/// Run `query` against `ledger` and build the `<view:results>` element.
///
/// A SELECT result becomes a `view:table` whose cells are already aligned to the header —
/// the XSLT cannot do that alignment itself (it would need a variable or `current()` to
/// match each binding to its column), so the result face is reshaped here, not recomputed.
/// A store refusal (a `FROM` clause, a syntax error, a query of the wrong shape) is shown as
/// the error it is, in the page, rather than as a failed request.
async fn sparql_results(inv: &Invocation<'_>, ledger: &Ledger, query: &str) -> String {
    let graph = ledger.graph();
    let wrap = |summary: String, body: String| {
        format!(
            "<view:results summary=\"{}\">{body}</view:results>",
            ikigai_fn::html::attr(&summary)
        )
    };
    let Some(form) = query_form(query) else {
        return wrap(
            String::new(),
            element(
                "error",
                &[],
                "Not a query form this page runs: SELECT, ASK, CONSTRUCT or DESCRIBE. Updates are \
                 not accepted here.",
            ),
        );
    };
    let graph_shaped = matches!(form, "construct" | "describe");
    let face = if graph_shaped {
        "text/turtle"
    } else {
        "application/sparql-results+json"
    };
    let answer = match request(Verb::Source, &format!("urn:iki:store:graph-{form}")) {
        Ok(r) => {
            inv.issue(with(
                with(with(r, "graph", &graph), "query", query),
                "as",
                face,
            ))
            .await
        }
        Err(e) => Err(e),
    };
    let repr = match answer {
        Ok(repr) => repr,
        Err(e) => return wrap(String::new(), element("error", &[], &e.to_string())),
    };
    if graph_shaped {
        return wrap(
            format!("{form} over {graph}"),
            element("graph", &[], &String::from_utf8_lossy(&repr.bytes)),
        );
    }
    let v: Value = match serde_json::from_slice(&repr.bytes) {
        Ok(v) => v,
        Err(e) => {
            return wrap(
                String::new(),
                element(
                    "error",
                    &[],
                    &format!("the store's results were not JSON: {e}"),
                ),
            )
        }
    };
    if let Some(b) = v.get("boolean").and_then(Value::as_bool) {
        return wrap(
            format!("ask over {graph}"),
            element("boolean", &[], flag(b)),
        );
    }
    let vars: Vec<&str> = v["head"]["vars"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let rows = v["results"]["bindings"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let rules = rules_in_effect(inv).await;
    let mut prefixes = BTreeMap::new();
    let mut table: String = vars.iter().map(|name| element("col", &[], name)).collect();
    for row in rows {
        table.push_str("<view:row>");
        for name in &vars {
            match row.get(*name) {
                Some(term) => {
                    let mut cell = cell(term);
                    if let Some((display, prefix, namespace)) =
                        rules.curie(name, cell.kind, &cell.lexical)
                    {
                        cell.display = display;
                        cell.full = Some(cell.lexical.clone());
                        prefixes.insert(prefix, namespace);
                    }
                    let mut action = rules.action(name, cell.kind, &cell.lexical, ledger.name());
                    if let Some(action) = &mut action {
                        // A shortened label must remain part of the accessible name
                        // (WCAG 2.5.3); rule templates still receive the full lexical IRI.
                        if cell.full.is_some() && !action.label.contains(&cell.display) {
                            action.label = format!("{} — {}", cell.display, action.label);
                        }
                    }
                    let mut attributes = vec![("kind", cell.kind)];
                    match &action {
                        // A link IS the reachable form of the full value, so the tooltip
                        // stops carrying it here — keeping both would be answering #241
                        // with the thing #241 is about.
                        Some(action) => {
                            attributes.push(("href", action.href.as_str()));
                            attributes.push(("label", action.label.as_str()));
                            attributes.push(("action", action.kind));
                        }
                        None => {
                            if let Some(full) = &cell.full {
                                attributes.push(("title", full.as_str()));
                            }
                        }
                    }
                    table.push_str(&element("cell", &attributes, &cell.display));
                }
                None => table.push_str(&element("cell", &[("kind", "unbound")], "")),
            }
        }
        table.push_str("</view:row>");
    }
    let legend: String = prefixes
        .into_iter()
        .map(|(prefix, namespace)| {
            element(
                "prefix",
                &[],
                &format!("{prefix}: is short for {namespace} — this table writes it that way."),
            )
        })
        .collect();
    wrap(
        format!("{} row(s) from {graph}", rows.len()),
        format!("{legend}<view:table>{table}</view:table>"),
    )
}

/// The faces `/sparql` answers in besides HTML — the SPARQL 1.1 Protocol's, as the store
/// serves them.
const PROTOCOL_FACES: [&str; 6] = [
    "application/sparql-results+json",
    "application/sparql-results+xml",
    "text/csv",
    "text/tab-separated-values",
    "text/turtle",
    "application/n-triples",
];

/// What one `/sparql` request asks, read from its arguments (`GET`) or from its body as well
/// (`POST`).
///
/// ★ **A POST is a READ here, and the transport cannot say so.** `ikigai-web` maps every POST
/// to `Sink` and hands the body over as `content`, with no seam for a host to route a POST to
/// a Source — so the SPARQL 1.1 Protocol's two POST forms (§2.1.2 form-encoded, §2.1.3
/// `application/sparql-query`) arrive at this endpoint's Sink action, which reads the query out
/// of the body and answers exactly as the GET would. It writes nothing: every hop it makes is a
/// Source. The standalone `ikigai-web` server answers its own `/sparql` POST outside that
/// library mapping, which is the seam this door does not have.
struct Asked {
    ledger: Option<String>,
    query: Option<String>,
    face: Option<String>,
    graph: Option<String>,
}

impl Asked {
    fn read(inv: &Invocation<'_>) -> Result<Asked> {
        let mut asked = Asked {
            ledger: optional_nonblank(inv, "ledger")?,
            query: optional_nonblank(inv, "query")?,
            face: inv.optional_str("as")?.map(bare).map(str::to_string),
            graph: optional_nonblank(inv, "graph")?,
        };
        let mut dataset_params: Vec<String> = DATASET_PARAMS
            .iter()
            .filter(|name| inv.request.args.contains_key(**name))
            .map(|name| name.to_string())
            .collect();
        if inv.request.verb == Verb::Sink {
            let body = inv.optional_str("content")?.unwrap_or("");
            let kind =
                optional_nonblank(inv, "content-type")?.map(|t| bare(&t).to_ascii_lowercase());
            match kind.as_deref() {
                Some("application/sparql-query") => {
                    asked.query = Some(body.to_string()).filter(|q| !q.trim().is_empty());
                }
                Some("application/x-www-form-urlencoded") => {
                    for (name, value) in form_pairs(body) {
                        let value = Some(value.trim().to_string()).filter(|v| !v.is_empty());
                        match name.as_str() {
                            "query" => asked.query = value,
                            "ledger" => asked.ledger = value,
                            "graph" => asked.graph = value,
                            "as" => asked.face = value.map(|v| bare(&v).to_string()),
                            other if DATASET_PARAMS.contains(&other) => {
                                dataset_params.push(other.to_string())
                            }
                            _ => {}
                        }
                    }
                }
                other => {
                    return Err(Error::InvalidArgument {
                        name: "content-type".to_string(),
                        detail: format!(
                            "a POST to /sparql carries its query as `application/sparql-query` \
                             or as a form field (`application/x-www-form-urlencoded`), as the \
                             SPARQL 1.1 Protocol has it; this one is {}",
                            other.map_or("unlabeled".to_string(), |t| format!("`{t}`"))
                        ),
                    })
                }
            }
        }
        if let Some(face) = &asked.face {
            if face != HTML && !PROTOCOL_FACES.contains(&face.as_str()) {
                return Err(Error::InvalidArgument {
                    name: "as".to_string(),
                    detail: format!("`{face}` is not a face this SPARQL endpoint serves"),
                });
            }
        }
        if let Some(name) = dataset_params.first() {
            return Err(Error::InvalidArgument {
                name: name.clone(),
                detail: "is not served. This store's dataset is a SET of graphs that is the \
                         default graph and the named graphs at once, so `default-graph-uri` \
                         and `named-graph-uri` cannot be honored separately — and answering \
                         over a different dataset than the one asked for would look right and \
                         be wrong. Name the graphs in `graph` (commas or whitespace between \
                         them), or address one with `GRAPH <iri> { … }` in the query"
                    .to_string(),
            });
        }
        Ok(asked)
    }
}

/// The SPARQL 1.1 Protocol's dataset parameters, refused rather than ignored — see
/// [`Asked::read`].
const DATASET_PARAMS: [&str; 2] = ["default-graph-uri", "named-graph-uri"];

#[async_trait]
impl Endpoint for Sparql {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if self.fragment && inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(
                "`urn:iki:gonk:fragment:sparql` answers Source only".to_string(),
            ));
        }
        let asked = Asked::read(inv)?;
        if self.fragment && asked.face.as_deref().is_some_and(|face| face != HTML) {
            return Err(Error::InvalidArgument {
                name: "as".to_string(),
                detail: format!("this SPARQL results fragment serves only {HTML}"),
            });
        }
        // ★ Before `query_form`, which parses the text with spargebra on THIS thread: a query
        // past the bound is a `400`, not a parse (ledger #915). On `b16f79c` one GET of
        // `/sparql/results` nested 3000 parentheses deep aborted the process here.
        if let Some(query) = &asked.query {
            crate::sparql::admit("query", query.as_bytes(), crate::sparql::Text::Query)?;
        }

        // ★ The PROTOCOL face (ledger #836): a caller asking for anything but HTML, and naming
        // no ledger, gets `urn:sparql:{form}` — the default dataset is the UNION of every graph
        // its capability may read, the same face the socket and QUIC doors serve, under the
        // same (here: the session's) grant. Naming a ledger keeps this page's own meaning: that
        // ledger's graph and nothing else.
        if !self.fragment {
            if let (Some(query), Some(face)) = (&asked.query, &asked.face) {
                if face != HTML {
                    let form = query_form(query).ok_or_else(|| Error::InvalidArgument {
                        name: "query".to_string(),
                        detail: "not a SELECT, ASK, CONSTRUCT or DESCRIBE query".to_string(),
                    })?;
                    let run = match (&asked.ledger, &asked.graph) {
                        (None, graph) => {
                            let run = with(
                                with(
                                    request(Verb::Source, &format!("urn:sparql:{form}"))?,
                                    "query",
                                    query,
                                ),
                                "as",
                                face,
                            );
                            match graph {
                                Some(graph) => with(run, "graph", graph),
                                None => run,
                            }
                        }
                        (Some(_), Some(_)) => {
                            return Err(Error::InvalidArgument {
                                name: "graph".to_string(),
                                detail: "name a `ledger` or a `graph`, not both: a ledger IS one \
                                         graph"
                                    .to_string(),
                            })
                        }
                        (Some(name), None) => {
                            let ledger = Ledger::parse(name)?;
                            require_graph(inv, &ledger)?;
                            with(
                                with(
                                    with(
                                        request(
                                            Verb::Source,
                                            &format!("urn:iki:store:graph-{form}"),
                                        )?,
                                        "graph",
                                        &ledger.graph(),
                                    ),
                                    "query",
                                    query,
                                ),
                                "as",
                                face,
                            )
                        }
                    };
                    return inv.issue(run).await;
                }
            }
        }

        // The editor page and its fragment read ONE ledger, which the page names.
        if asked.graph.is_some() {
            return Err(Error::InvalidArgument {
                name: "graph".to_string(),
                detail: "the editor page reads one ledger, chosen with `ledger`; `graph` belongs \
                         to the protocol face — ask for a SPARQL results or RDF type (Accept, or \
                         `as=`)"
                    .to_string(),
            });
        }
        let ledgers = readable_ledgers(&self.web, inv.capability);
        let ledger = match &asked.ledger {
            Some(name) => Ledger::parse(name)?,
            // Prefer the conventional ledger independently of configuration/grant order.
            // Only fall back to the first readable ledger when default is unavailable.
            None => ledgers
                .iter()
                .find(|ledger| ledger.is_default())
                .or_else(|| ledgers.first())
                .cloned()
                .unwrap_or_else(Ledger::default),
        };
        require_graph(inv, &ledger)?;
        let query = asked.query;

        if self.fragment {
            html_only(inv)?;
            let query = query.ok_or_else(|| Error::MissingArgument("query".to_string()))?;
            let results = sparql_results(inv, &ledger, &query).await;
            let doc = envelope("page", &[("view", "results"), ("full", "false")], &results);
            return Ok(html(render::render(&doc, false).map_err(render_err)?));
        }
        let results = match &query {
            Some(query) => sparql_results(inv, &ledger, query).await,
            None => String::new(),
        };
        let children = format!(
            "{}{}{}{}{}",
            nav_with(
                &self.web,
                inv.capability,
                &ledgers,
                Here::Sparql(ledger.name()),
                None,
            ),
            samples(),
            cross_graph(),
            element("query", &[], query.as_deref().unwrap_or(DEFAULT_QUERY)),
            results
        );
        let doc = envelope(
            "page",
            &[
                ("view", "sparql"),
                ("full", "true"),
                ("ui-theme", crate::render::theme_of(inv)),
                (
                    "safe",
                    crate::page_assets::flag(crate::page_assets::safe_of(inv)),
                ),
                ("title", "SPARQL"),
            ],
            &children,
        );
        Ok(html(render::render(&doc, true).map_err(render_err)?))
    }

    fn name(&self) -> &str {
        if self.fragment {
            "gonk-fragment-sparql"
        } else {
            "gonk-sparql"
        }
    }

    fn describe(&self) -> Description {
        if self.fragment {
            return page_description(self.name())
                .title("SPARQL results, as an htmx fragment")
                .summary(
                    "The editor page's results, as a fragment: a read-only SPARQL query over \
                     exactly one ledger's graph — the named ledger's, or the first readable \
                     one — at `urn:iki:store:graph-{select,ask,construct,describe}`, under the \
                     caller's capability.",
                )
                .verb(Verb::Source)
                .verb(Verb::Meta)
                .requires(ikigai_store::CAP_READ_GRAPH)
                .input(
                    arg(
                        "ledger",
                        "Which ledger's graph to query; the first readable one when omitted.",
                    )
                    .optional(),
                )
                .input(arg("query", "A SELECT, ASK, CONSTRUCT or DESCRIBE query."))
                .input(as_html_arg())
                .output(HTML);
        }
        let inputs = |action: ActionSpec| {
            action
                .requires(ikigai_store::CAP_READ_GRAPH)
                .input(
                    arg(
                        "ledger",
                        "The editor page: which ledger's graph to query (the first readable \
                         one when omitted). The protocol face: when named, that ledger's \
                         graph is the whole dataset instead of the union.",
                    )
                    .optional(),
                )
                .input(
                    arg(
                        "graph",
                        "The protocol face only: the named graphs to read instead of the \
                         union — commas or whitespace between them, each needing its read \
                         grant, as `urn:sparql:*` takes it.",
                    )
                    .optional(),
                )
                .input(
                    arg(
                        "as",
                        "text/html for the editor page; otherwise a SPARQL results or RDF \
                         serialization the store serves, which is the protocol face.",
                    )
                    .one_of(std::iter::once(HTML).chain(PROTOCOL_FACES))
                    .default_value(HTML)
                    .optional(),
                )
        };
        let faces = |action: ActionSpec| {
            PROTOCOL_FACES
                .iter()
                .fold(action.output(HTML), |action, face| action.output(*face))
        };
        Description::new(self.name())
            .title("SPARQL: the editor page, and the SPARQL 1.1 Protocol")
            .summary(format!(
                "A read-only SPARQL query, two ways. As HTML it is the editor page, which \
                 reads exactly one ledger's graph (the named ledger's, or the first readable \
                 one) at `urn:iki:store:graph-{{form}}`. Asked for any other face (Accept, or \
                 `as=`) it is the SPARQL 1.1 Protocol over `urn:sparql:{{form}}`, under the \
                 caller's capability. {} A `ledger` narrows the protocol face to that ledger's \
                 graph, and `graph` to the graphs named. `default-graph-uri` and \
                 `named-graph-uri` are refused rather than ignored: the store's dataset is one \
                 set of graphs, both default and named. FROM / FROM NAMED are refused by the \
                 store. A POST (form-encoded, or `application/sparql-query`) answers exactly as \
                 the GET would and writes nothing: the transport maps every POST to Sink, so \
                 this Sink is a read.",
                crate::sparql::DEFAULT_DATASET
            ))
            .action(faces(inputs(
                page_action(Verb::Source)
                    .summary("the editor page, or a query over the protocol face")
                    .input(arg("query", "A SELECT, ASK, CONSTRUCT or DESCRIBE query.").optional()),
            )))
            .action(faces(inputs(
                page_action(Verb::Sink)
                    .summary(
                        "the SPARQL 1.1 Protocol's POST: the query in the body, answered as \
                         the GET would be. Writes nothing",
                    )
                    .input(arg("query", "The query when the form body supplies none.").optional())
                    .input(arg(
                        "content",
                        "The request body: the query itself (`application/sparql-query`), \
                             or form fields (`query`, and optionally `ledger`, `graph`, `as`).",
                    ))
                    .input(
                        arg(
                            "content-type",
                            "The body's media type, as the transport read it.",
                        )
                        .optional(),
                    ),
            )))
            .verb(Verb::Meta)
    }
}

/// The exact read grant for `ledger`'s graph, checked before anything runs: the declared
/// family is "some graph", and this names THE graph the query will be confined to.
fn require_graph(inv: &Invocation<'_>, ledger: &Ledger) -> Result<()> {
    let scope = ikigai_store::cap_read_graph(&ledger.graph());
    if inv.capability.allows(&scope) {
        Ok(())
    } else {
        Err(Error::Denied(
            format!(
                "this capability does not hold `{scope}`, so it cannot query `{}`",
                ledger.graph()
            )
            .into(),
        ))
    }
}

// ----------------------------------------------------------------------------- passkeys

const PASSKEY_OPS: [&str; 12] = [
    "register-options",
    "register",
    "login-options",
    "login",
    "add-grant-options",
    "add-grant",
    "reassert-options",
    "reassert",
    "logout",
    "logout-all",
    "session",
    "site",
];

struct PasskeyDoor {
    passkeys: Arc<Passkeys>,
}

/// Whether the body of the passkey step `op` names a session token (ledger #4543): the whole
/// body for `session`, `logout` and `logout-all`, and a `session` field in the JSON of
/// `add-grant-options`, `add-grant`, `reassert-options` and `reassert`. A `sessionId` is the
/// token's digest, which authorizes nothing, so it is not one.
fn names_a_body_token(op: &str, content: &str) -> bool {
    match op {
        "session" | "logout" | "logout-all" => !content.trim().is_empty(),
        "add-grant-options" | "add-grant" | "reassert-options" | "reassert" => {
            serde_json::from_str::<Value>(content)
                .ok()
                .is_some_and(|body| body.get("session").is_some())
        }
        _ => false,
    }
}

/// What the passkey resource answers a session token in the body of an HTTP request to `op`
/// (ledger #4543): the cookie is the session there. One sentence with single spaces, whatever
/// the source's line breaks (ledger #4594).
fn body_token_refusal(op: &str) -> String {
    format!(
        "`{op}` over HTTP takes no session token in its body: the session is the \
         `{}` cookie your browser holds since it signed in, which this request \
         sends when it comes from that browser. Sign in again if it has none; a \
         token in the body is answered only on the owner's Unix socket",
        identity::SESSION_COOKIE
    )
}

/// `repr` with a `Set-Cookie` for the session ([`identity::session_cookie`]). A passkey answer
/// is to a Sink, a write, so the door lets the cookie ride (ledger #1591).
fn with_cookie(repr: Representation, cookie: &str) -> Result<Representation> {
    ikigai_web::with_headers(repr, &[("Set-Cookie", cookie)])
        .map_err(|e| Error::Endpoint(format!("the session cookie: {e}")))
}

/// What `session` answers about `who` at `now` (ledger #3815): the scopes it holds now,
/// `seconds` until the session ends, `writeSeconds` of write left (0 once the write bound has
/// passed, or for a grant of reads and a store budget only), and `restore`, the scopes a fresh
/// sign-in by the same passkey would give back. A page grays out its write controls when `writeSeconds`
/// reaches 0, and tells "write lapsed" (`restore` not empty) from "this passkey never could".
pub fn session_answer(
    who: &identity::Identity,
    labels: &std::collections::BTreeMap<String, String>,
    now: u64,
) -> Value {
    let mut answer = json!({
        "label": who.enrolled.label,
        "grant": who.enrolled.grant_names(),
        "grants": who.enrolled.grants,
        "scopes": who.scopes,
        "seconds": who.expires.saturating_sub(now),
        "writeSeconds": who.write_seconds(now),
        "restore": who.restore,
    });
    if let Some(person) = session_person(&who.enrolled.person, labels) {
        answer["person"] = person;
    }
    answer
}

/// ★ The signed-in PERSON (ledger #4745): `{ "iri", "label" }`, the person a write through
/// the HTTP door is stamped with ([`crate::doors::http_principal`]) and the label an item it
/// authors reads as ([`enrich_authors`]: the person's current label, or the IRI's id when
/// `clients.json` could not be read). Every passkey of one person answers the same, whatever
/// its own `label`. It grants nothing: authority stays the session's `scopes`. A passkey
/// naming no person answers `None`, and the answer has no `person` at all, never an invented
/// one.
fn session_person(iri: &str, labels: &std::collections::BTreeMap<String, String>) -> Option<Value> {
    let id = identity::person_id(iri)?;
    let label = labels.get(iri).map_or(id, String::as_str);
    Some(json!({ "iri": iri, "label": label }))
}

/// The refusal of a sign-out that ended nothing (ledger #4363): the person's passkeys could not
/// be read and no session was named, or the session table could not be reached (ledger #5426).
/// A refusal carries no `Set-Cookie`, so the browser keeps the cookie a retry needs.
fn sign_out_did_not_happen() -> Error {
    Error::Unavailable(
        "the sign-out did not happen: the passkeys of this person could not be read, so no \
         session was ended. Try again; if it keeps failing, the operator can end them with \
         `ikigai-gonk passkey logout --all <label>`"
            .to_string(),
    )
}

/// ★ Ledger #5426: a sign-out that could end only the cookie's own passkey's sessions, because
/// `gonk/clients.json` could not be read to list the person's other passkeys, says so in
/// `otherPasskeysUnchecked` (and only then): those may still be signed in.
fn mark_unchecked(answer: &mut Value, done: identity::SessionSignOut) {
    if done.others_unchecked {
        answer["otherPasskeysUnchecked"] = Value::Bool(true);
    }
}

/// ★ Ledger #5514: a sign-out whose sessions ended in memory only, because
/// `gonk/sessions.json` could not be written, does not answer `signedOut`: it says
/// `notSaved`, and `message` says what happened and what to do. Same status, cookie and
/// shape as `otherPasskeysUnchecked`.
fn mark_unsaved(answer: &mut Value, passkeys: &identity::Passkeys) {
    if passkeys.sessions_unsaved() {
        answer["signedOut"] = Value::Bool(false);
        answer["notSaved"] = Value::Bool(true);
        answer["message"] = Value::String(
            "The sign-out could not be saved: your sessions have ended now, but they come back \
             if gonk restarts before it can write gonk/sessions.json. Tell the operator, who can \
             free disk space or make that folder writable."
                .to_string(),
        );
    }
}

/// ★ Ledger #5514: a sign-out whose browser sent more than one session cookie
/// ([`crate::doors::SEVERAL_COOKIES_MARKER`]): which one is gonk's is not known, so no
/// session ends. gonk's cookie is cleared, and the answer says why and what fixes it.
fn several_cookies(site: &identity::Site) -> Result<Representation> {
    with_cookie(
        json_repr(json!({
            "signedOut": false,
            "severalCookies": true,
            "message": "Nothing was signed out: this browser sent more than one gonk session \
                        cookie, so gonk could not tell which session is yours. Sign in again \
                        to fix it.",
        })),
        &site.clear_session_cookie(),
    )
}

fn json_repr(value: Value) -> Representation {
    Representation::new(
        ReprType::new("application/json"),
        value.to_string().into_bytes(),
    )
}

#[async_trait]
impl Endpoint for PasskeyDoor {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        let op = binding(inv, "op")?;
        let now = identity::now_seconds();
        // Who the request is, as the HTTP door derived it from the HttpOnly cookie: the
        // principal (a PERSON since ledger #4305, which says nothing of which device), and the
        // key of the request's own session ([`crate::doors::session_key`], ledger #4363), so
        // the `session` answer, the idle clock, add-grant's passkey and a re-assertion are
        // this session's and never another device's session of the same person.
        let principal = inv.capability.principal();
        // ★ The listener's own site (ledger #4367): the public listener marks its requests
        // ([`crate::doors::PUBLIC_SITE_MARKER`]), and its ceremonies run at its relying party,
        // with a `Secure` cookie; every other request is the local listener's `localhost`.
        let site = if crate::doors::at_public_site(inv.capability) {
            self.passkeys.public_site().cloned().ok_or_else(|| {
                Error::Unavailable("this server has no public origin configured".to_string())
            })?
        } else {
            self.passkeys.local_site().clone()
        };
        // ★ Only `/auth/{op}` carries that key. A request that reached this resource any other
        // way (`/iki/gonk/passkey/{op}`, a `/k` command) names the person and no session, and
        // is answered as signed in as nobody ([`SignedIn::Principal`]), never from another
        // session of the person.
        let door = match crate::doors::session_key(inv.capability) {
            Some(key) => SignedIn::Session { key, principal },
            None => SignedIn::Principal(principal),
        };
        // What a `logout-all` or `session` POST with no body is told when `door` names no live
        // session: a request that carries a principal but no session key reached this resource
        // by a route other than `/auth/{op}`, so it is told which route answers for its session.
        let no_session = |route: &str| {
            Error::NotFound(match door {
                SignedIn::Principal(Some(_)) => format!(
                    "this request does not say which of your sessions it is: use {route}, \
                     which answers for the session your browser's cookie names, or send a \
                     session token as the body"
                ),
                _ => "you are not signed in; sign in first, or send a session token as the body"
                    .to_string(),
            })
        };
        // ★ Ledger #4543: over HTTP the session is the `gonk_session` cookie and nothing else.
        // A token named in the body would be a bearer credential that skips the cookie's
        // binding to the browser that signed in, so the HTTP door refuses it on every route
        // that reaches this resource; only the owner's Unix socket may name one. Checked before
        // the verb is (ledger #4594): a `/k` `source` command reaches `session` as a GET with
        // its `content=` argument, and is refused the same way as a POST.
        let content = inv.optional_str("content")?.unwrap_or("");
        if crate::doors::over_http(inv.capability) && names_a_body_token(&op, content) {
            return Err(Error::Denied(body_token_refusal(&op).into()));
        }
        // ★ `session` is also a READ (ledger #3841): ikigai-ui's shell reads the page family's
        // session answer with a GET (`<meta name="ikigai-ui-session">`) to gray out the
        // `data-ui-write` controls once write lapses. It answers the request's OWN session
        // only, named by the capability's principal (the HttpOnly cookie through
        // `doors::http_cap`), never a token, and uncacheable, so no answer outlives the
        // request or reaches another caller. No session (an anonymous or socket-owner
        // caller) answers an empty object: it has no numeric `writeSeconds`, which the shell
        // reads as "nothing changes". Not a 404, which every browser logs as a console error
        // on every page an anonymous reader opens.
        if inv.request.verb == Verb::Source && op == "session" {
            if !content.trim().is_empty() {
                return Err(Error::InvalidArgument {
                    name: "content".to_string(),
                    detail: "a GET of `session` answers the request's own session; \
                             POST a token to ask about another"
                        .to_string(),
                });
            }
            return match self.passkeys.signed_in(door, now) {
                Some(who) => {
                    let mut answer = session_answer(&who, &self.passkeys.labels(), now);
                    // ★ Ledger #4543: the nonce the page's next write signs, spent by that
                    // write. This GET is what the page asks before each signed write.
                    if let Ok(nonce) = self.passkeys.proof_nonce(now) {
                        answer["proofNonce"] = Value::String(nonce);
                    }
                    Ok(json_repr(answer))
                }
                None => Ok(json_repr(json!({}))),
            };
        }
        // ★ `site` is a READ (ledger #4700): which relying party and origin this listener's
        // ceremonies run at, so a page served at `gonk.http.public_origin` signs in there and
        // not only at `localhost`. It names nothing secret: both are in the page's own URL.
        if op == "site" {
            if inv.request.verb != Verb::Source {
                return Err(Error::Endpoint(
                    "`site` is a Source only: GET /auth/site".to_string(),
                ));
            }
            return Ok(json_repr(
                json!({ "rpId": site.rp_id, "origin": site.origin }),
            ));
        }
        if inv.request.verb != Verb::Sink {
            return Err(Error::Endpoint(
                "the passkey resources answer Sink only, except `session` and `site`, which are \
                 Sources"
                    .to_string(),
            ));
        }
        let refused = |detail: String| Error::InvalidArgument {
            name: "content".to_string(),
            detail,
        };
        // The session a sign-out ends when the person cannot be resolved (ledger #5426): the
        // key the HTTP door put in the capability for a sign-out whose cookie resolved to
        // nobody, or the request's own session key. Read by `logout` and `logout-all` alone,
        // and only to END sessions; never a token.
        let own_key = crate::doors::sign_out_key(inv.capability)
            .or(crate::doors::session_key(inv.capability));
        // The passkeys the door's capability names, from the HttpOnly session cookie: its
        // person's (ledger #4305), or the one passkey a session from before people names.
        let credentials: Vec<String> = principal
            .map(|p| self.passkeys.credentials_of(p))
            .unwrap_or_default();
        match op.as_str() {
            "register-options" | "login-options" => {
                let purpose = if op == "login-options" {
                    Purpose::Login
                } else {
                    Purpose::Register
                };
                // A registration may name its invite, so the answer carries the grant the
                // passkey's display name shows (#3387), and its label, so a taken one is refused
                // before the authenticator is asked to create anything (ledger #3384).
                // ★ The invite is checked FIRST, and the label only with a live one (ledger
                // #5398): a label checked without one told anyone at the door whether a named
                // person has a passkey here. Without an invite the label is not looked at, so
                // a taken and a free one get the same answer; `register` needs an invite anyway.
                let mut grant = None;
                if purpose == Purpose::Register && !content.trim().is_empty() {
                    #[derive(serde::Deserialize)]
                    struct RegisterOptions {
                        label: Option<String>,
                        invite: Option<String>,
                    }
                    let asked: RegisterOptions = serde_json::from_str(content).map_err(|e| {
                        refused(format!("expected registration options as JSON: {e}"))
                    })?;
                    if let Some(invite) = asked.invite {
                        grant = Some(self.passkeys.invite_grant(&invite, now).map_err(refused)?);
                        if let Some(label) = asked.label {
                            self.passkeys
                                .check_label(&label, &invite, now)
                                .map_err(refused)?;
                        }
                    }
                }
                let challenge = self
                    .passkeys
                    .challenge(purpose, now)
                    .map_err(Error::Unavailable)?;
                let mut answer = json!({ "challenge": challenge, "rpId": site.rp_id });
                if let Some(grant) = grant {
                    answer["grant"] = json!(grant);
                }
                Ok(json_repr(answer))
            }
            "register" => {
                let enrolled = self
                    .passkeys
                    .register_at(&site, content.as_bytes(), now)
                    .map_err(refused)?;
                Ok(json_repr(
                    json!({ "label": enrolled.label, "grant": enrolled.grant_names() }),
                ))
            }
            // Redeeming an invite while signed in adds its grant to the signed-in PERSON (ledger
            // #3388, #4305), and so to every passkey of that person. The options answer what
            // would be added, spending nothing, the passkey this session signs in with, and a
            // challenge only a fresh assertion by a passkey of the same person can answer; the
            // session alone is never enough.
            "add-grant-options" => {
                let asked = serde_json::from_str::<serde_json::Value>(content)
                    .map_err(|e| refused(format!("not JSON: {e}")))?;
                let field = |name: &str| {
                    asked
                        .get(name)
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_string)
                        .ok_or_else(|| refused(format!("`{name}` is missing")))
                };
                let token = field("session").ok();
                let signed_in = match token.as_deref() {
                    Some(token) => SignedIn::Token(token.trim()),
                    None => door,
                };
                let (grant, credential) = self
                    .passkeys
                    .add_grant_preview_as(signed_in, &field("invite")?, now)
                    .map_err(refused)?;
                let challenge = self
                    .passkeys
                    .challenge(Purpose::AddGrant, now)
                    .map_err(Error::Unavailable)?;
                Ok(json_repr(json!({
                    "challenge": challenge,
                    "rpId": site.rp_id,
                    "grant": grant,
                    "credential": credential,
                })))
            }
            // ★ The token rides in the HttpOnly `Set-Cookie` ONLY, never in the body (ledger
            // #4542): the script that made the request reads the body, so a token there is a
            // token any script on the page (or anything that logs bodies) can take. The body
            // names the session by `sessionId`, its digest, which authorizes nothing.
            "add-grant" => {
                let (token, who, added) = self
                    .passkeys
                    .add_grant_at(&site, content.as_bytes(), door, now)
                    .map_err(|m| Error::Denied(m.into()))?;
                let seconds = who.expires.saturating_sub(now);
                with_cookie(
                    json_repr(json!({
                        "sessionId": identity::session_id(&token),
                        "seconds": who.expires.saturating_sub(now),
                        "label": who.enrolled.label,
                        "grant": who.enrolled.grant_names(),
                        "grants": who.enrolled.grants,
                        "added": added,
                        // ★ Ledger #5357: the sessions of this person the new one ended.
                        "signedOutNotice": identity::signed_out_notice(
                            self.passkeys.sessions_per_person(),
                            who.signed_out,
                        ),
                    })),
                    &site.session_cookie(&token, seconds),
                )
            }
            "login" => {
                let (token, who) = self
                    .passkeys
                    .login_at(&site, content.as_bytes(), now)
                    .map_err(|m| Error::Denied(m.into()))?;
                let seconds = who.expires.saturating_sub(now);
                with_cookie(
                    json_repr(json!({
                        "sessionId": identity::session_id(&token),
                        "seconds": seconds,
                        "label": who.enrolled.label,
                        "grant": who.enrolled.grant_names(),
                        "grants": who.enrolled.grants,
                        // ★ How many of this person's own sessions the sign-in ended to stay
                        // within `gonk.http.sessions.per_person` (ledger #5357), and that
                        // bound: the page says so after it reloads.
                        "signedOut": who.signed_out,
                        "signedOutNotice": identity::signed_out_notice(
                            self.passkeys.sessions_per_person(),
                            who.signed_out,
                        ),
                    })),
                    &site.session_cookie(&token, seconds),
                )
            }
            // Reopen write with a fresh assertion by the SAME passkey (ledger #3816). The
            // options name the passkey to ask for (`allowCredentials`); `reassert` replaces
            // only the session the body names (`session`, or the `sessionId` a sign-in
            // answered; with neither, the passkey's only session) and sets the new cookie.
            "reassert-options" => {
                let asked = match content.trim() {
                    "" => serde_json::Value::Null,
                    text => serde_json::from_str::<serde_json::Value>(text)
                        .map_err(|e| refused(format!("not JSON: {e}")))?,
                };
                let field = |name: &str| asked.get(name).and_then(serde_json::Value::as_str);
                let (credential, challenge) = self
                    .passkeys
                    .reassert_options(field("session"), field("sessionId"), door, now)
                    .map_err(refused)?;
                Ok(json_repr(json!({
                    "challenge": challenge,
                    "rpId": site.rp_id,
                    "credential": credential,
                    "userVerification": "required",
                })))
            }
            "reassert" => {
                let (token, who) = self
                    .passkeys
                    .reassert_at(&site, content.as_bytes(), door, now)
                    .map_err(|m| Error::Denied(m.into()))?;
                let seconds = who.expires.saturating_sub(now);
                let mut answer = session_answer(&who, &self.passkeys.labels(), now);
                answer["sessionId"] = json!(identity::session_id(&token));
                // ★ Ledger #5357: the sessions of this person the new one ended.
                answer["signedOutNotice"] = json!(identity::signed_out_notice(
                    self.passkeys.sessions_per_person(),
                    who.signed_out,
                ));
                with_cookie(json_repr(answer), &site.session_cookie(&token, seconds))
            }
            // ★ A page cannot read its HttpOnly cookie (ledger #1591), so it names no token:
            // the door's principal, derived from that cookie, says whose sessions end, and
            // every one of them does. A token in the body (the socket, a script) still ends
            // that one session.
            "logout" => {
                if content.trim().is_empty()
                    && crate::doors::several_session_cookies(inv.capability)
                {
                    return several_cookies(&site);
                }
                let mut answer = json!({ "signedOut": true });
                match (content.trim(), credentials.is_empty(), own_key) {
                    // Every session of the person, on every device: signing out from a page
                    // signs the person out, and ending more is the safe direction.
                    ("", false, _) => {
                        for credential in &credentials {
                            self.passkeys.logout_credential(credential, "logout");
                        }
                    }
                    // ★ The person's passkeys cannot be resolved (`clients.json` unreadable),
                    // but the HTTP door said which session the cookie names (ledger #5426):
                    // every session of that session's passkey ends. The person's other
                    // passkeys cannot be listed, so the answer does not claim them.
                    ("", true, Some(key)) => {
                        match self
                            .passkeys
                            .logout_session(key, "logout")
                            .map_err(|_| sign_out_did_not_happen())?
                        {
                            Some(done) => mark_unchecked(&mut answer, done),
                            // Ended already, or never a session: still signed out.
                            None => self.passkeys.logout(""),
                        }
                    }
                    // ★ A person whose passkeys cannot be resolved, and no session named,
                    // ends nothing, so it must not answer `signedOut` (ledger #4363).
                    ("", true, None)
                        if principal.is_some_and(|p| identity::person_id(p).is_some()) =>
                    {
                        return Err(sign_out_did_not_happen());
                    }
                    (token, _, _) => self.passkeys.logout(token),
                }
                mark_unsaved(&mut answer, &self.passkeys);
                with_cookie(json_repr(answer), &site.clear_session_cookie())
            }
            // Every session of the caller's own person, this one included (ledger #1824, #4305).
            // The token is the proof of whose: a token that is no live session ends nothing.
            "logout-all" => {
                if content.trim().is_empty()
                    && crate::doors::several_session_cookies(inv.capability)
                {
                    return several_cookies(&site);
                }
                let mut unchecked = None;
                let ended = match (content.trim(), credentials.is_empty(), own_key) {
                    ("", false, _) => self.passkeys.signed_in(door, now).map(|_| {
                        credentials
                            .iter()
                            .map(|c| self.passkeys.logout_credential(c, "logout-all"))
                            .sum()
                    }),
                    // ★ The same rule as `logout` (ledger #5426): the cookie's session's
                    // passkey, when the person cannot be resolved.
                    ("", true, Some(key)) => self
                        .passkeys
                        .logout_session(key, "logout-all")
                        .map_err(|_| sign_out_did_not_happen())?
                        .map(|done| {
                            unchecked = Some(done);
                            done.sessions
                        }),
                    (token, _, _) => self.passkeys.logout_all(token, now),
                };
                match ended {
                    Some(ended) => {
                        let mut answer = json!({ "signedOut": true, "sessions": ended });
                        if let Some(done) = unchecked {
                            mark_unchecked(&mut answer, done);
                        }
                        mark_unsaved(&mut answer, &self.passkeys);
                        with_cookie(json_repr(answer), &site.clear_session_cookie())
                    }
                    None if content.trim().is_empty() => Err(no_session("POST /auth/logout-all")),
                    None => Err(Error::NotFound(
                        "no live session for that token".to_string(),
                    )),
                }
            }
            "session" => match match content.trim() {
                "" => self.passkeys.signed_in(door, now),
                token => self.passkeys.identity(token, now),
            } {
                Some(who) => {
                    let mut answer = session_answer(&who, &self.passkeys.labels(), now);
                    // ★ Ledger #4543: the nonce the page's next write signs, spent by that write.
                    if let Ok(nonce) = self.passkeys.proof_nonce(now) {
                        answer["proofNonce"] = Value::String(nonce);
                    }
                    Ok(json_repr(answer))
                }
                None if content.trim().is_empty() => Err(no_session("GET /auth/session")),
                None => Err(Error::NotFound(
                    "no live session for that token".to_string(),
                )),
            },
            other => Err(Error::InvalidArgument {
                name: "op".to_string(),
                detail: format!("`{other}` is not one of {}", PASSKEY_OPS.join(", ")),
            }),
        }
    }

    fn name(&self) -> &str {
        "gonk-passkey"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-passkey")
            .title("Passkey sign-in")
            .summary(
                "The WebAuthn ceremonies and the session they open. `register-options` and \
                 `login-options` mint a single-use challenge; `register` enrolls a credential \
                 against a one-time invite; `login` verifies an assertion and opens a session \
                 whose capability is the union of its passkey's grants in gonk/grants.json; \
                 `login`, `add-grant` and `reassert` set the session token in an HttpOnly \
                 cookie and answer only its `sessionId`, never the token itself; \
                 `add-grant-options` and `add-grant` redeem an invite while signed in by adding \
                 its grant to the signed-in person (so to every passkey of that person), against \
                 a fresh assertion by a passkey of that person, end every session of the \
                 person's passkeys and open one new session; `reassert-options` and `reassert` reopen write with a fresh \
                 assertion by the SAME passkey, replacing only the session the body names \
                 (`session`, or the `sessionId` a sign-in answered; with neither, the request's \
                 own session); `session`, `logout` and `logout-all` (every session of that \
                 token's passkey) take the session token as the body, and with no body answer \
                 for the request's own session when it comes through /auth/{op} (through any \
                 other route, `session` and `logout-all` name no session and say which route \
                 to use). Over HTTP a body never names a token: the door refuses one there \
                 (ledger #4543), and the session is the `gonk_session` cookie; only the owner's \
                 Unix socket may name one. A \
                 page's `logout` and `logout-all` end every session of the signed-in person, on \
                 every device. When the server cannot read whose passkeys those are, they end \
                 every session of the cookie's own passkey instead, and answer \
                 `otherPasskeysUnchecked: true` beside `signedOut`: the person's other \
                 passkeys could not be checked and may still be signed in. \
                 `session` answers `seconds` until the session ends, `writeSeconds` \
                 until its write lapses (12 h after the sign-in at most; past it only its reads \
                 and any store time budget are left) and `restore`, the scopes a fresh \
                 sign-in would give back; \
                 a Source of `session` (GET /auth/session) answers the same for the request's \
                 own session, and is what ikigai-ui's shell reads to gray out write controls \
                 once write lapses. A Source of `site` (GET /auth/site) answers the \
                 listener's relying party and origin (`rpId`, `origin`): `localhost` on the \
                 local port, the configured `gonk.http.public_origin` on the public one. \
                 Public by design — this is how a caller with no \
                 grant gets one — so it declares no capability. The HTTP door refuses a foreign \
                 Host or a cross-site POST before it reaches this resource (crate::admit), \
                 which is what keeps another site from filling the challenge table.",
            )
            .verb(Verb::Sink)
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .input(
                arg("op", "Which step.")
                    .binding()
                    .one_of(PASSKEY_OPS)
                    .default_value("login-options"),
            )
            .input(
                arg(
                    "content",
                    "The step's JSON body, or the session token for `session`, `logout` and \
                     `logout-all` — \
                     where a pipe's value lands.",
                )
                .optional(),
            )
            .output("application/json")
    }
}

// ------------------------------------------------------------------------- render rules

/// The rule table, served. See [`crate::rules`] for what it decides and why it is a
/// resource rather than a constant.
struct RenderRules {
    turtle: Arc<str>,
}

#[async_trait]
impl Endpoint for RenderRules {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if let Some(asked) = inv.optional_str("as")? {
            if !matches!(bare(asked), "text/turtle" | "text/plain") {
                return Err(Error::InvalidArgument {
                    name: "as".to_string(),
                    detail: format!("`{asked}` is not a face this table serves; it serves Turtle"),
                });
            }
        }
        Ok(Representation::new(
            ReprType::new("text/turtle").with_param("charset", "utf-8"),
            self.turtle.as_bytes().to_vec(),
        ))
    }

    fn name(&self) -> &str {
        "gonk-render-rules"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-render-rules")
            .title("SPARQL result controls and IRI abbreviation")
            .summary(
                "The render rules as Turtle: a rule matches a cell on its term KIND, its value \
                 SHAPE, a value PREFIX or (where the value alone cannot say — a bare integer) \
                 the variable NAME, and turns it into a link, a query the editor runs, or a CURIE. \
                 A resource rather than a compiled-in list of blessed column names, because a \
                 result set carries whatever variables its author chose: a deployment replaces \
                 the whole table with <config home>/gonk/render-rules.ttl. Read-only here; \
                 public, because it describes presentation and reads no ledger.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .input(
                arg("as", "The face: this table serves Turtle.")
                    .one_of(["text/turtle", "text/plain"])
                    .default_value("text/turtle")
                    .optional(),
            )
            .output("text/turtle")
    }
}

// ------------------------------------------------------------------------------ assets

const ASSETS: [(&str, &str, &str); 5] = [
    ("gonk.css", "text/css", include_str!("../web/gonk.css")),
    ("gonk.js", "text/javascript", include_str!("../web/gonk.js")),
    // The proof-of-possession client gonk.js and workspace.js share (ledgers #4543, #4577).
    (
        "proof.js",
        "text/javascript",
        include_str!("../web/proof.js"),
    ),
    // The workspace page's signed read (ledger #4577).
    (
        "workspace.js",
        "text/javascript",
        include_str!("../web/workspace.js"),
    ),
    // The per-browser safe-mode gate (ledger #3379, [`crate::page_assets::GATE`]).
    (
        crate::page_assets::GATE,
        "text/javascript",
        include_str!("../web/gonk-safe.js"),
    ),
];

/// The order an item page lists its comments in (`comments=newest`, ledger
/// [#3379](http://localhost:1062/l/default/item/3379)): `newest` first when asked, else `oldest`
/// first, the order they were written in. gonk's own control, so it needs no deployment script.
fn comment_order(inv: &Invocation<'_>) -> &'static str {
    // optional-arg: deliberate: comment order is a page preference; an unreadable or unknown hint keeps the written order.
    match inv.inline_str("comments") {
        Ok("newest") => "newest",
        _ => "oldest",
    }
}

/// The file named `name`: one of [`ASSETS`], or the bar around a face, whose sheet is composed
/// from ikigai-ui's palettes (ledger #3279, [`crate::face_frame::stylesheet`]).
fn asset(name: &str) -> Option<(&'static str, &'static str)> {
    if name == crate::face_frame::SHEET {
        return Some(("text/css", crate::face_frame::stylesheet()));
    }
    ASSETS
        .iter()
        .find(|(n, _, _)| *n == name)
        .map(|(_, media, body)| (*media, *body))
}

struct Asset;

#[async_trait]
impl Endpoint for Asset {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        let name = binding(inv, "name")?;
        let (media, body) =
            asset(&name).ok_or_else(|| Error::NotFound(format!("no asset called `{name}`")))?;
        // Only compiled files and the fixed palette sheet reach here. Let browsers
        // keep them and revalidate against the content ETag across builds (#5273).
        Ok(Representation::new(
            ReprType::new(media).with_param("charset", "utf-8"),
            body.as_bytes().to_vec(),
        )
        .cacheable())
    }

    fn name(&self) -> &str {
        "gonk-asset"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-asset")
            .title("The HTML face's static files")
            .summary(
                "gonk.css and gonk.js, compiled into the binary so the page needs no other \
                 origin — which is what lets the default same-origin CSP stand. The tokens, \
                 the shell script and htmx beside them under /static/ are ikigai-ui's.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .input(
                arg("name", "Which file.")
                    .binding()
                    .one_of(
                        ASSETS
                            .iter()
                            .map(|(n, _, _)| *n)
                            .chain([crate::face_frame::SHEET]),
                    )
                    .default_value("gonk.css"),
            )
            .output("text/css")
            .output("text/javascript")
    }
}

struct DisplayRules {
    turtle: Arc<str>,
}
#[async_trait]
impl Endpoint for DisplayRules {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        RenderRules {
            turtle: Arc::clone(&self.turtle),
        }
        .invoke(inv)
        .await
    }
    fn name(&self) -> &str {
        "gonk-display-rule"
    }
    fn describe(&self) -> Description {
        Description::new(self.name()).title("Deployment display rules")
            .summary("The validated display-rule table in effect, as Turtle. Public presentation data; contains no ledger reads. Replace gonk/display-rules.ttl in the configuration home.")
            .verb(Verb::Source).verb(Verb::Meta)
            .input(arg("as", "Turtle or plain text.").one_of(["text/turtle", "text/plain"]).default_value("text/turtle").optional())
            .output("text/turtle")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ledger #4594: the refusal of a body token over HTTP is one sentence a person reads, with
    /// no run of spaces from the source's line breaks, and it names the cookie and the step.
    #[test]
    fn the_body_token_refusal_has_single_spaces() {
        for op in ["session", "logout", "add-grant"] {
            let refusal = body_token_refusal(op);
            assert!(!refusal.contains("  "), "a run of spaces: {refusal:?}");
            assert!(
                refusal.starts_with(&format!("`{op}` over HTTP")),
                "{refusal}"
            );
            assert!(refusal.contains(identity::SESSION_COOKIE), "{refusal}");
        }
    }

    /// Ledger #3024: a session's counts are grouped and its wall-clock time is words; anything
    /// that is not a whole number is shown exactly as the ledger holds it.
    #[test]
    fn a_session_count_is_grouped_and_its_wall_clock_is_words() {
        for (raw, shown) in [
            ("0", "0"),
            ("999", "999"),
            ("5120", "5,120"),
            ("880000", "880,000"),
            ("1234567", "1,234,567"),
            ("-1000", "-1,000"),
            ("12.5", "12.5"),
            ("", ""),
        ] {
            assert_eq!(grouped(raw), shown, "{raw}");
        }
        for (raw, shown) in [
            ("850", "850 ms"),
            ("1000", "1 s"),
            ("1830000", "30 min 30 s"),
            ("3605000", "1 h 0 min 5 s"),
            ("soon", "soon"),
        ] {
            assert_eq!(wall_clock(raw), shown, "{raw}");
        }
    }

    /// ★ Ledger #4305, sent back from review: a person IRI renders as the person's label only
    /// on a write a door stamped (it carries a committer). The same IRI as committer-less free
    /// text — typed before admission refused it — reads as the text it is, never as the
    /// person, so nobody's words can be dressed as theirs.
    #[test]
    fn a_typed_person_iri_is_not_dressed_as_that_persons_label() {
        let config = tempfile::tempdir().unwrap();
        let layout = crate::quic::Layout::in_config_home(config.path());
        std::fs::create_dir_all(layout.clients_json().parent().unwrap()).unwrap();
        std::fs::write(
            layout.clients_json(),
            r#"{"passkeys": {"bGFwdG9w": {"grant": "brian", "label": "Brian", "public_key": "AAAA"}}}"#,
        )
        .unwrap();
        let passkeys = Passkeys::new(layout.clone(), 1062);
        let person = identity::read_passkeys(&layout).unwrap()["bGFwdG9w"]
            .person
            .clone();
        let turtle = format!(
            "<urn:x:typed> a <{LEDGER_NS}Item> ; <{LEDGER_NS}author> \"{person}\" .\n\
             <urn:x:stamped> a <{LEDGER_NS}Item> ; <{LEDGER_NS}author> <{person}> ; \
             <{LEDGER_NS}committer> <{person}> ; <{LEDGER_NS}authorSource> \"committer\" .\n\
             <urn:x:before> a <{LEDGER_NS}Item> ; <{LEDGER_NS}author> \
             <urn:iki:gonk:passkey:bGFwdG9w> .\n"
        );
        let mut graph = Graph::from_turtle(turtle.as_bytes()).unwrap();
        enrich_authors(&mut graph, &passkeys);
        let shown = |s: &str| {
            graph
                .value(s, &format!("{}author", render::VIEW_NS))
                .unwrap()
        };
        assert_eq!(shown("urn:x:typed"), person, "typed text stays text");
        assert_eq!(
            shown("urn:x:stamped"),
            "Brian",
            "a stamped person reads as its label"
        );
        assert_eq!(
            shown("urn:x:before"),
            "Brian",
            "a pre-upgrade passkey author too"
        );
    }

    /// The header can be drawn before any kernel invocation exists (ledger #2032).
    #[test]
    fn the_header_needs_only_the_callers_capability() {
        let config = tempfile::tempdir().unwrap();
        let web = Web {
            hub: Arc::new(crate::compose(
                ikigai_store::DurableStore::in_memory().unwrap(),
            )),
            ledgers: vec!["default".to_string()],
            browse_roots: vec!["repo".to_string()].into(),
            passkeys: Arc::new(Passkeys::new(
                crate::quic::Layout::in_config_home(config.path()),
                1062,
            )),
            rules: crate::rules::DEFAULT_RULES.into(),
            queue: crate::config::QueuePolicy::default(),
            epochs: None,
            holder_aliases: Default::default(),
            display: Default::default(),
            page_assets: Default::default(),
            projects: Default::default(),
            toolbox: false,
            faces: Vec::new(),
            inquiry: None,
            workspaces: None,
            revs: Default::default(),
            decision: Default::default(),
        };
        let root = Capability::root();
        let ledgers = readable_ledgers(&web, &root);
        assert_eq!(ledgers.len(), 1);
        let header = nav(&web, &root, &ledgers, None);
        for section in ["ledger-menu", "browse", "queue", "layers-link"] {
            assert!(header.contains(&format!("<view:{section}")), "{header}");
        }
        assert!(!header.contains("<view:withheld"));
        assert_eq!(header, nav_for(&web, &root));
        fn group_keys<'a>(header: &'a str, name: &str) -> Vec<&'a str> {
            let marker = format!("<view:nav-group name=\"{name}\">");
            let Some((_, rest)) = header.split_once(&marker) else {
                return Vec::new();
            };
            let group = rest.split_once("</view:nav-group>").unwrap().0;
            group
                .split("<view:")
                .skip(1)
                .map(|part| part.split_once(' ').unwrap().0)
                .collect()
        }
        assert_eq!(
            group_keys(&header, "work"),
            [
                "dashboard-link",
                "decision-link",
                "browse",
                "harness-link",
                "queue"
            ]
        );
        assert_eq!(
            group_keys(&header, "outside"),
            ["layers-link", "feeds-link"]
        );
        assert_eq!(group_keys(&header, "tool"), ["views-link", "sparql-link"]);
        for group in ["work", "outside", "tool"] {
            assert!(HEADER_LINKS.iter().filter(|link| link.1 == group).count() <= 6);
        }
        for (index, link) in HEADER_LINKS.iter().enumerate() {
            assert!(!HEADER_LINKS[index + 1..]
                .iter()
                .any(|other| other.0 == link.0 || other.3 == link.3));
        }

        let reader = Capability::scoped(
            crate::grants::grants_for("default", crate::grants::Authority::Read)
                .unwrap()
                .into_iter()
                .chain(["urn:cap:browse:read:repo".to_string()]),
        );
        let reader_header = nav_for(&web, &reader);
        assert_eq!(
            group_keys(&reader_header, "work"),
            ["dashboard-link", "browse", "harness-link"]
        );
        assert!(group_keys(&reader_header, "outside").is_empty());
        assert_eq!(group_keys(&reader_header, "tool"), ["sparql-link"]);
        for key in ["dashboard-link", "browse", "harness-link", "sparql-link"] {
            assert!(
                reader_header.contains(&format!("<view:{key} ")),
                "{reader_header}"
            );
        }
        for key in ["decision-link", "queue", "layers-link"] {
            assert!(
                !reader_header.contains(&format!("<view:{key} ")),
                "{reader_header}"
            );
        }
        assert!(!reader_header.contains("<view:nav-group name=\"outside\""));
        assert_eq!(
            reader_header.contains("<view:withheld"),
            withholds(&web, &reader, true, false)
        );
        let anonymous =
            Capability::scoped(crate::grants::anonymous_http_grants(&web.ledgers).unwrap());
        let anonymous_header = nav_for(&web, &anonymous);
        assert_eq!(group_keys(&anonymous_header, "work"), ["dashboard-link"]);
        assert!(group_keys(&anonymous_header, "outside").is_empty());
        assert_eq!(group_keys(&anonymous_header, "tool"), ["sparql-link"]);
        assert!(anonymous_header.contains("<view:dashboard-link "));
        assert!(anonymous_header.contains("<view:sparql-link "));
        assert!(!anonymous_header.contains("<view:nav-group name=\"outside\""));
        assert!(!anonymous_header.contains("<view:browse "));
        assert_eq!(
            anonymous_header.contains("<view:withheld"),
            withholds(&web, &anonymous, false, false)
        );

        // A ledger token alone lacks the graph read: it must not offer that ledger.
        let partial = Capability::scoped(["urn:cap:ledger:read:default"]);
        let ledgers = readable_ledgers(&web, &partial);
        assert!(ledgers.is_empty());
        let header = nav(&web, &partial, &ledgers, None);
        for section in ["ledger-menu", "browse", "queue", "layers-link"] {
            assert!(!header.contains(&format!("<view:{section}")), "{header}");
        }
        assert!(header.contains("<view:withheld"));
        assert!(!header.contains("<view:nav-group name=\"work\""));
        assert_eq!(header, nav_for(&web, &partial));

        // Onboard checks only the pending resource's description. Drawing the
        // header must never fetch the pending requests.
        struct Pending;
        #[async_trait]
        impl Endpoint for Pending {
            async fn invoke(&self, _: &Invocation<'_>) -> Result<Representation> {
                unreachable!("the header only checks whether Onboard is mounted")
            }
            fn name(&self) -> &str {
                "pending"
            }
            fn describe(&self) -> Description {
                Description::new(self.name())
                    .verb(Verb::Source)
                    .requires(crate::onboard::CAP_READ)
            }
        }
        let space = EndpointSpace::new().bind(Exact::new(crate::onboard::PENDING), Pending);
        let mounted = Web {
            hub: Arc::new(Kernel::new(Arc::new(space))),
            inquiry: Some("garden".into()),
            toolbox: true,
            ..web
        };
        let owner = nav_for(&mounted, &root);
        let groups: Vec<_> = owner
            .split("<view:nav-group name=\"")
            .skip(1)
            .map(|part| {
                let (name, rest) = part.split_once("\">").unwrap();
                let group = rest.split_once("</view:nav-group>").unwrap().0;
                let labels = group
                    .split(" label=\"")
                    .skip(1)
                    .map(|link| link.split_once('"').unwrap().0)
                    .collect::<Vec<_>>();
                (name, labels)
            })
            .collect();
        assert_eq!(
            groups,
            [
                (
                    "work",
                    vec!["Dashboard", "Decisions", "Browse", "Harness", "Queue"]
                ),
                ("outside", vec!["Layers", "Feeds", "Inquiries"]),
                ("tool", vec!["Views", "Onboard", "SPARQL", "Toolbox"]),
            ]
        );
        assert!(!owner.contains("<view:withheld"));
    }

    #[test]
    fn conflicting_terms_can_be_removed_independently() {
        let filters = LabelFilters {
            labels: Some("same,keep"),
            without: Some("same,skip"),
            ledgers: None,
            projects: None,
            priority: None,
            sort: None,
            phrase: None,
        };
        let listing = Listing {
            status: "all",
            text: None,
            labels: filters.labels,
            without: filters.without,
            limit: None,
            offset: Some("50"),
            ledgers: None,
            projects: None,
            priority: None,
            sort: None,
            phrase: None,
            refused: None,
        };
        assert_eq!(
            filters.url(&listing, "/l/default", LabelChange::RemoveRequired("same")),
            "/l/default?status=all&labels=keep&without=same%2Cskip"
        );
        assert_eq!(
            filters.url(&listing, "/l/default", LabelChange::RemoveExcluded("same")),
            "/l/default?status=all&labels=same%2Ckeep&without=skip"
        );
    }

    #[test]
    fn next_page_carries_encoded_label_filters() {
        let count = Count {
            shown: rows::MAX_ROWS,
            total: rows::MAX_ROWS + 1,
            offset: 0,
        };
        let filters = LabelFilters {
            labels: Some("book:ikigai,c++ & café"),
            without: Some("blocked,decide"),
            ledgers: None,
            projects: None,
            priority: None,
            sort: None,
            phrase: None,
        };
        let query = filters.append(count.next_query("closed", Some("queue & review")).unwrap());
        assert_eq!(query, format!("?status=closed&limit={0}&offset={0}&text=queue%20%26%20review&labels=book%3Aikigai%2Cc%2B%2B%20%26%20caf%C3%A9&without=blocked%2Cdecide", rows::MAX_ROWS));
    }

    /// Ledger #3216: the next page and every label link keep `ledgers=`, encoded, last.
    #[test]
    fn paging_and_label_links_keep_the_union() {
        let count = Count {
            shown: rows::MAX_ROWS,
            total: rows::MAX_ROWS + 1,
            offset: 0,
        };
        let filters = LabelFilters {
            labels: Some("team"),
            without: None,
            ledgers: Some("default,crew"),
            projects: None,
            priority: None,
            sort: None,
            phrase: None,
        };
        let query = filters.append(count.next_query("open", None).unwrap());
        assert_eq!(
            query,
            format!(
                "?status=open&limit={0}&offset={0}&labels=team&ledgers=default%2Ccrew",
                rows::MAX_ROWS
            )
        );
        let listing = Listing {
            status: "open",
            text: None,
            labels: filters.labels,
            without: None,
            limit: None,
            offset: None,
            ledgers: filters.ledgers,
            projects: filters.projects,
            priority: None,
            sort: None,
            phrase: None,
            refused: None,
        };
        for change in [
            LabelChange::Clear,
            LabelChange::Exclude("team"),
            LabelChange::RemoveRequired("team"),
        ] {
            assert!(filters
                .url(&listing, "/l/default", change)
                .ends_with("ledgers=default%2Ccrew"));
        }
    }

    #[test]
    fn a_union_note_names_what_was_read_and_what_was_left_out() {
        let note = |asked, read: &[&str]| {
            union_note(
                asked,
                &read.iter().map(|r| r.to_string()).collect::<Vec<_>>(),
            )
        };
        assert!(note("crew, default,crew", &["crew", "default"])
            .contains(">Items from 2 ledgers: crew, default.<"));
        assert!(note("default,secret", &["default"]).contains(
            ">Items from 1 ledger: default. Left out, because this grant cannot read it: \
             secret.<"
        ));
        assert!(note("secret", &[])
            .contains(">None of the ledgers asked for can be read with this grant.<"));
    }

    /// ★ Ledger #480: a page the CAP stopped says so, beside what it drew and out of what; a
    /// page the reader's own smaller `limit` stopped needs no such clause, and the "show more"
    /// link never asks for more than one page draws.
    #[test]
    fn a_listing_the_cap_stopped_names_the_cap() {
        let capped = Count {
            shown: rows::MAX_ROWS,
            total: 700,
            offset: 0,
        };
        assert_eq!(
            capped.sentence("open"),
            format!(
                "showing the {0} most recently updated of 700 open items (one page draws at \
                 most {0} rows)",
                rows::MAX_ROWS
            )
        );
        assert_eq!(capped.more_query("open", None), None);

        let chosen = Count {
            shown: 50,
            total: 700,
            offset: 0,
        };
        assert_eq!(
            chosen.sentence("open"),
            "showing the 50 most recently updated of 700 open items"
        );
        assert_eq!(
            chosen.more_query("open", None).as_deref(),
            Some(format!("?status=open&limit={}", rows::MAX_ROWS).as_str())
        );
        // A page that cannot grow offers the rows after it instead (ledger #419).
        assert_eq!(chosen.next_query("open", None), None);
        assert_eq!(
            capped.next_query("open", Some("a b")).as_deref(),
            Some(
                format!(
                    "?status=open&limit={0}&offset={0}&text=a%20b",
                    rows::MAX_ROWS
                )
                .as_str()
            )
        );
    }

    /// ★ Ledger #419, gonk's half: past the first page the sentence says WHERE in the set the
    /// page is, against the ledger's own total, and the last page offers nothing after it.
    #[test]
    fn a_page_past_the_first_says_where_it_is_and_what_follows() {
        let middle = Count {
            shown: 50,
            total: 2400,
            offset: 2300,
        };
        assert_eq!(
            middle.sentence("all"),
            "showing 2301–2350 of 2400 items, most recently updated first"
        );
        // It can still grow to the 100 that remain from its start…
        assert_eq!(
            middle.more_query("all", None).as_deref(),
            Some("?status=all&limit=100&offset=2300")
        );
        assert_eq!(middle.more_label(), "Show 100");
        let last = Count {
            shown: 100,
            total: 2400,
            offset: 2300,
        };
        // …and once it has, nothing follows it.
        assert_eq!(last.more_query("all", None), None);
        assert_eq!(last.next_query("all", None), None);
        assert_eq!(
            last.sentence("open"),
            "showing 2301–2400 of 2400 open items, most recently updated first"
        );
        assert_eq!(
            ledger_total(br#"{"schema": 1, "ledger": "default", "total": 2400}"#).unwrap(),
            2400
        );
        assert!(ledger_total(br#"{"schema": 1, "ledger": "default"}"#).is_err());
    }

    #[test]
    fn a_form_body_decodes_plus_percent_and_repeats() {
        let fields = form("_ledger=default&content=First+line%0A%0Abody+%26+more&x=1&x=2&flag");
        assert_eq!(fields["content"], "First line\n\nbody & more");
        assert_eq!(fields["x"], "2");
        assert_eq!(fields["flag"], "");
        assert_eq!(form("a=%zz%4")["a"], "%zz%4");
        // A multibyte character right after `%` must not panic the request.
        assert_eq!(form("a=%é1&b=%%")["a"], "%é1");
    }

    /// Ledger [#1376](http://localhost:1062/l/default/item/1376)'s sweep: a stored time is
    /// shown as `date time UTC` only when it has that shape; anything else (a wide character
    /// where the minutes go, a short value) is shown as written, never a panic.
    #[test]
    fn a_time_is_shortened_only_when_it_has_the_shape() {
        assert_eq!(when("2026-09-14T10:00:00.123Z"), "2026-09-14 10:00 UTC");
        for odd in [
            "2026-09-14T10:0€0Z",
            "2026-09-14T1€:00Z",
            "2026-09-14T",
            "é",
        ] {
            assert_eq!(when(odd), odd, "{odd:?}");
        }
    }

    #[test]
    fn the_query_form_is_read_past_the_prologue() {
        assert_eq!(query_form(DEFAULT_QUERY), Some("select"));
        assert_eq!(
            query_form("# a comment\nBASE <urn:x#>\nPREFIX a: <urn:a#> ask { ?s ?p ?o }"),
            Some("ask")
        );
        assert_eq!(
            query_form("CONSTRUCT WHERE { ?s ?p ?o }"),
            Some("construct")
        );
        assert_eq!(query_form("INSERT DATA { <a:b> <a:b> <a:b> }"), None);
        // The lexical fallback, for a query the parser refuses: the same prologue rules,
        // with no whitespace the language does not require.
        assert_eq!(
            lexical_form("# c\nPREFIX ex:<urn:x#>SELECT ?s WHERE { ?s"),
            Some("select")
        );
        assert_eq!(
            lexical_form("BASE <urn:x#> describe <a:b"),
            Some("describe")
        );
        assert_eq!(lexical_form("DELETE WHERE {"), None);
        assert_eq!(lexical_form(""), None);
    }
}

#[cfg(test)]
mod optional_argument_tests {
    use super::*;

    #[test]
    fn html_page_refuses_unreadable_face() {
        let req = Request::new(Verb::Source, Iri::parse("urn:page").unwrap())
            .with_arg("as", ArgRef::Inline(vec![0xff]));
        let bindings = ikigai_core::Bindings::new();
        let capability = ikigai_core::Capability::root();
        let inv = Invocation::detached(&req, &bindings, &capability);
        assert!(
            matches!(html_only(&inv), Err(Error::InvalidArgument { name, .. }) if name == "as")
        );
    }
}
