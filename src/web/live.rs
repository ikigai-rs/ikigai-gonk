//! Pages that update themselves (ledger [#4682](http://localhost:1062/l/default/item/4682)): a
//! revision token per view, polled by one small fragment, and the view redrawn only when the
//! token changes.
//!
//! ★ **The Queue's pattern, generalized** (`queue::Badge`, ledger #469): the server answers
//! "has this changed" as one opaque token, `web/gonk.js` compares it with the token the page
//! was drawn with, and only a different token fetches the view again. A poll that finds no
//! change renders nothing: its answer is one `<span data-rev>`, built here, with no stylesheet.
//!
//! ★ **What the token is.** A digest of the ledger's own answer to the question the page asks
//! (`count` and the page's window of `items` for a ledger page, the item's Turtle face for an
//! item page: the very bytes the page itself read), read under the viewer's capability. Those reads are cacheable and hang from the
//! ledger graph's own write thread (ikigai-ledger's `cached_in`, ledger #2916), so an idle
//! poll is a kernel cache hit: no store query, no listing, no render. Any write to the ledger
//! through the kernel (the CLI over the socket, another browser, a worker over QUIC) cuts that
//! thread, the next poll recomputes the read, and the token moves only if what the page shows
//! moved. Nothing is stored: a token is computed from what an older release already wrote.
//!
//! ⚠ **A lease renewal is not news.** A worker renews its claim's lease on a timer, and that
//! moves `claim.expires` and `claim.lease` and nothing a person reads in a list. Both are left
//! out of the digest, so a busy ledger does not redraw on every renewal. A claim taken or
//! released still moves the token (its holder and epoch are in it).
//!
//! ★ **"Has this changed" is kept apart from "how the page hears of it".** Today the page
//! asks every [`EVERY`]; push (ledger #4405, on core's target-matched push #4401, #4403) would
//! deliver the same "this token moved" notice without the ask. The token, the compare and the
//! redraw stay as they are; only the transport changes.

use std::sync::Arc;

use async_trait::async_trait;
use ikigai_core::{Description, Endpoint, Error, Invocation, Representation, Result, Verb};
use ikigai_ledger::Ledger;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{
    arg, binding, fetch, html, html_only, listing_read, optional_nonblank, request, require_read,
    with, Listing, Web, HTML, TOTAL_FACE,
};
use crate::render::element;
use crate::rows;

/// How often an open ledger or item page asks whether it has changed.
///
/// ★ Ten seconds, the Queue badge's own interval (`queue::BADGE_EVERY`): an idle ask is a
/// cache hit (measured in the pull request for ledger #4682), so the bound is how long a
/// person waits to see a write made elsewhere, not what the server pays. The Dashboard's
/// 30 s is for charts of a day; a list someone is working from wants its new item sooner.
pub const EVERY: &str = "10s";

/// A ledger page's token: the same arguments as the page (`status`, `text`, …, `offset`).
pub const LEDGER_TEMPLATE: &str = "urn:iki:gonk:fragment:rev:ledger:{ledger}";
/// Its HTTP route.
pub const LEDGER_ROUTE: &str = "/l/{ledger}/rev";
/// An item page's token.
pub const ITEM_TEMPLATE: &str = "urn:iki:gonk:fragment:rev:item:{ledger}:{id}";
/// Its HTTP route.
pub const ITEM_ROUTE: &str = "/l/{ledger}/item/{id}/rev";

/// What a page says, in `#status` and beside the view, when a change is held back because the
/// person is in the middle of something on it.
const HELD: &str = "This page has changed since it was drawn. It will update when you leave \
                    the field or form you are using, so nothing you have typed or chosen is lost.";

/// The fields of a claim that move on every lease renewal, and nothing a page shows.
const LEASE_FIELDS: [&str; 2] = ["expires", "lease"];
/// The same two, as the ledger's Turtle names them.
const LEASE_PREDICATES: [&str; 2] = ["lease", "leaseExpires"];

/// `value` with every claim's lease fields taken out, at any depth.
fn without_lease(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if let Some(Value::Object(claim)) = map.get_mut("claim") {
                for field in LEASE_FIELDS {
                    claim.remove(field);
                }
            }
            for child in map.values_mut() {
                without_lease(child);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(without_lease),
        _ => {}
    }
}

/// A Turtle answer less its lease lines. The ledger's Turtle is sorted and writes one predicate a
/// line, so a renewal's two triples are two lines, matched by their predicate.
fn turtle_without_lease(bytes: &[u8]) -> Vec<u8> {
    let mut kept = Vec::with_capacity(bytes.len());
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        let text = String::from_utf8_lossy(line);
        let lease = LEASE_PREDICATES
            .iter()
            .any(|p| text.contains(&format!("ledger:{p} ")) || text.contains(&format!("#{p}>")));
        if !lease {
            kept.extend_from_slice(line);
        }
    }
    kept
}

