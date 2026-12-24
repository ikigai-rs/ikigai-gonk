//! Host limits measured from backup metadata and volume stats, never the dataset.

use std::path::Path;

use chrono::{DateTime, Datelike, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};

use crate as ikigai_gonk;
use crate::{backup, system};

/// At or above this fraction of a limit, pay attention.
pub const WATCH_FRACTION: f64 = 0.75;
/// At or above this fraction of a limit, warn in the backup answer too.
pub const ACT_NOW_FRACTION: f64 = 0.90;

const DAY_MS: u64 = 86_400_000;
/// Bound the work per sample even for an unusually large rotation.
const MAX_TREND_VOTERS: usize = 9;

#[derive(Clone, Copy)]
enum Metric {
    Archive,
    Expanded,
    RestoreExpanded,
    Quads,
    StoreFree,
    BackupFree,
    RunTime,
}

impl Metric {
    const fn unit(self) -> &'static str {
        match self {
            Self::Quads => "quads",
            Self::RunTime => "ms",
            _ => "bytes",
        }
    }

    fn is_floor(self) -> bool {
        matches!(self, Self::StoreFree | Self::BackupFree)
    }
}

struct Limit {
    id: &'static str,
    name: &'static str,
    metric: Metric,
    value: u64,
    defined_by: &'static str,
    at_limit: &'static str,
    action: &'static str,
}

macro_rules! limit {
    (@value integer, $constant:path) => { $constant as u64 };
    (@value millis, $constant:path) => { $constant.as_millis() as u64 };
    ($id:literal, $name:literal, $metric:ident, $constant:path, $at:literal, $action:literal) => {
        limit!($id, $name, $metric, $constant, integer, $at, $action)
    };
    ($id:literal, $name:literal, $metric:ident, $constant:path, $convert:ident, $at:literal, $action:literal) => {
        Limit {
            id: $id,
            name: $name,
            metric: Metric::$metric,
            value: limit!(@value $convert, $constant),
            defined_by: stringify!($constant),
            at_limit: $at,
            action: $action,
        }
    };
}

const LIMITS: &[Limit] = &[
    limit!(
        "restore-frame", "Piped restore frame", Archive, ikigai_wire::MAX_FRAME,
        "A single wire frame cannot carry the archive once it and its framing overhead reach the frame limit.",
        "Take and verify a backup in pieces with urn:iki:gonk:backup:chunks before a piped restore stops fitting."
    ),
    limit!(
        "single-file-expanded", "Single-file backup expanded size", Expanded, ikigai_gonk::backup::JOB_ANSWER_BYTES_MAX,
        "Past this bound a full-authority backup switches to per-graph pieces.",
        "Verify the restore procedure for backups in pieces."
    ),
    limit!(
        "single-file-quads", "Single-file backup quad count", Quads, ikigai_gonk::backup::JOB_ANSWER_ROWS_MAX,
        "Past this bound a full-authority backup switches to per-graph pieces.",
        "Verify the restore procedure for backups in pieces."
    ),
    limit!(
        "restore-expanded", "Restore expanded size", RestoreExpanded, ikigai_gonk::backup::RESTORE_MAX_BYTES,
        "Single-file restore refuses expanded N-Quads past this bound.",
        "Take and verify backups in pieces instead of one file."
    ),
    limit!(
        "archive-size", "Encoded archive size", Archive, ikigai_gonk::backup::ARCHIVE_MAX_BYTES,
        "Archive reads and single-file restores refuse encoded input past this bound.",
        "Take and verify backups in pieces instead of one file."
    ),
    limit!(
        "store-free", "Store volume free space", StoreFree, ikigai_gonk::system::DISK_FLOOR_BYTES,
        "The System tab flags space below this floor because the store can stop accepting writes if the volume fills.",
        "Free space on the store volume or make a plan to move the store to a larger volume."
    ),
    limit!(
        "backup-free", "Backup volume free space", BackupFree, ikigai_gonk::system::DISK_FLOOR_BYTES,
        "The System tab flags space below this floor because backups can fail if the volume fills.",
        "Free space on the backup volume, review backup retention, or use a larger volume."
    ),
    limit!(
        "backup-time", "Scheduled backup runtime", RunTime, ikigai_time::DEFAULT_JOB_TIMEOUT,
        millis,
        "At the deadline the scheduler stops waiting and records a timeout.",
        "Check for slow storage or competing work and verify a manual backup before relying on the schedule."
    ),
];

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct Report {
    pub rows: Vec<Row>,
}

