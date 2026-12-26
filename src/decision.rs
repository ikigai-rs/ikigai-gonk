//! **Waiting for your decision** (ledger [#5268](http://localhost:1062/l/default/item/5268),
//! the first build step of the design in `docs/design/decision-page.md`): one page that lists,
//! across every ledger the reader may read, the items labeled `needs-person` and the hand-backs
//! awaiting their dispatcher that the reader may decide.
//!
//! ```text
//! /decision   urn:iki:gonk:page:decision   Source  the page, or the same rows as JSON (as=application/json)
//!             urn:iki:gonk:decision        Source  the rows and parts as JSON, from the same function
//! ```
//!
//! # The map, as built
//!
//! - **No state of its own.** Every row is composed on each request from three reads per
//!   readable ledger, each under the READER's capability: `next excluded=all` (the hand-backs,
//!   and what blocks what), `items labels={label} status=open` (the labeled items), and one
//!   SELECT of `ledger:awaitingAt` (when each hand-back began waiting, which the JSON face does
//!   not carry).
//! - **The ledgers are [`readable_ledgers`]**, the set the header and the Dashboard use. A ledger
//!   the grant cannot read is never asked for, never named and never counted.
//! - **A row is shown only to a reader who may decide it:** one holding `close:{ledger}` or
//!   `write:{ledger}` (`write` covers `close`). That rule holds for both kinds, as the accepted
//!   design's first correction set it for questions.
//! - **Two groups** (the design's second correction): "Needs a person" (the labeled items), then
//!   "Waiting for review" (the hand-backs). An item that is both is listed once, in the first.
//!   Inside each group: blocks more open work first, then priority (unset after 4), then the
//!   longest wait, then ledger name and number.
//! - **Each ledger is a part**, `read` or `not read` with a sentence. The page then says one of
//!   four things ([`summary`]), and never "Nothing waits" when anything could not be read.
//! - **It counts and ranks work, never people.** No holder, author or principal is read into a
//!   row, and nothing is counted per person.
//! - **Item text is data.** Every title is escaped on the page ([`html_text`]) and is never read
//!   as anything but text.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use ikigai_core::{
    Capability, Description, Endpoint, Error, Invocation, ReprType, Representation, Result, Verb,
};
use ikigai_fn::html::{attr, html_text, url_segment};
use ikigai_ledger::Ledger;
use serde_json::{json, Value};

use crate::render::{self, envelope};
use crate::web::{arg, fetch, html, menu_order, nav, readable_ledgers, request, with, Web, HTML};

/// The page's path.
pub const PAGE_PATH: &str = "/decision";
/// The page.
pub const PAGE_IRI: &str = "urn:iki:gonk:page:decision";
/// The same rows and parts as data.
pub const DATA_IRI: &str = "urn:iki:gonk:decision";
/// The config key naming the label that means "needs a person".
pub const LABEL_KEY: &str = "gonk.decision.label";
/// [`LABEL_KEY`]'s default.
pub const DEFAULT_LABEL: &str = "needs-person";
/// The JSON document's schema.
pub const SCHEMA: u32 = 1;

const JSON: &str = "application/json";
const SLOT: &str = "decision";
const RESULTS_JSON: &str = "application/sparql-results+json";
const AWAITING_AT: &str = "\
PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
SELECT ?number ?at WHERE {
  ?item a ledger:Item ; ledger:number ?number ; ledger:awaiting ?who ; ledger:awaitingAt ?at .
}";

/// What `gonk.decision.label` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The label that marks an item as needing a person's word.
    pub label: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            label: DEFAULT_LABEL.to_string(),
        }
    }
}

impl Settings {
    /// [`LABEL_KEY`]'s value, or the default when the line is absent.
    ///
    /// ```
    /// use ikigai_gonk::decision::Settings;
    /// assert_eq!(Settings::parse(None).unwrap().label, "needs-person");
    /// assert_eq!(Settings::parse(Some("decide")).unwrap().label, "decide");
    /// assert!(Settings::parse(Some("needs person")).is_err());
    /// assert!(Settings::parse(Some("")).is_err());
    /// ```
    pub fn parse(value: Option<&str>) -> std::result::Result<Settings, String> {
        let Some(value) = value else {
            return Ok(Settings::default());
        };
        let label = value.trim();
        if label.is_empty()
            || !label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
        {
            return Err(format!(
                "{LABEL_KEY}: `{value}` is not a label: letters, digits and `. _ : -` only"
            ));
        }
        Ok(Settings {
            label: label.to_string(),
        })
    }
}

