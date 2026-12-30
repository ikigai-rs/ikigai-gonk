//! Privacy-preserving grouping of access-log subjects.

use ikigai_core::{Grammar, Iri, Kernel, UriTemplate};

/// The catalog is sampled on each report, so dynamically rebound endpoints are seen.
/// Only patterns whose fixed text is known to come from code can be displayed.
struct Groups(Vec<UriTemplate>);

impl Groups {
    fn from_kernel(kernel: &Kernel) -> Self {
        Self::from_patterns(
            kernel
                .entries()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|e| e.origin.is_none().then_some(e.pattern)),
        )
    }

    fn from_patterns(patterns: impl IntoIterator<Item = String>) -> Self {
        let mut templates: Vec<_> = patterns
            .into_iter()
            .filter(|p| safe_pattern(p))
            .filter_map(|p| UriTemplate::parse(p).ok())
            .collect();
        templates.sort_by(|a, b| {
            fixed_len(b)
                .cmp(&fixed_len(a))
                .then_with(|| a.source().cmp(b.source()))
        });
        templates.dedup_by(|a, b| a.source() == b.source());
        Self(templates)
    }

    fn group(&self, name: &str) -> Option<&str> {
        let iri = Iri::parse(name).ok()?;
        self.0
            .iter()
            .find(|t| t.match_iri(&iri).is_some())
            .map(UriTemplate::source)
    }
}

fn fixed_len(t: &UriTemplate) -> usize {
    t.source().len() - t.variables().map(|v| v.len() + 2).sum::<usize>()
}

