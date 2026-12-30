//! Privacy-preserving grouping of access-log subjects.

use ikigai_core::{Grammar, Iri, Kernel, SpaceEntry, UriTemplate};

/// The catalog is sampled on each report, so dynamically rebound endpoints are seen.
/// Only patterns whose fixed text is known to come from code can be displayed.
struct Groups(Vec<(UriTemplate, bool)>, Seen);

/// Names already matched. A log names few resources many times; bounded, so a log of
/// distinct names cannot grow it.
type Seen = std::cell::RefCell<std::collections::HashMap<String, Option<String>>>;
const MAX_SEEN: usize = 20_000;

/// Whether a catalog entry can supply the printed name of a timing group.
pub fn trusted_timing_pattern(entry: &SpaceEntry) -> bool {
    entry.origin.is_none() && safe_pattern(&entry.pattern)
}

impl Groups {
    fn from_kernels(kernels: &[Arc<Kernel>]) -> Self {
        Self::from_catalog(
            kernels
                .iter()
                .flat_map(|kernel| kernel.entries().unwrap_or_default()),
        )
    }

    #[cfg(test)]
    fn from_patterns(patterns: impl IntoIterator<Item = String>) -> Self {
        Self::from_catalog(
            patterns
                .into_iter()
                .map(|pattern| SpaceEntry::new(pattern, "fixture")),
        )
    }

    fn from_catalog(patterns: impl IntoIterator<Item = SpaceEntry>) -> Self {
        let mut templates: Vec<_> = patterns
            .into_iter()
            .filter_map(|entry| {
                let trusted = trusted_timing_pattern(&entry);
                UriTemplate::parse(entry.pattern)
                    .ok()
                    .map(|template| (template, trusted))
            })
            .collect();
        // A conflicting untrusted binding wins a tie: a configured exact name must not be
        // attributed to a broader, code-owned template.
        templates.sort_by(|a, b| {
            fixed_len(&b.0)
                .cmp(&fixed_len(&a.0))
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.0.source().cmp(b.0.source()))
        });
        Self(templates, Seen::default())
    }

    fn group_once(&self, name: &str) -> Option<String> {
        if let Some(known) = self.1.borrow().get(name) {
            return known.clone();
        }
        let group = self.group(name).map(str::to_owned);
        let mut seen = self.1.borrow_mut();
        if seen.len() < MAX_SEEN {
            seen.insert(name.to_owned(), group.clone());
        }
        group
    }

    fn group(&self, name: &str) -> Option<&str> {
        let iri = Iri::parse(name).ok()?;
        if let Some((template, trusted)) = self.0.iter().find(|(t, _)| t.match_iri(&iri).is_some())
        {
            return trusted.then(|| template.source());
        }
        // LedgerGrammar also serves its code-bound default-ledger spelling without the
        // ledger component; its catalog advertises only the named-ledger template.
        let rest = name.strip_prefix("urn:iki:ledger:")?;
        let expanded = Iri::parse(format!("urn:iki:ledger:default:{rest}")).ok()?;
        let (template, trusted) = self.0.iter().find(|(t, _)| {
            t.source().starts_with("urn:iki:ledger:{ledger}:") && t.match_iri(&expanded).is_some()
        })?;
        trusted.then(|| template.source())
    }
}

fn fixed_len(t: &UriTemplate) -> usize {
    t.source().len() - t.variables().map(|v| v.len() + 2).sum::<usize>()
}