/// Which group a row is in, in the page's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// "Needs a person": items labeled with [`Settings::label`].
    NeedsPerson,
    /// "Waiting for review": hand-backs awaiting their dispatcher.
    Review,
}

impl Group {
    const ALL: [Group; 2] = [Group::NeedsPerson, Group::Review];

    fn key(self) -> &'static str {
        match self {
            Group::NeedsPerson => "needs-person",
            Group::Review => "review",
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Group::NeedsPerson => "Needs a person",
            Group::Review => "Waiting for review",
        }
    }
}

/// One thing waiting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub group: Group,
    pub ledger: Ledger,
    pub number: i64,
    pub display: String,
    pub iri: String,
    pub title: String,
    pub priority: Option<i64>,
    /// How many of this ledger's open items list it as a blocker.
    pub blocks: usize,
    /// When it began waiting: `ledger:awaitingAt` for a hand-back, the filing time for a label.
    pub since: DateTime<Utc>,
    /// Whether it is also handed back (a labeled item that is both is listed once).
    pub handed_back: bool,
    /// Why it is where it is, in words. Set by [`compose`].
    pub why: String,
}

impl Row {
    fn href(&self) -> String {
        format!(
            "/l/{}/item/{}",
            url_segment(self.ledger.name()),
            self.number
        )
    }

    fn key(&self) -> String {
        format!(
            "{}:{}:{}",
            self.group.key(),
            self.iri,
            self.since
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        )
    }
}

/// What one ledger's reads gave, as the ledger's documents.
#[derive(Debug, Clone, Default)]
pub struct Read {
    /// `next excluded=all as=application/json`.
    pub next: Value,
    /// `items labels={label} status=open as=application/json`.
    pub labeled: Value,
    /// Each handed-back item's `ledger:awaitingAt`, by number.
    pub awaiting_at: BTreeMap<i64, String>,
}

/// One ledger's outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub ledger: Ledger,
    /// `None` when read; the sentence saying why not otherwise.
    pub unread: Option<String>,
}

/// The page's content, as the HTML and the JSON both draw it.
#[derive(Debug, Clone)]
pub struct Decision {
    pub as_of: DateTime<Utc>,
    pub label: String,
    pub parts: Vec<Part>,
    pub rows: Vec<Row>,
}

/// One readable ledger's input to [`compose`].
pub struct Input {
    pub ledger: Ledger,
    /// Whether the reader holds `close:{ledger}` or `write:{ledger}`.
    pub may_decide: bool,
    pub read: std::result::Result<Read, String>,
}

/// Whether `capability` may decide what waits in `ledger`.
pub fn may_decide(capability: &Capability, ledger: &Ledger) -> bool {
    capability.allows(&ledger.cap_close()) || capability.allows(&ledger.cap_write())
}

