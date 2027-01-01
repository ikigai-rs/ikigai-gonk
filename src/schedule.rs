//! Named work-item schedules (ledger #4365). The timer evaluates a published ASK or SELECT
//! when configured, and can write only through the ledger's existing keyed append. It never
//! executes the work it files.
//!
//! An existing open item bearing `schedule:<name>` or the taken-over sensor labels blocks
//! filing in the target ledger. The newest live item
//! bearing that label and a slot key for this schedule supplies the phase, whether open or
//! closed. A new schedule is due at once. If several slots went by, only the current slot is
//! tried. The append stores its `<name>:<slot>` key atomically with the item.
//!
//! No new persistent state is needed. The next check after a quiet, blocked, or failed slot
//! and the consecutive failure count live only in the running timer. Legacy sensors not named
//! by a schedule retain their existing edge trigger, defaults and first-tick stamp.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use async_trait::async_trait;
use ikigai_core::{
    ArgRef, ArgSpec, Capability, Clock, Description, Endpoint, EndpointSpace, Error, Exact,
    Invocation, Iri, Kernel, ReprType, Representation, Request, Result as CoreResult, SystemClock,
    Verb,
};
use ikigai_ledger::Ledger;
use ikigai_script::Backend;
use serde::Serialize;
use serde_json::{json, Value};

use crate::{sensor, system::CAP_READ};

/// The dynamic key family admitted by the startup config reader.
pub const CONFIG_PREFIX: &str = "gonk.schedule.";
/// Schedule inventory.
pub const SCHEDULE: &str = "urn:iki:gonk:schedule";
/// Status of all schedules.
pub const STATUS: &str = "urn:iki:gonk:schedule:status";
/// Prefix for a single schedule's status.
pub const NAME: &str = "urn:iki:gonk:schedule:name:";

const JSON: &str = "application/json";
const PLAIN: &str = "text/plain";
const RESULTS: &str = "application/sparql-results+json";
const LABEL_PREFIX: &str = "schedule:";
const MAX_RETRY_MS: u64 = 5 * 60_000;

/// A checked schedule declaration. The reserved identity label is added to `labels` on append.
#[derive(Clone, Debug, Serialize)]
pub struct Schedule {
    name: String,
    ledger: String,
    labels: Vec<String>,
    interval_ms: u64,
    when: Option<String>,
}

impl Schedule {
    /// The harness script this schedule takes off the shared tick, if any.
    pub fn when(&self) -> Option<&str> {
        self.when.as_deref()
    }

    fn label(&self) -> String {
        format!("{LABEL_PREFIX}{}", self.name)
    }

    fn line(&self) -> String {
        let (scale, unit) = [(3_600_000, "h"), (60_000, "m"), (1_000, "s"), (1, "ms")]
            .into_iter()
            .find(|(scale, _)| self.interval_ms.is_multiple_of(*scale))
            .expect("milliseconds always fit");
        let cadence = format!("{}{unit}", self.interval_ms / scale);
        let when = self
            .when
            .as_ref()
            .map(|w| format!(" when={w}"))
            .unwrap_or_default();
        format!(
            "{CONFIG_PREFIX}{} = \"every={cadence} ledger={} labels={}{when}\"",
            self.name,
            self.ledger,
            self.labels.join(",")
        )
    }