// Ledger grammars and dispatch are built from constants in their respective modules.
// Configured roots, scripts, aliases and mounted peers are deliberately not trusted.
fn safe_pattern(p: &str) -> bool {
    // Every shape printed is on this list. A binding a later module adds is an "other name"
    // until someone adds it here, so a name taken from the configuration cannot appear.
    if [
        "urn:iki:ledger:{ledger}:",
        "urn:iki:gonk:page:",
        "urn:iki:gonk:fragment:",
        "urn:iki:gonk:ui:door:",
        "urn:iki:ui:",
    ]
    .iter()
    .any(|family| p.starts_with(family))
        || matches!(
            p,
            "urn:iki:ledger:ledgers"
                | "urn:iki:gonk:k"
                | "urn:iki:gonk:passkey:{op}"
                | "urn:iki:gonk:resolution:iri:{iri}"
                | "urn:log:trail:session:{session}"
                | "urn:log:{segment}"
                | "urn:nl:prompt:{name}"
                | "urn:repo:{root}:description"
                | "urn:space:{name}"
        )
    {
        return true;
    }

    if [
        crate::agents::QUESTION_TEMPLATE,
        crate::agents::AGENT_TEMPLATE,
        crate::agents::ANSWER_TEMPLATE,
        crate::agents::TOTAL_TEMPLATE,
        crate::harness::CONTROL_TEMPLATE,
        crate::harness::GUIDE_TEMPLATE,
        crate::harness::INCIDENT_TEMPLATE,
        crate::harness::COVERAGE_TEMPLATE,
        crate::harness::FIRING_TEMPLATE,
        crate::layers_view::LAYER_PAGE_TEMPLATE,
        crate::layers_view::KIND_PAGE_TEMPLATE,
        crate::layers_view::SAY_TEMPLATE,
        crate::layers_view::FILE_TEMPLATE,
        crate::k::BROWSE_PAGE_TEMPLATE,
        crate::dashboard::PAGE_IRI,
        crate::dashboard::LEDGERS_PAGE_IRI,
        crate::dashboard::AGENTS_PAGE_IRI,
        crate::dashboard::LEDGERS_PANEL_IRI,
        crate::dashboard::AGENTS_PANEL_IRI,
        crate::dashboard::STALLED_PAGE_IRI,
        crate::dashboard::STALLED_PANEL_IRI,
        crate::dashboard::CACHE_PAGE_IRI,
        crate::dashboard::SYSTEM_PAGE_IRI,
        crate::dashboard::CACHE_PANEL_IRI,
        crate::dashboard::SYSTEM_PANEL_IRI,
        crate::dashboard::NOTE_IRI,
        crate::web::LEDGERS_IRI,
        crate::decision::PAGE_IRI,
        crate::decision::DATA_IRI,
        crate::decision::ROWS_IRI,
        crate::decision::REV_IRI,
        crate::activity::ACTIVITY_IRI,
        crate::backup::STATUS,
        crate::schedule::STATUS,
        crate::instance::INSTANCE_IRI,
        crate::views::STATUS,
        crate::shadow::COUNTS,
        super::STATUS,
        super::TIMING,
    ]
    .contains(&p)
    {
        return true;
    }
    matches!(
        p,
        "urn:iki:gonk:dispatch:{ledger}"
            | "urn:iki:gonk:dispatch:{ledger}:item:{id}"
            | "urn:iki:gonk:fragment:queue-depth"
            | "urn:iki:ledger:next"
            | "urn:iki:gonk:page:item:{ledger}:{id}"
            | "urn:iki:ui:palette:{name}"
            | "urn:iki:annotation:{id}"
            | "urn:iki:finding:{id}"
            | "urn:iki:inquiry:data:pending:site:{key}"
            | "urn:iki:inquiry:data:held:site:{key}"
            | "urn:iki:inquiry:data:spam:date:{day}:part:{part}"
            | "urn:collab:{name}:participants"
            | "urn:collab:{name}"
            | "urn:iki:store:graph-written:{graph}"
            | "urn:iki:store:text-index:graph:{graph}"
            | "urn:iki:ledger:policy:{name}"
            | "urn:iki:ledger:lifecycle:{name}"
            | "urn:iki:ledger:evidence-kind:name:{name}"
            | "urn:iki:alias:scheme:{scheme}"
            | "urn:iki:alias:scheme:{scheme}:value:{value}"
            | "urn:iki:store:select"
            | "urn:iki:store:ask"
            | "urn:iki:store:construct"
            | "urn:iki:store:describe"
            | "urn:iki:store:graph-select"
            | "urn:iki:store:graph-ask"
            | "urn:iki:store:graph-construct"
            | "urn:iki:store:graph-describe"
            | "urn:iki:store:info"
            | "urn:iki:store:graph-info"
            | "urn:iki:store:graphs"
            | "urn:iki:store:dump"
            | "urn:sparql:select"
            | "urn:sparql:ask"
            | "urn:sparql:construct"
            | "urn:sparql:describe"
            | "urn:iki:gonk:page:home"
            | "urn:iki:gonk:act"
            | "urn:iki:gonk:sparql"
            | "urn:iki:gonk:fragment:sparql"
            | "urn:iki:gonk:asset:{name}"
            | "urn:iki:gonk:fragment:rev:ledger:{ledger}"
            | "urn:iki:gonk:fragment:rev:ledgers"
            | "urn:iki:gonk:fragment:rev:stalled"
            | "urn:iki:gonk:fragment:rev:harness"
            | "urn:iki:gonk:fragment:rev:views"
            | "urn:iki:gonk:fragment:rev:browse"
            | "urn:iki:gonk:browse:root:{name}"
            | "urn:iki:onboard:kind:{kind}"
            | "urn:iki:onboard:invite:{id}"
            | "urn:iki:onboard:check:{entry}"
            | "urn:iki:gonk:page:ledger:{ledger}"
            | "urn:iki:gonk:page:doctor:{ledger}"
            | "urn:iki:gonk:page:lifecycle:{ledger}"
            | "urn:iki:gonk:page:group:ledger:{ledger}:label:{label}"
            | "urn:iki:gonk:fragment:item:{ledger}:{id}"
            | "urn:iki:gonk:fragment:items:{ledger}"
            | "urn:iki:gonk:fragment:facet:ledger:{ledger}"
            | "urn:iki:gonk:fragment:dashboard-agents:{ledger}"
            | "urn:iki:gonk:fragment:dashboard-chart:{ledger}"
            | "urn:iki:gonk:activity:segment:{stamp}"
            | "urn:iki:gonk:backup:archive:{name}"
            | "urn:iki:gonk:inquiry:view:name:{view}:action:name:{action}"
            | "urn:iki:gonk:page:inquiry:view:name:{view}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_by_the_most_specific_catalog_template_without_values() {
        let groups = Groups::from_patterns(
            [
                "urn:iki:gonk:dispatch:{ledger}",
                "urn:iki:gonk:dispatch:{ledger}:item:{id}",
                "urn:iki:ledger:{ledger}:next",
                "urn:repo:secret-root:object:{id}",
                "urn:iki:gonk:github:secret-root:tree:{path}",
                "urn:iki:gonk:git-object:map:secret-root:repository:secret-repo:sha:{sha}",
                "urn:example:new-module:secret-value:{id}",
                "urn:iki:gonk:fragment:queue-depth",
            ]
            .into_iter()
            .map(str::to_owned),
        );
        assert_eq!(
            groups.group("urn:iki:gonk:dispatch:secret-ledger:item:42"),
            Some("urn:iki:gonk:dispatch:{ledger}:item:{id}")
        );
        assert_eq!(
            groups.group("urn:iki:ledger:secret-ledger:next"),
            Some("urn:iki:ledger:{ledger}:next")
        );
        assert_eq!(groups.group("urn:repo:secret-root:object:42"), None);
        assert_eq!(groups.group("urn:example:new-module:secret-value:42"), None);
        assert_eq!(
            groups.group("urn:iki:gonk:github:secret-root:tree:somewhere"),
            None
        );
        assert_eq!(
            groups.group("urn:iki:gonk:git-object:map:secret-root:repository:secret-repo:sha:123"),
            None
        );

        assert_eq!(
            groups.group("urn:iki:ledger:next"),
            Some("urn:iki:ledger:{ledger}:next")
        );
        let overlapping = Groups::from_patterns([
            "urn:iki:gonk:dispatch:{ledger}:item:{id}".to_string(),
            "urn:iki:gonk:dispatch:private:item:123".to_string(),
        ]);
        assert_eq!(
            overlapping.group("urn:iki:gonk:dispatch:private:item:123"),
            None
        );
        assert_eq!(
            groups.group("urn:iki:gonk:fragment:queue-depth"),
            Some("urn:iki:gonk:fragment:queue-depth")
        );
    }
}

use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
struct Build {
    version: String,
    commit: String,
}

impl Build {
    fn running() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").into(),
            commit: env!("GONK_BUILD_COMMIT").into(),
        }
    }
}

#[derive(Debug)]
enum Event {
    Start(Build),
    ProcessStart(u32),
    Read {
        group: Option<String>,
        duration: u64,
    },
    Other,
}