/// The token for some answers: the first 16 bytes of a SHA-256 over each, lease fields left
/// out (of a JSON answer by key, of a Turtle one by line), in hex.
fn digest(parts: &[&[u8]]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        let normalized = match serde_json::from_slice::<Value>(part) {
            Ok(mut value) => {
                without_lease(&mut value);
                serde_json::to_vec(&value).unwrap_or_else(|_| part.to_vec())
            }
            Err(_) => turtle_without_lease(part),
        };
        hash.update((normalized.len() as u64).to_be_bytes());
        hash.update(&normalized);
    }
    hash.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What a listing showed, for its token: an empty project's union (no reads at all), a refused
/// page of rows (its refusal), or the rows' Turtle.
pub(super) enum Rows<'a> {
    NoLedgers,
    Refused(&'a str),
    Read(&'a [u8]),
}

/// A ledger page's token from the two answers the page itself read: `count` for the filter,
/// and its window of `items` as Turtle. ★ The page computes it from its own bytes, and a poll
/// from the same two reads, which are the same cache entries: so drawing the page costs no
/// extra read, and the first poll after it is a cache hit.
pub(super) fn rows_rev(count: &[u8], rows: Rows<'_>) -> String {
    match rows {
        Rows::NoLedgers => digest(&[b"no ledgers"]),
        Rows::Refused(refusal) => digest(&[count, format!("refused: {refusal}").as_bytes()]),
        Rows::Read(items) => digest(&[count, items]),
    }
}

/// A ledger page's token, for the same listing the page draws: see [`rows_rev`].
pub(super) async fn listing_rev(
    web: &Web,
    inv: &Invocation<'_>,
    ledger: &Ledger,
    listing: &Listing<'_>,
) -> Result<String> {
    require_read(inv.capability, ledger)?;
    let expanded = web.projects.resolve(listing.projects, listing.ledgers)?;
    let union = expanded.as_deref();
    if union == Some("") && listing.projects.is_some_and(|p| !p.trim().is_empty()) {
        return Ok(rows_rev(b"", Rows::NoLedgers));
    }
    let count = fetch(
        inv,
        listing_read(ledger, listing, union, "count", TOTAL_FACE)?,
    )
    .await?;
    let wanted = rows::rows_wanted(listing.limit)?;
    let offset = rows::offset_wanted(listing.offset)?;
    // ⚠ Built exactly as the page builds its `rows_read`, so it is the same cache entry.
    let items = with(
        with(
            listing_read(ledger, listing, union, "items", "text/turtle")?,
            "limit",
            &wanted.to_string(),
        ),
        "offset",
        &offset.to_string(),
    );
    // A refused read (a relevance order the ledger refuses) is part of what the page shows: the
    // refusal's words go into the token, so it moves when they do.
    Ok(match fetch(inv, items).await {
        Ok(bytes) => rows_rev(&count, Rows::Read(&bytes)),
        Err(refusal) => rows_rev(&count, Rows::Refused(&refusal.to_string())),
    })
}

/// An item page's token: the item's Turtle face, its comments and links with it, which is the
/// read the item page itself makes ([`item_rev_of`]).
pub(super) async fn item_rev(inv: &Invocation<'_>, ledger: &Ledger, id: &str) -> Result<String> {
    require_read(inv.capability, ledger)?;
    let read = with(
        request(Verb::Source, &ledger.item(id))?,
        "as",
        "text/turtle",
    );
    Ok(item_rev_of(&fetch(inv, read).await?))
}

/// An item page's token from the Turtle the page read.
pub(super) fn item_rev_of(turtle: &[u8]) -> String {
    digest(&[turtle])
}

/// What a poll answers: the token, and nothing else.
fn answer(rev: &str) -> Representation {
    html(format!("<span data-rev=\"{rev}\"></span>"))
}

/// The page's part of it: a `view:live` element the stylesheet draws as the poll, the redraw
/// and the held notice. `target` is the id of the element a redraw replaces.
pub(super) fn view(rev_url: &str, redraw_url: &str, target: &str, rev: &str, what: &str) -> String {
    element(
        "live",
        &[
            ("rev-url", rev_url),
            ("redraw-url", redraw_url),
            ("target", target),
            ("rev", rev),
            ("every", EVERY),
            ("held", HELD),
            ("updated", &format!("{what} updated.")),
            (
                "running",
                &format!("{what} updates itself when it changes, every {EVERY} at most."),
            ),
        ],
        "",
    )
}

/// `urn:iki:gonk:fragment:rev:ledger:{ledger}`: a ledger page's token. See the module.
pub(crate) struct LedgerRev {
    pub web: Arc<Web>,
}

#[async_trait]
impl Endpoint for LedgerRev {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        html_only(inv)?;
        refuse_writes(inv)?;
        let ledger = Ledger::parse(&binding(inv, "ledger")?)?;
        let status = optional_nonblank(inv, "status")?.unwrap_or_else(|| "open".to_string());
        if !matches!(status.as_str(), "open" | "closed" | "all") {
            return Err(Error::InvalidArgument {
                name: "status".to_string(),
                detail: format!("`{status}` is not one of open, closed, all"),
            });
        }
        let args: Vec<Option<String>> = [
            "text", "labels", "without", "limit", "offset", "ledgers", "projects", "priority",
            "sort", "phrase",
        ]
        .iter()
        .map(|name| optional_nonblank(inv, name))
        .collect::<Result<_>>()?;
        let arg = |n: usize| args[n].as_deref();
        let listing = Listing {
            status: &status,
            text: arg(0),
            labels: arg(1),
            without: arg(2),
            limit: arg(3),
            offset: arg(4),
            ledgers: arg(5),
            projects: arg(6),
            priority: arg(7),
            sort: arg(8),
            phrase: arg(9),
        };
        Ok(answer(
            &listing_rev(&self.web, inv, &ledger, &listing).await?,
        ))
    }

    fn name(&self) -> &str {
        "gonk-fragment-rev-ledger"
    }

    fn describe(&self) -> Description {
        let mut description = Description::new(self.name())
            .title("A ledger page's revision token")
            .summary(
                "One opaque token for what a ledger page with these arguments shows: it changes \
                 when the listing does, and the page polls it to know when to redraw (ledger \
                 #4682).",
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
            );
        for (name, summary) in [
            ("status", "open, closed or all, as on the page."),
            ("text", "The page's title search."),
            ("labels", "The page's label filter."),
            ("without", "The page's excluded labels."),
            ("limit", "The page's row count."),
            ("offset", "The page's first row."),
            ("ledgers", "The page's ledger union."),
            ("projects", "The page's projects."),
            ("priority", "The page's priority filter."),
            ("sort", "The page's sort."),
            ("phrase", "The page's phrase search."),
        ] {
            description = description.input(arg(name, summary).optional());
        }
        description.input(super::as_html_arg()).output(HTML)
    }
}