// Ledger grammars and dispatch are built from constants in their respective modules.
// Configured roots, scripts, aliases and mounted peers are deliberately not trusted.
fn safe_pattern(p: &str) -> bool {
    if let Some(suffix) = p.strip_prefix("urn:iki:ledger:{ledger}:") {
        return matches!(
            suffix,
            "next"
                | "items"
                | "count"
                | "counts"
                | "item:{id}"
                | "item:{id}:state"
                | "item:{id}:state:{value}"
                | "item:{id}:holder:{holder}"
                | "item:{id}:closed"
                | "item:{id}:about"
                | "item:{id}:history"
                | "item:{id}:revisit"
                | "item:{id}:condition"
                | "item:{id}:condition:use:{use}:met"
                | "item:{id}:condition:use:{use}:stuck"
                | "item:{id}:notes"
                | "item:{id}:sessions"
                | "wait:item:{id}"
                | "offers"
                | "claim"
                | "doctor"
                | "stalled"
                | "history"
                | "sessions"
        );
    }
    matches!(
        p,
        "urn:iki:gonk:dispatch:{ledger}"
            | "urn:iki:gonk:dispatch:{ledger}:item:{id}"
            | "urn:iki:gonk:fragment:queue-depth"
            | "urn:iki:ledger:next"
            | "urn:iki:gonk:page:item:{ledger}:{id}"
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
    ProcessStart,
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
    running: Build,
    previous: Option<Build>,
    unversioned_lines: usize,
    other_names: usize,
    too_few_groups: usize,
    too_few_reads: usize,
    slower: Vec<SlowRead>,
    stopped_at_bytes: bool,
    stopped_at_age: bool,
}

fn compare(events: Vec<Event>, running: Build) -> Report {
    let latest_process = events
        .iter()
        .rposition(|e| matches!(e, Event::ProcessStart));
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
    let mut version = None;
    let mut unversioned_lines = 0;
    let mut other_names = 0;
    let mut groups: BTreeMap<String, (Samples, Samples)> = BTreeMap::new();
    for (index, event) in events.into_iter().enumerate() {
        match event {
            Event::Start(build) => version = Some(build),
            Event::ProcessStart if Some(index) == latest_process => version = Some(running.clone()),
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
        explanation: "The log does not identify cache hits. Successful reads under 1 ms are quick and are excluded from the median and slowest tenth.",
        running,
        previous,
        unversioned_lines,
        other_names,
        too_few_groups: 0,
        too_few_reads: 0,
        slower: Vec::new(),
        stopped_at_bytes: false,
        stopped_at_age: false,
    };
    if report.previous.is_none() {
        return report;
    }
    for (resource, (mut before, mut now)) in groups {
        if before.count() < 30 || now.count() < 30 {
            report.too_few_groups += 1;
            report.too_few_reads += before.count() + now.count();
            continue;
        }
        let old = before.stats();
        let new = now.stats();
        let slow = matches!((old.slowest_tenth_ms, new.slowest_tenth_ms),
            (Some(a), Some(b)) if b >= 100 && b >= a.saturating_mul(2));
        if slow {
            let quick_share_fell = old.quick > 0
                && (new.quick as u128) * (old.reads as u128) * 4
                    <= (old.quick as u128) * (new.reads as u128) * 3;
            report.slower.push(SlowRead {
                resource,
                before: old,
                running: new,
                quick_share_fell,
            });
        }
    }
    report
}

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_LINE: usize = 64 * 1024;

/// Parse only fields needed for the comparison. Never retain a concrete subject or caller.
fn parse_line(line: &str, groups: &Groups) -> Option<(chrono::DateTime<chrono::Utc>, Event)> {
    let mut words = line.split_ascii_whitespace();
    let time = chrono::DateTime::parse_from_rfc3339(words.next()?)
        .ok()?
        .to_utc();
    let class = words.next()?;
    let subject = words.next()?;
    let fields: Vec<_> = words.collect();
    let field = |key: &str| fields.iter().find_map(|word| word.strip_prefix(key));
    let event = match class {
        "urn:iki:gonk:upgrade:BuildStart" => Event::Start(Build {
            version: field("version=")?.to_string(),
            commit: field("commit=")?.to_string(),
        }),
        "log:ProcessStart" => Event::ProcessStart,
        "log:Access" if field("verb=") == Some("source") && field("outcome=") == Some("ok") => {
            Event::Read {
                group: groups.group(subject).map(str::to_owned),
                duration: field("dur=")?.parse().ok()?,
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
    let mut paths = match std::fs::read_dir(dir) {
        Ok(entries) => entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(prefix) && n.ends_with(".log"))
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
    'files: for (file_index, path) in paths.iter().enumerate() {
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
                    line.reverse();
                    if let Ok(text) = std::str::from_utf8(&line) {
                        if let Some((time, event)) = parse_line(text, groups) {
                            if time < cutoff {
                                stopped_age = true;
                                break 'files;
                            }
                            events.push(event);
                        }
                    }
                }
                line.clear();
                too_long = false;
            }
        }
        if pos == 0 && !too_long && !line.is_empty() {
            line.reverse();
            if let Ok(text) = std::str::from_utf8(&line) {
                if let Some((time, event)) = parse_line(text, groups) {
                    if time < cutoff {
                        stopped_age = true;
                        break;
                    }
                    events.push(event);
                }
            }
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

impl Report {
    fn text(&self) -> String {
        let mut out = format!(
            "Running version {} (commit {}).\n",
            self.running.version, self.running.commit
        );
        match &self.previous {
            Some(previous) => {
                let _ = writeln!(
                    out,
                    "Compared with version {} (commit {}).",
                    previous.version, previous.commit
                );
            }
            None => out.push_str(
                "No older version is available to compare; two builds must write a start entry.\n",
            ),
        }
        out.push_str("The log does not identify cache hits. Successful reads under 1 ms are quick; they are excluded from the median and slowest tenth.\n");
        let _ = writeln!(
            out,
            "{} lines have no version; other names hold {} reads and are not judged.",
            self.unversioned_lines, self.other_names
        );
        if self.stopped_at_age {
            out.push_str("Stopped at the 14-day limit.\n");
        }
        if self.stopped_at_bytes {
            out.push_str("Stopped at the 256 MiB limit.\n");
        }
        if self.previous.is_some() {
            let _ = writeln!(
                out,
                "{} groups ({} reads) had too few reads to judge.",
                self.too_few_groups, self.too_few_reads
            );
            if self.slower.is_empty() {
                out.push_str("No reads met the slowdown threshold.\n");
            }
            for row in &self.slower {
                let _ = writeln!(out, "{}: before {} reads, median {} ms, slowest tenth {} ms, quick {:.1}%; now {} reads, median {} ms, slowest tenth {} ms, quick {:.1}%{}",
                    row.resource, row.before.reads, row.before.median_ms.unwrap_or_default(), row.before.slowest_tenth_ms.unwrap_or_default(),
                    100.0 * row.before.quick as f64 / row.before.reads as f64,
                    row.running.reads, row.running.median_ms.unwrap_or_default(), row.running.slowest_tenth_ms.unwrap_or_default(),
                    100.0 * row.running.quick as f64 / row.running.reads as f64,
                    if row.quick_share_fell { "; quick share fell by at least a quarter; this read may be recomputed more often." } else { "." });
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
            return Err(Error::Endpoint(
                "A timing report is already running; try again when it finishes.".into(),
            ));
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

fn run(upgrade: &super::Upgrade) -> std::result::Result<Report, String> {
    let hub = upgrade
        .hub
        .get()
        .and_then(std::sync::Weak::upgrade)
        .ok_or("The kernel is not ready for a timing report.")?;
    let groups = Groups::from_kernel(&hub);
    let base = ikigai_log::LogConfig::default()
        .with_destination(ikigai_log::Destination::File)
        .with_instance(crate::access::APP)
        .with_directory(upgrade.layout.log_dir());
    let config = ikigai_log::load::complete_in(
        &upgrade.commands.config_home,
        Some(crate::access::APP),
        base,
    )
    .map_err(|_| "The log configuration could not be read.".to_string())?;
    let report = if config.destination == ikigai_log::Destination::File {
        let name: String = config
            .instance_name()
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
        let mut report = compare(events, Build::running());
        report.stopped_at_bytes = bytes;
        report.stopped_at_age = age;
        report
    } else {
        compare(Vec::new(), Build::running())
    };
    Ok(report)
}

#[cfg(test)]
mod fixtures {
    use super::*;
    use std::fmt::Write;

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
        format!("{time} urn:iki:gonk:upgrade:BuildStart urn:iki:gonk:upgrade seq=1 version={version} commit={commit}\n")
    }
    fn read(time: &str, name: &str, duration: u64) -> String {
        format!("{time} log:Access {name} seq=2 door=http verb=source outcome=ok bytes=1 dur={duration} wait=0 client=distinctive-client principal=distinctive-principal q=distinctive-argument\n")
    }
    #[test]
    fn written_segments_compare_two_builds_without_disclosing_fixture_values() {
        let dir = tempfile::tempdir().unwrap();
        let now = chrono::Utc::now();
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
        std::fs::write(dir.path().join("gonk-001.log"), first).unwrap();
        std::fs::write(dir.path().join("gonk-002.log"), second).unwrap();
        let (events, bytes, age) =
            read_log(dir.path(), "gonk-", &groups(), now, MAX_BYTES).unwrap();
        assert!(!bytes && !age);
        let report = compare(events, new);
        assert_eq!(report.previous, Some(old));
        assert_eq!(report.unversioned_lines, 1);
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
                Event::ProcessStart,
                Event::Read {
                    group: None,
                    duration: 1,
                },
            ],
            current,
        );
        assert!(report.previous.is_none());
        assert_eq!(report.unversioned_lines, 1);
        assert!(report.text().contains("No older version"));
    }
    #[test]
    fn byte_and_age_limits_stop_the_scan() {
        let dir = tempfile::tempdir().unwrap();
        let now = chrono::Utc::now();
        let mut log = String::new();
        let _ = write!(
            log,
            "{}",
            read(
                &(now - chrono::Duration::days(15)).to_rfc3339(),
                "urn:iki:ledger:x:next",
                4
            )
        );
        let _ = write!(
            log,
            "{}",
            read(&now.to_rfc3339(), "urn:iki:ledger:x:next", 5)
        );
        std::fs::write(dir.path().join("gonk-001.log"), log).unwrap();
        let (events, bytes, age) =
            read_log(dir.path(), "gonk-", &groups(), now, MAX_BYTES).unwrap();
        assert_eq!(events.len(), 1);
        assert!(!bytes && age);
        let (_, bytes, _) = read_log(dir.path(), "gonk-", &groups(), now, 12).unwrap();
        assert!(bytes);
    }
}