#[derive(Default)]
struct Samples {
    quick: usize,
    durations: Vec<u64>,
}

impl Samples {
    fn add(&mut self, duration: u64) {
        if duration == 0 {
            self.quick += 1;
        } else {
            self.durations.push(duration);
        }
    }
    fn count(&self) -> usize {
        self.quick + self.durations.len()
    }
    fn stats(&mut self) -> Stats {
        self.durations.sort_unstable();
        let n = self.durations.len();
        let median = if n == 0 {
            None
        } else if n % 2 == 1 {
            Some(self.durations[n / 2] as f64)
        } else {
            Some((self.durations[n / 2 - 1] as f64 + self.durations[n / 2] as f64) / 2.0)
        };
        let slowest_tenth = (n > 0).then(|| self.durations[(n * 9).div_ceil(10) - 1]);
        Stats {
            reads: self.count(),
            quick: self.quick,
            quick_percent: 100.0 * self.quick as f64 / self.count() as f64,
            median_ms: median,
            slowest_tenth_ms: slowest_tenth,
        }
    }
}

#[derive(Debug, Serialize)]
struct Stats {
    reads: usize,
    quick: usize,
    quick_percent: f64,
    median_ms: Option<f64>,
    slowest_tenth_ms: Option<u64>,
}

#[derive(Debug, Serialize)]
struct SlowRead {
    resource: String,
    before: Stats,
    running: Stats,
    quick_share_fell: bool,
}

#[derive(Debug, Serialize)]
struct Report {
    explanation: &'static str,
    status: &'static str,
    lookback_days: u32,
    byte_limit: u64,
    running: Build,
    previous: Option<Build>,
    unversioned_lines: usize,
    other_names: usize,
    too_few_groups: usize,
    too_few_reads: usize,
    no_longer_quick: Vec<SlowRead>,
    slower: Vec<SlowRead>,
    reached_running_start: bool,
    stopped_at_bytes: bool,
    stopped_at_age: bool,
}

fn compare(events: Vec<Event>, running: Build) -> Report {
    let latest_process = events
        .iter()
        .rposition(|e| matches!(e, Event::ProcessStart(_)));
    let anchor = events
        .iter()
        .rposition(|e| matches!(e, Event::Start(b) if b == &running))
        .into_iter()
        .chain(latest_process)
        .max();
    let previous = anchor.and_then(|anchor| {
        events[..anchor].iter().rev().find_map(|e| match e {
            Event::Start(build) if build != &running => Some(build.clone()),
            _ => None,
        })
    });
    let mut pid = None;
    let mut version = None;
    let mut unversioned_lines = 0;
    let mut other_names = 0;
    let mut groups: BTreeMap<String, (Samples, Samples)> = BTreeMap::new();
    for (index, event) in events.into_iter().enumerate() {
        match event {
            Event::Start(build) => version = Some(build),
            Event::ProcessStart(next) => {
                // Rotation repeats the pid. Only a new process loses the old build.
                if pid != Some(next) {
                    pid = Some(next);
                    version = None;
                }
                if version.is_none() {
                    unversioned_lines += 1;
                    // Recover a missing marker, never override a known build on rotation.
                    if Some(index) == latest_process {
                        version = Some(running.clone());
                    }
                }
            }
            event => {
                if version.is_none() {
                    unversioned_lines += 1;
                }
                if let Event::Read { group, duration } = event {
                    let Some(group) = group else {
                        other_names += 1;
                        continue;
                    };
                    let Some(version) = &version else {
                        continue;
                    };
                    if version == &running {
                        groups.entry(group).or_default().1.add(duration);
                    } else if Some(version) == previous.as_ref() {
                        groups.entry(group).or_default().0.add(duration);
                    }
                }
            }
        }
    }
    let mut report = Report {
        explanation: "The log does not identify cache hits. Successful reads under 1 ms are quick.\nThe median and slowest tenth leave out quick reads.",
        status: "gonk can compare after the next upgrade.",
        lookback_days: 14,
        byte_limit: MAX_BYTES,
        running,
        previous,
        unversioned_lines,
        other_names,
        too_few_groups: 0,
        too_few_reads: 0,
        no_longer_quick: Vec::new(),
        slower: Vec::new(),
        reached_running_start: anchor.is_some(),
        stopped_at_bytes: false,
        stopped_at_age: false,
    };
    if report.previous.is_none() {
        return report;
    }
    for (resource, (mut before, mut now)) in groups {
        if before.count() < 30
            || now.count() < 30
            || now.durations.len() < 10
            || (1..10).contains(&before.durations.len())
        {
            report.too_few_groups += 1;
            report.too_few_reads += before.count() + now.count();
            continue;
        }
        let old = before.stats();
        let new = now.stats();
        let Some(tenth) = new.slowest_tenth_ms else {
            continue;
        };
        if tenth < 100 {
            continue;
        }
        let rows = match old.slowest_tenth_ms {
            None => &mut report.no_longer_quick,
            Some(old) if u128::from(tenth) >= 2 * u128::from(old) => &mut report.slower,
            _ => continue,
        };
        let quick_share_fell = old.quick > 0
            && (new.quick as u128) * (old.reads as u128) * 4
                <= (old.quick as u128) * (new.reads as u128) * 3;
        rows.push(SlowRead {
            resource,
            before: old,
            running: new,
            quick_share_fell,
        });
    }
    report.slower.sort_by_key(slowest_first);
    report.no_longer_quick.sort_by_key(slowest_first);
    report.status = if report.slower.is_empty() && report.no_longer_quick.is_empty() {
        "No read got at least twice as slow and took 100 ms or more."
    } else {
        "These reads got slower."
    };
    report
}

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MAX_BYTES: u64 = 256_000_000;
const MAX_LINE: usize = 64 * 1024;

