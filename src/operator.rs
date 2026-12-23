//! The Dashboard's two operator tabs, Cache and System (ledger
//! [#2972](http://localhost:1062/l/default/item/2972)). Tabs and pages are [`crate::dashboard`]'s;
//! this is what each panel holds.
//!
//! ```text
//! Cache   urn:kernel:cache, :threads, :uncached   the HUB's, under the viewer's capability
//! System  urn:iki:gonk:system:{headroom,disk,store,gonk}   crate::system
//!         urn:iki:gonk:system:workers             here: it reads the ledgers the viewer may
//! ```
//!
//! ★ **Each part is its own fragment** ([`Part`]), polled as a chart is, so a part that fails says
//! so where it would be and the rest of the panel is still good, and a person's scroll or focus in
//! one is not disturbed by another's answer.
//!
//! ★ **A viewer whose grant does not include a tab never sees it**, the rule for a ledger they may
//! not read: `dashboard::offered` leaves it off the page, and its page, panel and parts
//! each declare the capability and answer `403` without it.
//!
//! ⚠ **The hub's cache, not this door's.** A door kernel caches nothing (`crate::doors`), and it
//! answers `urn:kernel:*` itself, so `urn:kernel:cache` asked through the invocation is an empty
//! readout of the wrong kernel. `hub_read` issues to the hub under the VIEWER's capability, which
//! is the one place a page reaches past its invocation, and it grants nothing: the hub checks
//! `urn:cap:kernel:inspect` against that same capability.
//!
//! ★ **Names, never argument values.** A cache entry's name can say what someone else read, so it
//! shows only under the operator grant, and an entry's arguments are not in the readout at all: a
//! SPARQL query's text is an argument. [`names_only`] holds that for a name written with a query
//! string, and a line this module cannot read is counted, never printed
//! (`tests/dashboard_operator_2972.rs`).
//!
//! ⚠ **The readouts are a human face, parsed here**, because core offers no other for
//! `urn:kernel:uncached`. The tests read them from a real kernel, so a change of grammar goes red.
//! Hits and misses are core's counts (its `hits` and `misses` lines, since ikigai-core 0.5.10); a
//! kernel whose readout has none, the tab says so rather than showing a zero. The other counter
//! lines core may print (`overlapping misses`, `leaf`, `prefix shadow`) carry no names and are
//! known, so they are not counted as unread; the prefix shadow has its own resource
//! (`urn:iki:gonk:kernel:shadow:prefix`, [`crate::shadow`]).
//!
//! ★ **Ledger text is data.** A worker's line and an item's title go through `html_text` like every
//! other title on these pages, and a line is drawn as text, with no link made from it.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use ikigai_core::{Description, Endpoint, Error, Expiry, Invocation, Representation, Result, Verb};
use ikigai_fn::html::{attr, html_text, url_segment};
use ikigai_ledger::Ledger;
use serde_json::{json, Value};

use crate::backup::{humanize, stamp_iso};
use crate::dashboard::{live, Tab};
use crate::system;
use crate::ui_retry::{self, Via};
use crate::web::{
    as_html_arg, fetch, html, html_only, ledger_href, menu_order, readable_ledgers, request, with,
    Web, HTML,
};

/// What the Cache tab requires: core's own token for its readouts.
pub const CAP_INSPECT: &str = "urn:cap:kernel:inspect";

/// Each worker status item's latest lines, and what is claimed now.
pub const WORKERS: &str = "urn:iki:gonk:system:workers";

/// The most cache rows a part draws. A poll redraws them, regardless of the configured capacity.
pub const MAX_ROWS: usize = 200;

const RESULTS_JSON: &str = "application/sparql-results+json";
const JSON: &str = "application/json";

/// The most of a worker's line a row shows: the first line of a comment anyone could write.
const MAX_LINE_CHARS: usize = 300;

/// A part of an operator tab, each its own fragment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Entries,
    Threads,
    Uncached,
    Headroom,
    Disk,
    Store,
    Gonk,
    Workers,
    Claimed,
}

impl Part {
    /// Every part, in the order the panels list them.
    pub const ALL: [Part; 9] = [
        Part::Entries,
        Part::Threads,
        Part::Uncached,
        Part::Headroom,
        Part::Disk,
        Part::Store,
        Part::Gonk,
        Part::Workers,
        Part::Claimed,
    ];

    /// The tab it is on.
    pub fn tab(self) -> Tab {
        match self {
            Part::Entries | Part::Threads | Part::Uncached => Tab::Cache,
            _ => Tab::System,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Part::Entries => "entries",
            Part::Threads => "threads",
            Part::Uncached => "uncached",
            Part::Headroom => "headroom",
            Part::Disk => "disk",
            Part::Store => "store",
            Part::Gonk => "gonk",
            Part::Workers => "workers",
            Part::Claimed => "claimed",
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Part::Entries => "Cache entries",
            Part::Threads => "Golden threads",
            Part::Uncached => "Reads not cached",
            Part::Headroom => "Headroom",
            Part::Disk => "Disk",
            Part::Store => "Store",
            Part::Gonk => "gonk",
            Part::Workers => "Workers",
            Part::Claimed => "Items claimed now",
        }
    }

    /// Its fragment's IRI.
    pub fn iri(self) -> String {
        format!("urn:iki:gonk:fragment:dashboard-part:{}", self.name())
    }

    /// Its fragment's path.
    pub fn path(self) -> String {
        format!("/dashboard/part/{}", self.name())
    }
}

/// A sentence to show in a part in place of a resource that did not answer. Written by class, as
/// `dashboard::unread` writes its own: what an error carries is written for a log.
fn unread(what: &str, error: &Error) -> String {
    let why = match error {
        Error::Unresolved(_) | Error::NotFound(_) => {
            "this server does not bind it. A server started without that family has no such row"
        }
        error if crate::dashboard::past_time_budget(error) => {
            "it took longer than your time budget"
        }
        Error::Timeout(_) => "it took longer than your time budget",
        Error::Unavailable(_) | Error::RetryAfter { .. } => {
            "the store is unavailable right now. Try again shortly"
        }
        Error::Denied(_) => "your grant no longer reaches it",
        _ => "this server failed while reading it",
    };
    format!(
        "<p class=\"note\">{} could not be read: {why}.</p>",
        html_text(what)
    )
}