    fn parse(name: &str, raw: &str) -> Result<Self, String> {
        // Leave room for a colon and the longest possible millisecond slot in the append key.
        if name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            || ikigai_ledger::model::parse_key(&format!("{name}:{}", u64::MAX)).is_err()
        {
            return Err("expected a short schedule name using letters, digits, dots, underscores or hyphens".into());
        }
        let table = format!("value = {raw}")
            .parse::<toml::Table>()
            .map_err(|_| "expected a quoted schedule declaration".to_string())?;
        let declaration = table
            .get("value")
            .and_then(toml::Value::as_str)
            .ok_or("expected a quoted schedule declaration")?;
        let (mut every, mut ledger, mut labels, mut when) = (None, None, None, None);
        for field in declaration.split_whitespace() {
            let (key, value) = field
                .split_once('=')
                .ok_or_else(|| format!("expected field=value, got `{field}`"))?;
            let destination = match key {
                "every" => &mut every,
                "ledger" => &mut ledger,
                "labels" => &mut labels,
                "when" => &mut when,
                _ => return Err(format!("unknown field `{key}`")),
            };
            if value.is_empty() || destination.replace(value).is_some() {
                return Err(format!("give `{key}` exactly once with a value"));
            }
        }
        let every = ikigai_time::parse_schedule(every.ok_or("missing every=")?)?.interval();
        if every < Duration::from_secs(60) {
            return Err("every= must be at least one minute".into());
        }
        let interval_ms = u64::try_from(every.as_millis()).map_err(|_| "every= is too long")?;
        let ledger = ledger.ok_or("missing ledger=")?;
        Ledger::parse(ledger).map_err(|e| e.to_string())?;
        let labels = labels.ok_or("missing labels=")?.split(',').map(|label| {
            if label.is_empty() || label.starts_with(LABEL_PREFIX)
                || !label.bytes().all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(&c)) {
                return Err(format!("`{label}` is not a valid label here (use letters, digits, dots, underscores, colons or hyphens; `{LABEL_PREFIX}` is reserved)"));
            }
            Ok(label.to_owned())
        }).collect::<Result<Vec<_>, _>>()?;
        if let Some(when) = when {
            if !when.starts_with(sensor::PREFIX)
                || when == sensor::PREFIX
                || ikigai_script::name::validate(when).is_err()
            {
                return Err(format!("when= must name a harness-* script, not `{when}`"));
            }
        }
        Ok(Self {
            name: name.into(),
            ledger: ledger.into(),
            labels,
            interval_ms,
            when: when.map(str::to_owned),
        })
    }

    fn first_due(&self, phase: Option<u64>) -> u64 {
        phase.map_or(0, |at| at.saturating_add(self.interval_ms))
    }

    /// The slot due now, aligned to the filing phase (or to the epoch before any filing).
    fn slot(&self, now: u64, phase: Option<u64>) -> Option<u64> {
        let first = self.first_due(phase);
        now.checked_sub(first)
            .map(|elapsed| first + elapsed / self.interval_ms * self.interval_ms)
    }

    async fn append(&self, hub: &Kernel, slot: u64) -> Result<(), String> {
        let label = self.label();
        let labels = format!("{},{label}", self.labels.join(","));
        let key = format!("{}:{slot}", self.name);
        let condition = self
            .when
            .as_ref()
            .map(|name| format!(" Its condition <urn:script:{name}> fired."))
            .unwrap_or_default();
        let content = format!(
            "Scheduled work: {}\n\nGonk filed this item for schedule `{}`.{condition} Close it when the work is done.",
            self.name, self.name,
        );
        let ledger = Ledger::parse(&self.ledger).expect("checked ledger");
        // The ledger currently requires its broader write grant, not an append-only grant.
        // Keep the root fallback here, at the configured ledger's append, never in query text.
        hub.issue(
            Request::new(Verb::Sink, iri(&ledger.resource("append")))
                .with_arg("content", inline(&content))
                .with_arg("labels", inline(&labels))
                .with_arg("key", inline(&key)),
            &Capability::root(),
        )
        .await
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Both answers come from one ledger snapshot. A human-filed blocker may carry the label,
    /// but only a filing with this schedule's own slot key can change its phase.
    async fn ledger_state(&self, hub: &Kernel) -> Result<LedgerState, String> {
        let graph = Ledger::parse(&self.ledger).expect("checked ledger").graph();
        let label = self.label();
        let name = &self.name;
        let legacy = self.when().map_or_else(String::new, |script| {
            // As with the schedule name, validation restricts script names to literal-safe text.
            let sensor = sensor::LABEL;
            format!(r#"UNION {{ ?open ledger:label "{sensor}", "{script}" . }}"#)
        });
        let query = format!(
            r#"PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
               SELECT ?last ?open WHERE {{
                 {{ SELECT ?last WHERE {{
                   ?item a ledger:Item ; ledger:label "{label}" ;
                     ledger:key ?key ; ledger:committedAt ?last .
                   FILTER(STRSTARTS(?key, "{name}:"))
                 }} ORDER BY DESC(?last) LIMIT 1 }}
                 UNION
                 {{ SELECT ?open WHERE {{
                   ?open a ledger:Item ; ledger:status ledger:open .
                   {{ ?open ledger:label "{label}" . }}
                   {legacy}
                 }} ORDER BY ?open LIMIT 1 }}
               }}"#,
        );
        let answer = hub
            .issue(
                Request::new(Verb::Source, iri("urn:iki:store:graph-select"))
                    .with_arg("query", inline(&query))
                    .with_arg("graph", inline(&graph))
                    .with_arg("as", inline(RESULTS)),
                &Capability::scoped([ikigai_store::cap_read_graph(&graph)]),
            )
            .await
            .map_err(|e| e.to_string())?;
        let doc: Value = serde_json::from_slice(&answer.bytes).map_err(|e| e.to_string())?;
        let rows = doc["results"]["bindings"]
            .as_array()
            .ok_or("no schedule ledger results")?;
        let mut state = LedgerState::default();
        for row in rows {
            if let Some(last) = row["last"]["value"].as_str() {
                state.last = Some(stamp_ms(last)?);
            }
            if let Some(open) = row["open"]["value"].as_str() {
                state.open = Some(open.to_owned());
            }
        }
        Ok(state)
    }
}

/// Read the dynamic key family from the shared config. A refusal identifies the whole line.
pub(crate) fn parse_config(text: &str) -> Result<Vec<Schedule>, String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for line in text
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with(CONFIG_PREFIX))
    {
        let refuse = |why| format!("config line `{line}` cannot declare a schedule: {why}");
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| refuse("expected key = value".into()))?;
        let name = &key.trim_end()[CONFIG_PREFIX.len()..];
        let schedule = Schedule::parse(name, value).map_err(refuse)?;
        if !seen.insert(name) {
            return Err(refuse("the schedule name is already declared".into()));
        }
        out.push(schedule);
    }
    Ok(out)
}