/// Parse only fields needed for the comparison. Never retain a concrete subject or caller.
fn parse_line(
    line: &str,
    groups: &Groups,
) -> Option<(Option<chrono::DateTime<chrono::Utc>>, Event)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') || line.starts_with('@') {
        return None;
    }
    let mut words = line.split_ascii_whitespace();
    let time = words
        .next()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|t| t.to_utc());
    let Some(class) = words.next() else {
        return Some((time, Event::Other));
    };
    let Some(subject) = words.next() else {
        return Some((time, Event::Other));
    };
    if time.is_none() {
        return Some((None, Event::Other));
    }
    let fields: Vec<_> = words.collect();
    let field = |key: &str| fields.iter().find_map(|word| word.strip_prefix(key));
    // The log writes a class outside its own prefixes as `<iri>`.
    let class = class
        .strip_prefix('<')
        .and_then(|c| c.strip_suffix('>'))
        .unwrap_or(class);
    let event = match class {
        super::BUILD_START => match (field("version="), field("commit=")) {
            (Some(version), Some(commit)) => Event::Start(Build {
                version: version.to_string(),
                commit: commit.to_string(),
            }),
            _ => Event::Other,
        },
        "log:ProcessStart" => field("pid=")
            .and_then(|pid| pid.parse().ok())
            .map_or(Event::Other, Event::ProcessStart),
        "log:Access" if field("verb=") == Some("source") && field("outcome=") == Some("ok") => {
            match field("dur=").and_then(|d| d.parse().ok()) {
                Some(duration) => Event::Read {
                    group: groups.group_once(subject),
                    duration,
                },
                None => Event::Other,
            }
        }
        _ => Event::Other,
    };
    Some((time, event))
}

/// Scan newest bytes and lines first. A partial oldest line is never interpreted.
fn read_log(
    dir: &Path,
    prefix: &str,
    groups: &Groups,
    now: chrono::DateTime<chrono::Utc>,
    limit: u64,
) -> std::io::Result<(Vec<Event>, bool, bool)> {
    // Segment stamps are sortable; collisions in one second carry a numeric suffix.
    let mut paths = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(|e| e.ok())
            .filter_map(|entry| {
                let name = entry.file_name();
                let name = name.to_str()?.strip_prefix(prefix)?.strip_suffix(".log")?;
                let stamp = name.get(..20)?;
                let timestamp =
                    chrono::NaiveDateTime::parse_from_str(stamp, "%Y-%m-%dT%H-%M-%SZ").ok()?;
                let suffix = match name.get(20..)? {
                    "" => 0,
                    other => other.strip_prefix('-')?.parse::<u64>().ok()?,
                };
                Some((timestamp, suffix, entry.path()))
            })
            .collect::<Vec<_>>(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    paths.sort_unstable();
    paths.reverse();
    let cutoff = now - chrono::Duration::days(14);
    let mut remaining = limit;
    let mut events = Vec::new();
    let mut stopped_bytes = false;
    let mut stopped_age = false;
    // A single bad clock reading cannot date an entire segment.
    let mut collect_line = |line: &mut [u8]| {
        line.reverse();
        if let Ok(text) = std::str::from_utf8(line) {
            if let Some((time, event)) = parse_line(text, groups) {
                if time.is_none_or(|time| time >= cutoff) {
                    events.push(event);
                }
            }
        }
    };
    for (file_index, (stamp, _, path)) in paths.iter().enumerate() {
        if stamp.and_utc() < cutoff {
            stopped_age = true;
            break;
        }
        if remaining == 0 {
            stopped_bytes = true;
            break;
        }
        let mut file = std::fs::File::open(path)?;
        let mut pos = file.metadata()?.len();
        let mut line = Vec::new();
        let mut too_long = false;
        while pos > 0 && remaining > 0 {
            let size = pos.min(remaining).min(8192) as usize;
            pos -= size as u64;
            remaining -= size as u64;
            file.seek(SeekFrom::Start(pos))?;
            let mut block = vec![0; size];
            file.read_exact(&mut block)?;
            for byte in block.into_iter().rev() {
                if byte != b'\n' {
                    if line.len() < MAX_LINE && !too_long {
                        line.push(byte);
                    } else {
                        too_long = true;
                    }
                    continue;
                }
                if !too_long && !line.is_empty() {
                    collect_line(&mut line);
                }
                line.clear();
                too_long = false;
            }
        }
        if pos == 0 && !too_long && !line.is_empty() {
            collect_line(&mut line);
        }
        if remaining == 0 && (pos > 0 || file_index + 1 < paths.len()) {
            stopped_bytes = true;
            break;
        }
    }
    events.reverse();
    Ok((events, stopped_bytes, stopped_age))
}

use async_trait::async_trait;
use ikigai_core::{
    ArgSpec, Description, Endpoint, Error, Invocation, ReprType, Representation, Result, Verb,
};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn slowest_first(row: &SlowRead) -> std::cmp::Reverse<Option<u64>> {
    std::cmp::Reverse(row.running.slowest_tenth_ms)
}

impl Stats {
    fn write_line(&self, out: &mut String, label: &str) {
        let median = self
            .median_ms
            .map_or_else(|| "none".into(), |ms| format!("{ms} ms"));
        let tenth = self
            .slowest_tenth_ms
            .map_or_else(|| "none".into(), |ms| format!("{ms} ms"));
        let _ = writeln!(
            out,
            "  {label}: {} reads, median {median}, slowest tenth {tenth}, {:.1}% quick.",
            self.reads, self.quick_percent
        );
    }
}

const LOG_OFF: &str =
    "The file log is off. Check destination in gonk.log.toml.\nThere is nothing to compare.";

impl Report {
    fn log_off() -> Self {
        Self {
            status: LOG_OFF,
            ..compare(Vec::new(), Build::running())
        }
    }

    fn with_limits(mut self, bytes: bool, age: bool) -> Self {
        self.stopped_at_bytes = bytes;
        self.stopped_at_age = age;
        if bytes && !self.reached_running_start {
            self.status = "gonk could not reach the running version's start, so it cannot compare.";
        }
        self
    }

    fn text(&self) -> String {
        let mut out = format!(
            "Running version {} (commit {}).\n",
            self.running.version, self.running.commit
        );
        if self.status == LOG_OFF {
            let _ = writeln!(out, "{}", self.status);
            return out;
        }
        if let Some(previous) = &self.previous {
            let _ = writeln!(
                out,
                "Compared with version {} (commit {}).",
                previous.version, previous.commit
            );
        }
        out.push_str("Scanned newest first, at most 14 days and 256 MB (256,000,000 bytes).\n");
        if self.stopped_at_age {
            out.push_str("Stopped at the 14-day limit.\n");
        }
        if self.stopped_at_bytes {
            out.push_str("Stopped at the 256 MB limit.\n");
        }
        if self.previous.is_none() {
            let _ = writeln!(out, "{}", self.status);
        }
        let _ = writeln!(out, "{}", self.explanation);
        let _ = writeln!(
            out,
            "{} {} no version.",
            self.unversioned_lines,
            if self.unversioned_lines == 1 {
                "line has"
            } else {
                "lines have"
            }
        );
        let _ = writeln!(
            out,
            "Other names hold {} read{} and are not judged.",
            self.other_names,
            if self.other_names == 1 { "" } else { "s" }
        );
        if self.previous.is_some() {
            let _ = writeln!(
                out,
                "{} group{} ({} read{}) had too few reads to judge.",
                self.too_few_groups,
                if self.too_few_groups == 1 { "" } else { "s" },
                self.too_few_reads,
                if self.too_few_reads == 1 { "" } else { "s" }
            );
            if self.slower.is_empty() && self.no_longer_quick.is_empty() {
                let _ = writeln!(out, "{}", self.status);
            }
            let mut rows: Vec<_> = self.slower.iter().chain(&self.no_longer_quick).collect();
            rows.sort_by_key(|row| slowest_first(row));
            for row in rows {
                let _ = writeln!(out, "{}", row.resource);
                row.before.write_line(&mut out, "Before");
                row.running.write_line(&mut out, "Now");
                if row.quick_share_fell {
                    out.push_str("  Quick share fell by at least a quarter. gonk may recompute more often.\n");
                }
            }
        }
        out
    }
}

struct Busy(Arc<AtomicBool>);
impl Drop for Busy {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub(super) struct TimingEndpoint(pub(super) Arc<super::Upgrade>);

#[async_trait]
impl Endpoint for TimingEndpoint {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!("{} answers Source", super::TIMING)));
        }
        if !inv.capability.allows(crate::system::CAP_READ) {
            return Err(Error::Denied(
                format!("{} needs `{}`", super::TIMING, crate::system::CAP_READ).into(),
            ));
        }
        let upgrade = Arc::clone(&self.0);
        if upgrade
            .timing_busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(Error::RetryAfter {
                delay: Some(std::time::Duration::from_secs(3)),
                detail: "A timing report is already running. Try again in 3 seconds.".into(),
            });
        }
        let busy = Busy(Arc::clone(&upgrade.timing_busy));
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("gonk-upgrade-timing".into())
            .spawn(move || {
                let _busy = busy;
                let answer = run(&upgrade);
                let _ = tx.send(answer);
            })
            .map_err(|e| Error::Endpoint(format!("Could not start the timing report: {e}")))?;
        let report = rx
            .await
            .map_err(|_| Error::Endpoint("The timing report stopped unexpectedly.".into()))?
            .map_err(Error::Endpoint)?;
        if matches!(inv.inline_str("as"), Ok(super::JSON)) {
            let mut bytes = serde_json::to_vec(&report)
                .map_err(|_| Error::Endpoint("Could not encode the timing report.".into()))?;
            bytes.push(b'\n');
            Ok(Representation::new(
                ReprType::new(super::JSON).with_param("charset", "utf-8"),
                bytes,
            ))
        } else {
            Ok(Representation::new(
                ReprType::new("text/plain").with_param("charset", "utf-8"),
                report.text().into_bytes(),
            ))
        }
    }
    fn name(&self) -> &str {
        "gonk-upgrade-timing"
    }
    fn describe(&self) -> Description {
        Description::new("gonk-upgrade-timing")
            .title("Reads slower after an upgrade")
            .summary(
                "Compare successful logged reads across builds, grouped without deployment names.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(crate::system::CAP_READ)
            .input(
                ArgSpec::new("as")
                    .summary("the representation to answer in")
                    .class(super::XSD_STRING)
                    .one_of(["text/plain", super::JSON])
                    .default_value("text/plain")
                    .optional(),
            )
            .output("text/plain")
            .output(super::JSON)
    }
}