/// `text`, with anything a name's query string or fragment would hold cut from each word: a
/// readout's words are names and counts, and what follows a `?` in one is an argument's value.
pub fn names_only(text: &str) -> String {
    text.split_whitespace()
        .map(|word| word.split(['?', '#']).next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The first line of `text`, at most [`MAX_LINE_CHARS`] characters.
fn one_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    let mut out: String = line.chars().take(MAX_LINE_CHARS).collect();
    if line.chars().count() > MAX_LINE_CHARS {
        out.push('…');
    }
    out
}

/// `1234567890` as `1.1 GiB`.
pub fn in_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// `<dl>` of `(term, value)`, both escaped.
fn totals(rows: &[(&str, String)]) -> String {
    let rows: String = rows
        .iter()
        .map(|(term, value)| {
            format!(
                "<div><dt>{}</dt><dd>{}</dd></div>",
                html_text(term),
                html_text(value)
            )
        })
        .collect();
    format!("<dl class=\"readout-totals\">{rows}</dl>")
}

/// A table in the frame that scrolls at phone width. Most hold no link, so the frame is itself a
/// stop on the keyboard's way (WCAG 2.1.1). `rows` is already written; `columns` are plain text.
pub(crate) fn table(label: &str, columns: &[&str], rows: &str) -> String {
    let head: String = columns
        .iter()
        .map(|column| format!("<th scope=\"col\">{}</th>", html_text(column)))
        .collect();
    format!(
        "<div class=\"table-wrap\" role=\"region\" tabindex=\"0\" aria-label=\"{label}\">\
         <table class=\"readout-table\"><caption class=\"sr-only\">{caption}</caption>\
         <thead><tr>{head}</tr></thead><tbody>{rows}</tbody></table></div>",
        label = attr(label),
        caption = html_text(label),
    )
}

/// One row: the first cell a row header, every cell escaped.
fn row(cells: &[&str]) -> String {
    let mut out = String::from("<tr>");
    for (n, cell) in cells.iter().enumerate() {
        if n == 0 {
            out.push_str(&format!("<th scope=\"row\">{}</th>", html_text(cell)));
        } else {
            out.push_str(&format!("<td>{}</td>", html_text(cell)));
        }
    }
    out.push_str("</tr>");
    out
}

/// A row's verdict, in words whatever the color: what is wrong and what to do, or that it is fine.
/// `.needs-attention` is what `web/gonk.js` counts to say a change aloud.
fn verdict(attention: bool, fine: &str, wrong: &str) -> String {
    if attention {
        format!(
            "<p class=\"readout-state needs-attention\"><strong>Needs attention:</strong> {}</p>",
            html_text(wrong)
        )
    } else {
        format!(
            "<p class=\"readout-state\"><strong>OK:</strong> {}</p>",
            html_text(fine)
        )
    }
}

// ------------------------------------------------------------------------------- the readouts

/// The totals `urn:kernel:cache` opens with, and its rows.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CacheReadout {
    pub entries: u64,
    pub max_entries: u64,
    pub stale: u64,
    pub size: String,
    pub max_size: String,
    pub policy: String,
    pub evictions: u64,
    /// Core's `hits` count, when the readout has one.
    pub hits: Option<String>,
    /// Core's `misses` line, by kind (`never 3, expired 0, …`), when the readout has one.
    pub misses: Option<String>,
    pub rows: Vec<CacheEntry>,
    /// Lines that were not understood: counted, and never printed.
    pub unread: usize,
}

/// One entry, as `urn:kernel:cache` prints it.
#[derive(Debug, PartialEq, Eq)]
pub struct CacheEntry {
    pub name: String,
    pub state: String,
    pub media_type: String,
    pub size: String,
    pub threads: String,
    pub chain: String,
}

/// Parse the text face of `urn:kernel:cache`. Columns are two spaces apart or more, a name holds
/// no space, and the section after the entries (`failures …`) starts with no indent.
pub fn parse_cache(text: &str) -> CacheReadout {
    let mut out = CacheReadout::default();
    for line in text.lines().skip(1) {
        let Some(body) = line.strip_prefix("  ") else {
            break;
        };
        if let Some(rest) = body.strip_prefix("entries  ") {
            let mut words = rest.split_whitespace();
            out.entries = words.next().and_then(|n| n.parse().ok()).unwrap_or(0);
            out.max_entries = words.nth(1).and_then(|n| n.parse().ok()).unwrap_or(0);
            out.stale = words
                .next()
                .and_then(|n| n.trim_start_matches('(').parse().ok())
                .unwrap_or(0);
        } else if let Some(rest) = body.strip_prefix("size  ") {
            if let Some((size, max)) = rest.split_once(" / ") {
                out.size = size.trim().to_string();
                out.max_size = max.trim().to_string();
            }
        } else if let Some(rest) = body.strip_prefix("policy  ") {
            out.policy = rest.trim().to_string();
        } else if let Some(rest) = body.strip_prefix("evictions  ") {
            out.evictions = rest.trim().parse().unwrap_or(0);
        } else if let Some(rest) = body.strip_prefix("hits  ") {
            out.hits = Some(rest.trim().to_string());
        } else if let Some(rest) = body.strip_prefix("misses  ") {
            out.misses = Some(rest.trim().to_string());
        } else if ["overlapping misses  ", "leaf  ", "prefix shadow  "]
            .iter()
            .any(|counter| body.starts_with(counter))
        {
            // Known counters with no names in them, not drawn on this tab.
        } else {
            let cells: Vec<&str> = body
                .split("  ")
                .map(str::trim)
                .filter(|cell| !cell.is_empty())
                .collect();
            match cells[..] {
                [name, state, media_type, size, threads, ref chain @ ..]
                    if matches!(state, "live" | "cut" | "expired") =>
                {
                    out.rows.push(CacheEntry {
                        name: names_only(name),
                        state: state.to_string(),
                        media_type: media_type.to_string(),
                        size: size.to_string(),
                        threads: threads.to_string(),
                        chain: names_only(&chain.join(" ")),
                    })
                }
                _ => out.unread += 1,
            }
        }
    }
    out
}

/// One row of `urn:kernel:uncached`: its name, how many times, why, and its chain.
#[derive(Debug, PartialEq, Eq)]
pub struct UncachedRow {
    pub name: String,
    pub count: String,
    pub reason: String,
    pub chain: String,
}

/// Parse the text face of `urn:kernel:uncached`, as `  {name}  ×{n}  {reason}  [{chain}]`. The
/// count in `.1` is how many lines were not understood.
pub fn parse_uncached(text: &str) -> (Vec<UncachedRow>, usize) {
    let mut rows = Vec::new();
    let mut unread = 0;
    for line in text.lines().skip(1) {
        let Some(body) = line.strip_prefix("  ") else {
            continue;
        };
        if body.starts_with('(') {
            continue; // "(nothing computed uncached)"
        }
        let parsed = (|| {
            let (head, chain) = body.rsplit_once('[')?;
            let chain = chain.strip_suffix(']')?;
            let (name, rest) = head.split_once(char::is_whitespace)?;
            let rest = rest.trim_start();
            let (count, reason) = rest.split_once(char::is_whitespace)?;
            count.starts_with('×').then(|| UncachedRow {
                name: names_only(name),
                count: count.trim_start_matches('×').to_string(),
                reason: names_only(reason),
                chain: names_only(chain),
            })
        })();
        match parsed {
            Some(row) => rows.push(row),
            None => unread += 1,
        }
    }
    (rows, unread)
}

/// Parse the text face of `urn:kernel:threads`, as `  {thread}  gen {n}`.
pub fn parse_threads(text: &str) -> (Vec<(String, String)>, usize) {
    let mut rows = Vec::new();
    let mut unread = 0;
    for line in text.lines().skip(1) {
        let Some(body) = line.strip_prefix("  ") else {
            continue;
        };
        if body.starts_with('(') {
            continue; // "(none cut)"
        }
        match body.rsplit_once("  gen ") {
            Some((thread, generation)) => {
                rows.push((names_only(thread), generation.trim().to_string()))
            }
            None => unread += 1,
        }
    }
    (rows, unread)
}