#[derive(Default)]
struct LedgerState {
    last: Option<u64>,
    open: Option<String>,
}

fn stamp_ms(at: &str) -> Result<u64, String> {
    // The ledger stamps UTC milliseconds. The store can canonicalize away fractional zeros.
    let bad = || format!("unreadable ledger filing time `{at}`");
    let utc = at.strip_suffix('Z').ok_or_else(bad)?;
    let (seconds, fraction) = utc.split_once('.').unwrap_or((utc, ""));
    if fraction.len() > 3 || !fraction.bytes().all(|c| c.is_ascii_digit()) {
        return Err(bad());
    }
    ikigai_log::Timestamp::parse(&format!("{seconds}.{fraction:0<3}Z"))
        .map(|t| t.as_millis())
        .map_err(|_| bad())
}

fn iri(text: &str) -> Iri {
    Iri::parse(text).expect("checked schedule resource IRI")
}

fn inline(text: &str) -> ArgRef {
    ArgRef::Inline(text.as_bytes().to_vec())
}

#[derive(Clone, Default)]
struct Health {
    next: Option<u64>,
    last_seen: Option<u64>,
    rebased: Option<RebasedPhase>,
    failures: u64,
    error: Option<String>,
}

#[derive(Clone, Copy)]
struct RebasedPhase {
    filing: u64,
    anchor: u64,
}

impl Health {
    fn observe(&mut self, now: u64) {
        if self.last_seen.is_some_and(|seen| now < seen) {
            // A cached wall-clock deadline (and any prior rebase) predates this clock step.
            self.next = None;
            self.rebased = None;
        }
        self.last_seen = Some(now);
    }

    fn rebase(&self, last: Option<u64>, now: u64) -> Option<RebasedPhase> {
        let filing = last.filter(|&at| at > now)?;
        // Anchor a future filing once, including on startup. Re-clamping to now at every
        // attempt would move the deadline forward forever until the clock catches up.
        Some(
            self.rebased
                .filter(|phase| phase.filing == filing)
                .unwrap_or(RebasedPhase {
                    filing,
                    anchor: now,
                }),
        )
    }
}

struct Job {
    schedule: Schedule,
    health: Mutex<Health>,
}

impl Job {
    fn health(&self) -> Health {
        self.health.lock().expect("schedule health").clone()
    }

    /// Return the next timer deadline. A tick with an open item or a false condition is not
    /// a failure. An error retries after at most five minutes without moving the filing phase.
    async fn step(&self, hub: &Kernel, backend: &dyn Backend, now: u64) -> u64 {
        {
            let mut health = self.health.lock().expect("schedule health");
            health.observe(now);
            if let Some(next) = health.next.filter(|&next| next > now) {
                return next;
            }
        }
        let result = self.attempt(hub, backend, now).await;
        let mut health = self.health.lock().expect("schedule health");
        let next = match result {
            Ok(next) => {
                health.failures = 0;
                health.error = None;
                next
            }
            Err(error) => {
                eprintln!("ikigai-gonk: schedule {}: {error}", self.schedule.name);
                health.failures = health.failures.saturating_add(1);
                health.error = Some(error);
                now.saturating_add(self.schedule.interval_ms.min(MAX_RETRY_MS))
            }
        };
        health.next = Some(next);
        next
    }

    async fn attempt(&self, hub: &Kernel, backend: &dyn Backend, now: u64) -> Result<u64, String> {
        let schedule = &self.schedule;
        let state = schedule.ledger_state(hub).await?;
        let phase = {
            let mut health = self.health.lock().expect("schedule health");
            health.rebased = health.rebase(state.last, now);
            health.rebased.map(|phase| phase.anchor).or(state.last)
        };
        let Some(slot) = schedule.slot(now, phase) else {
            return Ok(schedule.first_due(phase));
        };
        if state.open.is_none() {
            let fire = match schedule.when() {
                Some(name) => sensor::condition(backend, hub, name, now).await?,
                None => true,
            };
            if fire {
                schedule.append(hub, slot).await?;
                // The next step resolves the precise phase from the ledger's own write clock.
                return Ok(now.saturating_add(schedule.interval_ms));
            }
        }
        Ok(slot.saturating_add(schedule.interval_ms))
    }
}

/// The operator resources and the timer that files for them.
pub struct Schedules {
    jobs: Vec<Job>,
    backend: Arc<dyn Backend>,
    hub: OnceLock<Weak<Kernel>>,
}