fn instant(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// The rows one ledger's documents give, before any ordering.
fn rows_of(ledger: &Ledger, read: &Read) -> Vec<Row> {
    let mut blocks: BTreeMap<i64, usize> = BTreeMap::new();
    let mut handed_back: BTreeMap<i64, &Value> = BTreeMap::new();
    for excluded in read.next["excluded"].as_array().into_iter().flatten() {
        for blocker in excluded["blocked_by"].as_array().into_iter().flatten() {
            if let Some(n) = blocker.as_i64() {
                *blocks.entry(n).or_default() += 1;
            }
        }
        if excluded["why"].as_str() == Some("awaiting-dispatcher") {
            if let Some(n) = excluded["item"]["number"].as_i64() {
                handed_back.insert(n, &excluded["item"]);
            }
        }
    }
    let row = |group: Group, item: &Value, since: Option<&str>| -> Option<Row> {
        let number = item["number"].as_i64()?;
        let since = since
            .and_then(instant)
            .or_else(|| item["created"].as_str().and_then(instant))?;
        Some(Row {
            group,
            ledger: ledger.clone(),
            number,
            display: item["display"]
                .as_str()
                .map_or_else(|| format!("{}#{number}", ledger.name()), str::to_string),
            iri: item["iri"].as_str().unwrap_or_default().to_string(),
            title: item["title"].as_str().unwrap_or_default().to_string(),
            priority: item["priority"].as_i64(),
            blocks: blocks.get(&number).copied().unwrap_or(0),
            since,
            handed_back: handed_back.contains_key(&number),
            why: String::new(),
        })
    };
    let mut rows = Vec::new();
    let mut listed = BTreeSet::new();
    for item in read.labeled["items"].as_array().into_iter().flatten() {
        if item["status"].as_str().is_some_and(|s| s != "open") {
            continue;
        }
        if let Some(row) = row(Group::NeedsPerson, item, None) {
            listed.insert(row.number);
            rows.push(row);
        }
    }
    for (number, item) in &handed_back {
        if listed.contains(number) {
            continue;
        }
        let since = read.awaiting_at.get(number).map(String::as_str);
        let since = since.or_else(|| item["modified"].as_str());
        if let Some(row) = row(Group::Review, item, since) {
            rows.push(row);
        }
    }
    rows
}

fn rank(row: &Row) -> (std::cmp::Reverse<usize>, i64, DateTime<Utc>, String, i64) {
    (
        std::cmp::Reverse(row.blocks),
        row.priority.unwrap_or(5),
        row.since,
        row.ledger.name().to_string(),
        row.number,
    )
}

fn open_items(n: usize) -> String {
    if n == 1 {
        "1 open item".to_string()
    } else {
        format!("{n} open items")
    }
}

/// The line that says why `rows[at]` is where it is: from the first fact that sets it apart from
/// the row before it (the row after it, for the first).
fn why(rows: &[Row], at: usize) -> String {
    let row = &rows[at];
    let other = if at == 0 {
        rows.get(1)
    } else {
        rows.get(at - 1)
    };
    let Some(other) = other else {
        return if row.blocks > 0 {
            format!(
                "The only row in this group. It blocks {}.",
                open_items(row.blocks)
            )
        } else {
            "The only row in this group.".to_string()
        };
    };
    let first = at == 0;
    if row.blocks != other.blocks {
        return if first {
            format!("First because it blocks {}.", open_items(row.blocks))
        } else if row.blocks == 0 {
            "Blocks no open item, so it comes after the rows that do.".to_string()
        } else {
            format!(
                "Blocks {}, fewer than the row above.",
                open_items(row.blocks)
            )
        };
    }
    if row.priority != other.priority {
        return match (first, row.priority) {
            (true, Some(p)) => format!("First because it has priority {p}."),
            (true, None) => "First: no row near it has a priority set.".to_string(),
            (false, Some(p)) => format!("Priority {p}, after the higher priority above."),
            (false, None) => {
                "No priority set; ranked after every item with one, then by how long it has \
                 waited."
                    .to_string()
            }
        };
    }
    if row.since != other.since {
        return if first {
            "First because it has waited longest.".to_string()
        } else if row.priority.is_none() {
            "No priority set; ranked by how long it has waited.".to_string()
        } else {
            "The same priority as the row above; it has waited less long.".to_string()
        };
    }
    "Nothing else sets it apart, so it is ordered by ledger name and number.".to_string()
}

/// The page's content from each readable ledger's reads: the pure half, which the tests drive.
pub fn compose(as_of: DateTime<Utc>, label: &str, inputs: Vec<Input>) -> Decision {
    let mut parts = Vec::new();
    let mut rows = Vec::new();
    for input in inputs {
        match input.read {
            Ok(read) => {
                if input.may_decide {
                    rows.extend(rows_of(&input.ledger, &read));
                }
                parts.push(Part {
                    ledger: input.ledger,
                    unread: None,
                });
            }
            Err(sentence) => parts.push(Part {
                ledger: input.ledger,
                unread: Some(sentence),
            }),
        }
    }
    rows.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| rank(a).cmp(&rank(b))));
    let mut ordered = Vec::new();
    for group in Group::ALL {
        let mut in_group: Vec<Row> = rows.iter().filter(|r| r.group == group).cloned().collect();
        for at in 0..in_group.len() {
            in_group[at].why = why(&in_group, at);
        }
        ordered.extend(in_group);
    }
    Decision {
        as_of,
        label: label.to_string(),
        parts,
        rows: ordered,
    }
}

/// The sentence for a read that failed. The store's own words stay out of it.
fn unread_sentence(error: &Error) -> String {
    match error {
        Error::Denied(_) => "the store refused the read: your grant does not reach it".into(),
        _ => "the store did not answer the read".into(),
    }
}

async fn json_of(inv: &Invocation<'_>, read: ikigai_core::Request) -> Result<Value> {
    serde_json::from_slice(&fetch(inv, read).await?)
        .map_err(|e| Error::Endpoint(format!("an answer that is not JSON: {e}")))
}