impl Report {
    pub(crate) fn json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("headroom rows serialize")
    }

    pub(crate) fn plain(&self) -> String {
        plain(&self.rows)
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct Row {
    pub id: String,
    pub name: String,
    pub unit: String,
    pub limit: u64,
    pub defined_by: String,
    pub current: Option<u64>,
    pub unread: Option<String>,
    pub fraction_used: Option<f64>,
    pub state: String,
    pub at_limit: String,
    pub action: String,
    pub estimate: Option<Estimate>,
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct Estimate {
    pub backups: usize,
    pub growth_per_day: Option<f64>,
    pub date: Option<String>,
    pub note: Option<String>,
}

impl Estimate {
    pub(crate) fn text(&self, unit: &str) -> String {
        match self.growth_per_day {
            None => format!(
                "Not enough history ({} {} with this measurement).",
                self.backups,
                if self.backups == 1 {
                    "backup"
                } else {
                    "backups"
                }
            ),
            Some(rate) => {
                let forecast = match (&self.date, self.note.as_deref()) {
                    (Some(date), _) => format!("Estimated limit date {date} UTC."),
                    (None, Some(note)) => note.into(),
                    _ => String::new(),
                };
                if rate.abs() < 0.005 {
                    return format!(
                        "Not growing, estimate from {} backups. {forecast}",
                        self.backups
                    );
                }
                format!(
                    "{rate:+.2} {unit} per day, estimate from {} backups. {forecast}",
                    self.backups
                )
            }
        }
    }
}

impl Row {
    pub(crate) fn reading(&self) -> String {
        match self.fraction_used {
            Some(fraction) if fraction.is_finite() => {
                format!("{} ({:.1}%)", self.state, fraction * 100.0)
            }
            _ if self.current == Some(0) => "act now (no free space)".into(),
            _ => self.state.clone(),
        }
    }

    pub(crate) fn current_text(&self) -> String {
        match self.current {
            Some(value) => format!("{value} {}", self.unit),
            None => self
                .unread
                .as_deref()
                .unwrap_or("Could not be read.")
                .into(),
        }
    }
}

pub(crate) type Measurement = Result<u64, &'static str>;

struct Sample {
    at: Option<i64>,
    archive: Measurement,
    expanded: Measurement,
    quads: Measurement,
}

impl Sample {
    fn measure(&self, metric: Metric) -> Measurement {
        match metric {
            Metric::Archive => self.archive,
            Metric::Expanded | Metric::RestoreExpanded => self.expanded,
            Metric::Quads => self.quads,
            _ => unreachable!("not a backup measurement"),
        }
    }
}

fn recorded(dir: &Path) -> Result<History, &'static str> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(History::default()),
        Err(_) => return Err("Could not list the backup directory."),
    };
    let mut samples = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|_| "Could not list the backup directory.")?;
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|name| backup::is_own_archive(name)) else {
            continue;
        };
        let archive = entry
            .metadata()
            .ok()
            .filter(|meta| meta.is_file())
            .map(|meta| meta.len())
            .ok_or("Could not read the archive size.");
        let meta = match std::fs::read(dir.join(format!("{name}{}", backup::META_SUFFIX))) {
            Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes)
                .ok()
                .filter(serde_json::Value::is_object)
                .ok_or("The backup sidecar is not a JSON object."),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err("Not recorded (no backup sidecar).")
            }
            Err(_) => Err("Could not read the backup sidecar."),
        };
        let field = |key| {
            meta.as_ref().map_err(|reason| *reason)?.get(key).map_or(
                Err("Not recorded in the backup sidecar."),
                |v: &serde_json::Value| {
                    v.as_u64()
                        .ok_or("Invalid measurement in the backup sidecar.")
                },
            )
        };
        let at = field("taken_at_ms")
            .ok()
            .and_then(|ms| i64::try_from(ms).ok());
        // File names are also timestamps. Use this for newest-file selection, but only use
        // recorded timestamps for trend samples, including for archives copied between volumes.
        let named_at = name
            .strip_prefix("gonk-store-")
            .and_then(|stamp| stamp.strip_suffix(backup::ARCHIVE_SUFFIX))
            .and_then(|stamp| NaiveDateTime::parse_from_str(stamp, "%Y-%m-%dT%H%M%SZ").ok())
            .map(|t| t.and_utc().timestamp_millis());
        samples.push((
            name.to_owned(),
            Sample {
                at,
                archive,
                expanded: field("nquads_bytes"),
                quads: field("quads"),
            },
            named_at,
        ));
    }
    samples.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let single_at = samples
        .last()
        .and_then(|(_, sample, name_at)| sample.at.or(*name_at));
    let latest_chunk =
        backup::newest_chunked_measurement(dir, single_at).map(|(at, quads)| Sample {
            at,
            archive: Err("The newest backup is in pieces."),
            expanded: Err("Expanded size is not recorded for backups in pieces."),
            quads,
        });
    Ok(History {
        single: samples.into_iter().map(|(_, sample, _)| sample).collect(),
        latest_chunk,
    })
}

