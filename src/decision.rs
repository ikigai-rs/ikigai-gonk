//! **Waiting for your decision** (ledger [#5268](http://localhost:1062/l/default/item/5268),
//! the first build step of the design in `docs/design/decision-page.md`): one page that lists,
//! across every ledger the reader may read, the questions a claim's holder asked a person
//! (ledger [#5265](http://localhost:1062/l/default/item/5265)), the items labeled
//! `needs-person` and the hand-backs awaiting their dispatcher that the reader may decide.
//!
//! ```text
//! /decision       urn:iki:gonk:page:decision          Source  the page, or the same rows as JSON (as=application/json)
//!                 urn:iki:gonk:decision               Source  the rows and parts as JSON, from the same function
//! /decision/rows  urn:iki:gonk:fragment:decision      Source  the page's body without the frame, which web/gonk.js swaps
//! /rev/decision   urn:iki:gonk:fragment:rev:decision  Source  the page's change token: asks the store nothing
//! ```
//!
//! # The map, as built
//!
//! - **No state of its own.** Every row is composed on each request from these reads per
//!   readable ledger, each under the READER's capability, one ledger after another:
//!   `items labels={label} status=open`, every page of it (`items` answers at most 500 at once,
//!   so it is read again from `offset=` until its `total` is reached); `next excluded=all` (the
//!   hand-backs, and every open item, which is what a row's `blocks` links are counted
//!   against); one SELECT of `ledger:awaitingAt` (when each hand-back began waiting, which
//!   the JSON face does not carry); and, only for a ledger the reader may decide,
//!   `items awaiting=person status=open` with comments, every page of it the same way (ledger
//!   #5265). A ledger whose questions were not asked for holds [`Input::questions`] `None`: not
//!   a read, so it counts neither as one that succeeded nor as one that failed.
//! - **The ledgers are `readable_ledgers`**, the set the header and the Dashboard use. A ledger
//!   the grant cannot read is never asked for, never named and never counted.
//! - **A row is shown only to a reader who may decide it:** one holding `close:{ledger}` or
//!   `write:{ledger}` (`write` covers `close`). That rule holds for both kinds, as the accepted
//!   design's first correction set it for questions.
//! - **Questions are the first rows under "Needs a person"** (ledger #5265): one row per
//!   question whose `state` is `waiting`, saying who asks (the question's `holder`, which the
//!   ledger wrote from the claim), since when (`awaiting_at`), and the question's text, escaped,
//!   and linking to the item's page, where the answer form is. This page gains no way to act. A
//!   question counts as blocking one item: the claimed one it holds up.
//! - **Two groups** (the design's second correction): "Needs a person" (the labeled items), then
//!   "Waiting for review" (the hand-backs). An item that is both is listed once, in the first.
//!   Inside each group: blocks more open items of its own ledger first, then priority (unset
//!   after 4), then the earliest date (handed back, or filed when that is not recorded), then
//!   ledger name and number.
//! - **Each ledger is a part**, `read`, `partly read` or `not read`, with a clause for each
//!   gap: a read that failed (in one of [`Failure`]'s classes), items the answer said match but
//!   that could not be listed, items nothing could read. The page then says one of four things
//!   ([`Decision::summary`]), and never "Nothing waits" when any part has a gap.
//! - **It counts and ranks work, never people.** Nothing is counted or ranked per person. The
//!   one name read into a row is a question's holder, because "who asks" is part of the
//!   question; it never orders a row.
//! - **The review Queue is one more part, and one row** (ledger
//!   [#5269](http://localhost:1062/l/default/item/5269), the design's decision D4), only for a
//!   reader the header offers the Queue to (`queue::offers_queue`: it may read a repository and
//!   decide findings). For anyone else it leaves no trace, not even a part. The row is the
//!   badge's counts, under "Waiting for review", ranked as priority 0 while a finding of the
//!   contract's most serious severity is pending, 1 for the next, and 2 otherwise. Its part is
//!   `counting` while the badge has not counted a root yet ("still counting"), which is a gap:
//!   the all-clear is never said over it.
//! - **It updates itself without moving the reader.** `/rev/decision` joins `/rev/ledgers`'s
//!   tokens, each ledger's grant to decide, and the Queue's root epochs, all from memory.
//!   `web/gonk.js` polls it and swaps `/decision/rows` in only at the top of the page with focus
//!   outside the list; otherwise the change is held and announced.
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
use crate::web::{
    arg, fetch, html, menu_order, nav_on_decision, readable_ledgers, request, with, Web, HTML,
};

/// The page's path.
pub const PAGE_PATH: &str = "/decision";

/// The plural a person types (ledger #5283). It redirects to [`PAGE_PATH`] and names nothing.
pub const PLURAL_PATH: &str = "/decisions";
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
/// The page's body without the frame (ledger #5269).
pub const ROWS_IRI: &str = "urn:iki:gonk:fragment:decision";
/// Where [`ROWS_IRI`] is served.
pub const ROWS_PATH: &str = "/decision/rows";
/// The page's change token (ledger #5269).
pub const REV_IRI: &str = "urn:iki:gonk:fragment:rev:decision";
/// Where [`REV_IRI`] is served.
pub const REV_PATH: &str = "/rev/decision";
/// The Queue's part, as the JSON names it.
pub const QUEUE_PART: &str = "urn:iki:gonk:decision:part:source:queue";
/// Where the Queue is.
const QUEUE_HREF: &str = "/queue";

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

/// Which date a row is ranked by, and what that date is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Since {
    /// A labeled item: when it was filed. When the label was added is not recorded.
    Filed,
    /// A hand-back: when it was handed back (`ledger:awaitingAt`).
    Awaiting,
    /// A hand-back whose `ledger:awaitingAt` is missing: when it was filed, which no comment
    /// moves. It is never shown as the start of a wait.
    FiledHandbackUnrecorded,
    /// The Queue's row when none of its findings carries a readable date: it ranks after every
    /// dated row of its priority and blocking, and says so.
    Undated,
    /// The Queue's row: when its oldest pending finding was found (`created`).
    OldestFinding,
    /// A question: when its item began waiting on a person (`awaiting_at`), or, when that is
    /// not recorded, when the question was written.
    Asked,
}

impl Since {
    fn key(self) -> &'static str {
        match self {
            Since::Filed => "filed",
            Since::Awaiting => "awaiting",
            Since::FiledHandbackUnrecorded => "filed-handback-unrecorded",
            Since::Undated => "undated",
            Since::OldestFinding => "oldest-finding",
            Since::Asked => "asked",
        }
    }

    /// The event the date records, said of `who` ("it", "the row above", "the next row").
    fn event(self, who: &str) -> String {
        match self {
            Since::Awaiting => format!("{who} was handed back"),
            Since::Filed | Since::FiledHandbackUnrecorded => format!("{who} was filed"),
            Since::Undated => format!("{who} was listed"),
            Since::Asked => format!("{who} was asked"),
            Since::OldestFinding if who == "it" => "its oldest finding was found".to_string(),
            Since::OldestFinding => format!("{who}'s oldest finding was found"),
        }
    }
}

/// One thing waiting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub group: Group,
    /// The item's ledger; `None` for the Queue's row.
    pub ledger: Option<Ledger>,
    pub number: i64,
    pub display: String,
    pub iri: String,
    pub title: String,
    pub priority: Option<i64>,
    /// How many open items of its own ledger it blocks, by its own `blocks` links; `None` when
    /// its ledger's open items could not be read.
    pub blocks: Option<usize>,
    /// The date it is ranked by; [`Row::since_is`] says which.
    pub since: DateTime<Utc>,
    pub since_is: Since,
    /// Whether it is also handed back (a labeled item that is both is listed once).
    pub handed_back: bool,
    /// Why it is where it is, in words. Set by [`compose`].
    pub why: String,
    /// The Queue's counts, on the Queue's row only.
    pub queue: Option<QueueRow>,
    /// A question waiting on a person (ledger #5265), on a question's row only.
    pub question: Option<QuestionRow>,
}

/// What a question's row says: who asks and what. The text is the ledger's data, escaped
/// wherever it is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionRow {
    /// The question comment's IRI.
    pub iri: String,
    /// The claim's holder that asked.
    pub holder: String,
    /// The question's text.
    pub text: String,
}

/// What the Queue's row says: how many findings the Queue asks about, and how many of them
/// carry each of the contract's two most serious severity words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueRow {
    pub findings: usize,
    /// The contract's words, most serious first, each with its count.
    pub ranks: Vec<(String, usize)>,
    /// Of the findings, how many carry no readable date, so take no part in its date.
    pub undated: usize,
}

/// The Queue's input to [`compose`]: the badge's counts from the roots that are ready, and how
/// many are not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueueInput {
    /// Findings the Queue asks about (serious or unrated, not hidden by a verdict), in the
    /// roots that were read.
    pub findings: usize,
    /// The contract's two most serious severity words, each with its count.
    pub ranks: Vec<(String, usize)>,
    /// When the oldest of those findings was found, of those that say so readably.
    pub oldest: Option<DateTime<Utc>>,
    /// Of the findings, how many carry no readable date.
    pub undated: usize,
    /// The roots the reader may read.
    pub roots: usize,
    /// Of them, how many could not be read.
    pub refused: usize,
    /// Of them, how many are still being counted: their first read is running.
    pub counting: usize,
    /// Of them, how many were counted once and could not be read again: their last count is
    /// in `findings`, and it is old.
    pub stale: usize,
}

impl QueueRow {
    /// D4: 0 while a finding of the most serious word waits, 1 for the next word, else 2.
    fn priority(&self) -> i64 {
        self.ranks
            .iter()
            .position(|(_, n)| *n > 0)
            .map_or(2, |at| at as i64)
    }
}

impl Row {
    fn ledger_name(&self) -> &str {
        self.ledger.as_ref().map_or("", Ledger::name)
    }

    fn href(&self) -> String {
        if self.queue.is_some() {
            return QUEUE_HREF.to_string();
        }
        format!(
            "/l/{}/item/{}",
            url_segment(self.ledger_name()),
            self.number
        )
    }

    fn key(&self) -> String {
        if self.queue.is_some() {
            return format!("{}:queue", self.group.key());
        }
        if let Some(question) = &self.question {
            return format!("{}:question:{}", self.group.key(), question.iri);
        }
        format!(
            "{}:{}:{}",
            self.group.key(),
            self.iri,
            self.since
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        )
    }
}

/// Why a read did not answer, in a class a person can act on. The store's own words stay out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The reader's grant does not reach the graph.
    Refused,
    /// The read ran past the reader's time budget.
    TimeBudget,
    /// The answer was larger than the store gives at once.
    TooLarge,
    /// The store is unavailable for now.
    Unavailable,
    /// The ledger refused to rank its open items: its `blocks` links form a cycle.
    Cycle,
    /// Anything else.
    Failed,
}

impl Failure {
    /// The class of `error`.
    pub fn of(error: &Error) -> Failure {
        match error {
            Error::Denied(_) => Failure::Refused,
            error if crate::dashboard::past_time_budget(error) => Failure::TimeBudget,
            Error::Timeout(_) => Failure::TimeBudget,
            Error::OverBudget { .. } => Failure::TooLarge,
            Error::Unavailable(_) | Error::RetryAfter { .. } => Failure::Unavailable,
            // ⚠ By the ledger's words, as `dashboard::from_the_counts` goes: a cycle is
            // `Endpoint`, which the store's internal failures are too.
            Error::Endpoint(reason)
                if reason.contains("graph has a cycle")
                    || reason.contains("because of a cycle") =>
            {
                Failure::Cycle
            }
            _ => Failure::Failed,
        }
    }