/// One ledger's three reads, under the reader's capability.
async fn read_ledger(inv: &Invocation<'_>, ledger: &Ledger, label: &str) -> Result<Read> {
    let prefix = ledger.prefix();
    let next = with(
        with(
            with(
                request(Verb::Source, &format!("{prefix}next"))?,
                "excluded",
                "all",
            ),
            "limit",
            "1",
        ),
        "as",
        JSON,
    );
    let next = json_of(inv, with(with(next, "omit", "body"), "comments", "none")).await?;
    let labeled = with(
        with(
            with(
                with(
                    request(Verb::Source, &format!("{prefix}items"))?,
                    "labels",
                    label,
                ),
                "status",
                "open",
            ),
            "limit",
            "0",
        ),
        "as",
        JSON,
    );
    let labeled = json_of(inv, with(with(labeled, "omit", "body"), "comments", "none")).await?;
    let select = with(
        with(
            with(
                request(Verb::Source, "urn:sparql:select")?,
                "query",
                AWAITING_AT,
            ),
            "as",
            RESULTS_JSON,
        ),
        "graph",
        &ledger.graph(),
    );
    let results = json_of(inv, select).await?;
    let mut awaiting_at = BTreeMap::new();
    for binding in results["results"]["bindings"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let number = binding["number"]["value"]
            .as_str()
            .and_then(|n| n.parse::<i64>().ok());
        if let (Some(number), Some(at)) = (number, binding["at"]["value"].as_str()) {
            awaiting_at.insert(number, at.to_string());
        }
    }
    Ok(Read {
        next,
        labeled,
        awaiting_at,
    })
}

/// Read every ledger `inv`'s capability may read, and compose.
pub async fn gather(web: &Web, inv: &Invocation<'_>) -> Decision {
    let ledgers = readable_ledgers(web, inv.capability);
    let mut inputs = Vec::new();
    for ledger in menu_order(&ledgers) {
        let read = read_ledger(inv, ledger, &web.decision.label)
            .await
            .map_err(|e| unread_sentence(&e));
        inputs.push(Input {
            ledger: ledger.clone(),
            may_decide: may_decide(inv.capability, ledger),
            read,
        });
    }
    compose(Utc::now(), &web.decision.label, inputs)
}

fn things(n: usize) -> String {
    if n == 1 {
        "1 thing waits for you".to_string()
    } else {
        format!("{n} things wait for you")
    }
}

fn ledgers_words(n: usize) -> String {
    if n == 1 {
        "the 1 ledger you may read".to_string()
    } else {
        format!("the {n} ledgers you may read")
    }
}

fn clock(at: &DateTime<Utc>) -> String {
    at.format("%b %-d, %H:%M UTC").to_string()
}

impl Decision {
    fn unread(&self) -> Vec<&Part> {
        self.parts.iter().filter(|p| p.unread.is_some()).collect()
    }

    /// The summary sentence: one of the design's four (section 6).
    pub fn summary(&self) -> String {
        let unread = self.unread().len();
        let read = self.parts.len() - unread;
        if !self.parts.is_empty() && read == 0 {
            "Nothing could be read, so this page cannot say whether anything waits for you."
                .to_string()
        } else if unread > 0 && self.rows.is_empty() {
            "Nothing was found waiting in the parts that could be read.".to_string()
        } else if unread > 0 {
            format!(
                "{}, from the parts that could be read.",
                things(self.rows.len())
            )
        } else if self.rows.is_empty() {
            "Nothing waits for your decision.".to_string()
        } else {
            format!("{}.", things(self.rows.len()))
        }
    }

    /// What was read, in words.
    pub fn read_sentence(&self) -> String {
        let total = self.parts.len();
        let unread = self.unread().len();
        let as_of = clock(&self.as_of);
        if unread == 0 {
            format!(
                "Every part was read: {}, as of {as_of}.",
                ledgers_words(total)
            )
        } else if unread == total {
            format!(
                "None of {} could be read, as of {as_of}.",
                ledgers_words(total)
            )
        } else {
            format!(
                "Read {} of {}, as of {as_of}.",
                total - unread,
                ledgers_words(total)
            )
        }
    }