#[derive(Default)]
struct History {
    single: Vec<Sample>,
    latest_chunk: Option<Sample>,
}

impl History {
    fn latest(&self, metric: Metric) -> Measurement {
        let sample = match metric {
            Metric::Archive | Metric::RestoreExpanded => self.single.last(),
            _ => self.latest_chunk.as_ref().or_else(|| self.single.last()),
        };
        sample
            .ok_or("No matching backup has been taken.")?
            .measure(metric)
    }

    fn points(&self, metric: Metric) -> Vec<(i64, u64)> {
        self.single
            .iter()
            .chain(
                self.latest_chunk
                    .as_ref()
                    .filter(|_| matches!(metric, Metric::Quads)),
            )
            .filter_map(|s| Some((s.at?, s.measure(metric).ok()?)))
            .collect()
    }
}

fn median(values: &mut [f64]) -> f64 {
    let even = values.len().is_multiple_of(2);
    let (lower, upper_middle, _) = values.select_nth_unstable_by(values.len() / 2, f64::total_cmp);
    if even {
        (lower
            .iter()
            .copied()
            .max_by(f64::total_cmp)
            .expect("an even median has two middle values")
            + *upper_middle)
            / 2.0
    } else {
        *upper_middle
    }
}

fn estimate(
    mut points: Vec<(i64, u64)>,
    limit: u64,
    current: Measurement,
    now: i64,
    interval: Option<std::time::Duration>,
) -> Estimate {
    points.sort_unstable();
    points.dedup_by_key(|point| point.0);
    let backups = points.len();
    let mut result = Estimate {
        backups,
        growth_per_day: None,
        date: None,
        note: None,
    };
    if backups < 3 {
        result.note = Some("Not enough history.".into());
        return result;
    }
    let slope = |a: (i64, u64), b: (i64, u64)| {
        (b.1 as f64 - a.1 as f64) / ((b.0 - a.0) as f64 / DAY_MS as f64)
    };
    // Repeated median: evenly spaced anchors vote with the median slope
    // to every sample. An isolated outlier cannot dominate a long rotation.
    let voters = backups.min(MAX_TREND_VOTERS);
    let mut slopes = Vec::with_capacity(backups - 1);
    let mut votes: Vec<_> = (0..voters)
        .map(|anchor| {
            let i = anchor * (backups - 1) / (voters - 1);
            slopes.clear();
            slopes.extend(
                points
                    .iter()
                    .enumerate()
                    .filter(|&(j, _)| i != j)
                    .map(|(_, &other)| slope(points[i], other)),
            );
            median(&mut slopes)
        })
        .collect();
    let rate = median(&mut votes);
    result.growth_per_day = Some(rate);
    let latest = points[backups - 1].0;
    // Fit the level robustly too: one anomalous newest sample should not become
    // the anchor of the whole forecast.
    let mut levels: Vec<_> = points
        .iter()
        .map(|&(at, value)| value as f64 + rate * (latest - at) as f64 / DAY_MS as f64)
        .collect();
    let level = median(&mut levels);
    if now > latest
        && interval.is_some_and(|every| {
            now.saturating_sub(latest) as u128 > every.as_millis().saturating_mul(2)
        })
    {
        result.note = Some(format!(
            "The newest backup is {} days old; no estimate.",
            now.saturating_sub(latest) / DAY_MS as i64
        ));
    } else if current.is_ok_and(|value| value >= limit) {
        result.note = Some("The latest measurement is already at or past the limit.".into());
    } else if current.is_err() {
        result.note = Some("No limit date without a current measurement.".into());
    } else if rate < 0.005 {
        result.note = Some("The limit is not approaching at this rate.".into());
    } else if level >= limit as f64 {
        result.note = Some("The fitted trend is already at or past the limit.".into());
    } else {
        let date_ms = latest as f64 + (limit as f64 - level) / rate * DAY_MS as f64;
        if date_ms <= now as f64 {
            result.note = Some("The projected limit date has passed; no estimate.".into());
            return result;
        }
        result.date = DateTime::<Utc>::from_timestamp_millis(date_ms.ceil() as i64)
            .filter(|date| date.year() <= 9999)
            .map(|date| date.format("%Y-%m-%d").to_string());
        if result.date.is_none() {
            result.note = Some("The estimated date is out of range.".into());
        }
    }
    result
}