    /// Why, in words for a person.
    pub fn sentence(self) -> &'static str {
        match self {
            Failure::Refused => "the store refused the read: your grant does not reach it",
            Failure::TimeBudget => {
                "the read took longer than your time budget (an operator can raise it with a \
                 urn:cap:store:budget:<ms> grant)"
            }
            Failure::TooLarge => "the answer was larger than the store will give at once",
            Failure::Unavailable => "the store is unavailable right now; try again shortly",
            Failure::Cycle => {
                "its blocks links form a cycle, so the ledger refused to rank its open items \
                 (its own page names the cycle)"
            }
            Failure::Failed => "this server failed while reading it",
        }
    }
}

/// The items labeled [`Settings::label`], every page read.
#[derive(Debug, Clone, Default)]
pub struct Labeled {
    /// The items, each once.
    pub items: Vec<Value>,
    /// How many items the ledger says match (`total`).
    pub total: usize,
    /// How many items of the ledger nothing could read (`unreadable`).
    pub unreadable: usize,
}

/// The hand-backs' reads.
#[derive(Debug, Clone, Default)]
pub struct Handbacks {
    /// `next excluded=all as=application/json`: every open item it does not offer, and why.
    pub next: Value,
    /// Each handed-back item's `ledger:awaitingAt`, by number.
    pub awaiting_at: BTreeMap<i64, String>,
}

/// One ledger's outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// The ledger; `None` for the review Queue's part.
    pub ledger: Option<Ledger>,
    /// The Queue's part only: its counts are not ready yet.
    pub counting: bool,
    /// Whether anything of it was read.
    pub read_any: bool,
    /// What was not read, each a clause; empty when the ledger was read in full.
    pub gaps: Vec<String>,
}

impl Part {
    fn complete(&self) -> bool {
        self.gaps.is_empty()
    }

    fn outcome(&self) -> &'static str {
        if self.counting {
            "counting"
        } else if self.complete() {
            "read"
        } else if self.read_any {
            "partly read"
        } else {
            "not read"
        }
    }
}

/// The page's content, as the HTML and the JSON both draw it.
#[derive(Debug, Clone)]
pub struct Decision {
    pub as_of: DateTime<Utc>,
    pub label: String,
    /// Whether the reader is signed in (holds a principal).
    pub signed_in: bool,
    pub parts: Vec<Part>,
    pub rows: Vec<Row>,
    /// Whether the request came from a page that is not this server's own, which drops the
    /// session's unproven scopes (`admit::FOREIGN_PAGE`): the page cannot tell what waits.
    pub foreign: bool,
}

/// The sentence a part says while its counts are not ready.
pub const STILL_COUNTING: &str = "still counting";

/// One readable ledger's input to [`compose`].
pub struct Input {
    pub ledger: Ledger,
    /// Whether the reader holds `close:{ledger}` or `write:{ledger}`.
    pub may_decide: bool,
    pub labeled: std::result::Result<Labeled, Failure>,
    pub handbacks: std::result::Result<Handbacks, Failure>,
    /// `items awaiting=person status=open`, with their comments, every page read (ledger
    /// #5265): each item a holder asked about. `None` when it was not asked: it is read only
    /// for a ledger the reader may decide, and a read never made is neither a success nor a
    /// failure, so it counts toward neither [`Part::read_any`] nor a merged failure.
    pub questions: Option<std::result::Result<Labeled, Failure>>,
}

/// Whether `capability` may decide what waits in `ledger`: it holds `close:{ledger}` or
/// `write:{ledger}`, or would with a proof of possession.
///
/// ★ The page OFFERS a link to where the decision is made, so it asks [`crate::admit::offers`],
/// as the header does before it offers the Queue (ledger #5269). A browser's navigation carries
/// no proof (ledger #4543), so its session's close and write scopes reach the page only as
/// `admit::UNPROVEN_PREFIX` markers; asking `allows` showed a signed-in person no row at all.
/// The close itself is still a signed act on the item's page.
pub fn may_decide(capability: &Capability, ledger: &Ledger) -> bool {
    crate::admit::offers(capability, &ledger.cap_close())
        || crate::admit::offers(capability, &ledger.cap_write())
}

fn instant(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text.trim())
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

fn items_words(n: usize) -> String {
    if n == 1 {
        "1 item".to_string()
    } else {
        format!("{n} items")
    }
}

/// How many of `open`'s items `item` blocks, by its own outbound `blocks` links to its own
/// ledger. `next` excludes every open item an open item blocks, whatever else it says of it
/// (claimed, deferred, handed back), so `open` holds them all.
fn blocked_by_links(item: &Value, open: &BTreeSet<i64>) -> usize {
    item["links"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|link| link["type"].as_str() == Some("blocks"))
        .filter(|link| link["target"]["ledger"].is_null())
        .filter_map(|link| link["target"]["number"].as_i64())
        .filter(|n| open.contains(n))
        .count()
}

/// One ledger's rows, before any ordering, and its part.
fn ledger_rows(label: &str, input: &Input) -> (Vec<Row>, Part) {
    let ledger = &input.ledger;
    let mut gaps = Vec::new();
    let open: Option<BTreeSet<i64>> = input.handbacks.as_ref().ok().map(|h| {
        h.next["excluded"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e["item"]["number"].as_i64())
            .collect()
    });
    let row = |group: Group, item: &Value, since: Option<(&str, Since)>| -> Option<Row> {
        let number = item["number"].as_i64()?;
        let (since, since_is) = match since {
            Some((text, is)) => (instant(text)?, is),
            None => (item["created"].as_str().and_then(instant)?, Since::Filed),
        };
        Some(Row {
            group,
            ledger: Some(ledger.clone()),
            number,
            display: item["display"]
                .as_str()
                .map_or_else(|| format!("{}#{number}", ledger.name()), str::to_string),
            iri: item["iri"].as_str().unwrap_or_default().to_string(),
            title: item["title"].as_str().unwrap_or_default().to_string(),
            priority: item["priority"].as_i64(),
            blocks: open.as_ref().map(|open| blocked_by_links(item, open)),
            since,
            since_is,
            handed_back: false,
            why: String::new(),
            queue: None,
            question: None,
        })
    };
    let mut handed_back: BTreeMap<i64, &Value> = BTreeMap::new();
    if let Ok(h) = &input.handbacks {
        for excluded in h.next["excluded"].as_array().into_iter().flatten() {
            if excluded["why"].as_str() == Some("awaiting-dispatcher") {
                if let Some(n) = excluded["item"]["number"].as_i64() {
                    handed_back.insert(n, &excluded["item"]);
                }
            }
        }
    }
    let mut rows = Vec::new();
    let mut listed = BTreeSet::new();
    let all_same = matches!(
        (&input.labeled, &input.handbacks, &input.questions),
        (Err(a), Err(b), Some(Err(c))) if a == b && b == c
    );
    match &input.questions {
        None => {}
        Some(Err(_)) if all_same => {}
        Some(Err(failure)) => gaps.push(format!(
            "its questions could not be read: {}",
            failure.sentence()
        )),
        Some(Ok(asked)) => {
            let mut skipped = 0;
            for item in &asked.items {
                if item["status"].as_str().is_some_and(|s| s != "open") {
                    continue;
                }
                for comment in item["comments"].as_array().into_iter().flatten() {
                    // Only a waiting question gets a row; the item's page says the others.
                    if comment["kind"].as_str() != Some("question")
                        || comment["state"].as_str() != Some("waiting")
                    {
                        continue;
                    }
                    let since = item["awaiting_at"]
                        .as_str()
                        .or_else(|| comment["time"].as_str());
                    match row(Group::NeedsPerson, item, since.map(|t| (t, Since::Asked))) {
                        Some(mut row) => {
                            // A question blocks one item: the claimed one it holds up.
                            row.blocks = Some(1);
                            row.question = Some(QuestionRow {
                                iri: comment["id"].as_str().unwrap_or_default().to_string(),
                                holder: comment["holder"]
                                    .as_str()
                                    .unwrap_or("its holder")
                                    .to_string(),
                                text: comment["text"].as_str().unwrap_or_default().to_string(),
                            });
                            rows.push(row);
                        }
                        None => skipped += 1,
                    }
                }
            }
            let missing = asked.total.saturating_sub(asked.items.len()) + skipped;
            if missing > 0 {
                gaps.push(format!(
                    "{} waiting on a person could not be listed",
                    items_words(missing)
                ));
            }
            if asked.unreadable > 0 && !matches!(&input.labeled, Ok(l) if l.unreadable > 0) {
                gaps.push(format!(
                    "{} in it could not be read at all, so rows may be missing",
                    items_words(asked.unreadable)
                ));
            }
        }
    }
    match (&input.labeled, &input.handbacks) {
        (Err(a), Err(b)) if a == b => gaps.push(a.sentence().to_string()),
        (labeled, handbacks) => {
            if let Err(failure) = labeled {
                gaps.push(format!(
                    "its items labeled {label} could not be read: {}",
                    failure.sentence()
                ));
            }
            if let Err(failure) = handbacks {
                gaps.push(format!(
                    "its hand-backs could not be read: {}",
                    failure.sentence()
                ));
            }
        }
    }
    if let Ok(labeled) = &input.labeled {
        let mut skipped = 0;
        for item in &labeled.items {
            if item["status"].as_str().is_some_and(|s| s != "open") {
                continue;
            }
            match row(Group::NeedsPerson, item, None) {
                Some(mut row) => {
                    row.handed_back = handed_back.contains_key(&row.number);
                    listed.insert(row.number);
                    rows.push(row);
                }
                None => skipped += 1,
            }
        }
        let missing = labeled.total.saturating_sub(labeled.items.len()) + skipped;
        if missing > 0 {
            gaps.push(format!(
                "{} labeled {label} could not be listed",
                items_words(missing)
            ));
        }
        if labeled.unreadable > 0 {
            gaps.push(format!(
                "{} in it could not be read at all, so rows may be missing",
                items_words(labeled.unreadable)
            ));
        }
    }
    if let Ok(h) = &input.handbacks {
        let mut skipped = 0;
        for (number, item) in &handed_back {
            if listed.contains(number) {
                continue;
            }
            let since = match h.awaiting_at.get(number) {
                Some(at) => (at.as_str(), Since::Awaiting),
                None => (
                    item["created"].as_str().unwrap_or_default(),
                    Since::FiledHandbackUnrecorded,
                ),
            };
            match row(Group::Review, item, Some(since)) {
                Some(mut row) => {
                    row.handed_back = true;
                    rows.push(row);
                }
                None => skipped += 1,
            }
        }
        if skipped > 0 {
            gaps.push(format!(
                "{} handed back could not be listed",
                items_words(skipped)
            ));
        }
    }
    let part = Part {
        ledger: Some(ledger.clone()),
        counting: false,
        read_any: input.labeled.is_ok()
            || input.handbacks.is_ok()
            || matches!(input.questions, Some(Ok(_))),
        gaps,
    };
    (rows, part)
}

