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
/// `/l` (ledger #4682, stage 3). ★ It is built over [`readable_ledgers`] under the CALLER's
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
    /// The page's own state, for [`readable_ledgers`].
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