    /// The JSON face.
    pub fn to_json(&self) -> Value {
        json!({
            "schema": SCHEMA,
            "as_of": self.as_of.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            "label": self.label,
            "summary": self.summary(),
            "ledgers": self.parts.len(),
            "parts": self.parts.iter().map(|part| {
                let mut out = json!({
                    "part": format!("{DATA_IRI}:part:ledger:{}", part.ledger.name()),
                    "ledger": part.ledger.name(),
                    "outcome": if part.unread.is_some() { "not read" } else { "read" },
                });
                if let Some(sentence) = &part.unread {
                    out["sentence"] = json!(sentence);
                }
                out
            }).collect::<Vec<_>>(),
            "rows": self.rows.iter().map(|row| json!({
                "key": row.key(),
                "group": row.group.key(),
                "kind": if row.group == Group::NeedsPerson { "label" } else { "hand-back" },
                "ledger": row.ledger.name(),
                "number": row.number,
                "display": row.display,
                "item": row.iri,
                "href": row.href(),
                "title": row.title,
                "priority": row.priority,
                "blocks": row.blocks,
                "since": row.since.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                "since_is": if row.group == Group::NeedsPerson { "filed" } else { "awaiting" },
                "handed_back": row.handed_back,
                "why": row.why,
            })).collect::<Vec<_>>(),
        })
    }

    /// The page's body, which the frame's slot takes.
    pub fn to_html(&self) -> String {
        let mut out = String::from("<h1 id=\"decision-title\">Waiting for your decision</h1>");
        out.push_str(&format!(
            "<p class=\"decision-summary\">{}</p>",
            html_text(&self.summary())
        ));
        if !self.rows.is_empty() {
            out.push_str(
                "<p class=\"note\">Most urgent first: what blocks other open work, then \
                 priority, then the longest wait. Each row links to the page where you \
                 decide.</p>",
            );
        }
        out.push_str(&format!(
            "<p class=\"note decision-read\">{} <a href=\"{PAGE_PATH}\">Check again</a></p>",
            html_text(&self.read_sentence())
        ));
        let unread = self.unread();
        if !unread.is_empty() {
            let heading = if unread.len() == 1 {
                "1 part could not be read".to_string()
            } else {
                format!("{} parts could not be read", unread.len())
            };
            out.push_str(&format!(
                "<section class=\"decision-unread\" aria-labelledby=\"decision-unread-title\">\
                 <h2 id=\"decision-unread-title\">{heading}</h2>\
                 <p>The list may be missing rows from {}.</p><ul>",
                if unread.len() == 1 { "it" } else { "them" }
            ));
            for part in unread {
                out.push_str(&format!(
                    "<li>Ledger <a href=\"{}\">{}</a> was not read: {}.</li>",
                    attr(&crate::web::ledger_href(&part.ledger)),
                    html_text(part.ledger.name()),
                    html_text(part.unread.as_deref().unwrap_or_default())
                ));
            }
            out.push_str("</ul></section>");
        }
        for group in Group::ALL {
            let rows: Vec<&Row> = self.rows.iter().filter(|r| r.group == group).collect();
            if rows.is_empty() {
                continue;
            }
            let id = format!("decision-{}", group.key());
            out.push_str(&format!(
                "<section class=\"decision-group\" aria-labelledby=\"{id}\">\
                 <h2 id=\"{id}\">{}</h2><ol class=\"decision-rows\">",
                group.heading()
            ));
            for row in rows {
                out.push_str(&self.row_html(row));
            }
            out.push_str("</ol></section>");
        }
        out
    }