fn rank(
    row: &Row,
) -> (
    std::cmp::Reverse<usize>,
    i64,
    bool,
    DateTime<Utc>,
    String,
    i64,
) {
    (
        std::cmp::Reverse(row.blocks.unwrap_or(0)),
        row.priority.unwrap_or(5),
        row.since_is == Since::Undated,
        row.since,
        row.ledger_name().to_string(),
        row.number,
    )
}

/// That `n` of the Queue's findings were left out of its date.
fn undated_words(n: usize) -> String {
    if n == 1 {
        "1 of the Queue's findings carries no readable date, so it was not compared.".to_string()
    } else {
        format!("{n} of the Queue's findings carry no readable date, so they were not compared.")
    }
}

fn open_items(n: usize) -> String {
    if n == 1 {
        "1 open item".to_string()
    } else {
        format!("{n} open items")
    }
}

/// The line that says why `rows[at]` is where it is: from the first fact that sets it apart from
/// the row before it (the row after it, for the first). Each line says only what was compared.
fn why(rows: &[Row], at: usize) -> String {
    let row = &rows[at];
    // A question holds up its own claimed item; it blocks no other one (ledger #5265).
    if row.question.is_some() {
        return "Questions come first. It holds up its claimed item, whose holder keeps the claim \
                and waits for an answer; it does not block another item."
            .to_string();
    }
    let other = if at == 0 {
        rows.get(1)
    } else {
        rows.get(at - 1)
    };
    let Some(other) = other else {
        return match row.blocks {
            Some(n) if n > 0 => format!("The only row in this group. It blocks {}.", open_items(n)),
            _ => "The only row in this group.".to_string(),
        };
    };
    let first = at == 0;
    let (mine, theirs) = (row.blocks.unwrap_or(0), other.blocks.unwrap_or(0));
    if mine != theirs {
        return if first {
            format!("First because it blocks {}.", open_items(mine))
        } else if row.blocks.is_none() {
            "What it blocks is not known, because its ledger's open items could not be read, so \
             it comes after the rows that block open work."
                .to_string()
        } else if mine == 0 && row.queue.is_some() {
            // The Queue has no ledger: its findings block no item.
            "The review Queue's findings block no open item, so it comes after the rows that do."
                .to_string()
        } else if mine == 0 {
            "Blocks no open item in its ledger, so it comes after the rows that do.".to_string()
        } else {
            format!(
                "Blocks {} in its ledger, fewer than the row above.",
                open_items(mine)
            )
        };
    }
    if row.priority != other.priority {
        return match (first, row.priority) {
            (true, Some(p)) => format!("First because it has priority {p}."),
            (true, None) => "First: no row near it has a priority set.".to_string(),
            (false, Some(p)) => format!("Priority {p}, after the higher priority above."),
            (false, None) => {
                "No priority set, so it comes after rows that block as much and have one."
                    .to_string()
            }
        };
    }
    // The Queue's count has no date, so it ranks after every dated row it ties with: it is only
    // ever below one, or first above none.
    let (undated, other_undated) = (
        row.since_is == Since::Undated,
        other.since_is == Since::Undated,
    );
    if undated && !other_undated {
        let same = match row.priority {
            Some(p) => format!("Priority {p}, as the row above"),
            None => "No priority set, as the row above".to_string(),
        };
        return format!("{same}; the Queue's count has no date, so it comes after the dated rows.");
    }
    if first && other_undated && !undated {
        return "First because it has a date and the Queue's count next to it has none."
            .to_string();
    }
    if row.since != other.since {
        let same = match row.priority {
            Some(p) => format!("Priority {p}, as the row above"),
            None => "No priority set, as the row above".to_string(),
        };
        let line = if first {
            // Only the next row was compared: one further down, with a lower priority, may be older.
            format!(
                "First because {} before {}.",
                row.since_is.event("it"),
                other.since_is.event("the next row")
            )
        } else {
            format!(
                "{same}; {} after {}.",
                row.since_is.event("it"),
                other.since_is.event("the row above")
            )
        };
        // A Queue finding with no readable date took no part in the comparison: said, not hidden.
        return match (&row.queue, &other.queue) {
            (Some(q), _) | (_, Some(q)) if q.undated > 0 => {
                format!("{line} {}", undated_words(q.undated))
            }
            _ => line,
        };
    }
    "Nothing else sets it apart, so it is ordered by ledger name and number.".to_string()
}

/// The page's content from each readable ledger's reads: the pure half, which the tests drive.
pub fn compose(as_of: DateTime<Utc>, label: &str, signed_in: bool, inputs: Vec<Input>) -> Decision {
    compose_with_queue(as_of, label, signed_in, inputs, None)
}

/// The Queue's row (when anything waits in it) and its part.
fn queue_row(input: &QueueInput, as_of: DateTime<Utc>) -> (Option<Row>, Part) {
    let mut part = Part {
        ledger: None,
        counting: false,
        read_any: true,
        gaps: Vec::new(),
    };
    let QueueInput {
        findings,
        roots,
        refused,
        counting,
        stale,
        ..
    } = *input;
    if counting > 0 && counting == roots {
        part.counting = true;
        part.read_any = false;
        part.gaps.push(STILL_COUNTING.to_string());
        return (None, part);
    }
    part.read_any = refused + counting < roots;
    if counting > 0 {
        // Counts, never names: which repositories is the Queue's to say.
        part.gaps.push(format!(
            "{STILL_COUNTING} the findings of {counting} of its {roots} repositories"
        ));
    }
    if refused > 0 {
        part.gaps.push(if refused == roots {
            "its findings could not be read".to_string()
        } else {
            format!("the findings of {refused} of its {roots} repositories could not be read")
        });
    }
    if stale > 0 {
        // ★ The row still counts them, from their last count: the gap says that count is old,
        // so a count of zero is never an all-clear.
        part.gaps.push(format!(
            "the findings of {stale} of its {roots} repositories could not be read again, so \
             their last count is shown"
        ));
    }
    if findings == 0 {
        return (None, part);
    }
    let queue = QueueRow {
        findings,
        ranks: input.ranks.clone(),
        undated: input.undated,
    };
    let row = Row {
        group: Group::Review,
        ledger: None,
        number: 0,
        display: "the review Queue".to_string(),
        iri: QUEUE_PART.to_string(),
        title: String::new(),
        priority: Some(queue.priority()),
        blocks: Some(0),
        since: input.oldest.unwrap_or(as_of),
        since_is: if input.oldest.is_some() {
            Since::OldestFinding
        } else {
            Since::Undated
        },
        handed_back: false,
        why: String::new(),
        queue: Some(queue),
        question: None,
    };
    (Some(row), part)
}

/// [`compose`], with the review Queue's part when the reader may open the Queue.
pub fn compose_with_queue(
    as_of: DateTime<Utc>,
    label: &str,
    signed_in: bool,
    inputs: Vec<Input>,
    queue: Option<QueueInput>,
) -> Decision {
    let mut parts = Vec::new();
    let mut rows = Vec::new();
    for input in &inputs {
        let (found, part) = ledger_rows(label, input);
        if input.may_decide {
            rows.extend(found);
        }
        parts.push(part);
    }
    if let Some(queue) = &queue {
        let (row, part) = queue_row(queue, as_of);
        rows.extend(row);
        parts.push(part);
    }
    // Questions are the first rows under "Needs a person" (ledger #5265).
    rows.sort_by(|a, b| {
        a.group
            .cmp(&b.group)
            .then_with(|| b.question.is_some().cmp(&a.question.is_some()))
            .then_with(|| rank(a).cmp(&rank(b)))
    });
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
        signed_in,
        parts,
        rows: ordered,
        foreign: false,
    }
}

async fn json_of(inv: &Invocation<'_>, read: ikigai_core::Request) -> Result<Value> {
    serde_json::from_slice(&fetch(inv, read).await?)
        .map_err(|e| Error::Endpoint(format!("an answer that is not JSON: {e}")))
}

/// At most this many pages of labeled items (500 each) are read; past it, the rest are counted
/// as not listed.
const MAX_PAGES: usize = 200;

/// Every page of an `items` read: `items` answers at most 500 at once, so it is read again from
/// `offset=` until its `total` is reached (or [`MAX_PAGES`] pages). `page` reads one page at the
/// offset it is given. Each item is kept once, by number; `total` is what the last answer said
/// matches, so a short answer shows as `total` above `items.len()`.
async fn read_pages<F, Fut>(mut page: F) -> Result<Labeled>
where
    F: FnMut(usize) -> Fut,
    Fut: std::future::Future<Output = Result<Value>>,
{
    let mut out = Labeled::default();
    let mut seen = BTreeSet::new();
    let mut offset = 0usize;
    for _ in 0..MAX_PAGES {
        let answer = page(offset).await?;
        let items = answer["items"].as_array().cloned().unwrap_or_default();
        out.unreadable = answer["unreadable"].as_array().map_or(0, Vec::len);
        out.total = answer["total"]
            .as_u64()
            .map_or(offset + items.len(), |t| t as usize);
        if items.is_empty() {
            break;
        }
        offset += items.len();
        for item in items {
            if let Some(n) = item["number"].as_i64() {
                if seen.insert(n) {
                    out.items.push(item);
                }
            }
        }
        if offset >= out.total {
            break;
        }
    }
    Ok(out)
}

/// One page of `items` under `filter`, from `offset`.
async fn items_page(
    inv: &Invocation<'_>,
    ledger: &Ledger,
    filter: &[(&str, &str)],
    offset: usize,
) -> Result<Value> {
    let mut read = request(Verb::Source, &format!("{}items", ledger.prefix()))?;
    let offset = offset.to_string();
    for (name, value) in filter.iter().copied().chain([
        ("status", "open"),
        ("limit", "0"),
        ("offset", offset.as_str()),
        ("as", JSON),
        ("omit", "body"),
    ]) {
        read = with(read, name, value);
    }
    json_of(inv, read).await
}

/// The labeled items, every page of them.
async fn read_labeled(inv: &Invocation<'_>, ledger: &Ledger, label: &str) -> Result<Labeled> {
    let filter = [("labels", label), ("comments", "none")];
    read_pages(|offset| items_page(inv, ledger, &filter, offset)).await
}

/// The items whose holder asked a person (`items awaiting=person`), with their comments, so
/// each waiting question is its own row (ledger #5265), every page of them.
async fn read_questions(inv: &Invocation<'_>, ledger: &Ledger) -> Result<Labeled> {
    let filter = [("awaiting", "person")];
    read_pages(|offset| items_page(inv, ledger, &filter, offset)).await
}

/// `next excluded=all`, and each hand-back's `ledger:awaitingAt`.
async fn read_handbacks(inv: &Invocation<'_>, ledger: &Ledger) -> Result<Handbacks> {
    let prefix = ledger.prefix();
    let mut next = request(Verb::Source, &format!("{prefix}next"))?;
    for (name, value) in [
        ("excluded", "all"),
        ("limit", "1"),
        ("as", JSON),
        ("omit", "body"),
        ("comments", "none"),
    ] {
        next = with(next, name, value);
    }
    let next = json_of(inv, next).await?;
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
    Ok(Handbacks { next, awaiting_at })
}