/// How many readout lines were left out, if any.
fn unread_lines(unread: usize) -> String {
    match unread {
        0 => String::new(),
        n => format!(
            "<p class=\"note\">{n} line(s) of this readout could not be read, so they are not \
             shown. This gonk and the ikigai-core it links may disagree on the format.</p>"
        ),
    }
}

/// A readout of the HUB, under the viewer's capability. See the module's note.
/// A part's read of the hub, tried again while the store is briefly unavailable
/// ([`crate::ui_retry::read`], ledger #3811) before the part says it could not be read.
async fn hub_read(web: &Web, inv: &Invocation<'_>, target: &str) -> Result<String> {
    let read = request(Verb::Source, target)?;
    let answer = ui_retry::read(inv, read, Via::Hub(Arc::clone(&web.hub))).await?;
    Ok(String::from_utf8_lossy(&answer.bytes).into_owned())
}

fn entries_html(readout: &CacheReadout) -> String {
    let live = readout.entries.saturating_sub(readout.stale);
    let mut out = totals(&[
        ("Policy", readout.policy.clone()),
        (
            "Entries",
            format!("{} of at most {}", readout.entries, readout.max_entries),
        ),
        ("Live", live.to_string()),
        ("Stale", readout.stale.to_string()),
        (
            "Size",
            format!("{} of at most {}", readout.size, readout.max_size),
        ),
        ("Evictions", readout.evictions.to_string()),
        (
            "Hits and misses",
            match (&readout.hits, &readout.misses) {
                (Some(hits), Some(misses)) => format!("{hits} hits. Misses: {misses}."),
                (Some(hits), None) => format!("{hits} hits"),
                _ => "not counted by this kernel".to_string(),
            },
        ),
    ]);
    out.push_str(
        "<p class=\"note\">A stale entry stays until a read replaces it, so some are normal \
         after a write. Evictions climbing with entries at the limit mean the cache is too small \
         for what is being read.</p>",
    );
    if !readout.rows.is_empty() {
        let rows: String = readout
            .rows
            .iter()
            .take(MAX_ROWS)
            .map(|e| {
                row(&[
                    &e.name,
                    &e.state,
                    &e.media_type,
                    &e.size,
                    &e.threads,
                    &e.chain,
                ])
            })
            .collect();
        out.push_str(&table(
            "Cache entries, by name",
            &["Name", "State", "Type", "Size", "Depends on", "Chain"],
            &rows,
        ));
        if readout.rows.len() > MAX_ROWS {
            out.push_str(&format!(
                "<p class=\"note\">The first {MAX_ROWS} of {} entries, by name.</p>",
                readout.rows.len()
            ));
        }
    }
    out.push_str(&unread_lines(readout.unread));
    out
}

fn threads_html(rows: &[(String, String)], unread: usize) -> String {
    let mut out = if rows.is_empty() {
        "<p class=\"note\">No golden thread has been cut since this server started.</p>".to_string()
    } else {
        let body: String = rows
            .iter()
            .take(MAX_ROWS)
            .map(|(thread, generation)| row(&[thread, generation]))
            .collect();
        let mut out = format!(
            "<p class=\"note\">{} threads tracked. A thread that is cut often makes what hangs \
             from it recompute as often.</p>",
            rows.len()
        );
        out.push_str(&table(
            "Cut golden threads and their generations",
            &["Thread", "Generation"],
            &body,
        ));
        out
    };
    out.push_str(&unread_lines(unread));
    out
}

fn uncached_html(rows: &[UncachedRow], unread: usize) -> String {
    let mut out = if rows.is_empty() {
        "<p class=\"note\">Every read computed lately was cached.</p>".to_string()
    } else {
        let body: String = rows
            .iter()
            .map(|r| row(&[&r.name, &r.count, &r.reason, &r.chain]))
            .collect();
        let mut out = String::from(
            "<p class=\"note\">Most recent first. A slow page's read that shows here with a \
             high count recomputes every time: its reason says why, and that is what to \
             change.</p>",
        );
        out.push_str(&table(
            "Reads computed and not cached",
            &["Name", "Times", "Why", "Chain"],
            &body,
        ));
        out
    };
    out.push_str(&unread_lines(unread));
    out
}

// ------------------------------------------------------------------------------------- System