#[cfg(test)]
mod written {
    use super::*;
    #[test]
    fn the_entry_the_record_writes_is_the_entry_the_report_reads() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("log");
        let record = crate::access::Record::open(dir.path(), &log)
            .unwrap()
            .unwrap();
        record.close();
        let groups = Groups::from_patterns([]);
        let (events, _, _) =
            read_log(&log, "gonk-", &groups, chrono::Utc::now(), MAX_BYTES).unwrap();
        assert!(events
            .iter()
            .any(|e| matches!(e, Event::ProcessStart(pid) if *pid == std::process::id())));
        assert!(events
            .iter()
            .any(|e| matches!(e, Event::Start(b) if *b == Build::running())));
    }
    #[test]
    fn a_read_that_stopped_being_quick_is_said() {
        let build = |v: &str| Build {
            version: v.into(),
            commit: v.into(),
        };
        let mut events = vec![Event::Start(build("old"))];
        let read = |duration| Event::Read {
            group: Some("g".into()),
            duration,
        };
        events.extend((0..30).map(|_| read(0)));
        events.push(Event::Start(build("new")));
        events.extend((0..30).map(|_| read(900)));
        let report = compare(events, build("new"));
        assert!(report
            .text()
            .contains("g\n  Before: 30 reads, median none, slowest tenth none, 100.0% quick."));
        assert!(!report.text().contains("No read got"));
    }
}

fn run(upgrade: &super::Upgrade) -> std::result::Result<Report, String> {
    let hub = upgrade
        .hub
        .get()
        .and_then(std::sync::Weak::upgrade)
        .ok_or("The kernel is not ready for a timing report.")?;
    let mut kernels = vec![hub];
    if let Some(http) = upgrade.http.get().and_then(std::sync::Weak::upgrade) {
        kernels.push(http);
    }
    let groups = Groups::from_kernels(&kernels);
    let Some(handle) = upgrade.log.get() else {
        return Ok(Report::log_off());
    };
    let config = handle.config();
    let report = if config.destination == ikigai_log::Destination::File {
        let instance = handle.open_segment().map(|(_, instance)| instance);
        let instance_name = instance
            .as_deref()
            .map(|name| name.strip_prefix(ikigai_log::INSTANCE_NS).unwrap_or(name))
            .unwrap_or_else(|| config.instance_name());
        let name: String = instance_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let prefix = format!("{name}-");
        let directory = config
            .directory
            .as_deref()
            .ok_or("The log directory is not known.")?;
        let (events, bytes, age) =
            read_log(directory, &prefix, &groups, chrono::Utc::now(), MAX_BYTES)
                .map_err(|_| "The log segments could not be read.".to_string())?;
        compare(events, Build::running()).with_limits(bytes, age)
    } else {
        Report::log_off()
    };
    Ok(report)
}