/// Read every ledger `inv`'s capability may read, one after another, and the Queue's counts
/// when the reader may open the Queue, and compose.
pub async fn gather(web: &Web, inv: &Invocation<'_>) -> Decision {
    let ledgers = readable_ledgers(web, inv.capability);
    let label = &web.decision.label;
    let mut inputs = Vec::new();
    for ledger in menu_order(&ledgers) {
        let labeled = read_labeled(inv, ledger, label)
            .await
            .map_err(|e| Failure::of(&e));
        let handbacks = read_handbacks(inv, ledger)
            .await
            .map_err(|e| Failure::of(&e));
        let may = may_decide(inv.capability, ledger);
        // A reader who may not answer never has the questions read for it.
        let questions = if may {
            Some(
                read_questions(inv, ledger)
                    .await
                    .map_err(|e| Failure::of(&e)),
            )
        } else {
            None
        };
        inputs.push(Input {
            ledger: ledger.clone(),
            may_decide: may,
            labeled,
            handbacks,
            questions,
        });
    }
    let queue = if crate::queue::offers_queue(web, inv.capability) {
        Some(crate::queue::decision_input(web, inv).await)
    } else {
        None
    };
    let mut decision = compose_with_queue(
        Utc::now(),
        label,
        inv.capability.principal().is_some(),
        inputs,
        queue,
    );
    decision.foreign = scopes_dropped(inv.capability);
    decision
}