fn disk_html(disk: &Value, workers: Option<&Value>) -> String {
    let volumes = disk["volumes"].as_array().cloned().unwrap_or_default();
    let mut rows = String::new();
    let mut low = Vec::new();
    let mut floor = 0;
    for volume in &volumes {
        let name = volume["name"].as_str().unwrap_or_default();
        floor = volume["floor_bytes"].as_u64().unwrap_or(floor);
        let path = volume["path"].as_str().unwrap_or_default();
        let attention = volume["attention"].as_bool().unwrap_or(true);
        if attention {
            low.push(name.to_string());
        }
        let (free, total) = match volume["free_bytes"].as_u64() {
            Some(free) => (
                in_bytes(free),
                in_bytes(volume["total_bytes"].as_u64().unwrap_or(0)),
            ),
            None => ("could not be read".to_string(), "unknown".to_string()),
        };
        let state = if attention { "Under the floor" } else { "OK" };
        rows.push_str(&row(&[name, &free, &total, state, path]));
    }
    let floor = in_bytes(floor);
    let mut out = verdict(
        !low.is_empty(),
        &format!("every volume has more than the {floor} floor free."),
        &format!(
            "{} under the {floor} floor, or could not be read. Free space on that volume: old \
             worktrees and logs first, then fewer kept backups (gonk.backup.keep). The store \
             stops taking writes when its volume fills.",
            low.join(" and ")
        ),
    );
    out.push_str(&table(
        "This server's volumes",
        &["Volume", "Free", "Total", "State", "Path"],
        &rows,
    ));
    let lines: Vec<String> = workers
        .and_then(|w| w["workers"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|worker| {
            let line = worker["disk"].as_str()?;
            Some(format!(
                "<li><strong>{}</strong>: {}</li>",
                html_text(worker["name"].as_str().unwrap_or_default()),
                html_text(line)
            ))
        })
        .collect();
    if lines.is_empty() {
        out.push_str(
            "<p class=\"note\">No worker in a ledger you may read has posted a Disk: line. A \
             worker posts one when its own volume is under its floor.</p>",
        );
    } else {
        out.push_str(&format!(
            "<p class=\"note\">The latest Disk: line of each worker, as it wrote it. A worker \
             under its floor takes no new item until space returns on its machine.</p>\
             <ul class=\"readout-lines\">{}</ul>",
            lines.concat()
        ));
    }
    out
}

/// What the agent lane does with `lane` slots, and what to raise when agents' reads wait
/// behind page reads, in gonk's `config.toml` keys (ledger #5079).
fn lane_sentence(lane: u64) -> String {
    if lane == 0 {
        "There is no agent lane: grants holding its token share the callers' slots with page \
         reads. If agents' reads wait behind page reads, set gonk.store.agent_lane, or raise \
         gonk.store.max_overdue."
            .to_string()
    } else {
        format!(
            "{lane} slot(s) are the agent lane: a grant holding its token takes a free lane slot \
             first, and with the lane full waits for the callers' slots like anyone. If agents' \
             reads still wait behind page reads, raise gonk.store.agent_lane or \
             gonk.store.max_overdue."
        )
    }
}

/// The newest backup's rehearsal in words (ledger #4837): a backup never rehearsed says so
/// plainly and is not a failure; one that was says what happened and when.
fn rehearsal_words(rehearsal: &Value, now_ms: u64) -> String {
    let ago = |at: u64| humanize(Duration::from_millis(now_ms.saturating_sub(at)));
    let took = humanize(Duration::from_millis(
        rehearsal["took_ms"].as_u64().unwrap_or(0),
    ));
    let at = rehearsal["at_ms"].as_u64().unwrap_or(0);
    match rehearsal["result"].as_str() {
        Some(crate::backup::rehearse::PASSED) => format!(
            "Restored and verified {} ago, in {took}; the copy was removed",
            ago(at)
        ),
        Some(crate::backup::rehearse::FAILED) => format!(
            "Failed {} ago: {}",
            ago(at),
            rehearsal["cause"]
                .as_str()
                .unwrap_or("the newest backup did not restore")
        ),
        Some(crate::backup::rehearse::NOT_RUN) => format!(
            "Not run {} ago: {}",
            ago(at),
            rehearsal["cause"]
                .as_str()
                .unwrap_or("see urn:iki:gonk:backup:status")
        ),
        _ => "Never rehearsed: no restore of the newest backup has been tried".to_string(),
    }
}

/// What the health panel says of a backup older than its schedule.
fn late_sentence(schedule: &str) -> String {
    format!(
        "the last backup is older than its schedule ({schedule}). Read \
         urn:iki:gonk:backup:status over the owner's socket for the timer's health, then take \
         one with Source urn:iki:gonk:backup."
    )
}

fn store_html(store: &Value, now_ms: u64) -> String {
    let backup = &store["backup"];
    let attention = backup["attention"].as_bool().unwrap_or(true);
    let every = backup["every_seconds"].as_u64().map(Duration::from_secs);
    let schedule = every.map_or("nothing scheduled".to_string(), |e| {
        format!("every {}", humanize(e))
    });
    let taken = backup["taken_at_ms"].as_u64();
    let fine = match taken {
        Some(_) => format!("the last backup is within its schedule ({schedule})."),
        None => "a backup exists.".to_string(),
    };
    let failures = backup["failures_in_a_row"].as_u64().unwrap_or(0);
    let rehearsal = &backup["rehearsal"];
    let failing = &backup["rehearsal_failing"];
    // The schedule's own problem first (ledger #4837's second review): a rehearsal failure
    // stays until a rehearsal passes, and one can pass only after a scheduled backup, so it
    // must never stand in for backups that fail or are late. When both hold, both are said.
    let late = backup["age_seconds"]
        .as_u64()
        .is_some_and(|age| crate::system::backup_late(Some(Duration::from_secs(age)), every));
    let schedule_wrong = if failures > 0 {
        Some(format!(
            "the last {failures} scheduled backup(s) failed. Read urn:iki:gonk:backup:status over \
             the owner's socket for the reason, then take one with Source urn:iki:gonk:backup."
        ))
    } else if late {
        Some(late_sentence(&schedule))
    } else {
        None
    };
    // With `gonk.backup.rehearse` off, a failure reaches here only as the newest archive's own
    // record (ledger #4837's third review): no rehearsal will run, so none is promised.
    let rehearsing = backup["rehearsing"].as_bool().unwrap_or(true);
    let rehearsal_wrong = (!failing.is_null()).then(|| {
        let ago = humanize(Duration::from_millis(
            now_ms.saturating_sub(failing["at_ms"].as_u64().unwrap_or(0)),
        ));
        let cause = failing["cause"]
            .as_str()
            .unwrap_or("a restore of it was tried and did not verify");
        if rehearsing {
            format!(
                "the last rehearsal of a scheduled backup failed {ago} ago: {cause}. Read \
                 urn:iki:gonk:backup:status over the owner's socket for the detail. The next \
                 scheduled backup is rehearsed whatever the cadence says, and this stays until \
                 a rehearsal passes."
            )
        } else {
            format!(
                "the newest backup failed its restore rehearsal {ago} ago: {cause}. Read \
                 urn:iki:gonk:backup:status over the owner's socket for the detail. Rehearsal \
                 is now off (gonk.backup.rehearse), so no later backup will be checked. Take a \
                 new backup with Source urn:iki:gonk:backup, or set gonk.backup.rehearse again \
                 to rehearse the next scheduled one."
            )
        }
    });
    let wrong = if taken.is_none() {
        "there is no backup to restore. Take one over the owner's socket with Source \
         urn:iki:gonk:backup, and check gonk.backup.every."
            .to_string()
    } else {
        match (schedule_wrong, rehearsal_wrong) {
            (Some(schedule), Some(rehearsal)) => {
                format!("{schedule} Also, {rehearsal}")
            }
            (Some(one), None) | (None, Some(one)) => one,
            (None, None) => late_sentence(&schedule),
        }
    };
    let mut out = verdict(attention, &fine, &wrong);
    let quads = match (
        store["quads"].as_u64(),
        store["quads_counted_at_ms"].as_u64(),
    ) {
        (Some(quads), Some(at)) => format!(
            "{quads}, counted {} ago",
            humanize(Duration::from_millis(now_ms.saturating_sub(at)))
        ),
        (Some(quads), None) => quads.to_string(),
        (None, _) => "could not be read".to_string(),
    };
    let backup_at = taken.map_or("none".to_string(), |at| {
        format!(
            "{} UTC, {} ago",
            stamp_iso(at),
            humanize(Duration::from_millis(now_ms.saturating_sub(at)))
        )
    });
    let mut readout = vec![
        ("Quads", quads),
        (
            "Backing",
            store["backing"].as_str().unwrap_or("unknown").to_string(),
        ),
        (
            "Size on disk",
            in_bytes(store["size_bytes"].as_u64().unwrap_or(0)),
        ),
        ("Last backup", backup_at),
        ("Schedule", schedule),
        ("Rehearsal", rehearsal_words(rehearsal, now_ms)),
    ];
    for (key, label) in [
        ("max_overdue", "Evaluation slot cap"),
        ("reserve", "Host-only slots"),
        ("caller_share", "Slots per caller"),
        ("agent_lane", "Agent lane slots"),
    ] {
        if let Some(slots) = store["evaluation_slots"][key].as_u64() {
            readout.push((label, slots.to_string()));
        }
    }
    // A count, never names (ledger #5079 review): this face answers a second operator too.
    if let Some(lane) = store["evaluation_slots"]["agent_lane"].as_u64() {
        let holders = match store["agent_lane_grants"].as_u64() {
            Some(count) => count.to_string(),
            None => "grants.json could not be read".to_string(),
        };
        readout.push(("Grants holding the agent lane", holders));
        out.push_str(&totals(&readout));
        out.push_str(&format!(
            "<p class=\"note\">{}</p>",
            html_text(&lane_sentence(lane))
        ));
    } else {
        out.push_str(&totals(&readout));
    }
    let hidden = store["graphs_hidden"].as_u64().unwrap_or(0);
    match store["graphs"].as_object() {
        Some(graphs) if !graphs.is_empty() => {
            let rows: String = graphs
                .iter()
                .map(|(graph, quads)| row(&[graph, &quads.to_string()]))
                .collect();
            out.push_str(
                "<p class=\"note\">Quads per graph as of the last backup: counting them live \
                 would scan the store on every poll.</p>",
            );
            out.push_str(&table("Quads per graph", &["Graph", "Quads"], &rows));
            match hidden {
                0 => {}
                1 => out.push_str("<p class=\"note\">And 1 more graph this grant cannot read.</p>"),
                n => out.push_str(&format!(
                    "<p class=\"note\">And {n} more graphs this grant cannot read.</p>"
                )),
            }
        }
        _ if hidden > 0 => out.push_str(&format!(
            "<p class=\"note\">Graphs in the last backup's record that this grant cannot read: \
             {hidden}. It can read none of them, so none is named.</p>"
        )),
        _ => out.push_str(
            "<p class=\"note\">Quads per graph come from the last backup's record, and there is \
             none to read.</p>",
        ),
    }
    out
}

fn gonk_html(gonk: &Value) -> String {
    let seconds = gonk["built_at_seconds"].as_u64().unwrap_or(0);
    let built = if seconds == 0 {
        "unknown".to_string()
    } else {
        format!("{} UTC", stamp_iso(seconds * 1000))
    };
    let text = |key: &str| gonk[key].as_str().unwrap_or("unknown").to_string();
    let doors: Vec<String> = gonk["doors"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|door| {
            format!(
                "{} at {}",
                door["name"].as_str().unwrap_or_default(),
                door["at"].as_str().unwrap_or_default()
            )
        })
        .collect();
    let mut out = totals(&[
        ("Version", text("version")),
        ("Commit", text("commit")),
        ("Built", built),
        (
            "Up for",
            humanize(Duration::from_secs(
                gonk["uptime_seconds"].as_u64().unwrap_or(0),
            )),
        ),
        (
            "Doors listening",
            if doors.is_empty() {
                "none recorded".to_string()
            } else {
                doors.join("; ")
            },
        ),
        ("ikigai-ledger", text("ledger_version")),
        ("ikigai-browse", text("browse_version")),
    ]);
    out.push_str(
        "<p class=\"note\">If a door you expect is missing, read this server's startup banner, \
         where a door that failed says why, and check gonk.http and --no-quic. If the commit is \
         not the one you deployed, the running process is older than the binary: restart it.</p>",
    );
    out
}

fn workers_html(workers: &Value) -> String {
    let list = workers["workers"].as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        return format!(
            "<p class=\"note\">No open item in a ledger you may read is labeled \
             worker-status:&lt;name&gt;. A worker finds its status item by that label, so label \
             one for each worker that should report here.</p>{}",
            unread_ledgers(workers)
        );
    }
    let mut rows = String::new();
    let mut silent = Vec::new();
    for worker in &list {
        let name = worker["name"].as_str().unwrap_or_default();
        let line = worker["line"].as_str();
        if line.is_none() {
            silent.push(name.to_string());
        }
        let at = worker["line_at"].as_str().unwrap_or("never");
        rows.push_str(&format!(
            "<tr><th scope=\"row\">{}</th><td><a href=\"{}\">#{}</a></td><td>{}</td><td>{}</td>\
             <td>{}</td></tr>",
            html_text(name),
            attr(worker["href"].as_str().unwrap_or_default()),
            html_text(worker["item"].as_str().unwrap_or_default()),
            html_text(line.unwrap_or("no Worker: line")),
            html_text(at),
            html_text(worker["disk"].as_str().unwrap_or("none")),
        ));
    }
    let mut out = verdict(
        !silent.is_empty(),
        "every worker has said who it is. A worker's line is its own words, as of the time beside \
         it.",
        &format!(
            "{} has posted no Worker: line. A worker posts one when its loop starts, so start the \
             loop on that machine, or close the status item if the worker is gone.",
            silent.join(", ")
        ),
    );
    out.push_str(&table(
        "Each worker's status item and its latest lines",
        &[
            "Worker",
            "Item",
            "Latest Worker: line",
            "Posted",
            "Latest Disk: line",
        ],
        &rows,
    ));
    out.push_str(&unread_ledgers(workers));
    out
}