    fn row_html(&self, row: &Row) -> String {
        let (verb, kind) = match row.group {
            Group::NeedsPerson => ("Decide", format!("Labeled {}", self.label)),
            Group::Review => (
                "Close or send back",
                "Hand-back waiting for its dispatcher".to_string(),
            ),
        };
        let mut facts = vec![
            html_text(&kind).to_string(),
            format!("ledger {}", html_text(row.ledger.name())),
            match row.priority {
                Some(p) => format!("priority {p}"),
                None => "no priority".to_string(),
            },
        ];
        if row.blocks > 0 {
            facts.push(format!("blocks {}", open_items(row.blocks)));
        }
        if row.group == Group::NeedsPerson && row.handed_back {
            facts.push("also handed back".to_string());
        }
        let since = format!(
            "<time datetime=\"{}\">{}</time> ({})",
            attr(&row.since.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
            html_text(&clock(&row.since)),
            html_text(&waited(&self.as_of, &row.since))
        );
        facts.push(match row.group {
            Group::NeedsPerson => format!("filed {since}, label date not recorded"),
            Group::Review => format!("waiting since {since}"),
        });
        format!(
            "<li class=\"decision-row\"><a href=\"{}\">{verb} {}: {}</a>\
             <p class=\"decision-facts\">{}</p>\
             <p class=\"decision-why\">{} You may decide: you can close items in {}.</p></li>",
            attr(&row.href()),
            html_text(&row.display),
            html_text(&row.title),
            facts.join(" · "),
            html_text(&row.why),
            html_text(row.ledger.name())
        )
    }
}

/// How long since `since`, in words, as a fact about the item.
fn waited(now: &DateTime<Utc>, since: &DateTime<Utc>) -> String {
    let minutes = (*now - *since).num_minutes().max(0);
    let plural = |n: i64, unit: &str| {
        if n == 1 {
            format!("1 {unit}")
        } else {
            format!("{n} {unit}s")
        }
    };
    if minutes < 60 {
        "under an hour".to_string()
    } else if minutes < 48 * 60 {
        plural(minutes / 60, "hour")
    } else {
        plural(minutes / (24 * 60), "day")
    }
}

fn json_repr(value: &Value) -> Representation {
    Representation::new(
        ReprType::new(JSON).with_param("charset", "utf-8"),
        serde_json::to_vec_pretty(value).unwrap_or_default(),
    )
}

/// Which face `inv` asks for.
fn face(inv: &Invocation<'_>, default: &'static str) -> Result<&'static str> {
    match inv
        .optional_str("as")?
        .map(|a| a.split(';').next().unwrap_or("").trim())
    {
        None | Some("") => Ok(default),
        Some(HTML) => Ok(HTML),
        Some(JSON) => Ok(JSON),
        Some(other) => Err(Error::InvalidArgument {
            name: "as".to_string(),
            detail: format!("`{other}` is not a face this resource serves: {HTML}, {JSON}"),
        }),
    }
}

/// [`PAGE_IRI`] (HTML, or JSON with `as=application/json`) and [`DATA_IRI`] (JSON).
pub struct DecisionPage {
    pub web: Arc<Web>,
    /// `true` for [`DATA_IRI`], whose face is JSON by default.
    pub data: bool,
}