impl Limit {
    fn row(
        &self,
        current: Measurement,
        points: Option<Vec<(i64, u64)>>,
        now: i64,
        interval: Option<std::time::Duration>,
    ) -> Row {
        let timed_out = matches!(self.metric, Metric::RunTime)
            && current == Err("The last scheduled run timed out.");
        let current = if timed_out { Ok(self.value) } else { current };
        // Floors use the inverse ratio: 100% at the floor, greater than 100%
        // below it. At zero free space even the inverse ratio has no finite value.
        let fraction_used = current.ok().and_then(|value| {
            if self.metric.is_floor() {
                (value != 0).then_some(self.value as f64 / value as f64)
            } else {
                Some(value as f64 / self.value as f64)
            }
        });
        let state = match (current, fraction_used) {
            (Err(_), _) => "unavailable",
            (Ok(_), None) => "act now",
            (_, Some(ratio)) if ratio >= ACT_NOW_FRACTION => "act now",
            (_, Some(ratio)) if ratio >= WATCH_FRACTION => "watch",
            _ => "plenty",
        };
        Row {
            id: self.id.into(),
            name: self.name.into(),
            unit: self.metric.unit().into(),
            limit: self.value,
            defined_by: self.defined_by.into(),
            current: current.ok(),
            unread: current.err().map(str::to_string),
            fraction_used,
            state: state.into(),
            at_limit: if timed_out {
                "The last scheduled run timed out.".into()
            } else {
                self.at_limit.into()
            },
            action: self.action.into(),
            estimate: points.map(|points| estimate(points, self.value, current, now, interval)),
        }
    }
}

pub(crate) fn rows(
    store: &Path,
    dir: &Path,
    runtime: Measurement,
    forecast: bool,
    now: i64,
    interval: Option<std::time::Duration>,
) -> Vec<Row> {
    let free = |path| {
        system::volume(path)
            .map(|(free, _)| free)
            .map_err(|_| "Could not read free space on this volume.")
    };
    from_measurements_at(
        &recorded(dir),
        free(store),
        free(dir),
        runtime,
        forecast,
        now,
        interval,
    )
}

