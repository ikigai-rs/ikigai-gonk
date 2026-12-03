//! `/l/{ledger}/rev`: a ledger's revision token (ledger #4682), the Queue's `data-rev`
//! generalized.
//!
//! ★ **"Has this changed" is this resource; "how the page hears about it" is a poll today.**
//! The ledger page and an item's page poll this small answer, and `web/gonk.js` redraws the
//! page part only when the token differs from the last one it saw, holding the redraw while a
//! person is mid-decision exactly as the Queue does. When push arrives (ledger #4405) the
//! token stays and only the transport changes.
//!
//! ★ **The token renders nothing.** It is two reads the ledger already serves under the
//! CALLER's capability: the `count` of every item (`status=all`), and the one item `items`
//! lists first in its default order (`-modified`, `limit=1`). Both are kernel-cacheable and
//! hang from the ledger's store threads, so an idle poll is two cache hits and no list, no
//! XSLT and no store query. Every ledger write stamps the item's `dcterms:modified`, and a
//! filing or a delete moves the count, so either half moving is news.
//!
//! ⚠ What it cannot see: an import replaying a comment dated BEFORE the item's current
//! `modified` (ledger #2928: a claimed date only moves `modified` forward). That page catches
//! up on the next stamped write or a reload.
//!
//! Nothing is stored: the token is computed on each ask, so an older release's data serves it.

use async_trait::async_trait;
use ikigai_core::{Description, Endpoint, Error, Invocation, Representation, Result, Verb};
use ikigai_ledger::Ledger;
use serde_json::Value;

use std::sync::Arc;

use super::{
    arg, binding, fetch, html, ledger_total, readable_ledgers, request, require_read, with, Web,
    HTML, TOTAL_FACE,
};

/// The resource, bound in [`super::space`] and routed at [`PATH`].
pub const TEMPLATE: &str = "urn:iki:gonk:fragment:rev:ledger:{ledger}";

/// Where the HTTP door routes it.
pub const PATH: &str = "/l/{ledger}/rev";

/// How often a ledger or item page asks, in seconds. Fifteen: a person filing or closing
/// elsewhere sees it on this page within the time it takes to switch windows and look, and an
/// idle ask is two kernel cache hits, so the cadence is bounded by the network, not the store.
pub const POLL_EVERY_SECS: u32 = 15;

/// A ledger's revision token, computed from `count` and the first item's `modified`.
pub struct LedgerRev;

/// The token: `{total}.{number}.{modified}` of the newest-modified item, or `{total}` for an
/// empty ledger.
pub(crate) async fn ledger_rev(inv: &Invocation<'_>, ledger: &Ledger) -> Result<String> {
    let count = with(
        with(
            request(Verb::Source, &format!("{}count", ledger.prefix()))?,
            "as",
            TOTAL_FACE,
        ),
        "status",
        "all",
    );
    let total = ledger_total(&fetch(inv, count).await?)?;
    let newest = with(
        with(
            with(
                request(Verb::Source, &format!("{}items", ledger.prefix()))?,
                "as",
                "application/json",
            ),
            "status",
            "all",
        ),
        "limit",
        "1",
    );
    let doc: Value = serde_json::from_slice(&fetch(inv, newest).await?)
        .map_err(|e| Error::Endpoint(format!("the ledger's newest item: {e}")))?;
    let first = doc
        .get("items")
        .and_then(Value::as_array)
        .and_then(|a| a.first());
    Ok(match first {
        Some(item) => format!(
            "{total}.{}.{}",
            item.get("number").and_then(Value::as_u64).unwrap_or(0),
            item.get("modified").and_then(Value::as_str).unwrap_or("-")
        ),
        None => total.to_string(),
    })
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
        let rev = ledger_rev(inv, &ledger).await?;
        // The token is ledger-generated digits, punctuation and a date; escaped all the same.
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
        match ledger_rev(inv, &ledger).await {
            Ok(rev) => parts.push(format!("{}={rev}", ledger.name())),
            Err(_) => parts.push(format!("{}=?", ledger.name())),
        }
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