/// Whether this request's capability lost scopes the caller holds, rather than never holding
/// them: a navigation from a page that is not this server's own keeps only
/// `admit::FOREIGN_PAGE_KEEPS` and is marked `admit::FOREIGN_PAGE`, which drops the session's
/// unproven close and write markers. Such a page cannot tell what waits for the reader.
fn scopes_dropped(capability: &Capability) -> bool {
    capability
        .scopes()
        .is_some_and(|scopes| scopes.iter().any(|s| s == crate::admit::FOREIGN_PAGE))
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

/// The sentence when the reader may read no ledger, as `/l` says it.
pub const NO_LEDGER_SIGNED_OUT: &str =
    "There is no ledger you may read signed out. Sign in to read the ledgers.";
/// The same, signed in.
pub const NO_LEDGER_SIGNED_IN: &str =
    "There is no ledger you may read: your passkey's grant doesn't include any ledger.";
/// Every part read, nothing waits, signed in.
pub const NOTHING_WAITS: &str = "Nothing waits for your decision.";
/// The same, signed out (the design's section 10).
pub const NOTHING_WAITS_SIGNED_OUT: &str = "Nothing waits for your decision among the ledgers \
     you may read signed out. Sign in to see yours.";
/// Opened from another site's page, which keeps only part of the session's authority: never an
/// all-clear (ledger #5269).
pub const OPENED_FROM_ANOTHER_SITE: &str = "This page was opened from another site, so it \
     cannot tell what waits for you. Check again to see it.";

impl Decision {
    fn incomplete(&self) -> Vec<&Part> {
        self.parts.iter().filter(|p| !p.complete()).collect()
    }

    fn ledger_parts(&self) -> usize {
        self.parts.iter().filter(|p| p.ledger.is_some()).count()
    }

    fn has_queue(&self) -> bool {
        self.parts.iter().any(|p| p.ledger.is_none())
    }

    /// The summary sentence: one of the design's four (section 6), the signed-out all-clear
    /// (section 10), or that there is no ledger to read.
    pub fn summary(&self) -> String {
        if self.foreign {
            return OPENED_FROM_ANOTHER_SITE.to_string();
        }
        if self.parts.is_empty() {
            return if self.signed_in {
                NO_LEDGER_SIGNED_IN
            } else {
                NO_LEDGER_SIGNED_OUT
            }
            .to_string();
        }
        let incomplete = self.incomplete().len();
        if self.parts.iter().all(|p| !p.read_any) {
            "Nothing could be read, so this page cannot say whether anything waits for you."
                .to_string()
        } else if incomplete > 0 && self.rows.is_empty() {
            "Nothing was found waiting in the parts that could be read.".to_string()
        } else if incomplete > 0 {
            format!(
                "{}, from the parts that could be read.",
                things(self.rows.len())
            )
        } else if self.rows.is_empty() {
            if self.signed_in {
                NOTHING_WAITS
            } else {
                NOTHING_WAITS_SIGNED_OUT
            }
            .to_string()
        } else {
            format!("{}.", things(self.rows.len()))
        }
    }

    /// What was read, in words; `None` when there is no ledger to read.
    pub fn read_sentence(&self) -> Option<String> {
        let total = self.parts.len();
        if total == 0 {
            return None;
        }
        let incomplete = self.incomplete().len();
        let unread = self.parts.iter().filter(|p| !p.read_any).count();
        let as_of = clock(&self.as_of);
        if self.has_queue() {
            let what = match self.ledger_parts() {
                0 => "the review Queue".to_string(),
                n => format!("{} and the review Queue", ledgers_words(n)),
            };
            return Some(if incomplete == 0 {
                format!("Every part was read: {what}, as of {as_of}.")
            } else if unread == total {
                format!("None of the {total} parts could be read in full: {what}, as of {as_of}.")
            } else {
                format!(
                    "Read {} of the {total} parts in full: {what}, as of {as_of}.",
                    total - incomplete
                )
            });
        }
        Some(if incomplete == 0 {
            format!(
                "Every part was read: {}, as of {as_of}.",
                ledgers_words(total)
            )
        } else if unread == total && total == 1 {
            format!("The 1 ledger you may read could not be read, as of {as_of}.")
        } else if unread == total {
            format!("None of the {total} ledgers you may read could be read, as of {as_of}.")
        } else {
            format!(
                "Read {} of {} in full, as of {as_of}.",
                total - incomplete,
                ledgers_words(total)
            )
        })
    }

    /// A digest of what the list says, its times left out: the JSON face without `as_of` and
    /// the `read` sentence (which says "as of"). The HTML's "3 hours ago" is drawn from the
    /// same rows' dates, which are in it. Two pages with the same digest list the same thing.
    pub fn digest(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut said = self.to_json();
        if let Some(said) = said.as_object_mut() {
            said.remove("as_of");
            said.remove("read");
        }
        let hash = Sha256::digest(said.to_string().as_bytes());
        hash.iter().take(12).map(|b| format!("{b:02x}")).collect()
    }

    /// The JSON face.
    pub fn to_json(&self) -> Value {
        json!({
            "schema": SCHEMA,
            "as_of": self.as_of.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            "label": self.label,
            "summary": self.summary(),
            "opened_from_another_site": self.foreign,
            "read": self.read_sentence(),
            "ledgers": self.ledger_parts(),
            "parts": self.parts.iter().map(|part| {
                let mut out = match &part.ledger {
                    Some(ledger) => json!({
                        "part": format!("{DATA_IRI}:part:ledger:{}", ledger.name()),
                        "ledger": ledger.name(),
                        "outcome": part.outcome(),
                    }),
                    None => json!({
                        "part": QUEUE_PART,
                        "source": "queue",
                        "outcome": part.outcome(),
                    }),
                };
                if !part.complete() {
                    out["gaps"] = json!(part.gaps);
                }
                out
            }).collect::<Vec<_>>(),
            "rows": self.rows.iter().map(|row| if let Some(queue) = &row.queue { json!({
                "key": row.key(),
                "group": row.group.key(),
                "kind": "queue",
                "href": row.href(),
                "findings": queue.findings,
                "severities": queue.ranks.iter().map(|(word, n)| json!({"severity": word, "count": n})).collect::<Vec<_>>(),
                "priority": row.priority,
                "blocks": row.blocks,
                "since": (row.since_is == Since::OldestFinding)
                    .then(|| row.since.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
                "since_is": row.since_is.key(),
                "undated_findings": queue.undated,
                "why": row.why,
            }) } else { json!({
                "key": row.key(),
                "group": row.group.key(),
                "kind": if row.question.is_some() { "question" } else if row.group == Group::NeedsPerson { "label" } else { "hand-back" },
                "question": row.question.as_ref().map(|q| json!({"iri": q.iri, "holder": q.holder, "text": q.text})),
                "ledger": row.ledger_name(),
                "number": row.number,
                "display": row.display,
                "item": row.iri,
                "href": row.href(),
                "title": row.title,
                "priority": row.priority,
                "blocks": row.blocks,
                "since": row.since.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                "since_is": row.since_is.key(),
                "handed_back": row.handed_back,
                "why": row.why,
            }) }).collect::<Vec<_>>(),
        })
    }

    /// The page's body, which the frame's slot takes.
    pub fn to_html(&self) -> String {
        let mut out = String::from("<h1 id=\"decision-title\">Waiting for your decision</h1>");
        if self.foreign {
            out.push_str(&format!(
                "<p class=\"decision-summary\">This page was opened from another site, so it \
                 cannot tell what waits for you. <a href=\"{PAGE_PATH}\">Check again</a> to see \
                 it.</p>"
            ));
        } else {
            out.push_str(&format!(
                "<p class=\"decision-summary\">{}</p>",
                html_text(&self.summary())
            ));
        }
        if !self.rows.is_empty() {
            out.push_str(
                "<p class=\"note\">Most urgent first: what blocks other open work, then \
                 priority, then the earliest date. Each row links to the page where you \
                 decide.</p>",
            );
        }
        if let Some(read) = self.read_sentence() {
            out.push_str(&format!(
                "<p class=\"note decision-read\">{} <a href=\"{PAGE_PATH}\">Check again</a></p>",
                html_text(&read)
            ));
        }
        let incomplete = self.incomplete();
        if !incomplete.is_empty() {
            let heading = if incomplete.len() == 1 {
                "1 part was not read in full".to_string()
            } else {
                format!("{} parts were not read in full", incomplete.len())
            };
            out.push_str(&format!(
                "<section class=\"decision-unread\" aria-labelledby=\"decision-unread-title\">\
                 <h2 id=\"decision-unread-title\">{heading}</h2>\
                 <p>The list may be missing rows from {}.</p><ul>",
                if incomplete.len() == 1 { "it" } else { "them" }
            ));
            for part in incomplete {
                let Some(ledger) = &part.ledger else {
                    out.push_str(&if part.counting {
                        format!(
                            "<li>The <a href=\"{QUEUE_HREF}\">review Queue</a> was not read in \
                             full: {STILL_COUNTING} its findings. When the count is ready, a row \
                             shows here if any finding waits. <a href=\"{PAGE_PATH}\">Check \
                             again</a> to see it. With scripts on, the page adds it by itself \
                             while you are at the top.</li>"
                        )
                    } else {
                        format!(
                            "<li>The <a href=\"{QUEUE_HREF}\">review Queue</a> was {}: {}.</li>",
                            if part.read_any {
                                "not read in full"
                            } else {
                                "not read"
                            },
                            html_text(&part.gaps.join("; "))
                        )
                    });
                    continue;
                };
                out.push_str(&format!(
                    "<li>Ledger <a href=\"{}\">{}</a> was {}: {}.</li>",
                    attr(&crate::web::ledger_href(ledger)),
                    html_text(ledger.name()),
                    if part.read_any {
                        "not read in full"
                    } else {
                        "not read"
                    },
                    html_text(&part.gaps.join("; "))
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

    fn queue_row_html(&self, row: &Row, queue: &QueueRow) -> String {
        let mut facts = vec!["Review Queue".to_string()];
        let priority = queue.priority();
        facts.push(match queue.ranks.get(priority as usize) {
            Some((word, _)) => format!(
                "ranked as priority {priority}: a finding rated {} is pending",
                html_text(word)
            ),
            None => format!("ranked as priority {priority}"),
        });
        let mut counted = 0;
        let mut split: Vec<String> = queue
            .ranks
            .iter()
            .filter(|(_, n)| *n > 0)
            .map(|(word, n)| {
                counted += n;
                format!("{n} {}", html_text(word))
            })
            .collect();
        if queue.findings > counted {
            split.push(format!("{} other", queue.findings - counted));
        }
        facts.push(split.join(", "));
        if row.since_is == Since::OldestFinding {
            facts.push(format!(
                "oldest found <time datetime=\"{}\">{}</time> ({})",
                attr(&row.since.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
                html_text(&row.since.format("%b %-d").to_string()),
                html_text(&ago(&self.as_of, &row.since))
            ));
        }
        match (row.since_is, queue.undated) {
            (Since::Undated, _) => facts.push("its findings carry no readable date".to_string()),
            (_, 0) => {}
            (_, 1) => facts.push("1 finding carries no readable date".to_string()),
            (_, n) => facts.push(format!("{n} findings carry no readable date")),
        }
        let findings = if queue.findings == 1 {
            "1 finding".to_string()
        } else {
            format!("{} findings", queue.findings)
        };
        format!(
            "<li class=\"decision-row\"><a href=\"{QUEUE_HREF}\">Decide {findings} in the review \
             Queue</a>\
             <p class=\"decision-facts\">{}</p>\
             <p class=\"decision-why\">{} You may decide: your grant may decide findings in \
             the review Queue.</p></li>",
            facts.join(" · "),
            html_text(&row.why),
        )
    }

    fn row_html(&self, row: &Row) -> String {
        if let Some(queue) = &row.queue {
            return self.queue_row_html(row, queue);
        }
        if let Some(question) = &row.question {
            return self.question_row_html(row, question);
        }
        let (verb, kind) = match row.group {
            Group::NeedsPerson => ("Decide", format!("Labeled {}", self.label)),
            Group::Review => (
                "Close or send back",
                "Hand-back waiting for its dispatcher".to_string(),
            ),
        };
        let mut facts = vec![
            html_text(&kind).to_string(),
            format!("ledger {}", html_text(row.ledger_name())),
            match row.priority {
                Some(p) => format!("priority {p}"),
                None => "no priority".to_string(),
            },
        ];
        match row.blocks {
            Some(n) if n > 0 => facts.push(format!("blocks {}", open_items(n))),
            None => facts.push("what it blocks could not be read".to_string()),
            Some(_) => {}
        }
        if row.group == Group::NeedsPerson && row.handed_back {
            facts.push("also handed back".to_string());
        }
        let at = |words: &str| {
            format!(
                "{words} <time datetime=\"{}\">{}</time> ({})",
                attr(&row.since.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
                html_text(&clock(&row.since)),
                html_text(&ago(&self.as_of, &row.since))
            )
        };
        facts.push(match row.since_is {
            Since::Filed => format!("{}, label date not recorded", at("filed")),
            Since::Awaiting => at("waiting since"),
            Since::FiledHandbackUnrecorded => {
                format!("handed back, date not recorded; {}", at("filed"))
            }
            Since::Undated | Since::OldestFinding | Since::Asked => "date not recorded".to_string(),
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
            html_text(row.ledger_name())
        )
    }
}

impl Decision {
    /// A question's row (ledger #5265): who asks, since when, the question, and a link to the
    /// item's page, where the answer is written. This page gains no way to act.
    fn question_row_html(&self, row: &Row, question: &QuestionRow) -> String {
        format!(
            "<li class=\"decision-row decision-question\"><a href=\"{}\">Answer the question on {}: {}</a>\
             <p class=\"decision-facts\">Question from {} · ledger {} · waiting since \
             <time datetime=\"{}\">{}</time> ({}) · holds up 1 claimed item</p>\
             <blockquote class=\"decision-question-text\"><p>{}</p></blockquote>\
             <p class=\"decision-why\">Questions come first: the item's holder keeps its claim \
             and waits for an answer. You may answer: you can close items in {}.</p></li>",
            attr(&row.href()),
            html_text(&row.display),
            html_text(&row.title),
            html_text(&question.holder),
            html_text(row.ledger_name()),
            attr(&row.since.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
            html_text(&clock(&row.since)),
            html_text(&ago(&self.as_of, &row.since)),
            html_text(&question.text),
            html_text(row.ledger_name())
        )
    }
}

/// How long ago `since` was, in words, as a fact about the item.
fn ago(now: &DateTime<Utc>, since: &DateTime<Utc>) -> String {
    let minutes = (*now - *since).num_minutes().max(0);
    let plural = |n: i64, unit: &str| {
        if n == 1 {
            format!("1 {unit} ago")
        } else {
            format!("{n} {unit}s ago")
        }
    };
    if minutes < 60 {
        "under an hour ago".to_string()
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
        // ★ Taken before the reads start, so whatever lands during them moves it (ledger #5269).
        let rev = token(&self.web, inv).await;
        let decision = gather(&self.web, inv).await;
        if want == JSON {
            return Ok(json_repr(&decision.to_json()));
        }
        let ledgers = readable_ledgers(&self.web, inv.capability);
        let mut children = nav_on_decision(&self.web, inv.capability, &ledgers);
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
            render::splice(shell, &[(SLOT.to_string(), section(&decision, &rev))])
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
        crate::web::page_description(self.name())
            .title("Waiting for your decision")
            .summary(
                "Across every ledger this caller may read: the questions a claim's holder asked \
                 a person (items awaiting=person, one row per waiting question, first), the \
                 open items labeled with gonk.decision.label (needs-person by default), then \
                 the hand-backs awaiting their dispatcher, each only where the caller holds \
                 close or write on its ledger. Most urgent first inside each group: blocks more open work, then \
                 priority, then the earliest date. Each ledger is a part, read or not read; a \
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

/// The section the page's body sits in, in the page and in [`ROWS_IRI`] alike: what
/// `web/gonk.js` replaces.
///
/// - `data-rev-at`: the change token ([`token`]) taken BEFORE the reads started, the page's
///   baseline: a change that lands between the reads and the page's first poll is still news.
/// - `data-digest`: what the list says without its times ([`Decision::digest`]): a new token
///   whose list says the same is swapped in and announced never.
/// - `data-scroll-hold`: a change is held while the reader has scrolled past the first row.
pub fn section(decision: &Decision, rev: &str) -> String {
    format!(
        "<section id=\"decision\" class=\"decision-page\" aria-labelledby=\"decision-title\" \
         data-rev-src=\"{REV_PATH}\" data-rev-at=\"{}\" data-digest=\"{}\" \
         data-scroll-hold=\"\">{}</section>",
        attr(rev),
        decision.digest(),
        decision.to_html()
    )
}

/// [`ROWS_IRI`]: the page's body in its section, without the frame (ledger #5269).
pub struct DecisionRows {
    pub web: Arc<Web>,
}

#[async_trait]
impl Endpoint for DecisionRows {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!(
                "the decision rows answer Source, not {:?}",
                inv.request.verb
            )));
        }
        let rev = token(&self.web, inv).await;
        let decision = gather(&self.web, inv).await;
        Ok(html(section(&decision, &rev)))
    }

    fn name(&self) -> &str {
        "gonk-fragment-decision"
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("Waiting for your decision, without the frame")
            .summary(
                "The decision page's body in its section, as the page draws it: what the page \
                 swaps in when its change token moves. Holds no state.",
            )
            .verb(Verb::Source)
            .output(HTML)
    }
}

/// The page's change token: `/rev/ledgers`'s join of each readable ledger's token, whether the
/// reader may decide in each, and the Queue's root epochs (`queue::decision_token`). Read from
/// memory only: it asks the store nothing.
pub async fn token(web: &Web, inv: &Invocation<'_>) -> String {
    let mut out = crate::web::rev::index_rev(inv, web).await;
    out.push('|');
    for ledger in readable_ledgers(web, inv.capability) {
        if may_decide(inv.capability, &ledger) {
            out.push_str(ledger.name());
            out.push(',');
        }
    }
    out.push('|');
    out.push_str(&crate::queue::decision_token(web, inv));
    out
}

/// [`REV_IRI`].
pub struct DecisionRev {
    pub web: Arc<Web>,
}

#[async_trait]
impl Endpoint for DecisionRev {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!(
                "a revision answers Source, not {:?}",
                inv.request.verb
            )));
        }
        Ok(crate::web::rev::token(&token(&self.web, inv).await))
    }

    fn name(&self) -> &str {
        "gonk-fragment-rev-decision"
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("The decision page's revision token")
            .summary(
                "One token for what the decision page shows this caller: every readable \
                 ledger's revision, where the caller may decide, and the review Queue's root \
                 epochs, all from memory, and how often a page should ask. A page redraws only \
                 when it changes.",
            )
            .verb(Verb::Source)
            .output(HTML)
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
            "links": [],
        })
    }

    /// `item` with a `blocks` link to each of `targets`.
    fn blocking(mut item: Value, targets: &[i64]) -> Value {
        item["links"] = json!(targets
            .iter()
            .map(
                |n| json!({"type": "blocks", "target": {"number": n, "iri": format!("urn:x:{n}")}})
            )
            .collect::<Vec<_>>());
        item
    }

    fn handback(item: Value) -> Value {
        json!({"why": "awaiting-dispatcher", "blocked_by": [], "item": item})
    }

    fn excluded(item: Value, why: &str) -> Value {
        json!({"why": why, "blocked_by": [], "item": item})
    }

    fn labeled(items: Vec<Value>) -> Labeled {
        Labeled {
            total: items.len(),
            items,
            unreadable: 0,
        }
    }

    fn handbacks(excluded: Vec<Value>) -> Handbacks {
        Handbacks {
            next: json!({"excluded": excluded}),
            awaiting_at: BTreeMap::new(),
        }
    }

    fn input(name: &str, may_decide: bool, l: Vec<Value>, x: Vec<Value>) -> Input {
        Input {
            ledger: ledger(name),
            may_decide,
            labeled: Ok(labeled(l)),
            handbacks: Ok(handbacks(x)),
            questions: None,
        }
    }

    fn failed(name: &str, failure: Failure) -> Input {
        Input {
            ledger: ledger(name),
            may_decide: false,
            labeled: Err(failure),
            handbacks: Err(failure),
            questions: None,
        }
    }

    fn signed_in(inputs: Vec<Input>) -> Decision {
        compose(at(NOW), DEFAULT_LABEL, true, inputs)
    }

    const NOW: &str = "2026-12-26T12:00:00Z";

    #[test]
    fn a_failed_part_is_named_and_the_others_still_list_their_rows() {
        let a = vec![handback(item(
            1,
            "a hand-back",
            Some(1),
            "2026-12-20T00:00:00Z",
        ))];
        let decision = signed_in(vec![
            input("a", true, vec![], a),
            failed("b", Failure::Unavailable),
        ]);
        let html = decision.to_html();
        assert_eq!(decision.rows.len(), 1);
        assert!(html.contains("a hand-back"), "{html}");
        assert!(html.contains("1 part was not read in full"), "{html}");
        assert!(
            html.contains(
                ">b</a> was not read: the store is unavailable right now; try again shortly."
            ),
            "{html}"
        );
        assert!(
            html.contains("1 thing waits for you, from the parts that could be read."),
            "{html}"
        );
        assert!(!html.contains("Nothing waits"), "{html}");
        assert!(
            html.contains("Read 1 of the 2 ledgers you may read in full"),
            "{html}"
        );
        let data = decision.to_json();
        assert_eq!(data["parts"][1]["outcome"], "not read");
        assert_eq!(data["parts"][0]["outcome"], "read");
    }

    #[test]
    fn a_failed_part_with_no_rows_elsewhere_claims_no_all_clear() {
        let decision = signed_in(vec![
            input("a", true, vec![], vec![]),
            failed("b", Failure::Failed),
        ]);
        let html = decision.to_html();
        assert!(
            html.contains("Nothing was found waiting in the parts that could be read."),
            "{html}"
        );
        assert!(!html.contains("Nothing waits"), "{html}");
    }

    #[test]
    fn when_every_part_fails_nothing_claims_that_nothing_waits() {
        let decision = signed_in(vec![
            failed("a", Failure::TimeBudget),
            failed("b", Failure::Refused),
        ]);
        let html = decision.to_html();
        assert!(!html.contains("Nothing waits"), "{html}");
        assert!(html.contains(
            "Nothing could be read, so this page cannot say whether anything waits for you."
        ));
        assert!(html.contains("2 parts were not read in full"), "{html}");
        assert!(
            html.contains("None of the 2 ledgers you may read could be read"),
            "{html}"
        );
        assert!(!decision.to_json().to_string().contains("Nothing waits"));
        let one = signed_in(vec![failed("a", Failure::TimeBudget)]);
        assert!(
            one.to_html()
                .contains("The 1 ledger you may read could not be read"),
            "{}",
            one.to_html()
        );
    }

    #[test]
    fn with_no_rows_and_every_part_read_nothing_waits() {
        let decision = signed_in(vec![
            input("a", true, vec![], vec![]),
            input("b", false, vec![], vec![]),
        ]);
        let html = decision.to_html();
        assert!(
            html.contains("<p class=\"decision-summary\">Nothing waits for your decision.</p>"),
            "{html}"
        );
        assert!(html.contains("Every part was read: the 2 ledgers you may read"));
        assert!(!html.contains("<h2"), "no group and no failed part: {html}");
    }

    /// Section 10: signed out, the all-clear says it covers only what a signed-out reader may
    /// read; with no ledger at all it says so, in the HTML and the JSON alike.
    #[test]
    fn signed_out_and_no_ledger_have_their_own_sentences() {
        let out = compose(
            at(NOW),
            DEFAULT_LABEL,
            false,
            vec![input("a", false, vec![], vec![])],
        );
        assert_eq!(out.summary(), NOTHING_WAITS_SIGNED_OUT);
        assert!(out.to_html().contains(NOTHING_WAITS_SIGNED_OUT));
        assert_eq!(out.to_json()["summary"], NOTHING_WAITS_SIGNED_OUT);
        for (signed_in, sentence) in [(false, NO_LEDGER_SIGNED_OUT), (true, NO_LEDGER_SIGNED_IN)] {
            let none = compose(at(NOW), DEFAULT_LABEL, signed_in, vec![]);
            let html = none.to_html();
            assert!(html.contains(&*html_text(sentence)), "{html}");
            assert_eq!(none.to_json()["summary"], sentence);
            for wrong in ["Nothing waits", "0 ledgers", "Every part"] {
                assert!(!html.contains(wrong), "{wrong}: {html}");
                assert!(!none.to_json().to_string().contains(wrong), "{wrong}");
            }
        }
    }

    /// Four items in one group, in section 3's order: blocking first, then priority (unset
    /// after 4), then the earliest date.
    #[test]
    fn a_group_is_ordered_by_blocking_then_priority_then_date() {
        let excluded = vec![
            handback(item(1, "old, no priority", None, "2026-11-01T00:00:00Z")),
            handback(item(2, "priority 0, new", Some(0), "2026-12-25T00:00:00Z")),
            handback(item(3, "priority 4", Some(4), "2026-12-01T00:00:00Z")),
            handback(blocking(
                item(4, "blocks two", Some(3), "2026-12-24T00:00:00Z"),
                &[5, 6],
            )),
            excluded(
                item(5, "blocked", Some(1), "2026-12-01T00:00:00Z"),
                "blocked",
            ),
            excluded(
                item(6, "blocked too", Some(1), "2026-12-01T00:00:00Z"),
                "blocked",
            ),
        ];
        let decision = signed_in(vec![input("a", true, vec![], excluded)]);
        let order: Vec<i64> = decision.rows.iter().map(|r| r.number).collect();
        assert_eq!(order, [4, 2, 3, 1]);
        assert_eq!(
            decision.rows[0].why,
            "First because it blocks 2 open items."
        );
        assert_eq!(
            decision.rows[1].why,
            "Blocks no open item in its ledger, so it comes after the rows that do."
        );
        assert_eq!(
            decision.rows[3].why,
            "No priority set, so it comes after rows that block as much and have one."
        );
        let html = decision.to_html();
        assert!(
            html.contains("First because it blocks 2 open items."),
            "{html}"
        );
    }

    /// A row that blocks work and has no priority is above a row with one that blocks less:
    /// its line does not say it is ranked after every item with a priority.
    #[test]
    fn no_priority_is_compared_only_with_rows_that_block_as_much() {
        let excluded = vec![
            handback(blocking(
                item(1, "blocks, no priority", None, "2026-12-01T00:00:00Z"),
                &[9],
            )),
            handback(blocking(
                item(2, "blocks, priority 2", Some(2), "2026-12-02T00:00:00Z"),
                &[9],
            )),
            handback(item(
                3,
                "priority 0, blocks nothing",
                Some(0),
                "2026-12-01T00:00:00Z",
            )),
            excluded(item(9, "blocked", None, "2026-12-01T00:00:00Z"), "blocked"),
        ];
        let decision = signed_in(vec![input("a", true, vec![], excluded)]);
        let order: Vec<i64> = decision.rows.iter().map(|r| r.number).collect();
        assert_eq!(order, [2, 1, 3]);
        assert_eq!(
            decision.rows[1].why,
            "No priority set, so it comes after rows that block as much and have one."
        );
        assert!(!decision.rows[1].why.contains("every item"));
    }

    /// An item the row blocks that `next` says is claimed, deferred or handed back is still
    /// blocked by it: the count comes from the row's own `blocks` links.
    #[test]
    fn a_blocked_item_with_another_reason_still_counts() {
        let excluded = vec![
            handback(blocking(
                item(1, "blocks three", None, "2026-12-01T00:00:00Z"),
                &[5, 6, 7, 8],
            )),
            handback(item(2, "blocks nothing", None, "2026-11-01T00:00:00Z")),
            excluded(item(5, "claimed", None, "2026-12-01T00:00:00Z"), "claimed"),
            excluded(
                item(6, "deferred", None, "2026-12-01T00:00:00Z"),
                "deferred",
            ),
            handback(item(7, "handed back", None, "2026-12-01T00:00:00Z")),
        ];
        let decision = signed_in(vec![input("a", true, vec![], excluded)]);
        let first = &decision.rows[0];
        assert_eq!(first.number, 1, "{:?}", decision.rows);
        // 8 is not open (closed, or never filed): it is not counted.
        assert_eq!(first.blocks, Some(3));
        assert_eq!(first.why, "First because it blocks 3 open items.");
    }

    /// The first of two hand-backs of one priority is older than the next row, and its line says
    /// only that: a third row, lower because of its priority, has waited longer than both.
    #[test]
    fn the_first_row_claims_only_what_was_compared() {
        let excluded = vec![
            handback(item(
                1,
                "priority 1, older",
                Some(1),
                "2026-12-20T00:00:00Z",
            )),
            handback(item(
                2,
                "priority 1, newer",
                Some(1),
                "2026-12-21T00:00:00Z",
            )),
            handback(item(
                3,
                "priority 2, oldest",
                Some(2),
                "2026-12-01T00:00:00Z",
            )),
        ];
        let mut read = input("a", true, vec![], excluded);
        read.handbacks.as_mut().unwrap().awaiting_at = [
            (1, "2026-12-22T00:00:00Z".to_string()),
            (2, "2026-12-23T00:00:00Z".to_string()),
            (3, "2026-12-02T00:00:00Z".to_string()),
        ]
        .into();
        let decision = signed_in(vec![read]);
        let order: Vec<i64> = decision.rows.iter().map(|r| r.number).collect();
        assert_eq!(order, [1, 2, 3]);
        assert_eq!(
            decision.rows[0].why,
            "First because it was handed back before the next row was handed back."
        );
        assert!(!decision.to_html().contains("waited longest"));
    }

    /// A labeled row is ranked by when it was filed, and says so; never "waited longest".
    #[test]
    fn a_labeled_row_says_filed_earliest() {
        let labeled = vec![
            item(1, "newer", None, "2026-12-20T00:00:00Z"),
            item(2, "older", None, "2026-12-01T00:00:00Z"),
        ];
        let decision = signed_in(vec![input("a", true, labeled, vec![])]);
        assert_eq!(decision.rows[0].number, 2);
        assert_eq!(
            decision.rows[0].why,
            "First because it was filed before the next row was filed."
        );
        assert_eq!(
            decision.rows[1].why,
            "No priority set, as the row above; it was filed after the row above was filed."
        );
        let text = decision.to_json().to_string() + &decision.to_html();
        assert!(!text.contains("waited"), "{text}");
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
        let decision = signed_in(vec![input("a", true, labeled, excluded)]);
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
        let decision = signed_in(vec![input(
            "a",
            true,
            vec![],
            vec![handback(item(1, "x", None, "2026-12-20T00:00:00Z"))],
        )]);
        let html = decision.to_html();
        assert!(!html.contains("Needs a person"), "{html}");
        assert!(html.contains("Waiting for review"), "{html}");
    }

    #[test]
    fn a_title_with_markup_is_text() {
        let decision = signed_in(vec![input(
            "a",
            true,
            vec![item(
                1,
                "<script>alert(1)</script><b>bold</b>",
                None,
                "2026-12-20T00:00:00Z",
            )],
            vec![],
        )]);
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
        let mut h = handbacks(vec![handback(item(7, "x", None, "2026-12-01T00:00:00Z"))]);
        h.awaiting_at
            .insert(7, "2026-12-24T12:00:00.000Z".to_string());
        let decision = signed_in(vec![Input {
            ledger: ledger("a"),
            may_decide: true,
            labeled: Ok(Labeled::default()),
            handbacks: Ok(h),
            questions: None,
        }]);
        assert_eq!(decision.rows[0].since, at("2026-12-24T12:00:00Z"));
        let html = decision.to_html();
        assert!(
            html.contains("waiting since <time datetime=\"2026-12-24T12:00:00Z\">Dec 24, 12:00 UTC</time> (2 days ago)"),
            "{html}"
        );
        assert_eq!(decision.to_json()["rows"][0]["since_is"], "awaiting");
    }

    /// Without `ledger:awaitingAt` a hand-back is ranked by its filing date, which a comment does
    /// not move, and the page claims no wait.
    #[test]
    fn a_hand_back_without_its_date_says_so_and_ranks_by_filing() {
        let mut commented = item(7, "x", None, "2026-12-01T00:00:00Z");
        commented["modified"] = json!("2026-12-26T11:00:00Z");
        let decision = signed_in(vec![input("a", true, vec![], vec![handback(commented)])]);
        let row = &decision.rows[0];
        assert_eq!(row.since, at("2026-12-01T00:00:00Z"));
        assert_eq!(row.since_is, Since::FiledHandbackUnrecorded);
        let html = decision.to_html();
        assert!(
            html.contains("handed back, date not recorded; filed <time"),
            "{html}"
        );
        assert!(!html.contains("waiting since"), "{html}");
        assert_eq!(
            decision.to_json()["rows"][0]["since_is"],
            "filed-handback-unrecorded"
        );
    }

    /// Fewer items than `total` were listed, or some could not be read, or one has no date that
    /// reads: the ledger is not read in full, and there is no all-clear.
    #[test]
    fn missing_items_are_counted_and_no_all_clear_is_given() {
        let mut short = labeled(vec![]);
        short.total = 5;
        let mut undated = item(1, "undated", None, "yesterday");
        undated["modified"] = json!("yesterday");
        let mut broken = labeled(vec![undated]);
        broken.unreadable = 1;
        let decision = signed_in(vec![
            Input {
                ledger: ledger("a"),
                may_decide: true,
                labeled: Ok(short),
                handbacks: Ok(handbacks(vec![])),
                questions: None,
            },
            Input {
                ledger: ledger("b"),
                may_decide: true,
                labeled: Ok(broken),
                handbacks: Ok(handbacks(vec![])),
                questions: None,
            },
        ]);
        let html = decision.to_html();
        assert!(!html.contains("Nothing waits"), "{html}");
        assert!(
            html.contains(
                ">a</a> was not read in full: 5 items labeled needs-person could not be listed."
            ),
            "{html}"
        );
        assert!(
            html.contains(">b</a> was not read in full: 1 item labeled needs-person could not be listed; 1 item in it could not be read at all, so rows may be missing."),
            "{html}"
        );
        assert_eq!(decision.to_json()["parts"][0]["outcome"], "partly read");
    }

    /// `next` failing leaves the labeled items listed, and names the part.
    #[test]
    fn a_failed_next_keeps_the_labeled_rows() {
        let decision = signed_in(vec![Input {
            ledger: ledger("a"),
            may_decide: true,
            labeled: Ok(labeled(vec![item(
                1,
                "labeled",
                None,
                "2026-12-01T00:00:00Z",
            )])),
            handbacks: Err(Failure::Cycle),
            questions: None,
        }]);
        let html = decision.to_html();
        assert!(html.contains("labeled"), "{html}");
        assert_eq!(decision.rows.len(), 1);
        assert_eq!(decision.rows[0].blocks, None);
        assert!(
            html.contains(
                ">a</a> was not read in full: its hand-backs could not be read: its blocks links \
                 form a cycle"
            ),
            "{html}"
        );
        assert!(!html.contains("Nothing waits"), "{html}");
    }

    #[test]
    fn each_failure_class_has_its_own_words() {
        use ikigai_core::Error;
        let cases = [
            (Error::Timeout("t".into()), Failure::TimeBudget),
            (Error::Unavailable("u".into()), Failure::Unavailable),
            (
                Error::OverBudget {
                    detail: "the answer is 9 MB".into(),
                },
                Failure::TooLarge,
            ),
            (
                Error::Endpoint(
                    "the `blocks` graph has a cycle and the ready set cannot be computed".into(),
                ),
                Failure::Cycle,
            ),
            (Error::Endpoint("store: disk".into()), Failure::Failed),
        ];
        for (error, want) in cases {
            assert_eq!(Failure::of(&error), want, "{error}");
        }
        let sentences: BTreeSet<&str> = [
            Failure::Refused,
            Failure::TimeBudget,
            Failure::TooLarge,
            Failure::Unavailable,
            Failure::Cycle,
            Failure::Failed,
        ]
        .iter()
        .map(|f| f.sentence())
        .collect();
        assert_eq!(sentences.len(), 6);
    }

    fn queue(findings: usize, first: usize, second: usize) -> QueueInput {
        QueueInput {
            findings,
            ranks: vec![("worst".to_string(), first), ("bad".to_string(), second)],
            undated: findings,
            roots: 2,
            ..Default::default()
        }
    }

    fn found(mut queue: QueueInput, oldest: &str, undated: usize) -> QueueInput {
        queue.oldest = Some(at(oldest));
        queue.undated = undated;
        queue
    }

    fn with_queue(inputs: Vec<Input>, queue: QueueInput) -> Decision {
        compose_with_queue(at(NOW), DEFAULT_LABEL, true, inputs, Some(queue))
    }

    /// D4: the Queue's one row ranks as priority 0 with a finding of the contract's most serious
    /// word pending, 1 with the next, 2 otherwise, under "Waiting for review", in the JSON too.
    #[test]
    fn the_queue_row_ranks_by_its_most_serious_pending_finding() {
        for (first, second, want) in [(1, 3, 0), (0, 3, 1), (0, 0, 2)] {
            let decision = with_queue(vec![], queue(5, first, second));
            let row = decision.rows.iter().find(|r| r.queue.is_some()).unwrap();
            assert_eq!(row.priority, Some(want), "{first} {second}");
            assert_eq!(row.group, Group::Review);
            let data = decision.to_json();
            assert_eq!(data["rows"][0]["kind"], "queue");
            assert_eq!(data["rows"][0]["priority"], want);
            assert_eq!(data["rows"][0]["findings"], 5);
            assert_eq!(data["parts"][0]["part"], QUEUE_PART);
            assert_eq!(data["parts"][0]["outcome"], "read");
        }
        let html = with_queue(vec![], queue(12, 3, 9)).to_html();
        assert!(
            html.contains("<a href=\"/queue\">Decide 12 findings in the review Queue</a>"),
            "{html}"
        );
        assert!(
            html.contains(
                "Review Queue · ranked as priority 0: a finding rated worst is pending · 3 worst, \
                 9 bad · its findings carry no readable date"
            ),
            "{html}"
        );
        assert!(
            html.contains("Every part was read: the review Queue, as of"),
            "{html}"
        );
    }

    /// The Queue row's line says only what was compared with the row next to it: a hand-back
    /// of the same priority and blocking is dated, the Queue's count is not.
    #[test]
    fn the_queue_rows_line_says_only_what_was_compared() {
        let excluded = vec![
            handback(blocking(
                item(1, "blocks one", Some(3), "2026-12-20T00:00:00Z"),
                &[9],
            )),
            handback(item(2, "priority 0", Some(0), "2026-12-20T00:00:00Z")),
            handback(item(3, "priority 2", Some(2), "2026-12-20T00:00:00Z")),
            excluded(item(9, "blocked", None, "2026-12-01T00:00:00Z"), "blocked"),
        ];
        let decision = with_queue(vec![input("a", true, vec![], excluded)], queue(4, 0, 0));
        let order: Vec<Option<i64>> = decision
            .rows
            .iter()
            .map(|r| r.queue.as_ref().map_or(Some(r.number), |_| None))
            .collect();
        assert_eq!(order, [Some(1), Some(2), Some(3), None]);
        let row = decision.rows.last().unwrap();
        assert_eq!(
            row.why,
            "Priority 2, as the row above; the Queue's count has no date, so it comes after the \
             dated rows."
        );
        let at_top = with_queue(vec![], queue(4, 4, 0));
        assert_eq!(at_top.rows[0].why, "The only row in this group.");
    }

    /// With the Queue's counts not ready its part says "still counting", in words, and the page
    /// claims no all-clear.
    #[test]
    fn a_queue_still_counting_says_so_and_gives_no_all_clear() {
        let counting = QueueInput {
            roots: 2,
            counting: 2,
            ..Default::default()
        };
        let decision = with_queue(vec![input("a", true, vec![], vec![])], counting);
        let html = decision.to_html();
        assert!(!html.contains("Nothing waits"), "{html}");
        assert!(
            html.contains(
                "<li>The <a href=\"/queue\">review Queue</a> was not read in full: still \
                 counting its findings. When the count is ready, a row shows here if any \
                 finding waits. <a href=\"/decision\">Check again</a> to see it. With scripts \
                 on, the page adds it by itself while you are at the top.</li>"
            ),
            "{html}"
        );
        assert!(
            html.contains("Nothing was found waiting in the parts that could be read."),
            "{html}"
        );
        assert!(
            html.contains(
                "Read 1 of the 2 parts in full: the 1 ledger you may read and the review Queue"
            ),
            "{html}"
        );
        let data = decision.to_json();
        assert_eq!(data["parts"][1]["outcome"], "counting");
        assert_eq!(data["parts"][1]["gaps"][0], STILL_COUNTING);
        assert_eq!(data["ledgers"], 1);
    }

    /// A root whose findings could not be read is a gap, by count, never by name.
    #[test]
    fn a_queue_with_an_unread_root_is_partly_read() {
        let decision = with_queue(
            vec![],
            QueueInput {
                roots: 3,
                refused: 1,
                ..Default::default()
            },
        );
        let html = decision.to_html();
        assert!(
            html.contains(
                "review Queue</a> was not read in full: the findings of 1 of its 3 repositories \
                 could not be read."
            ),
            "{html}"
        );
        assert!(!html.contains("Nothing waits"), "{html}");
        assert_eq!(decision.to_json()["parts"][0]["outcome"], "partly read");
    }

    /// Rework 2, point 2: a repository counted once whose later read failed. Its last count
    /// still draws the row, the part is partly read and says so by count, and with an old count
    /// of zero there is no all-clear.
    #[test]
    fn a_queue_read_once_and_then_not_again_shows_its_last_count_and_names_the_gap() {
        let gap = "the findings of 1 of its 2 repositories could not be read again, so their \
                   last count is shown";
        for findings in [1, 0] {
            let decision = with_queue(
                vec![input("a", true, vec![], vec![])],
                QueueInput {
                    findings,
                    roots: 2,
                    stale: 1,
                    ..Default::default()
                },
            );
            let data = decision.to_json();
            let part = &data["parts"][1];
            assert_eq!(part["outcome"], "partly read", "{data}");
            assert_eq!(part["gaps"], serde_json::json!([gap]), "{data}");
            assert_eq!(
                decision.rows.iter().any(|r| r.queue.is_some()),
                findings > 0
            );
            let html = decision.to_html();
            assert!(
                html.contains(&format!("review Queue</a> was not read in full: {gap}.")),
                "{html}"
            );
            assert!(!html.contains("Nothing waits"), "{html}");
            assert!(!data.to_string().contains("Nothing waits"), "{data}");
        }
    }

    /// No Queue input (a reader the Queue is not offered to): no part, no row, no word of it.
    #[test]
    fn without_the_queue_there_is_no_trace_of_it() {
        let decision = signed_in(vec![input("a", true, vec![], vec![])]);
        let text = decision.to_html() + &decision.to_json().to_string();
        for word in ["Queue", "queue"] {
            assert!(!text.contains(word), "{word}: {text}");
        }
    }

    #[test]
    fn the_rows_fragment_is_the_section_the_page_draws() {
        let decision = signed_in(vec![input("a", true, vec![], vec![])]);
        let section = section(&decision, "a=1&b");
        assert!(section.starts_with(&format!(
            "<section id=\"decision\" class=\"decision-page\" \
             aria-labelledby=\"decision-title\" data-rev-src=\"/rev/decision\" \
             data-rev-at=\"a=1&amp;b\" data-digest=\"{}\" data-scroll-hold=\"\"><h1",
            decision.digest()
        )));
        // The page's frame draws no section of its own: the slot holds this one.
        let xsl = include_str!("../web/gonk.xsl");
        assert!(!xsl.contains("<section id=\"decision\""));
    }

    /// ★ Point 2 of the rework: the digest leaves the times out, so a page drawn a minute later
    /// with the same list has the same digest; a list that says something else has another.
    #[test]
    fn the_digest_leaves_the_times_out_and_follows_the_list() {
        let rows = || {
            vec![input(
                "a",
                true,
                vec![],
                vec![handback(item(1, "one", Some(1), "2026-12-20T00:00:00Z"))],
            )]
        };
        let now = signed_in(rows());
        let later = compose(at("2026-12-26T15:07:00Z"), DEFAULT_LABEL, true, rows());
        assert_ne!(now.to_html(), later.to_html(), "the times differ");
        assert_eq!(now.digest(), later.digest());
        let other = signed_in(vec![input(
            "a",
            true,
            vec![],
            vec![handback(item(
                1,
                "one, retitled",
                Some(1),
                "2026-12-20T00:00:00Z",
            ))],
        )]);
        assert_ne!(now.digest(), other.digest());
    }

    /// ★ Point 1 of the rework: with some roots still counting, the Queue's row is drawn from the
    /// roots that are ready, and the part says how many are still counted and how many could
    /// not be read, by count.
    #[test]
    fn a_queue_partly_counted_draws_its_row_from_the_roots_that_are_ready() {
        let decision = with_queue(
            vec![],
            QueueInput {
                findings: 2,
                ranks: vec![("worst".to_string(), 1), ("bad".to_string(), 0)],
                undated: 2,
                roots: 4,
                refused: 1,
                counting: 2,
                ..Default::default()
            },
        );
        assert_eq!(decision.rows.len(), 1);
        assert_eq!(decision.rows[0].priority, Some(0));
        let data = decision.to_json();
        assert_eq!(data["parts"][0]["outcome"], "partly read");
        assert_eq!(
            data["parts"][0]["gaps"],
            json!([
                "still counting the findings of 2 of its 4 repositories",
                "the findings of 1 of its 4 repositories could not be read"
            ])
        );
        let html = decision.to_html();
        assert!(!html.contains("Nothing waits"), "{html}");
        assert!(
            html.contains("1 thing waits for you, from the parts"),
            "{html}"
        );
    }

    /// ★ Point 5 of the rework: the Queue's row ranks by its oldest pending finding, says so in
    /// its facts, its "why" line and its JSON, and a finding with no readable date is said.
    #[test]
    fn the_queue_row_ranks_by_its_oldest_pending_finding() {
        let excluded = vec![handback(item(1, "handed", Some(2), "2026-12-20T00:00:00Z"))];
        let older = with_queue(
            vec![input("a", true, vec![], excluded.clone())],
            found(queue(3, 0, 0), "2026-12-01T00:00:00Z", 1),
        );
        assert!(older.rows[0].queue.is_some(), "older first");
        assert_eq!(
            older.rows[0].why,
            "First because its oldest finding was found before the next row was filed. 1 of \
             the Queue's findings carries no readable date, so it was not compared."
        );
        let data = older.to_json();
        assert_eq!(data["rows"][0]["since"], "2026-12-01T00:00:00.000Z");
        assert_eq!(data["rows"][0]["since_is"], "oldest-finding");
        assert_eq!(data["rows"][0]["undated_findings"], 1);
        let html = older.to_html();
        assert!(
            html.contains(
                "oldest found <time datetime=\"2026-12-01T00:00:00Z\">Dec 1</time> (25 days \
                 ago) · 1 finding carries no readable date"
            ),
            "{html}"
        );
        let newer = with_queue(
            vec![input("a", true, vec![], excluded)],
            found(queue(3, 0, 0), "2026-12-24T00:00:00Z", 0),
        );
        assert!(newer.rows[1].queue.is_some(), "newer second");
        assert_eq!(
            newer.rows[1].why,
            "Priority 2, as the row above; its oldest finding was found after the row above \
             was filed."
        );
    }

    /// ★ Point 6 of the rework: after a row that blocks work, the Queue's line says what is true
    /// of the Queue, which has no ledger.
    #[test]
    fn the_queue_rows_line_after_a_blocking_row_names_no_ledger() {
        let excluded = vec![
            handback(blocking(
                item(1, "blocks", Some(3), "2026-12-20T00:00:00Z"),
                &[9],
            )),
            excluded(item(9, "blocked", None, "2026-12-01T00:00:00Z"), "blocked"),
        ];
        let decision = with_queue(vec![input("a", true, vec![], excluded)], queue(1, 1, 0));
        let row = decision.rows.last().unwrap();
        assert!(row.queue.is_some());
        assert_eq!(
            row.why,
            "The review Queue's findings block no open item, so it comes after the rows that do."
        );
    }

    /// ★ Point 3 of the rework: opened from another site's page, the page says it cannot tell,
    /// offers "Check again", and never gives the all-clear, in either face.
    #[test]
    fn opened_from_another_site_it_gives_no_all_clear() {
        let mut decision = signed_in(vec![input("a", false, vec![], vec![])]);
        decision.foreign = true;
        let html = decision.to_html();
        assert!(!html.contains("Nothing waits"), "{html}");
        assert!(
            html.contains(
                "This page was opened from another site, so it cannot tell what waits for you. \
                 <a href=\"/decision\">Check again</a> to see it."
            ),
            "{html}"
        );
        let data = decision.to_json();
        assert_eq!(data["summary"], OPENED_FROM_ANOTHER_SITE);
        assert_eq!(data["opened_from_another_site"], true);
        assert!(scopes_dropped(&Capability::scoped(vec![
            crate::admit::FOREIGN_PAGE.to_string()
        ])));
        assert!(!scopes_dropped(&Capability::scoped(Vec::<String>::new())));
    }

    /// A browser's navigation carries no proof of possession, so a session's close scope reaches
    /// the page only as an unproven marker: the row is still offered (ledger #5269).
    #[test]
    fn a_close_scope_held_without_proof_still_offers_the_row() {
        let a = ledger("a");
        let marker = format!("{}{}", crate::admit::UNPROVEN_PREFIX, a.cap_close());
        assert!(may_decide(&Capability::scoped(vec![marker]), &a));
        assert!(!may_decide(
            &Capability::scoped(vec![format!(
                "{}{}",
                crate::admit::UNPROVEN_PREFIX,
                ledger("bee").cap_close()
            )]),
            &a
        ));
        assert!(!may_decide(&Capability::scoped(Vec::<String>::new()), &a));
    }

    fn asked(items: Vec<Value>) -> Labeled {
        Labeled {
            total: items.len(),
            items,
            unreadable: 0,
        }
    }

    fn asking(number: i64, questions: Vec<(&str, &str)>) -> Value {
        let mut asked = item(number, "Migrate", None, "2026-12-01T09:00:00Z");
        asked["awaiting_at"] = json!("2026-12-26T13:00:00Z");
        asked["comments"] = json!(questions
            .iter()
            .enumerate()
            .map(
                |(at, (state, text))| json!({"id": format!("urn:iki:ledger:a:comment:q{at}"),
                "kind": "question", "state": state, "holder": "worker-1", "epoch": 1,
                "time": "2026-12-26T13:00:00Z", "text": text})
            )
            .collect::<Vec<_>>());
        asked
    }

    #[test]
    fn each_waiting_question_is_its_own_first_row_and_its_text_is_escaped() {
        let mut with_questions = input(
            "a",
            true,
            vec![item(4, "Labeled", Some(0), "2026-12-01T09:00:00Z")],
            vec![],
        );
        with_questions.questions = Some(Ok(asked(vec![asking(
            7,
            vec![
                ("waiting", "First <script>alert(1)</script>?"),
                ("waiting", "Second?"),
                ("answered", "Old"),
                ("withdrawn", "Gone"),
            ],
        )])));
        let decision = signed_in(vec![with_questions]);
        let questions: Vec<&Row> = decision
            .rows
            .iter()
            .filter(|r| r.question.is_some())
            .collect();
        assert_eq!(questions.len(), 2, "only the waiting ones, one row each");
        assert!(decision.rows[0].question.is_some() && decision.rows[1].question.is_some());
        assert_eq!(decision.rows[0].blocks, Some(1));
        let html = decision.to_html();
        assert!(!html.contains("<script>alert"), "{html}");
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("Question from worker-1"));
        assert!(html.contains("href=\"/l/a/item/7\""));
        assert!(!html.contains("<form"), "the page gains no way to act");
        assert_eq!(decision.to_json()["rows"][0]["kind"], "question");
        let why = decision.to_json()["rows"][0]["why"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(why.contains("holds up its claimed item"), "{why}");
        assert!(why.contains("does not block another item"), "{why}");
    }

    #[test]
    fn a_reader_who_may_not_decide_gets_no_question_row() {
        let mut reader = input("a", false, vec![], vec![]);
        reader.questions = Some(Ok(asked(vec![asking(7, vec![("waiting", "Hidden?")])])));
        let decision = signed_in(vec![reader]);
        assert!(decision.rows.iter().all(|r| r.question.is_none()));
        assert!(!decision.to_html().contains("Hidden?"));
    }

    /// `read_questions` reads on from `offset=` until `total` is reached (ledger #5265): 1001
    /// matching items, 500 to an answer, are three reads and every item once.
    #[test]
    fn every_page_is_read_until_total() {
        let asked = std::cell::RefCell::new(Vec::new());
        let read = futures::executor::block_on(read_pages(|offset| {
            asked.borrow_mut().push(offset);
            let items: Vec<Value> = (offset..(offset + 500).min(1001))
                .map(|n| json!({"number": n as i64 + 1}))
                .collect();
            async move { Ok(json!({"items": items, "total": 1001})) }
        }))
        .unwrap();
        assert_eq!(*asked.borrow(), vec![0, 500, 1000]);
        assert_eq!(read.items.len(), 1001);
        assert_eq!(read.total, 1001);
    }

    /// An answer that stops short of its `total` is a gap on the ledger's part, never an
    /// all-clear (ledger #5265).
    #[test]
    fn a_short_answer_of_questions_is_a_gap() {
        let mut short = input("a", true, vec![], vec![]);
        let mut read = asked(vec![asking(7, vec![("waiting", "Kept?")])]);
        read.total = 3;
        short.questions = Some(Ok(read));
        let decision = signed_in(vec![short]);
        assert_eq!(
            decision.parts[0].gaps,
            vec!["2 items waiting on a person could not be listed".to_string()]
        );
        assert!(!decision.to_html().contains("Nothing waits"));
    }

    /// A ledger whose questions were not asked for (the reader may not answer) is not read by
    /// that: a failure of the other reads stays a ledger that was not read (ledger #5265).
    #[test]
    fn questions_not_asked_do_not_count_as_a_read() {
        let mut unread = failed("a", Failure::TimeBudget);
        unread.may_decide = false;
        let decision = signed_in(vec![unread]);
        assert!(!decision.parts[0].read_any);
        let mut asked_and_failed = failed("a", Failure::TimeBudget);
        asked_and_failed.may_decide = true;
        asked_and_failed.questions = Some(Err(Failure::TimeBudget));
        let decision = signed_in(vec![asked_and_failed]);
        assert!(!decision.parts[0].read_any);
        assert_eq!(
            decision.parts[0].gaps.len(),
            1,
            "{:?}",
            decision.parts[0].gaps
        );
    }
}