/// The ledgers a row could not read, if any: a row that left one out says so.
fn unread_ledgers(workers: &Value) -> String {
    let names: Vec<&str> = workers["unread_ledgers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if names.is_empty() {
        return String::new();
    }
    format!(
        "<p class=\"note\">Could not read {}, so this leaves that out. Try again shortly.</p>",
        html_text(&names.join(", "))
    )
}

fn claimed_html(workers: &Value) -> String {
    let list = workers["claimed"].as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        return format!(
            "<p class=\"note\">Nothing is claimed in a ledger you may read.</p>{}",
            unread_ledgers(workers)
        );
    }
    let rows: String = list
        .iter()
        .map(|claim| {
            format!(
                "<tr><th scope=\"row\"><a href=\"{}\">#{}</a></th><td>{}</td><td>{}</td><td>{}</td></tr>",
                attr(claim["href"].as_str().unwrap_or_default()),
                html_text(claim["item"].as_str().unwrap_or_default()),
                html_text(claim["ledger"].as_str().unwrap_or_default()),
                html_text(claim["title"].as_str().unwrap_or_default()),
                html_text(claim["holder"].as_str().unwrap_or_default()),
            )
        })
        .collect();
    let mut out = format!(
        "<p class=\"note\">{} claimed. An item held long past its lease is what to release.</p>",
        list.len()
    );
    out.push_str(&table(
        "Items claimed now",
        &["Item", "Ledger", "Title", "Holder"],
        &rows,
    ));
    out.push_str(&unread_ledgers(workers));
    out
}