/// `urn:iki:gonk:fragment:rev:item:{ledger}:{id}`: an item page's token. See the module.
pub(crate) struct ItemRev;

#[async_trait]
impl Endpoint for ItemRev {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        html_only(inv)?;
        refuse_writes(inv)?;
        let ledger = Ledger::parse(&binding(inv, "ledger")?)?;
        let id = binding(inv, "id")?;
        Ok(answer(&item_rev(inv, &ledger, &id).await?))
    }

    fn name(&self) -> &str {
        "gonk-fragment-rev-item"
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("An item page's revision token")
            .summary(
                "One opaque token for what an item page shows: it changes when the item, its \
                 comments or its links do, and the page polls it to know when to redraw \
                 (ledger #4682).",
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
            .input(super::as_html_arg())
            .output(HTML)
    }
}

/// A token answers `Source`, and nothing else.
fn refuse_writes(inv: &Invocation<'_>) -> Result<()> {
    if inv.request.verb == Verb::Source {
        return Ok(());
    }
    Err(Error::Endpoint(format!(
        "a revision token answers Source, not {:?}",
        inv.request.verb
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lease_renewal_does_not_move_the_token() {
        let before = br#"{"items":[{"iri":"a","claim":{"holder":"w","epoch":3,"expires":"T1","lease":"PT10M"}}]}"#;
        let renewed = br#"{"items":[{"iri":"a","claim":{"holder":"w","epoch":3,"expires":"T2","lease":"PT10M"}}]}"#;
        let taken = br#"{"items":[{"iri":"a","claim":{"holder":"v","epoch":4,"expires":"T2","lease":"PT10M"}}]}"#;
        assert_eq!(digest(&[before]), digest(&[renewed]));
        assert_ne!(digest(&[before]), digest(&[taken]));
    }

    #[test]
    fn a_lease_renewal_in_turtle_does_not_move_the_token() {
        let before = b"<urn:a> ledger:claimedBy \"w\" ;\n  ledger:lease \"PT10M\" ;\n  ledger:leaseExpires \"T1\" ;\n  ledger:status ledger:open .\n";
        let renewed = b"<urn:a> ledger:claimedBy \"w\" ;\n  ledger:lease \"PT10M\" ;\n  ledger:leaseExpires \"T2\" ;\n  ledger:status ledger:open .\n";
        let taken = b"<urn:a> ledger:claimedBy \"v\" ;\n  ledger:lease \"PT10M\" ;\n  ledger:leaseExpires \"T2\" ;\n  ledger:status ledger:open .\n";
        assert_eq!(item_rev_of(before), item_rev_of(renewed));
        assert_ne!(item_rev_of(before), item_rev_of(taken));
    }

    #[test]
    fn the_parts_are_kept_apart() {
        assert_ne!(digest(&[b"ab", b"c"]), digest(&[b"a", b"bc"]));
        assert_eq!(digest(&[b"x"]).len(), 32);
    }
}