#[cfg(test)]
mod fixtures {
    use super::*;

    fn build(commit: &str) -> Build {
        Build {
            version: "1".into(),
            commit: commit.into(),
        }
    }

    fn samples(durations: impl IntoIterator<Item = u64>) -> impl Iterator<Item = Event> {
        durations.into_iter().map(|duration| Event::Read {
            group: Some("g".into()),
            duration,
        })
    }

    fn pair(before: &[u64], running: &[u64]) -> Report {
        let mut events = vec![Event::Start(build("old"))];
        events.extend(samples(before.iter().copied()));
        events.push(Event::Start(build("new")));
        events.extend(samples(running.iter().copied()));
        compare(events, build("new"))
    }

    #[test]
    fn twice_as_slow_still_needs_100_ms() {
        assert!(pair(&[40; 30], &[99; 30]).slower.is_empty());
        assert!(pair(&[51; 30], &[100; 30]).slower.is_empty());
        assert_eq!(pair(&[50; 30], &[100; 30]).slower.len(), 1);
        assert!(pair(&[0; 30], &[99; 30]).no_longer_quick.is_empty());
    }

    #[test]
    fn both_versions_need_thirty_reads() {
        for (old, new) in [(29, 30), (30, 29), (29, 29)] {
            let report = pair(&vec![20; old], &vec![200; new]);
            assert!(report.slower.is_empty());
            assert_eq!(report.too_few_reads, old + new);
            assert_eq!(report.too_few_groups, 1);
        }
    }

    #[test]
    fn a_restart_alone_has_no_previous_version() {
        let report = compare(
            vec![Event::Start(build("new")), Event::Start(build("new"))],
            build("new"),
        );
        assert_eq!(report.previous, None);
    }

    #[test]
    fn previous_is_the_last_different_commit_before_a_restart() {
        let events = ["first", "old", "new", "new"].map(|c| Event::Start(build(c)));
        assert_eq!(
            compare(events.into(), build("new")).previous,
            Some(build("old"))
        );
    }

    #[test]
    fn only_the_latest_process_can_supply_a_missing_build() {
        let mut events = vec![Event::ProcessStart(1)];
        events.extend(samples([30; 3]));
        events.push(Event::ProcessStart(2));
        events.extend(samples([60; 2]));
        assert_eq!(compare(events, build("new")).unversioned_lines, 5);
    }

    #[test]
    fn the_slowest_tenth_is_the_ninetieth_percentile() {
        let mut times = [30; 30];
        times[26..].copy_from_slice(&[100, 150, 200, 900]);
        let report = pair(&[50; 30], &times);
        assert_eq!(report.slower[0].running.slowest_tenth_ms, Some(100));
        assert_eq!(report.slower[0].running.median_ms, Some(30.0));
    }

    #[test]
    fn quick_share_must_fall_by_at_least_a_quarter() {
        let mut old = [20; 40];
        old[..20].fill(0);
        for (quick, fell) in [(16, false), (15, true), (14, true)] {
            let mut new = [200; 40];
            new[..quick].fill(0);
            assert_eq!(pair(&old, &new).slower[0].quick_share_fell, fell);
        }
    }

    #[test]
    fn untrusted_templates_win_ties() {
        let groups = Groups::from_patterns([
            "urn:iki:ledger:{ledger}:next".into(),
            "urn:iki:ledger:{tenant}:next".into(),
        ]);
        assert_eq!(groups.group("urn:iki:ledger:private:next"), None);
    }

    #[test]
    fn a_mounted_pattern_is_never_trusted() {
        let groups =
            Groups::from_catalog([
                SpaceEntry::new("urn:iki:ledger:{ledger}:next", "ledger").with_origin("peer")
            ]);
        assert_eq!(groups.group("urn:iki:ledger:private:next"), None);
    }

    #[test]
    fn each_side_needs_ten_timed_reads_unless_all_were_quick_before() {
        for (old, new) in [(1, 30), (9, 10), (10, 9), (30, 1), (0, 9), (10, 0)] {
            let mut before = [0; 30];
            before[..old].fill(1);
            let mut now = [0; 30];
            now[..new].fill(100);
            let report = pair(&before, &now);
            assert_eq!(
                (report.too_few_groups, report.too_few_reads),
                (1, 60),
                "{old}, {new}"
            );
            assert!(report.slower.is_empty() && report.no_longer_quick.is_empty());
        }
        let mut before = [0; 30];
        before[..10].fill(1);
        let mut now = [0; 30];
        now[..10].fill(100);
        assert_eq!(pair(&before, &now).slower.len(), 1);
        assert_eq!(pair(&[0; 30], &now).no_longer_quick.len(), 1);
    }

    #[test]
    fn rotation_keeps_the_build_but_a_release_without_a_marker_has_none() {
        let time = chrono::Utc::now().to_rfc3339();
        let process = |pid| format!("{time} log:ProcessStart urn:log:gonk seq=1 pid={pid}\n");
        let reads = |duration| read(&time, "urn:iki:ledger:default:next", duration).repeat(15);
        let log = process(10)
            + &start(&time, "1", "old")
            + &reads(20)
            + &process(10)
            + &reads(20)
            + &process(11)
            + &reads(900)
            + &process(12)
            + &start(&time, "1", "new")
            + &reads(200)
            + &process(12)
            + &reads(200);
        let groups = groups();
        let events = log
            .lines()
            .filter_map(|line| parse_line(line, &groups).map(|(_, e)| e))
            .collect();
        let report = compare(events, build("new"));
        assert_eq!(report.previous, Some(build("old")));
        assert_eq!(report.slower.len(), 1);
        assert_eq!(report.slower[0].before.reads, 30);
        assert_eq!(report.slower[0].running.reads, 30);
        assert_eq!(report.unversioned_lines, 18);
    }