#[cfg(test)]
fn from_measurements(
    recorded: &Result<History, &'static str>,
    store_free: Measurement,
    backup_free: Measurement,
    runtime: Measurement,
    forecast: bool,
) -> Vec<Row> {
    from_measurements_at(
        recorded,
        store_free,
        backup_free,
        runtime,
        forecast,
        0,
        None,
    )
}

fn from_measurements_at(
    recorded: &Result<History, &'static str>,
    store_free: Measurement,
    backup_free: Measurement,
    runtime: Measurement,
    forecast: bool,
    now: i64,
    interval: Option<std::time::Duration>,
) -> Vec<Row> {
    let mut rows: Vec<_> = LIMITS
        .iter()
        .map(|limit| {
            let mut points = None;
            let current = match limit.metric {
                Metric::StoreFree => store_free,
                Metric::BackupFree => backup_free,
                Metric::RunTime => runtime,
                metric => match recorded {
                    Ok(history) => {
                        if forecast {
                            points = Some(history.points(metric));
                        }
                        history.latest(metric)
                    }
                    Err(reason) => {
                        if forecast {
                            points = Some(Vec::new());
                        }
                        Err(*reason)
                    }
                },
            };
            limit.row(current, points, now, interval)
        })
        .collect();
    // Unreadable is neither zero nor last place in the usage scale; it follows measured rows.
    let used = |row: &Row| {
        row.fraction_used.unwrap_or_else(|| {
            if row.current.is_some() {
                f64::INFINITY
            } else {
                f64::NEG_INFINITY
            }
        })
    };
    rows.sort_by(|a, b| used(b).total_cmp(&used(a)));
    rows
}

pub(crate) fn warnings(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .filter(|row| row.state == "act now")
        .map(|row| {
            format!(
                "Act now on {} ({} against {} {}) — {}",
                row.name,
                row.current_text(),
                row.limit,
                row.unit,
                if row.at_limit == "The last scheduled run timed out." {
                    format!("{} {}", row.at_limit, row.action)
                } else {
                    row.action.clone()
                }
            )
        })
        .collect()
}