impl Schedules {
    /// Build the inventory and its runtime health, without starting a timer.
    pub fn new(schedules: Vec<Schedule>, backend: Arc<dyn Backend>) -> Arc<Self> {
        Arc::new(Self {
            jobs: schedules
                .into_iter()
                .map(|schedule| Job {
                    schedule,
                    health: Mutex::default(),
                })
                .collect(),
            backend,
            hub: OnceLock::new(),
        })
    }

    /// Bind the inventory, aggregate status, and one status resource per configured name.
    pub fn space(self: &Arc<Self>) -> EndpointSpace {
        let endpoint = |view| ScheduleEndpoint {
            schedules: self.clone(),
            view,
        };
        self.jobs.iter().enumerate().fold(
            EndpointSpace::new()
                .bind(Exact::new(SCHEDULE), endpoint(View::Inventory))
                .bind(Exact::new(STATUS), endpoint(View::Status)),
            |space, (i, job)| {
                space.bind(
                    Exact::new(format!("{NAME}{}", job.schedule.name)),
                    endpoint(View::One(i)),
                )
            },
        )
    }

    /// Attach the composed kernel and start one timer thread, unless no schedules are configured.
    pub fn start(self: &Arc<Self>, hub: &Arc<Kernel>) -> std::io::Result<()> {
        if self.hub.set(Arc::downgrade(hub)).is_err() || self.jobs.is_empty() {
            return Ok(());
        }
        let schedules = self.clone();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        std::thread::Builder::new()
            .name("gonk-schedules".into())
            .spawn(move || {
                loop {
                    let Some(hub) = schedules.hub.get().and_then(Weak::upgrade) else {
                        return;
                    };
                    let next = runtime.block_on(async {
                        let mut next = u64::MAX;
                        for job in &schedules.jobs {
                            let now = SystemClock.now().as_millis();
                            next = next.min(job.step(&hub, schedules.backend.as_ref(), now).await);
                        }
                        next
                    });
                    drop(hub);
                    // Bound the sleep so a wall clock step or hub shutdown is noticed promptly.
                    let wait = next
                        .saturating_sub(SystemClock.now().as_millis())
                        .min(60_000);
                    std::thread::sleep(Duration::from_millis(wait));
                }
            })?;
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum View {
    Inventory,
    Status,
    One(usize),
}

struct ScheduleEndpoint {
    schedules: Arc<Schedules>,
    view: View,
}

#[derive(Serialize)]
struct Row<'a> {
    schedule: &'a Schedule,
    last_firing: Option<String>,
    next_run_due: Option<String>,
    overdue: bool,
    failures_in_a_row: u64,
    open_item: Option<String>,
    error: Option<String>,
    ledger_error: Option<String>,
}

impl<'a> Row<'a> {
    async fn read(job: &'a Job, hub: &Kernel, now: u64) -> Self {
        let mut health = job.health();
        health.observe(now);
        let (state, ledger_error) = match job.schedule.ledger_state(hub).await {
            Ok(state) => (state, None),
            Err(error) => (LedgerState::default(), Some(error)),
        };
        let due = match state.last {
            Some(at) => {
                let phase = health
                    .rebase(Some(at), now)
                    .map_or(at, |phase| phase.anchor);
                Some(
                    job.schedule
                        .first_due(Some(phase))
                        .max(health.next.unwrap_or(0)),
                )
            }
            None => health
                .next
                .or_else(|| ledger_error.is_none().then_some(now)),
        };
        Self {
            schedule: &job.schedule,
            last_firing: state.last.map(sensor::date_time),
            next_run_due: due.map(sensor::date_time),
            overdue: due.is_some_and(|at| at < now),
            failures_in_a_row: health.failures,
            open_item: state.open,
            error: health.error,
            ledger_error,
        }
    }