fn headroom_html(bytes: &[u8]) -> Result<String> {
    let report: crate::headroom::Report = serde_json::from_slice(bytes)
        .map_err(|e| Error::Endpoint(format!("{}: {e}", system::HEADROOM)))?;
    let mut rows = String::new();
    for limit in report.rows {
        let current = if limit.unit == "bytes" {
            limit.current.map_or_else(|| limit.current_text(), in_bytes)
        } else {
            limit.current_text()
        };
        let bound = if limit.unit == "bytes" {
            in_bytes(limit.limit)
        } else {
            format!("{} {}", limit.limit, limit.unit)
        };
        let reading = if (limit.id == "store-free" || limit.id == "backup-free")
            && limit.fraction_used.is_some_and(|fraction| fraction > 1.0)
        {
            format!("{} (below its floor)", limit.state)
        } else {
            limit.reading()
        };
        let cells = row(&[
            &limit.name,
            &current,
            &bound,
            &reading,
            &limit.estimate.as_ref().map_or_else(
                || "No historical measurements.".to_string(),
                |estimate| estimate.text(&limit.unit),
            ),
            &limit.at_limit,
            &limit.action,
            &limit.defined_by,
        ]);
        if matches!(limit.state.as_str(), "act now" | "watch") {
            rows.push_str(&cells.replacen("<tr>", "<tr class=\"needs-attention\">", 1));
        } else {
            rows.push_str(&cells);
        }
    }
    let mut out = "<p>Most used limits first. For free space, 100% means the volume is at its free-space floor.</p>".to_string();
    out.push_str(&table(
        "Headroom against host limits",
        &[
            "Limit",
            "Current",
            "Bound",
            "State",
            "Trend",
            "At the limit",
            "What to do",
            "Defined by",
        ],
        &rows,
    ));
    Ok(out)
}

/// A part's JSON read, tried again as [`hub_read`] is.
async fn json_of(inv: &Invocation<'_>, target: &str) -> Result<Value> {
    let bytes = ui_retry::read(inv, request(Verb::Source, target)?, Via::Run)
        .await?
        .bytes;
    serde_json::from_slice(&bytes).map_err(|e| Error::Endpoint(format!("{target}: {e}")))
}

/// A part's body, under the viewer's capability. Its own failure is said here, in the part.
async fn body_of(web: &Web, inv: &Invocation<'_>, part: Part) -> String {
    let answer = match part {
        Part::Entries => hub_read(web, inv, "urn:kernel:cache")
            .await
            .map(|text| entries_html(&parse_cache(&text))),
        Part::Threads => hub_read(web, inv, "urn:kernel:threads").await.map(|text| {
            let (rows, unread) = parse_threads(&text);
            threads_html(&rows, unread)
        }),
        Part::Uncached => hub_read(web, inv, "urn:kernel:uncached").await.map(|text| {
            let (rows, unread) = parse_uncached(&text);
            uncached_html(&rows, unread)
        }),
        Part::Headroom => ui_retry::read(
            inv,
            request(Verb::Source, system::HEADROOM).expect("a constant IRI"),
            Via::Run,
        )
        .await
        .and_then(|answer| headroom_html(&answer.bytes)),
        Part::Disk => match json_of(inv, system::DISK).await {
            Ok(disk) => Ok(disk_html(&disk, json_of(inv, WORKERS).await.ok().as_ref())),
            Err(error) => Err(error),
        },
        Part::Store => match crate::agents::now_ms(inv) {
            Ok(now) => json_of(inv, system::STORE)
                .await
                .map(|store| store_html(&store, now)),
            Err(error) => Err(error),
        },
        Part::Gonk => json_of(inv, system::GONK).await.map(|g| gonk_html(&g)),
        Part::Workers => json_of(inv, WORKERS).await.map(|w| workers_html(&w)),
        Part::Claimed => json_of(inv, WORKERS).await.map(|w| claimed_html(&w)),
    };
    answer.unwrap_or_else(|error| unread(part.heading(), &error))
}

/// A part with its heading, as its fragment. `data-live="readout"` because these change on every
/// poll (the uptime, the cache): `web/gonk.js` says only a change in what needs attention.
async fn part_fragment(web: &Web, inv: &Invocation<'_>, part: Part) -> String {
    let inner = format!(
        "<section class=\"readout\"><h3>{}</h3>{}</section>",
        html_text(part.heading()),
        body_of(web, inv, part).await
    );
    live("readout", &part.path(), &inner)
}

/// What an operator tab's panel holds.
pub(crate) async fn panel(web: &Web, inv: &Invocation<'_>, tab: Tab) -> String {
    let mut out = format!(
        "<h2 class=\"sr-only\" id=\"dashboard-{}\">{}</h2>",
        tab.name(),
        tab.label()
    );
    // Said where the tab is shown to a person who signed in (ledger #4731): it opens only for the
    // requests their browser signs, so a copied session cookie, or another browser, is refused it.
    if tab.proof_bound() && inv.capability.principal().is_some() {
        out.push_str(&format!(
            "<p class=\"note\">The {} tab needs this browser's sign-in: it names what other \
             callers have read, so gonk shows it only to a request this browser signs.</p>",
            tab.label()
        ));
    }
    for part in Part::ALL.into_iter().filter(|part| part.tab() == tab) {
        out.push_str(&part_fragment(web, inv, part).await);
    }
    out
}

/// `urn:iki:gonk:fragment:dashboard-part:{part}`: what an open tab asks for one part.
pub struct PartFragment {
    pub web: Arc<Web>,
    pub part: Part,
}

#[async_trait]
impl Endpoint for PartFragment {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        html_only(inv)?;
        self.part.tab().require(inv.capability)?;
        Ok(html(part_fragment(&self.web, inv, self.part).await).with_expiry(Expiry::Always))
    }

    fn name(&self) -> &str {
        match self.part.tab() {
            Tab::Cache => "gonk-fragment-dashboard-cache",
            _ => "gonk-fragment-dashboard-system",
        }
    }

    fn describe(&self) -> Description {
        let description = Description::new(self.name())
            .title("One part of an operator tab on the Dashboard, as a fragment")
            .summary(
                "A section of the Dashboard's Cache or System tab, with no page around it, under \
                 the caller's capability. Names are shown; argument values never are.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .input(as_html_arg())
            .output(HTML);
        self.part.tab().declared(description)
    }
}

// ----------------------------------------------------------------------------------- workers