    #[test]
    fn full_rows_are_slowest_first_in_both_faces() {
        let mut events = Vec::new();
        for commit in ["old", "new"] {
            events.push(Event::Start(build(commit)));
            for (name, before, now) in
                [("a", 20, 100), ("b", 0, 200), ("c", 50, 300), ("d", 0, 400)]
            {
                events.extend((0..30).map(|_| Event::Read {
                    group: Some(name.into()),
                    duration: if commit == "old" { before } else { now },
                }));
            }
        }
        let report = compare(events, build("new"));
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["status"], "These reads got slower.");
        assert_eq!(json["slower"][0]["resource"], "c");
        let row = &json["no_longer_quick"][0];
        assert_eq!(row["resource"], "d");
        assert_eq!(row["before"]["reads"], 30);
        assert_eq!(row["before"]["quick_percent"], 100.0);
        assert_eq!(row["before"]["median_ms"], serde_json::Value::Null);
        assert_eq!(row["running"]["slowest_tenth_ms"], 400);
        assert_eq!(row["quick_share_fell"], true);
        let text = report.text();
        assert!(text.lines().all(|line| line.len() <= 80), "{text}");
        assert!(text.contains("d\n  Before: 30 reads, median none, slowest tenth none, 100.0% quick.\n  Now: 30 reads, median 400 ms, slowest tenth 400 ms, 0.0% quick.\n  Quick share fell by at least a quarter. gonk may recompute more often.\nc\n  Before: 30 reads, median 50 ms, slowest tenth 50 ms, 0.0% quick.\n  Now: 30 reads, median 300 ms, slowest tenth 300 ms, 0.0% quick.\nb\n"), "{text}");
    }

    #[test]
    fn an_old_line_is_skipped_but_only_an_old_segment_stops_the_scan() {
        let dir = tempfile::tempdir().unwrap();
        let now = "2026-01-16T00:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap();
        let good = |ms| read(&now.to_rfc3339(), "urn:iki:ledger:x:next", ms);
        let old = read("2001-01-01T00:00:00Z", "urn:iki:ledger:x:next", 99);
        let scan = || read_log(dir.path(), "gonk-", &groups(), now, MAX_BYTES).unwrap();
        std::fs::write(
            dir.path().join("gonk-2026-01-16T00-00-00Z.log"),
            old.clone() + &good(2) + &old + &good(3),
        )
        .unwrap();
        std::fs::write(dir.path().join("gonk-2026-01-02T00-00-00Z.log"), good(1)).unwrap();
        let (events, bytes, age) = scan();
        assert!(!bytes && !age);
        assert!(matches!(
            events.as_slice(),
            [
                Event::Read { duration: 1, .. },
                Event::Read { duration: 2, .. },
                Event::Read { duration: 3, .. }
            ]
        ));
        std::fs::write(dir.path().join("gonk-2026-01-01T23-59-59Z.log"), good(4)).unwrap();
        let (events, bytes, age) = scan();
        assert!(!bytes && age);
        assert_eq!(events.len(), 3);
    }

    #[test]
    fn last_rotation_does_not_replace_a_known_build() {
        let mut events = vec![Event::ProcessStart(1), Event::Start(build("old"))];
        events.extend(samples([20; 15]));
        events.push(Event::ProcessStart(1));
        events.extend(samples([20; 15]));
        events.push(Event::Start(build("new")));
        events.extend(samples([200; 30]));
        let report = compare(events, build("new"));
        assert_eq!(report.slower.len(), 1);
        assert_eq!(report.slower[0].before.reads, 30);
        assert_eq!(report.slower[0].running.reads, 30);
    }

    fn groups() -> Groups {
        Groups::from_patterns(
            [
                "urn:iki:gonk:dispatch:{ledger}:item:{id}",
                "urn:iki:ledger:{ledger}:next",
                "urn:iki:ledger:{ledger}:items",
            ]
            .into_iter()
            .map(str::to_owned),
        )
    }
    fn start(time: &str, version: &str, commit: &str) -> String {
        format!("{time} <urn:iki:gonk:class:BuildStart> urn:iki:gonk:upgrade seq=1 version={version} commit={commit}\n")
    }
    fn read(time: &str, name: &str, duration: u64) -> String {
        format!("{time} log:Access {name} seq=2 door=http verb=source outcome=ok bytes=1 dur={duration} wait=0 client=distinctive-client principal=distinctive-principal q=distinctive-argument\n")
    }
    #[test]
    fn written_segments_compare_two_builds_without_disclosing_fixture_values() {
        let dir = tempfile::tempdir().unwrap();
        let now = "2026-01-01T00:01:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap();
        let time = now.to_rfc3339();
        let old = Build {
            version: "0.0.1".into(),
            commit: "old".into(),
        };
        let new = Build {
            version: "0.0.2".into(),
            commit: "new".into(),
        };
        let mut first = read(&time, "urn:iki:ledger:distinctive-ledger:next", 5);
        first.push_str("this does not parse\n");
        first.push_str(&start(&time, &old.version, &old.commit));
        let mut second = String::new();
        for i in 0..40 {
            first.push_str(&read(
                &time,
                "urn:iki:gonk:dispatch:distinctive-ledger:item:123",
                if i < 10 { 0 } else { 20 },
            ));
            first.push_str(&read(&time, "urn:iki:ledger:distinctive-ledger:next", 300));
            second.push_str(&read(
                &time,
                "urn:iki:gonk:dispatch:distinctive-ledger:item:456",
                200,
            ));
            second.push_str(&read(&time, "urn:iki:ledger:distinctive-ledger:next", 20));
        }
        for _ in 0..10 {
            first.push_str(&read(&time, "urn:iki:ledger:distinctive-ledger:items", 20));
            second.push_str(&read(&time, "urn:iki:ledger:distinctive-ledger:items", 300));
        }
        first.push_str(&start(&time, &new.version, &new.commit));
        second.push_str(&read(&time, "urn:repo:distinctive-browse-root:tree", 900));
        second.push_str(&read(&time, "urn:script:distinctive-script-name", 900));
        std::fs::write(dir.path().join("gonk-2026-01-01T00-00-00Z.log"), first).unwrap();
        std::fs::write(dir.path().join("gonk-2026-01-01T00-00-01Z.log"), second).unwrap();
        let (events, bytes, age) =
            read_log(dir.path(), "gonk-", &groups(), now, MAX_BYTES).unwrap();
        assert!(!bytes && !age);
        let report = compare(events, new);
        assert_eq!(report.previous, Some(old));
        assert_eq!(report.unversioned_lines, 2);
        assert_eq!(report.other_names, 2);
        assert_eq!(report.too_few_groups, 1);
        assert_eq!(report.too_few_reads, 20);
        assert_eq!(report.slower.len(), 1);
        assert_eq!(
            report.slower[0].resource,
            "urn:iki:gonk:dispatch:{ledger}:item:{id}"
        );
        assert!(report.slower[0].quick_share_fell);
        assert_eq!(report.slower[0].before.median_ms, Some(20.0));
        let text = report.text();
        assert!(text.contains("The log does not identify cache hits. Successful reads under 1 ms are quick.\nThe median and slowest tenth leave out quick reads."));
        assert!(
            text.contains("2 lines have no version.\nOther names hold 2 reads and are not judged.")
        );
        assert!(text.contains("1 group (20 reads) had too few reads to judge."));
        assert!(
            text.contains("Quick share fell by at least a quarter. gonk may recompute more often.")
        );
        for face in [report.text(), serde_json::to_string(&report).unwrap()] {
            for secret in [
                "distinctive-ledger",
                "distinctive-browse-root",
                "distinctive-script-name",
                "distinctive-client",
                "distinctive-principal",
                "distinctive-argument",
            ] {
                assert!(!face.contains(secret), "{secret} appeared in {face}");
            }
        }
    }
    #[test]
    fn no_older_build_and_process_start_fallback() {
        let current = Build::running();
        let report = compare(
            vec![
                Event::Read {
                    group: None,
                    duration: 1,
                },
                Event::ProcessStart(2),
                Event::Read {
                    group: None,
                    duration: 1,
                },
            ],
            current,
        );
        assert!(report.previous.is_none());
        assert_eq!(report.unversioned_lines, 2);
        assert!(report
            .text()
            .contains("gonk can compare after the next upgrade."));
        assert!(serde_json::to_string(&report)
            .unwrap()
            .contains("gonk can compare after the next upgrade."));
    }
    #[test]
    fn latest_process_start_recovers_running_build_after_a_deleted_marker() {
        let old = Build {
            version: "0.0.1".into(),
            commit: "old".into(),
        };
        let current = Build::running();
        let mut events = vec![Event::Start(old.clone())];
        for _ in 0..30 {
            events.push(Event::Read {
                group: Some("urn:iki:ledger:{ledger}:next".into()),
                duration: 20,
            });
        }
        events.push(Event::ProcessStart(2));
        for _ in 0..30 {
            events.push(Event::Read {
                group: Some("urn:iki:ledger:{ledger}:next".into()),
                duration: 200,
            });
        }
        let report = compare(events, current);
        assert_eq!(report.previous, Some(old));
        assert_eq!(report.slower.len(), 1);
        assert_eq!(report.slower[0].before.reads, 30);
        assert_eq!(report.slower[0].running.reads, 30);
    }
    #[test]
    fn extreme_durations_do_not_overflow_the_slowdown_threshold() {
        let old = Build {
            version: "old".into(),
            commit: "old".into(),
        };
        let current = Build::running();
        let mut events = vec![Event::Start(old)];
        for _ in 0..30 {
            events.push(Event::Read {
                group: Some("urn:example:read".into()),
                duration: u64::MAX / 2 + 1,
            });
        }
        events.push(Event::Start(current.clone()));
        for _ in 0..30 {
            events.push(Event::Read {
                group: Some("urn:example:read".into()),
                duration: u64::MAX,
            });
        }
        let report = compare(events, current);
        assert!(report.slower.is_empty());
        assert!(report
            .text()
            .contains("No read got at least twice as slow and took 100 ms or more."));
    }
    #[test]
    fn only_successful_source_reads_are_samples() {
        let time = chrono::Utc::now().to_rfc3339();
        let good = read(&time, "urn:iki:ledger:private:next", 5);
        assert!(matches!(
            parse_line(&good, &groups()),
            Some((_, Event::Read { .. }))
        ));
        assert!(matches!(
            parse_line(&good.replace("outcome=ok", "outcome=denied"), &groups()),
            Some((_, Event::Other))
        ));
        assert!(matches!(
            parse_line(&good.replace("verb=source", "verb=sink"), &groups()),
            Some((_, Event::Other))
        ));
        assert!(matches!(
            parse_line(&good.replace("dur=5", "dur=broken"), &groups()),
            Some((_, Event::Other))
        ));
    }
    #[test]
    fn byte_and_age_limits_stop_the_scan() {
        let dir = tempfile::tempdir().unwrap();
        let now = "2026-01-16T00:00:00Z"
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap();
        let log = read(&now.to_rfc3339(), "urn:iki:ledger:x:next", 5);
        std::fs::write(dir.path().join("gonk-2026-01-16T00-00-00Z.log"), &log).unwrap();
        std::fs::write(dir.path().join("gonk-2026-01-01T00-00-00Z.log"), log).unwrap();
        let (events, bytes, age) =
            read_log(dir.path(), "gonk-", &groups(), now, MAX_BYTES).unwrap();
        assert_eq!(events.len(), 1);
        assert!(!bytes && age);
        let (_, bytes, _) = read_log(dir.path(), "gonk-", &groups(), now, 12).unwrap();
        assert!(bytes);
        let report = compare(Vec::new(), Build::running()).with_limits(true, true);
        assert!(report.text().contains("Stopped at the 256 MB limit.\ngonk could not reach the running version's start, so it cannot compare."));
        let reached = compare(vec![Event::Start(Build::running())], Build::running())
            .with_limits(true, false);
        assert!(!reached.text().contains("could not reach"));
        assert!(report
            .text()
            .contains("at most 14 days and 256 MB (256,000,000 bytes)"));
        assert!(report.text().contains("Stopped at the 14-day limit."));
        assert!(report.text().contains("Stopped at the 256 MB limit."));
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["byte_limit"], 256_000_000);
        assert_eq!(json["lookback_days"], 14);
        assert_eq!(json["stopped_at_age"], true);
        assert_eq!(json["stopped_at_bytes"], true);
    }
}