    fn text(&self) -> String {
        let mut out = format!(
            "{}\n  Last firing: {}. Next due: {}{}. Consecutive failures: {}. Open item: {}.\n",
            self.schedule.line(),
            self.last_firing.as_deref().unwrap_or("none known"),
            self.next_run_due.as_deref().unwrap_or("unknown"),
            if self.overdue { " (OVERDUE)" } else { "" },
            self.failures_in_a_row,
            self.open_item.as_deref().unwrap_or("none known"),
        );
        if let Some(error) = &self.error {
            out.push_str(&format!("  Last attempt failed: {error}\n"));
        }
        if let Some(error) = &self.ledger_error {
            out.push_str(&format!("  Could not read the ledger: {error}\n"));
        }
        out
    }
}

#[async_trait]
impl Endpoint for ScheduleEndpoint {
    async fn invoke(&self, inv: &Invocation<'_>) -> CoreResult<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(
                "Schedule resources answer Source only.".into(),
            ));
        }
        if !inv.capability.allows(CAP_READ) {
            return Err(Error::Denied(
                format!("Reading configured schedules needs `{CAP_READ}`.").into(),
            ));
        }
        let face = crate::web::response_face(inv, PLAIN, &[PLAIN, JSON])?;
        let jobs = &self.schedules.jobs;
        let empty = || "No named schedules are configured.\n".to_string();
        let body = match self.view {
            View::Inventory if face == JSON => json!({
                "schedules": jobs.iter().map(|job| &job.schedule).collect::<Vec<_>>(),
            })
            .to_string(),
            View::Inventory => {
                if jobs.is_empty() {
                    empty()
                } else {
                    jobs.iter()
                        .map(|job| format!("{}\n", job.schedule.line()))
                        .collect()
                }
            }
            view => {
                let hub = self
                    .schedules
                    .hub
                    .get()
                    .and_then(Weak::upgrade)
                    .ok_or_else(|| Error::Endpoint("The schedule timer is not attached.".into()))?;
                let now = inv.now().unwrap_or_else(|| SystemClock.now()).as_millis();
                let selected = match view {
                    View::One(i) => &jobs[i..=i],
                    _ => jobs.as_slice(),
                };
                let mut rows = Vec::new();
                for job in selected {
                    rows.push(Row::read(job, &hub, now).await);
                }
                match (face, view) {
                    (JSON, View::One(_)) => json!(rows[0]).to_string(),
                    (JSON, _) => json!({ "schedules": rows }).to_string(),
                    _ if rows.is_empty() => empty(),
                    _ => rows.iter().map(Row::text).collect(),
                }
            }
        };
        let body = if face == JSON {
            format!("{body}\n")
        } else {
            body
        };
        Ok(Representation::new(
            ReprType::new(face).with_param("charset", "utf-8"),
            body.into_bytes(),
        ))
    }

    fn name(&self) -> &str {
        match self.view {
            View::Inventory => "gonk-schedule",
            View::Status => "gonk-schedule-status",
            View::One(_) => "gonk-schedule-name",
        }
    }

    fn describe(&self) -> Description {
        let (title, summary) = match self.view {
            View::Inventory => ("Configured schedules", "The startup declarations for named work-item schedules."),
            View::Status => ("Named schedule status", "Last firing, next due, consecutive failures and open item for each configured schedule."),
            View::One(_) => ("One named schedule", "The startup declaration and status for this named schedule."),
        };
        Description::new(self.name())
            .title(title)
            .summary(summary)
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(CAP_READ)
            .input(
                ArgSpec::new("as")
                    .summary("The representation to answer in")
                    .class("http://www.w3.org/2001/XMLSchema#string")
                    .one_of([PLAIN, JSON])
                    .default_value(PLAIN)
                    .optional(),
            )
            .output(PLAIN)
            .output(JSON)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use futures::executor::block_on;
    use ikigai_core::Time;
    use ikigai_ledger::json::ItemsDocument;
    use ikigai_store::DurableStore;

    use super::*;
    use crate::script::Scripts;

    const HOUR: u64 = 3_600_000;
    // A millisecond fraction that the store may shorten to two digits.
    const FIRST: u64 = 500_000_120;

    struct TestClock(AtomicU64);

    impl Clock for TestClock {
        fn now(&self) -> Time {
            Time::from_millis(self.0.load(Ordering::Relaxed))
        }
    }

    struct Fixture {
        hub: Arc<Kernel>,
        schedules: Arc<Schedules>,
        clock: Arc<TestClock>,
        scripts: Scripts,
    }

    impl Fixture {
        fn new(config: &str) -> Self {
            let scripts = Scripts::in_memory();
            let schedules = Schedules::new(parse_config(config).unwrap(), scripts.backend());
            let clock = Arc::new(TestClock(AtomicU64::new(FIRST)));
            let hub = Arc::new(
                crate::compose_with(
                    DurableStore::in_memory().unwrap(),
                    None,
                    Vec::new(),
                    vec![Arc::new(schedules.space())],
                    None,
                    Some(&scripts),
                    None,
                )
                .with_clock(clock.clone()),
            );
            scripts.attach(&hub);
            schedules.hub.set(Arc::downgrade(&hub)).ok().unwrap();
            Self {
                hub,
                schedules,
                clock,
                scripts,
            }
        }

        fn at(&self, now: u64) {
            self.clock.0.store(now, Ordering::Relaxed);
        }

        fn step(&self, job: &Job, now: u64) -> u64 {
            self.at(now);
            block_on(job.step(&self.hub, self.scripts.backend().as_ref(), now))
        }

        fn job(&self) -> &Job {
            &self.schedules.jobs[0]
        }

        fn items(&self, ledger: &str) -> ItemsDocument {
            let bytes = self.issue(
                Verb::Source,
                &format!("urn:iki:ledger:{ledger}:items"),
                &[("status", "all"), ("as", JSON)],
            );
            serde_json::from_slice(&bytes).unwrap()
        }

        fn issue(&self, verb: Verb, target: &str, args: &[(&str, &str)]) -> Vec<u8> {
            let request = args
                .iter()
                .fold(Request::new(verb, iri(target)), |request, (arg, value)| {
                    request.with_arg(*arg, inline(value))
                });
            block_on(self.hub.issue(request, &Capability::root()))
                .unwrap()
                .bytes
        }

        fn close(&self, item: &str) {
            self.issue(
                Verb::Sink,
                "urn:iki:ledger:crew:close",
                &[("item", item), ("reason", "done")],
            );
        }

        fn publish(&self, name: &str, content: &str) {
            self.issue(
                Verb::Sink,
                &format!("urn:script:{name}"),
                &[("language", "sparql"), ("content", content)],
            );
        }
    }

    const HOURLY: &str = r#"gonk.schedule.upkeep = "every=1h ledger=crew labels=maintenance,work""#;

    #[test]
    fn files_in_its_configured_ledger_with_its_labels_and_slot_key() {
        let config = format!(
            "{HOURLY}\ngonk.schedule.cleanup = \"every=2h ledger=cleanup labels=maintenance\""
        );
        let f = Fixture::new(&config);
        let cleanup = &f.schedules.jobs[1];
        assert_eq!(f.step(f.job(), FIRST), FIRST + HOUR);
        assert_eq!(f.step(cleanup, FIRST), FIRST + 2 * HOUR);
        let crew = f.items("crew");
        assert_eq!(crew.items.len(), 1, "{:?}", f.job().health().error);
        let item = &crew.items[0];
        assert_eq!(item.labels, ["maintenance", "schedule:upkeep", "work"]);
        assert_eq!(
            item.key.as_deref(),
            Some(format!("upkeep:{}", FIRST / HOUR * HOUR).as_str())
        );
        assert_eq!(item.title, "Scheduled work: upkeep");
        assert!(item.body.contains("Close it when the work is done."));
        assert_eq!(
            f.items("cleanup").items[0].labels,
            ["maintenance", "schedule:cleanup"]
        );
        assert!(f.items("default").items.is_empty());
    }

    #[test]
    fn an_open_item_blocks_the_next_slot_even_if_filed_by_someone_else() {
        let f = Fixture::new(HOURLY);
        f.issue(
            Verb::Sink,
            "urn:iki:ledger:crew:append",
            &[
                ("content", "Already doing upkeep"),
                ("labels", "schedule:upkeep"),
            ],
        );
        f.step(f.job(), FIRST);
        assert_eq!(f.items("crew").items.len(), 1);
        assert_eq!(
            block_on(f.job().schedule.ledger_state(&f.hub))
                .unwrap()
                .last,
            None
        );
        f.close(&f.items("crew").items[0].iri);
        f.step(f.job(), FIRST + HOUR);
        assert_eq!(f.items("crew").items.len(), 2);
        f.step(f.job(), FIRST + 2 * HOUR);
        assert_eq!(f.items("crew").items.len(), 2);
    }

    #[test]
    fn resending_the_same_slot_key_after_close_does_not_append_again() {
        let f = Fixture::new(HOURLY);
        let schedule = &f.job().schedule;
        block_on(schedule.append(&f.hub, FIRST)).unwrap();
        let item = f.items("crew").items.remove(0);
        f.close(&item.iri);
        // No open item remains. It is the ledger's durable append key that suppresses this.
        assert!(block_on(schedule.ledger_state(&f.hub))
            .unwrap()
            .open
            .is_none());
        block_on(schedule.append(&f.hub, FIRST)).unwrap();
        assert_eq!(f.items("crew").items.len(), 1);
        assert_eq!(f.items("crew").items[0].iri, item.iri);
    }

    #[test]
    fn a_false_condition_is_quiet_and_a_true_condition_files_on_its_own_tick() {
        let f = Fixture::new(
            r#"gonk.schedule.upkeep = "every=1m ledger=crew labels=work when=harness-upkeep""#,
        );
        f.publish(
            "harness-upkeep",
            "ASK FROM <urn:iki:ledger:graph:default> WHERE { ?s ?p ?o }",
        );
        let next = f.step(f.job(), FIRST);
        assert!(f.items("crew").items.is_empty());
        assert_eq!(f.job().health().failures, 0, "{:?}", f.job().health().error);
        f.issue(
            Verb::Sink,
            "urn:iki:ledger:default:append",
            &[("content", "A fact to find")],
        );
        f.step(f.job(), next - 1);
        assert!(f.items("crew").items.is_empty());
        f.step(f.job(), next);
        assert_eq!(f.items("crew").items.len(), 1);
        // A named condition is level-triggered when due, unlike the legacy sensor.
        f.close(&f.items("crew").items[0].iri);
        f.step(f.job(), next + 60_000);
        assert_eq!(f.items("crew").items.len(), 2);
    }

    #[test]
    fn a_failed_condition_retries_within_the_slot_and_files_once() {
        let f = Fixture::new(
            r#"gonk.schedule.upkeep = "every=24h ledger=crew labels=work when=harness-upkeep""#,
        );
        let retry = FIRST + 300_000;
        let next = f.step(f.job(), FIRST);
        assert_eq!(f.job().health().failures, 1);
        assert!(f.items("crew").items.is_empty());
        f.publish(
            "harness-upkeep",
            "ASK FROM <urn:iki:ledger:graph:default> WHERE { ?s ?p ?o }",
        );
        f.issue(
            Verb::Sink,
            "urn:iki:ledger:default:append",
            &[("content", "A fact to find")],
        );
        f.step(f.job(), retry - 1);
        assert!(f.items("crew").items.is_empty());
        f.step(f.job(), retry);
        assert_eq!(f.items("crew").items.len(), 1, "retry deadline was {next}");
        assert_eq!(next, retry);
        assert_eq!(f.job().health().failures, 0);
        let item = f.items("crew").items.remove(0);
        let slot = FIRST / (24 * HOUR) * (24 * HOUR);
        assert_eq!(item.key, Some(format!("upkeep:{slot}")));
        f.close(&item.iri);
        f.step(f.job(), retry + 300_000);
        assert_eq!(f.items("crew").items.len(), 1);
    }

    #[test]
    fn a_failed_short_schedule_retries_after_one_cadence() {
        let f = Fixture::new(
            r#"gonk.schedule.upkeep = "every=1m ledger=crew labels=work when=harness-upkeep""#,
        );
        assert_eq!(f.step(f.job(), FIRST), FIRST + 60_000);
        assert_eq!(f.job().health().failures, 1);
    }

    #[test]
    fn a_backward_clock_step_waits_at_most_one_cadence() {
        for restart in [false, true] {
            let f = Fixture::new(HOURLY);
            f.step(f.job(), FIRST);
            f.close(&f.items("crew").items[0].iri);

            // Exercise both an old cached deadline and startup from a future ledger timestamp.
            let restarted = Schedules::new(parse_config(HOURLY).unwrap(), f.scripts.backend());
            let job = if restart { &restarted.jobs[0] } else { f.job() };
            let rolled_back = FIRST - 3 * HOUR;
            let due = rolled_back + HOUR;
            assert_eq!(f.step(job, rolled_back), due);
            assert_eq!(f.step(job, due - 1), due);
            let row = block_on(Row::read(job, &f.hub, due - 1));
            assert_eq!(row.last_firing, Some(sensor::date_time(FIRST)));
            assert_eq!(row.next_run_due, Some(sensor::date_time(due)));
            assert_eq!(f.items("crew").items.len(), 1);
            f.step(job, due);
            assert_eq!(f.items("crew").items.len(), 2);
        }
    }

    #[test]
    fn a_forward_clock_correction_restores_the_filing_phase() {
        let f = Fixture::new(HOURLY);
        f.step(f.job(), FIRST);
        f.close(&f.items("crew").items[0].iri);

        let rolled_back = FIRST - 3 * HOUR - 17 * 60_000;
        assert_eq!(f.step(f.job(), rolled_back), rolled_back + HOUR);
        let next = f.step(f.job(), FIRST + 5 * 60_000);
        assert_eq!(f.items("crew").items.len(), 1);
        assert_eq!(next, FIRST + HOUR);

        f.step(f.job(), FIRST + HOUR);
        assert_eq!(f.items("crew").items.len(), 2);
    }

    #[test]
    fn an_open_legacy_sensor_item_blocks_its_named_schedule() {
        let f = Fixture::new(
            r#"gonk.schedule.upkeep = "every=1h ledger=crew labels=work when=harness-upkeep""#,
        );
        f.publish(
            "harness-upkeep",
            "ASK FROM <urn:iki:ledger:graph:default> WHERE { ?s ?p ?o }",
        );
        f.issue(
            Verb::Sink,
            "urn:iki:ledger:default:append",
            &[("content", "A fact to find")],
        );
        let legacy = sensor::Sensors::new(f.scripts.backend(), None, Some("crew".into()));
        assert!(block_on(legacy.tick(&f.hub, FIRST))[0].fired);
        let legacy_item = f.items("crew").items.remove(0);
        let next = f.step(f.job(), FIRST);
        assert_eq!(f.items("crew").items.len(), 1);
        let row = block_on(Row::read(f.job(), &f.hub, FIRST));
        assert_eq!(row.open_item.as_deref(), Some(legacy_item.iri.as_str()));
        assert_eq!(row.last_firing, None);
        f.close(&legacy_item.iri);
        // A script label alone does not identify a legacy sensor filing.
        f.issue(
            Verb::Sink,
            "urn:iki:ledger:crew:append",
            &[("content", "Related work"), ("labels", "harness-upkeep")],
        );
        f.step(f.job(), next);
        assert_eq!(f.items("crew").items.len(), 3);
    }

    #[test]
    fn a_select_condition_can_bind_the_tick_time() {
        let f = Fixture::new(
            r#"gonk.schedule.upkeep = "every=1m ledger=crew labels=work when=harness-upkeep""#,
        );
        let at = (FIRST / 60_000 + 1) * 60_000;
        f.publish(
            "harness-upkeep",
            &format!(
                "# @param now xsd:dateTime\nPREFIX xsd: <http://www.w3.org/2001/XMLSchema#>\n\
                 SELECT ?now FROM <urn:iki:ledger:graph:default> \
                 WHERE {{ FILTER(?now >= \"{}\"^^xsd:dateTime) }}",
                sensor::date_time(at)
            ),
        );
        f.step(f.job(), FIRST);
        assert!(f.items("crew").items.is_empty());
        assert_eq!(f.job().health().failures, 0, "{:?}", f.job().health().error);
        f.step(f.job(), at);
        assert_eq!(f.items("crew").items.len(), 1);
    }

    #[test]
    fn a_restart_halfway_through_the_cadence_keeps_the_ledger_phase() {
        let f = Fixture::new(HOURLY);
        f.step(f.job(), FIRST);
        f.close(&f.items("crew").items[0].iri);

        // A new timer has no retained deadline or counters, just the declaration and ledger.
        let restarted = Schedules::new(parse_config(HOURLY).unwrap(), f.scripts.backend());
        let job = &restarted.jobs[0];
        let due = FIRST + HOUR;
        assert_eq!(f.step(job, FIRST + HOUR / 2), due);
        assert_eq!(f.items("crew").items.len(), 1);
        f.step(job, due - 1);
        assert_eq!(f.items("crew").items.len(), 1);
        f.step(job, due);
        assert_eq!(f.items("crew").items.len(), 2);
    }

    #[test]
    fn an_unconfigured_sensor_keeps_legacy_labels_and_edge_trigger() {
        let f = Fixture::new(
            r#"gonk.schedule.upkeep = "every=1h ledger=crew labels=work when=harness-upkeep""#,
        );
        let query = "ASK FROM <urn:iki:ledger:graph:default> WHERE { ?s ?p ?o }";
        f.publish("harness-upkeep", query);
        f.publish("harness-legacy", query);
        f.issue(
            Verb::Sink,
            "urn:iki:ledger:default:append",
            &[("content", "A fact to find")],
        );
        let legacy = sensor::Sensors::new(f.scripts.backend(), None, Some("legacy".into()))
            .with_scheduled(
                f.schedules
                    .jobs
                    .iter()
                    .filter_map(|j| j.schedule.when().map(str::to_owned)),
            );
        let readings = block_on(legacy.tick(&f.hub, FIRST));
        assert_eq!(readings.len(), 1);
        assert_eq!(readings[0].name, "harness-legacy");
        assert!(readings[0].fired);
        assert_eq!(
            f.items("legacy").items[0].labels,
            ["harness-legacy", "sensor"]
        );
        assert!(!block_on(legacy.tick(&f.hub, FIRST + HOUR))[0].fired);
    }

    #[test]
    fn operator_status_reports_failures_due_time_and_live_open_item() {
        let f = Fixture::new(
            r#"gonk.schedule.upkeep = "every=1h ledger=crew labels=work when=harness-upkeep""#,
        );
        let one = format!("{NAME}upkeep");
        f.step(f.job(), FIRST);
        f.at(FIRST + 300_001);
        let row: Value =
            serde_json::from_slice(&f.issue(Verb::Source, &one, &[("as", JSON)])).unwrap();
        assert_eq!(row["failures_in_a_row"], 1);
        assert_eq!(row["next_run_due"], sensor::date_time(FIRST + 300_000));
        assert_eq!(row["overdue"], true);
        let text = String::from_utf8(f.issue(Verb::Source, STATUS, &[])).unwrap();
        assert!(text.contains("OVERDUE"), "{text}");
        let inventory = String::from_utf8(f.issue(Verb::Source, SCHEDULE, &[])).unwrap();
        assert!(inventory.contains("every=1h ledger=crew labels=work when=harness-upkeep"));
        for target in [SCHEDULE, STATUS, &one] {
            let result = block_on(f.hub.issue(
                Request::new(Verb::Source, iri(target)),
                &Capability::scoped(Vec::<String>::new()),
            ));
            assert!(matches!(result, Err(Error::Denied(_))));
        }
        f.publish(
            "harness-upkeep",
            "ASK FROM <urn:iki:ledger:graph:default> WHERE { ?s ?p ?o }",
        );
        f.issue(
            Verb::Sink,
            "urn:iki:ledger:default:append",
            &[("content", "A fact to find")],
        );
        f.step(f.job(), FIRST + 300_001);
        let row: Value =
            serde_json::from_slice(&f.issue(Verb::Source, &one, &[("as", JSON)])).unwrap();
        assert_eq!(row["failures_in_a_row"], 0);
        assert_eq!(row["last_firing"], sensor::date_time(FIRST + 300_001));
        assert_eq!(row["open_item"], f.items("crew").items[0].iri);
    }
}