const STATUS_QUERY: &str = "\
PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>
SELECT ?number ?label ?body ?created WHERE {
  ?item a ledger:Item ; ledger:number ?number ; ledger:status ledger:open ; ledger:label ?label .
  FILTER(STRSTARTS(STR(?label), \"worker-status:\"))
  OPTIONAL {
    ?comment ledger:onItem ?item ; ledger:body ?body ; dcterms:created ?created .
    FILTER(STRSTARTS(STR(?body), \"Worker:\") || STRSTARTS(STR(?body), \"Disk:\"))
  }
}
ORDER BY DESC(?created)
LIMIT 500";

const CLAIMED_QUERY: &str = "\
PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>
SELECT ?number ?title ?holder WHERE {
  ?item a ledger:Item ; ledger:number ?number ; ledger:claimedBy ?holder ; dcterms:title ?title .
}
ORDER BY ?number
LIMIT 500";

async fn select(inv: &Invocation<'_>, ledger: &Ledger, query: &str) -> Result<Vec<Value>> {
    let read = with(request(Verb::Source, "urn:sparql:select")?, "query", query);
    let read = with(with(read, "as", RESULTS_JSON), "graph", &ledger.graph());
    let results: Value = serde_json::from_slice(&fetch(inv, read).await?)
        .map_err(|e| Error::Endpoint(format!("urn:sparql:select: {e}")))?;
    Ok(results["results"]["bindings"]
        .as_array()
        .cloned()
        .unwrap_or_default())
}

fn cell<'a>(row: &'a Value, name: &str) -> Option<&'a str> {
    row[name]["value"].as_str()
}

/// A worker's newest line of each kind.
#[derive(Default)]
struct Latest {
    line: Option<String>,
    line_at: Option<String>,
    disk: Option<String>,
}

/// One worker from `rows`, newest first: its latest line of each kind.
fn workers_of(ledger: &Ledger, rows: &[Value]) -> Vec<Value> {
    let mut found: BTreeMap<(String, String), Latest> = BTreeMap::new();
    for row in rows {
        let (Some(number), Some(label)) = (cell(row, "number"), cell(row, "label")) else {
            continue;
        };
        let Some(name) = label.strip_prefix("worker-status:") else {
            continue;
        };
        let latest = found
            .entry((name.to_string(), number.to_string()))
            .or_default();
        let (Some(body), Some(created)) = (cell(row, "body"), cell(row, "created")) else {
            continue;
        };
        if body.starts_with("Worker:") && latest.line.is_none() {
            latest.line = Some(one_line(body));
            latest.line_at = Some(created.to_string());
        } else if body.starts_with("Disk:") && latest.disk.is_none() {
            latest.disk = Some(one_line(body));
        }
    }
    found
        .into_iter()
        .map(|((name, number), latest)| {
            json!({
                "name": name,
                "ledger": ledger.name(),
                "item": number,
                "href": item_href(ledger, &number),
                "line": latest.line,
                "line_at": latest.line_at,
                "disk": latest.disk,
            })
        })
        .collect()
}

fn item_href(ledger: &Ledger, number: &str) -> String {
    format!("{}/item/{}", ledger_href(ledger), url_segment(number))
}

/// `urn:iki:gonk:system:workers`: JSON, under the viewer's capability, for the ledgers they may
/// read. A ledger whose read fails is left out and named, so its rows say what they could not see.
pub struct Workers {
    pub web: Arc<Web>,
}

#[async_trait]
impl Endpoint for Workers {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        system::require(inv.capability)?;
        let ledgers = readable_ledgers(&self.web, inv.capability);
        let mut workers = Vec::new();
        let mut claimed = Vec::new();
        let mut failed = Vec::new();
        for ledger in menu_order(&ledgers) {
            match select(inv, ledger, STATUS_QUERY).await {
                Ok(rows) => workers.extend(workers_of(ledger, &rows)),
                Err(_) => failed.push(ledger.name().to_string()),
            }
            match select(inv, ledger, CLAIMED_QUERY).await {
                Ok(rows) => claimed.extend(rows.iter().map(|row| {
                    let number = cell(row, "number").unwrap_or_default();
                    json!({
                        "ledger": ledger.name(),
                        "item": number,
                        "href": item_href(ledger, number),
                        "title": one_line(cell(row, "title").unwrap_or_default()),
                        "holder": cell(row, "holder"),
                    })
                })),
                Err(_) => failed.push(ledger.name().to_string()),
            }
        }
        Ok(Representation::new(
            ikigai_core::ReprType::new(JSON).with_param("charset", "utf-8"),
            json!({ "workers": workers, "claimed": claimed, "unread_ledgers": failed })
                .to_string()
                .into_bytes(),
        )
        .with_expiry(Expiry::Always))
    }

    fn name(&self) -> &str {
        "gonk-system-workers"
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("Each worker's status item, and what is claimed now")
            .summary(
                "For each open item labeled worker-status:<name> in a ledger this caller may \
                 read: its latest Worker: and Disk: lines, as the worker wrote them, and every \
                 item claimed now in those ledgers.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(system::CAP_READ)
            .output(JSON)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The System tab's backup lines say the newest backup's rehearsal in words (ledger #4837):
    /// a failed one needs attention and says what to do; one never rehearsed says so plainly
    /// and is not a failure.
    #[test]
    fn the_backup_lines_say_the_rehearsal_in_words() {
        let hour = 3_600_000_u64;
        let now = 100 * hour;
        let store = |rehearsal: Value, attention: bool| {
            let failing = if rehearsal["result"] == "failed" {
                rehearsal.clone()
            } else {
                Value::Null
            };
            json!({
                "quads": 2,
                "size_bytes": 10,
                "backup": {
                    "taken_at_ms": now - 2 * hour,
                    "age_seconds": 7_200,
                    "every_seconds": 86_400,
                    "failures_in_a_row": 0,
                    "attention": attention,
                    "rehearsal": rehearsal,
                    "rehearsal_failing": failing,
                },
            })
        };
        let never = store_html(&store(Value::Null, false), now);
        assert!(never.contains("<strong>OK:</strong>"), "{never}");
        assert!(
            never.contains(
                "<dt>Rehearsal</dt><dd>Never rehearsed: no restore of the newest backup has been \
                 tried</dd>"
            ),
            "{never}"
        );
        let passed = store_html(
            &store(
                json!({"result": "passed", "at_ms": now - hour, "took_ms": 4_000,
                       "sentence": "passed …"}),
                false,
            ),
            now,
        );
        assert!(
            passed.contains(
                "<dt>Rehearsal</dt><dd>Restored and verified 1h0m ago, in 4s; the copy was \
                 removed</dd>"
            ),
            "{passed}"
        );
        let failed = store_html(
            &store(
                json!({"result": "failed", "at_ms": now - hour, "took_ms": 4_000,
                       "cause": "the restored dataset did not match the archive"}),
                true,
            ),
            now,
        );
        assert!(
            failed.contains(
                "<strong>Needs attention:</strong> the last rehearsal of a scheduled backup \
                 failed 1h0m ago: the restored dataset did not match the archive. Read \
                 urn:iki:gonk:backup:status over the owner&#39;s socket for the detail. The \
                 next scheduled backup is rehearsed whatever the cadence says, and this stays \
                 until a rehearsal passes.</p>"
            ),
            "{failed}"
        );
        assert!(
            failed.contains(
                "<dt>Rehearsal</dt><dd>Failed 1h0m ago: the restored dataset did not match the \
                 archive</dd>"
            ),
            "{failed}"
        );
        // A standing rehearsal failure never hides the schedule's own problem (ledger #4837's
        // second review): the schedule's sentence first, the rehearsal's second.
        let rehearsal_said = "Also, the last rehearsal of a scheduled backup failed 1h0m ago: the \
                              restored dataset did not match the archive. Read \
                              urn:iki:gonk:backup:status over the owner&#39;s socket for the \
                              detail. The next scheduled backup is rehearsed whatever the cadence \
                              says, and this stays until a rehearsal passes.</p>";
        let failed_record = json!({"result": "failed", "at_ms": now - hour, "took_ms": 4_000,
                                   "cause": "the restored dataset did not match the archive"});
        let mut failing_backups = store(failed_record.clone(), true);
        failing_backups["backup"]["failures_in_a_row"] = json!(3);
        let both = store_html(&failing_backups, now);
        assert!(
            both.contains(&format!(
                "<strong>Needs attention:</strong> the last 3 scheduled backup(s) failed. Read \
                 urn:iki:gonk:backup:status over the owner&#39;s socket for the reason, then take \
                 one with Source urn:iki:gonk:backup. {rehearsal_said}"
            )),
            "{both}"
        );
        let mut late = store(failed_record, true);
        late["backup"]["taken_at_ms"] = json!(now - 30 * hour);
        late["backup"]["age_seconds"] = json!(30 * 3_600);
        let both = store_html(&late, now);
        assert!(
            both.contains(&format!(
                "<strong>Needs attention:</strong> the last backup is older than its schedule \
                 (every 1d0h). Read urn:iki:gonk:backup:status over the owner&#39;s socket for \
                 the timer&#39;s health, then take one with Source urn:iki:gonk:backup. \
                 {rehearsal_said}"
            )),
            "{both}"
        );
        let not_run = store_html(
            &store(
                json!({"result": "not run", "at_ms": now - hour, "took_ms": 0,
                       "cause": "the backup volume did not have the room a rehearsal needs"}),
                false,
            ),
            now,
        );
        assert!(not_run.contains("<strong>OK:</strong>"), "{not_run}");
        assert!(
            not_run.contains(
                "<dt>Rehearsal</dt><dd>Not run 1h0m ago: the backup volume did not have the \
                 room a rehearsal needs</dd>"
            ),
            "{not_run}"
        );
    }

    #[test]
    fn the_graphs_a_grant_cannot_read_are_one_count_in_words() {
        let drawn = |graphs: Value, hidden: u64| {
            store_html(&json!({ "graphs": graphs, "graphs_hidden": hidden }), 0)
        };
        let one = json!({ "urn:iki:ledger:graph:sample": 3 });
        let none = drawn(one.clone(), 0);
        assert!(none.contains("<table"), "{none}");
        assert!(!none.contains("cannot read"), "{none}");
        let single = drawn(one.clone(), 1);
        assert!(single.contains("And 1 more graph this grant cannot read."));
        let many = drawn(one, 4);
        assert!(many.contains("And 4 more graphs this grant cannot read."));
        // With nothing to list there is no empty table, and it is not "no backup".
        let all = drawn(json!({}), 4);
        assert!(!all.contains("<table"), "{all}");
        assert!(all.contains("cannot read: 4."), "{all}");
        assert!(!all.contains("there is none to read"), "{all}");
        let unrecorded = drawn(Value::Null, 0);
        assert!(unrecorded.contains("there is none to read"), "{unrecorded}");
    }

    #[test]
    fn a_query_string_in_a_name_is_cut() {
        assert_eq!(names_only("urn:a:b?secret=1"), "urn:a:b");
        assert_eq!(names_only("volatile urn:a#x urn:b"), "volatile urn:a urn:b");
    }

    #[test]
    fn a_line_is_the_first_and_is_bounded() {
        assert_eq!(one_line("Worker: a\nmore"), "Worker: a");
        let long = "x".repeat(MAX_LINE_CHARS + 1);
        assert_eq!(one_line(&long).chars().count(), MAX_LINE_CHARS + 1);
        assert!(one_line(&long).ends_with('…'));
    }

    #[test]
    fn headroom_accepts_quoted_text() {
        let fixture = include_str!("../tests/fixtures/headroom/report.json");
        let quoted = fixture.replacen("Piped restore frame", r#"Piped \"restore\" frame"#, 1);
        assert!(headroom_html(quoted.as_bytes()).is_ok());
    }

    #[test]
    fn headroom_displays_floor_and_unavailable_safely() {
        let mut report: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/headroom/report.json")).unwrap();
        let rows = report["rows"].as_array_mut().unwrap();
        let floor = rows.iter_mut().find(|r| r["id"] == "store-free").unwrap();
        floor["current"] = 1.into();
        floor["fraction_used"] = 32212254720_u64.into();
        floor["state"] = "act now".into();
        let unavailable = rows.iter_mut().find(|r| r["id"] == "backup-time").unwrap();
        unavailable["state"] = "unavailable".into();
        let html = headroom_html(serde_json::to_string(&report).unwrap().as_bytes()).unwrap();
        assert!(html.contains("below its floor"));
        assert!(html.contains("30.0 GiB"));
        assert!(!html.contains("3221225472000.0%"));
        let row = html
            .split("Scheduled backup runtime")
            .next()
            .unwrap()
            .rsplit("<tr")
            .next()
            .unwrap();
        assert!(!row.contains("needs-attention"));
    }

    #[test]
    fn bytes_read_in_the_largest_whole_unit() {
        assert_eq!(in_bytes(12), "12 B");
        assert_eq!(in_bytes(2048), "2.0 KiB");
        assert_eq!(in_bytes(30 * (1 << 30)), "30.0 GiB");
    }

    #[test]
    fn a_line_of_a_readout_that_does_not_parse_is_counted_and_not_kept() {
        let text = "cache\n  entries  1 / 9 (1 stale)\n  size     5 B / 64.0 MiB\n  \
                    policy   lru\n  evictions  3\n  hits  12\n  misses  never 3, expired 0, cut \
                    1, evicted 0, unusable 0\n  overlapping misses  not counted\n  prefix shadow  \
                    kept 4, exact 0\n  SECRET unparsable\n  urn:a?x=1  cut      \
                    text/plain                    5 B  1 thread    root\nfailures (…)\n  entries  0\n";
        let out = parse_cache(text);
        assert_eq!((out.entries, out.max_entries, out.stale), (1, 9, 1));
        assert_eq!(out.evictions, 3);
        assert_eq!(out.hits.as_deref(), Some("12"));
        assert_eq!(
            out.misses.as_deref(),
            Some("never 3, expired 0, cut 1, evicted 0, unusable 0")
        );
        assert_eq!(out.size, "5 B");
        assert_eq!(out.policy, "lru");
        assert_eq!(out.unread, 1);
        assert_eq!(out.rows.len(), 1);
        assert_eq!(out.rows[0].name, "urn:a");
        assert_eq!(out.rows[0].threads, "1 thread");
        assert_eq!(out.rows[0].chain, "root");
        assert!(!format!("{out:?}").contains("SECRET"));
    }

    #[test]
    fn the_other_readouts_parse_and_count_the_rest() {
        let (rows, unread) = parse_uncached(
            "uncached (why)\n  urn:a?x=1   ×12  volatile urn:b  [root chain]\n  nonsense\n",
        );
        assert_eq!(unread, 1);
        assert_eq!(rows[0].name, "urn:a");
        assert_eq!(rows[0].count, "12");
        assert_eq!(rows[0].reason, "volatile urn:b");
        assert_eq!(rows[0].chain, "root chain");
        assert_eq!(
            parse_uncached("uncached\n  (nothing computed uncached)\n").0,
            vec![]
        );
        assert_eq!(
            parse_threads("threads\n  urn:t  gen 3\n  bad\n"),
            (vec![("urn:t".to_string(), "3".to_string())], 1)
        );
        assert_eq!(parse_threads("threads\n  (none cut)\n").0, vec![]);
    }
}