#[async_trait]
impl Endpoint for DecisionPage {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        let want = face(inv, if self.data { JSON } else { HTML })?;
        let decision = gather(&self.web, inv).await;
        if want == JSON {
            return Ok(json_repr(&decision.to_json()));
        }
        let ledgers = readable_ledgers(&self.web, inv.capability);
        let mut children = nav(&self.web, inv.capability, &ledgers, None);
        children.push_str(&render::slot(SLOT));
        let doc = envelope(
            "page",
            &[
                ("view", "decision"),
                ("full", "true"),
                ("ui-theme", render::theme_of(inv)),
                (
                    "safe",
                    crate::page_assets::flag(crate::page_assets::safe_of(inv)),
                ),
                ("title", "Waiting for your decision"),
            ],
            &children,
        );
        let shell = render::render(&doc, true).map_err(crate::web::render_err)?;
        Ok(html(
            render::splice(shell, &[(SLOT.to_string(), decision.to_html())])
                .map_err(crate::web::render_err)?,
        ))
    }

    fn name(&self) -> &str {
        if self.data {
            "gonk-decision"
        } else {
            "gonk-page-decision"
        }
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("Waiting for your decision")
            .summary(
                "Across every ledger this caller may read: the open items labeled with \
                 gonk.decision.label (needs-person by default), then the hand-backs awaiting \
                 their dispatcher, each only where the caller holds close or write on its \
                 ledger. Most urgent first inside each group: blocks more open work, then \
                 priority, then the longest wait. Each ledger is a part, read or not read; a \
                 ledger the caller may not read is never named or counted. Holds no state.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .input(
                arg(
                    "as",
                    "The face: text/html for the page, or application/json for the same rows \
                     and parts as a document.",
                )
                .one_of([HTML, JSON])
                .default_value(if self.data { JSON } else { HTML })
                .optional(),
            )
            .output(if self.data { JSON } else { HTML })
            .output(if self.data { HTML } else { JSON })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        instant(text).unwrap()
    }

    fn ledger(name: &str) -> Ledger {
        Ledger::parse(name).unwrap()
    }

    fn item(number: i64, title: &str, priority: Option<i64>, created: &str) -> Value {
        json!({
            "number": number, "display": format!("#{number}"),
            "iri": format!("urn:iki:ledger:x:item:{number}"), "title": title,
            "priority": priority, "status": "open", "created": created, "modified": created,
        })
    }

    fn handback(item: Value) -> Value {
        json!({"why": "awaiting-dispatcher", "blocked_by": [], "item": item})
    }

    fn blocked(item: Value, by: &[i64]) -> Value {
        json!({"why": "blocked", "blocked_by": by, "item": item})
    }

    fn read(labeled: Vec<Value>, excluded: Vec<Value>) -> Read {
        Read {
            next: json!({"excluded": excluded}),
            labeled: json!({"items": labeled}),
            awaiting_at: BTreeMap::new(),
        }
    }

    fn input(name: &str, may_decide: bool, read: std::result::Result<Read, String>) -> Input {
        Input {
            ledger: ledger(name),
            may_decide,
            read,
        }
    }

    const NOW: &str = "2026-12-26T12:00:00Z";

    #[test]
    fn a_failed_part_is_named_and_the_others_still_list_their_rows() {
        let a = read(
            vec![],
            vec![handback(item(
                1,
                "a hand-back",
                Some(1),
                "2026-12-20T00:00:00Z",
            ))],
        );
        let decision = compose(
            at(NOW),
            DEFAULT_LABEL,
            vec![
                input("a", true, Ok(a)),
                input("b", false, Err("the store did not answer the read".into())),
            ],
        );
        let html = decision.to_html();
        assert_eq!(decision.rows.len(), 1);
        assert!(html.contains("a hand-back"), "{html}");
        assert!(html.contains("1 part could not be read"), "{html}");
        assert!(
            html.contains(">b</a> was not read: the store did not answer the read."),
            "{html}"
        );
        assert!(
            html.contains("1 thing waits for you, from the parts that could be read."),
            "{html}"
        );
        assert!(!html.contains("Nothing waits"), "{html}");
        assert!(
            html.contains("Read 1 of the 2 ledgers you may read"),
            "{html}"
        );
        let data = decision.to_json();
        assert_eq!(data["parts"][1]["outcome"], "not read");
        assert_eq!(data["parts"][0]["outcome"], "read");
    }

    #[test]
    fn a_failed_part_with_no_rows_elsewhere_claims_no_all_clear() {
        let decision = compose(
            at(NOW),
            DEFAULT_LABEL,
            vec![
                input("a", true, Ok(read(vec![], vec![]))),
                input("b", false, Err("the store did not answer the read".into())),
            ],
        );
        let html = decision.to_html();
        assert!(
            html.contains("Nothing was found waiting in the parts that could be read."),
            "{html}"
        );
        assert!(!html.contains("Nothing waits"), "{html}");
    }

    #[test]
    fn when_every_part_fails_nothing_claims_that_nothing_waits() {
        let decision = compose(
            at(NOW),
            DEFAULT_LABEL,
            vec![
                input("a", true, Err("the store did not answer the read".into())),
                input("b", false, Err("the store did not answer the read".into())),
            ],
        );
        let html = decision.to_html();
        assert!(!html.contains("Nothing waits"), "{html}");
        assert!(html.contains(
            "Nothing could be read, so this page cannot say whether anything waits for you."
        ));
        assert!(html.contains("2 parts could not be read"), "{html}");
        assert!(!decision.to_json().to_string().contains("Nothing waits"));
    }

    #[test]
    fn with_no_rows_and_every_part_read_nothing_waits() {
        let decision = compose(
            at(NOW),
            DEFAULT_LABEL,
            vec![
                input("a", true, Ok(read(vec![], vec![]))),
                input("b", false, Ok(read(vec![], vec![]))),
            ],
        );
        let html = decision.to_html();
        assert!(
            html.contains("<p class=\"decision-summary\">Nothing waits for your decision.</p>"),
            "{html}"
        );
        assert!(html.contains("Every part was read: the 2 ledgers you may read"));
        assert!(!html.contains("<h2"), "no group and no failed part: {html}");
    }

    /// Four items in one group, in section 3's order: blocking first, then priority (unset
    /// after 4), then the longest wait.
    #[test]
    fn a_group_is_ordered_by_blocking_then_priority_then_wait() {
        let excluded = vec![
            handback(item(1, "old, no priority", None, "2026-11-01T00:00:00Z")),
            handback(item(2, "priority 0, new", Some(0), "2026-12-25T00:00:00Z")),
            handback(item(3, "priority 4", Some(4), "2026-12-01T00:00:00Z")),
            handback(item(4, "blocks two", Some(3), "2026-12-24T00:00:00Z")),
            blocked(item(5, "blocked", Some(1), "2026-12-01T00:00:00Z"), &[4]),
            blocked(
                item(6, "blocked too", Some(1), "2026-12-01T00:00:00Z"),
                &[4],
            ),
        ];
        let decision = compose(
            at(NOW),
            DEFAULT_LABEL,
            vec![input("a", true, Ok(read(vec![], excluded)))],
        );
        let order: Vec<i64> = decision.rows.iter().map(|r| r.number).collect();
        assert_eq!(order, [4, 2, 3, 1]);
        assert_eq!(
            decision.rows[0].why,
            "First because it blocks 2 open items."
        );
        assert_eq!(
            decision.rows[3].why,
            "No priority set; ranked after every item with one, then by how long it has waited."
        );
        let html = decision.to_html();
        assert!(
            html.contains("First because it blocks 2 open items."),
            "{html}"
        );
    }

    #[test]
    fn a_labeled_item_comes_first_under_its_own_heading_and_once() {
        let excluded = vec![
            handback(item(
                1,
                "older, higher priority hand-back",
                Some(0),
                "2026-10-01T00:00:00Z",
            )),
            handback(item(
                2,
                "both labeled and handed back",
                Some(2),
                "2026-12-20T00:00:00Z",
            )),
        ];
        let labeled = vec![
            item(3, "labeled", Some(3), "2026-12-25T00:00:00Z"),
            item(
                2,
                "both labeled and handed back",
                Some(2),
                "2026-12-20T00:00:00Z",
            ),
        ];
        let decision = compose(
            at(NOW),
            DEFAULT_LABEL,
            vec![input("a", true, Ok(read(labeled, excluded)))],
        );
        let order: Vec<(Group, i64)> = decision.rows.iter().map(|r| (r.group, r.number)).collect();
        assert_eq!(
            order,
            [
                (Group::NeedsPerson, 2),
                (Group::NeedsPerson, 3),
                (Group::Review, 1)
            ]
        );
        let html = decision.to_html();
        let needs = html
            .find("<h2 id=\"decision-needs-person\">Needs a person</h2>")
            .unwrap();
        let review = html
            .find("<h2 id=\"decision-review\">Waiting for review</h2>")
            .unwrap();
        let labeled_at = html.find("#3: labeled").unwrap();
        let older = html.find("older, higher priority hand-back").unwrap();
        assert!(
            needs < labeled_at && labeled_at < review && review < older,
            "{html}"
        );
        assert_eq!(
            html.matches("both labeled and handed back").count(),
            1,
            "{html}"
        );
    }

    #[test]
    fn an_empty_group_is_left_out_when_the_other_has_rows() {
        let decision = compose(
            at(NOW),
            DEFAULT_LABEL,
            vec![input(
                "a",
                true,
                Ok(read(
                    vec![],
                    vec![handback(item(1, "x", None, "2026-12-20T00:00:00Z"))],
                )),
            )],
        );
        let html = decision.to_html();
        assert!(!html.contains("Needs a person"), "{html}");
        assert!(html.contains("Waiting for review"), "{html}");
    }

    #[test]
    fn a_title_with_markup_is_text() {
        let decision = compose(
            at(NOW),
            DEFAULT_LABEL,
            vec![input(
                "a",
                true,
                Ok(read(
                    vec![item(
                        1,
                        "<script>alert(1)</script><b>bold</b>",
                        None,
                        "2026-12-20T00:00:00Z",
                    )],
                    vec![],
                )),
            )],
        );
        let html = decision.to_html();
        assert!(!html.contains("<script>"), "{html}");
        assert!(!html.contains("<b>"), "{html}");
        assert!(
            html.contains("&lt;script&gt;alert(1)&lt;/script&gt;&lt;b&gt;bold&lt;/b&gt;"),
            "{html}"
        );
    }

    #[test]
    fn a_hand_back_waits_since_its_awaiting_at() {
        let mut r = read(
            vec![],
            vec![handback(item(7, "x", None, "2026-12-01T00:00:00Z"))],
        );
        r.awaiting_at
            .insert(7, "2026-12-24T12:00:00.000Z".to_string());
        let decision = compose(at(NOW), DEFAULT_LABEL, vec![input("a", true, Ok(r))]);
        assert_eq!(decision.rows[0].since, at("2026-12-24T12:00:00Z"));
        let html = decision.to_html();
        assert!(
            html.contains("waiting since <time datetime=\"2026-12-24T12:00:00Z\">Dec 24, 12:00 UTC</time> (2 days)"),
            "{html}"
        );
    }
}