fn plain(rows: &[Row]) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for row in rows {
        writeln!(
            out,
            "{}: {} [limit {} {}, defined by {}], {}\n  {} {}",
            row.name,
            row.current_text(),
            row.limit,
            row.unit,
            row.defined_by,
            row.reading(),
            row.at_limit,
            row.action
        )
        .expect("writing to a String");
        if let Some(estimate) = &row.estimate {
            writeln!(out, "  {}", estimate.text(&row.unit)).expect("writing to a String");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAMP: &str = "2026-11-01T000000Z";
    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/headroom");
    const ORIGINAL: &str = include_str!("../tests/fixtures/headroom/original.json");

    fn write_single(dir: &Path, stamp: &str, bytes: u64, meta: &str) {
        let name = format!("gonk-store-{stamp}{}", backup::ARCHIVE_SUFFIX);
        std::fs::File::create(dir.join(&name))
            .unwrap()
            .set_len(bytes)
            .unwrap();
        std::fs::write(dir.join(format!("{name}{}", backup::META_SUFFIX)), meta).unwrap();
    }

    #[test]
    fn thresholds_are_inclusive_for_ceiling_and_floor() {
        for metric in [Metric::Archive, Metric::StoreFree] {
            let limit = Limit {
                id: "test",
                name: "test",
                metric,
                value: 900,
                defined_by: "test",
                at_limit: "test",
                action: "test",
            };
            let values = if metric.is_floor() {
                [
                    (1201, "plenty"),
                    (1200, "watch"),
                    (1001, "watch"),
                    (1000, "act now"),
                ]
            } else {
                [
                    (674, "plenty"),
                    (675, "watch"),
                    (809, "watch"),
                    (810, "act now"),
                ]
            };
            for (value, expected) in values {
                assert_eq!(limit.row(Ok(value), None, 0, None).state, expected);
            }
        }
    }

    #[test]
    fn stale_and_past_forecasts_do_not_show_dates() {
        let day = DAY_MS as i64;
        let points = vec![(0, 10), (day, 20), (2 * day, 30)];
        let stale = estimate(
            points.clone(),
            100,
            Ok(30),
            5 * day,
            Some(std::time::Duration::from_millis(DAY_MS)),
        );
        assert_eq!(
            stale.note.as_deref(),
            Some("The newest backup is 3 days old; no estimate.")
        );
        assert!(stale.date.is_none());
        let past = estimate(points, 40, Ok(30), 3 * day, None);
        assert!(past.date.is_none());
        assert!(past.note.unwrap().contains("passed"));
        let flat = estimate(
            vec![(0, 1), (1000 * day, 2), (2000 * day, 3)],
            100,
            Ok(3),
            2000 * day,
            None,
        );
        assert!(flat.text("bytes").contains("Not growing"));
        assert!(flat.date.is_none());
    }

    #[test]
    fn every_limit_is_plenty_watch_and_act_now_from_the_same_table() {
        let dir = tempfile::tempdir().unwrap();
        for limit in LIMITS {
            for (fraction, expected) in [
                (0.50, "plenty"),
                (0.80, "watch"),
                (0.95, "act now"),
                (1.20, "act now"),
            ] {
                let scaled = |bound: u64| (bound as f64 * fraction).round() as u64;
                let free = (system::DISK_FLOOR_BYTES as f64 / fraction).round() as u64;
                let sidecar = serde_json::json!({
                    "taken_at_ms": 1793491200000_u64,
                    "quads": scaled(backup::JOB_ANSWER_ROWS_MAX),
                    "nquads_bytes": scaled(limit.value),
                });
                write_single(dir.path(), STAMP, scaled(limit.value), &sidecar.to_string());
                let rows = from_measurements(
                    &recorded(dir.path()),
                    Ok(free),
                    Ok(free),
                    Ok(scaled(limit.value)),
                    true,
                );
                let row = rows.iter().find(|row| row.id == limit.id).unwrap();
                assert_eq!(row.state, expected, "{row:?}");
                assert!(
                    (row.fraction_used.unwrap() - fraction).abs() < 1e-7,
                    "{row:?}"
                );
                assert_eq!(
                    warnings(&rows)
                        .iter()
                        .any(|warning| warning.contains(&row.name)),
                    expected == "act now",
                    "{row:?}"
                );
            }
        }
    }

    #[test]
    fn the_forecast_needs_three_dated_backups_and_ignores_one_large_outlier() {
        let dir = tempfile::tempdir().unwrap();
        let start = chrono::NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let bound = LIMITS[0].value;
        let rate = 1_400_000;
        let baseline = bound - 20 * rate;
        let read = |count: usize| {
            let history = recorded(dir.path()).unwrap();
            let trend = estimate(
                history.points(Metric::Archive),
                bound,
                history.latest(Metric::Archive),
                0,
                None,
            );
            assert_eq!(trend.backups, count);
            trend
        };
        assert!(read(0).date.is_none());
        for day in 0..10 {
            let date = start + chrono::Days::new(day);
            let at = date
                .and_hms_opt(0, 0, 0)
                .unwrap()
                .and_utc()
                .timestamp_millis();
            let size = baseline + day * rate;
            let size = if day == 3 { size + 8 * rate } else { size };
            write_single(
                dir.path(),
                &format!("{date}T000000Z"),
                size,
                &format!(r#"{{"taken_at_ms":{at}}}"#),
            );
            match day {
                1 => {
                    let trend = read(2);
                    assert_eq!(trend.note.as_deref(), Some("Not enough history."));
                    assert!(trend.date.is_none());
                }
                2 | 9 => {
                    let trend = read(day as usize + 1);
                    assert!((trend.growth_per_day.unwrap() - rate as f64).abs() < 1e-6);
                    assert_eq!(trend.date.as_deref(), Some("2026-11-21"));
                }
                _ => {}
            }
        }
        let shrink = estimate(
            (0..10)
                .map(|day| (day * DAY_MS as i64, (100 - day) as u64))
                .collect(),
            110,
            Ok(91),
            0,
            None,
        );
        assert_eq!(shrink.growth_per_day, Some(-1.0));
        assert!(shrink.date.is_none());
    }

    #[test]
    fn every_released_sidecar_shape_and_missing_or_unreadable_values() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "original",
            "scripts",
            "content-id",
            "content-id-and-scripts",
        ] {
            let meta = std::fs::read_to_string(format!("{FIXTURES}/{name}.json")).unwrap();
            write_single(dir.path(), STAMP, 601, &meta);
            let history = recorded(dir.path()).unwrap();
            assert_eq!(history.latest(Metric::Archive), Ok(601));
            assert_eq!(history.latest(Metric::Expanded), Ok(2600));
            assert_eq!(history.latest(Metric::Quads), Ok(42));
        }
        let chunk = dir.path().join("gonk-chunks-2026-11-02T000000Z-000");
        std::fs::create_dir(&chunk).unwrap();
        std::fs::copy(
            format!("{FIXTURES}/chunks.json"),
            chunk.join("manifest.json"),
        )
        .unwrap();
        let history = recorded(dir.path()).unwrap();
        assert_eq!(history.latest(Metric::Quads), Ok(45));
        assert_eq!(history.latest(Metric::Archive), Ok(601));
        assert_eq!(history.latest(Metric::RestoreExpanded), Ok(2600));
        assert_eq!(
            history.latest(Metric::Expanded),
            Err("Expanded size is not recorded for backups in pieces.")
        );
        std::fs::remove_file(chunk.join("manifest.json")).unwrap();
        let history = recorded(dir.path()).unwrap();
        assert_eq!(
            history.latest(Metric::Quads),
            Err("Could not read the newest chunk manifest.")
        );
        assert_eq!(history.latest(Metric::Archive), Ok(601));
        std::fs::remove_dir_all(chunk).unwrap();

        for (meta, reason) in [
            (
                include_str!("../tests/fixtures/headroom/missing-fields.json"),
                "Not recorded in the backup sidecar.",
            ),
            ("not JSON", "The backup sidecar is not a JSON object."),
        ] {
            write_single(dir.path(), STAMP, 600, meta);
            let rows = from_measurements(
                &recorded(dir.path()),
                Ok(0),
                Err("Cannot stat volume."),
                Err("Not recorded."),
                true,
            );
            let row = rows
                .iter()
                .find(|r| r.id == "single-file-expanded")
                .unwrap();
            assert_eq!(
                (
                    row.current,
                    row.fraction_used,
                    row.unread.as_deref(),
                    row.state.as_str()
                ),
                (None, None, Some(reason), "unavailable")
            );
            assert_eq!(
                (rows[0].id.as_str(), rows[0].state.as_str()),
                ("store-free", "act now")
            );
        }
        let archive = dir
            .path()
            .join(format!("gonk-store-{STAMP}{}", backup::ARCHIVE_SUFFIX));
        std::fs::remove_file(&archive).unwrap();
        std::fs::create_dir(&archive).unwrap();
        assert_eq!(
            recorded(dir.path()).unwrap().latest(Metric::Archive),
            Err("Could not read the archive size.")
        );
        assert!(recorded(&archive.join("gone")).unwrap().single.is_empty());
        std::fs::remove_dir(&archive).unwrap();
        std::fs::write(&archive, []).unwrap();
        assert_eq!(
            recorded(&archive).err(),
            Some("Could not list the backup directory.")
        );
    }

    #[test]
    fn both_faces_byte_for_byte() {
        let dir = tempfile::tempdir().unwrap();
        write_single(dir.path(), STAMP, 60 * (1 << 20), ORIGINAL);
        let report = Report {
            rows: from_measurements(
                &recorded(dir.path()),
                Ok(system::DISK_FLOOR_BYTES * 2),
                Ok(system::DISK_FLOOR_BYTES - 1),
                Err("No backup timer is scheduled."),
                true,
            ),
        };
        assert_eq!(
            report.json(),
            include_bytes!("../tests/fixtures/headroom/report.json")
        );
        assert_eq!(
            report.plain(),
            include_str!("../tests/fixtures/headroom/report.txt")
        );
    }
}
