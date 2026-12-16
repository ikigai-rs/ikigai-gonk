# Scale rig: design and decision

This is a design, not an implemented rig. Its purpose is to exercise the operator's actual
commands on synthetic state larger than reported hosts, including failure at documented
boundaries. It must never collect operator content, identifiers, archives, credentials, or
names. [The limits audit](limits.md) is the starting inventory, not a promise that every
limit has been measured. In particular it reproduces a socket pipe failing above the 64 MiB
frame; the [README](../../README.md#backup-and-restore) now documents that boundary and the
by-name path. The rig must test both, rather than count the expected refusal as a successful
large restore.

## Shape and growth

Maintain a versioned, public **shape-only** registry: for each dimension record the largest
reported number, unit, date and confidence, without source identity or data. Take the maximum
across reports, independently per dimension, and set the target to `max(floor, 2 * maximum)`;
round upward to a convenient unit. A newly reported maximum raises the next run's target;
review floors and bounds quarterly. Unknown is not zero: until a maximum is obtained, the
floor is a provisional engineering target, and the report must say the multiplier is unknown.
No claim that this rig is larger than every real host is justified until all dimensions have
reported maxima. Do not infer a complete host by multiplying independent maxima: run the
combined stress shape and separate one-dimensional extremes, since their combinations may be
unrealistic and may exceed supported limits.

| Dimension | Initial target / floor | Reported maximum and multiplier |
| --- | --- | --- |
| Total quads | 10,000,000 | README records 361,607; 27.65× that observed count, not necessarily the largest operator report |
| Ledgers | 100 | unknown; 2× once known |
| Items | 100,000 in one hot ledger; 200,000 total | unknown; 2× |
| Comments, events | 20 comments and 100 events on each hot item; one tail item with 1,000 of each | unknown; 2× separately |
| Claims | 1,000 simultaneously in flight; 100 active workers, 10 claim/handback cycles/s aggregate | unknown; 2× count and rate separately |
| Readers | 100 independent readers, 1 poll/s each, with 10% expensive doctor/search/list reads | unknown; 2× count and rate separately |
| Grants | 1,000 principals, 100 grant definitions and 100 scopes per large grant | unknown; 2× separately |
| Backup | ≥1.2 GiB expanded N-Quads, and a separate single-file fixture with compressed archive >64 MiB but expanded <1 GiB | unknown; 2× reported bytes, subject to format boundaries |
| Scripts | 1,000 scripts, 10 versions and 100 runs each; 1 KiB median and 64 KiB tail payload | unknown; 2× counts and lengths separately |
| Layers | 100 layers, 10,000 entries in the largest; 1 KiB median and 16 KiB tail entry | unknown; 2× counts and sizes separately |

These floors are workload specifications, not measurements of existing hosts. Counts must be
internally consistent: budget quads for real item, comment, event, layer and browse predicates,
then fill the remainder with synthetic browse quads. If the structured workload exceeds ten
million quads, raise the total; never silently drop history to meet a count. Place at least
100,001 quads in one ledger graph, spread others over graphs including a graveyard, and share
some blank nodes across chunk boundaries. Produce both compressible prose and seeded
high-entropy strings, quotes, newlines, Unicode and long literals. Record expanded and
compressed sizes independently; ten million quads alone cannot guarantee either byte target.
Threshold probes use below/at/above values, including 64 MiB frame, 1 GiB expanded single-file,
10 million rows, 100,000 rows/64 MiB per chunk, and 16 MiB manifest. Where a bound is per
window, measure the largest window rather than dividing it by the whole snapshot.

## Generator and calibration

Use a versioned seed and a counter-based PRNG keyed by `(seed, entity type, ordinal)` so
parallelism and restarts do not change the logical dataset. Generate valid N-Quads with a real
serializer, stable synthetic IRIs and references, a skewed distribution of literal lengths,
link fan-out, item states and history depth. Generate script files and layer state in their
actual formats, using their own writers when direct generation cannot preserve invariants.
A manifest specifies seed, generator version, per-graph counts, length histograms, links,
checksums, and expected doctor findings; verify counts and relationships independently after
load. No input is copied from an operator. For each supported historical release, create
state using that release's own commands and formats, with deterministic input; do not relabel
current-format bytes as an old store. Keep immutable versioned fixture recipes and checksums.

Bulk-load generated data in bounded `urn:iki:store:load` batches into an empty scratch store;
this makes the large rebuild practical and exercises the real indexes and on-disk format, but
does not test ledger writes or guarantee ledger invariants. Validate a sample against the
ledger API, then exercise creation, comments, state transitions, claims and handbacks through
real names on a separately seeded cohort and throughout the load. Compare a smaller cohort
created both ways at the logical level. Rebuild the text index and wait for ready; record its
cost separately. Preserve a clean, closed seed image for repeated procedure branches, never
copy a live RocksDB directory. Seed images are an optimization, not a substitute for regularly
rebuilding from the recipe. Validate script heads, versions and runs through the script library.

**Measurement, 2026-12-09:** at commit `b1ee015f0554dc6f3c25eab6f3b3fec0176ca8c0`,
`cargo build --release --example backup-memory` followed by
`/usr/bin/time -v target/release/examples/backup-memory seed target/scale-4836/source 10000000`
completed successfully and printed `seeded 10000000 quads in 394.09s` (394.43 s wall,
803,504 KiB peak RSS, 4.6 GiB on disk after close). The build itself took 6m 14s and is
excluded from seed time. This was a shared Linux 7.2.15 x86-64 machine with 16 logical CPUs
(Intel i7-11800H) and 62 GiB RAM, Rust 1.100.1, on local scratch storage. It generates fixed,
deterministic synthetic quads in two graphs and loads 200,000 at a time; it has no configurable
seed and does not generate valid ledger histories, scripts, layers or the full combined shape.
The printed count is the generator's load count, not an independent store census. This measures
the ten-million-quad floor only, not the build time of the proposed full rig. An attempted
self-comparison could not open the same RocksDB directory twice because of its lock; a separate
independent count and full-shape measurement are implementation acceptance work, not assumed
here.

## Procedure contract

Each row is a separately timed, scripted step with exit status, explicit timeout and artifacts.
Run first on a quiescent snapshot and then the marked operations under the load below. Before
mutation capture an independent sorted quad digest and per-graph counts, script file digests,
configuration and expected grant behavior. Compare restored data independently, not only to
the backup's own manifest. Each restore uses a new empty directory, followed by the documented
stop/swap/start drill on a disposable copy and a read through the restarted server. Fail on
missing data, graph changes, wrong access, timeout, truncation or an unexpected refusal.

| Step (README section) | Pass condition |
| --- | --- |
| Start, configure and service restart | Server starts with generated configuration, all doors respond, grants isolate tenants, and state survives restart. Exercise socket, HTTP and QUIC; verify text-index rebuild after an unclean stop. |
| Backup and status, scheduled and owner | Each produces complete store and scripts artifacts, correct sidecar and status; scheduled job uses its actual scoped grants. At single-file ceilings automatic fallback produces a complete chunked snapshot. Run also under load. |
| Single-file restore by name | For the <1 GiB fixture, restore by name with required grants, verify independent quad and script digests, then adopt the copy. Missing backup grant is refused. |
| Single-file restore by socket pipe | Under 64 MiB archive, pipe to a fresh store and compare; just above 64 MiB, require the documented explicit refusal and no published partial store. Separately prove by-name restores that large archive. |
| Scripts restore, by name and pipe | Restore each to a fresh scripts directory, verify every file and run a restored script. Probe the pipe frame boundary and require an explicit refusal above it. Include the chunk snapshot's scripts archive via the documented local pipe. |
| Chunk backup and restore | Run explicit `backup:chunks`, copy the entire directory to the destination backup directory, restore `content=<name>`, compare every quad and scripts digest. Cross multiple graphs and piece boundaries; corrupt or omit a piece and require refusal without publication. Exercise automatic fallback separately. Run under load. |
| Download | Download each single-file archive through a door authorized for it, check length and digest; resume with Range/If-Range where supported. Test socket CLI below and above 64 MiB: above it the collected CLI answer must explicitly refuse, not silently truncate. The gonk HTTP door grants no backup capability; a test harness with an authorized HTTP door is required for the range test. |
| Tenant graph export/import | Export a >100,000-quad graph under its scoped read grant, verify full graph/digest and denial of another graph; load bounded pieces into a new store and compare. A third concurrent export must receive the documented retry response. |
| Doctor | Query `/l/{ledger}/doctor` and the underlying resource on the hot ledger, compare all five categories to seeded truth, with no repairs or truncation. Run under load. |
| Upgrade from older releases | Enumerate every published `ledger-v*` release before the tested head, pin source and build digest, generate a valid state with that release, stop it, start current on a copy, inspect `upgrade:status`, execute applicable documented refresh/canonical-IRI and browse-graph migrations, restart and compare graph counts, grants, scripts and representative reads/writes. Missing build or unsupported format is **Blocked**, not Pass; include the release and reason. Partition releases across scheduled runs only if a coverage manifest proves every release ran within a month. |
| Browse migration and import | Follow README dry run, stopped-server commit and post-migration verification on synthetic old/default graph and a separate synthetic source store; counts and representative links agree, dry run does not mutate. |
| Other operator procedures | Maintain an explicit checklist keyed to README headings and commands: install/configure; identities, passkeys and grants; file/read/claim/close and lifecycle; imports and backfills; mounts and QUIC; layers, feeds and onboarding; scripts and views; review queue and schedules; repository roots; export, upgrades and rollback. For each supported command, script its stated success and refusal and compare durable effects after restart. A README change without a mapped check fails coverage. External providers, OS-specific launchd, human passkey ceremonies and third-party networks use controlled doubles or are Blocked and named, never silently passed. |

The load runs for 30 minutes after five minutes warmup with 100 workers cycling claim/handback
and 100 independent readers polling at the rates in the table. Use distinct synthetic items,
include contention on 10% of claims, record offered and completed rates, errors and timeouts,
and compare with a no-reader control. Bounds fixed before the run: successful claim and
handback each p95 ≤ 2 s and p99 ≤ 5 s; normal list/item poll p95 ≤ 2 s and p99 ≤ 5 s;
doctor/search p95 ≤ 10 s and p99 ≤ 30 s; <1% unexpected errors, no lost successful writes,
and completed throughput ≥90% of offered non-conflicting operations. Record expected claim
conflicts separately. Per-operation timeout is 30 s for ordinary calls and 120 s for doctor;
backup/restore get the documented client timeout unless explicitly testing a raised timeout.
A quiet control and the concurrent profile both must meet bounds. These are proposed service
objectives, not measured guarantees; review them before implementation, never relax them after
seeing a result without recording a versioned decision.

## Execution, cost and reporting

Use an organization-owned external scheduler with its own heartbeat and credentials, independent
of both the tested gonk and GitHub's repository-activity-dependent scheduled workflows. It
starts an ephemeral dedicated Linux runner weekly and dispatches the release matrix; a watchdog
outside the runner alerts an on-call human by the organization's existing paging channel for
failure, missing heartbeat, timeout, or stale results. Assign an owner and test delivery before
calling this operational. Pin runner image, binary commits, tool versions, seed and machine type;
prevent overlapping runs. Keep no real credentials or operator data on it.

Provisional capacity budget: 16 vCPU, 64 GiB RAM, 500 GiB local SSD, 1 Gbit/s network; reserve
250 GiB peak scratch (source, multiple restored copies, backups, indexes, build and safety margin),
then destroy the runner. Budget 480 runner-minutes per full weekly run: 30 setup, 120 build,
120 seed/index, 120 procedures/load, 60 upgrade shards and 30 cleanup/upload. This is an
unvalidated planning allowance, not a benchmark or a guarantee; upgrade shards may add machine
minutes and must be metered. At an assumed $0.80/hour plus $0.10/GB-month for 500 GiB provisioned
for eight hours, the illustrative compute plus disk cost is about $6.96/run, excluding network,
artifact retention, scheduler, paging and labor. Replace assumptions with actual provider prices,
parallel shard hours and measured peak disk before procurement. Budget a 50% time/disk contingency;
fail as infrastructure error if exceeded, never silently reduce shape. Retain small summaries and
logs for a year and large synthetic artifacts for 30 days with restricted access and a quota.

Write a versioned `result.json` and equivalent `summary.md` per run: shape and unknown maxima,
seed, commit, versions, hardware, start/end, per-step Pass/Fail/Blocked, commands, durations,
counts, errors, digest evidence, latency histograms and artifact paths. Report observed value,
limit, unit, scope, and signed headroom `limit - observed` plus percentage for each applicable
limit, including time budgets, frame, archive, pieces, manifest, rows and disk; use null with a
reason where no limit or observation exists. A refusal expected at a boundary has its own row;
it does not erase a failed success path. A machine-readable timeseries keyed by shape version,
procedure, commit and hardware compares with the previous comparable run and a rolling baseline;
show absolute and percent change, and flag incomparable environments or insufficient samples.
Do not treat a missing result as success. Alert on any Fail, Blocked release coverage, regression
past the fixed latency bounds, or missed run.

## Alternatives and order of work

Only API writes would test the write path but make every rebuild expensive; only bulk load misses
write-path defects and risks invalid state. The hybrid above gives both, with independent
validation. A single enormous archived fixture is quick to restore but hides generator and
format regressions; retain recipes and rebuild. PR CI is too costly and repository cron can go
quiet; an external clock plus an ephemeral runner provides a heartbeat independent of both.
A production clone would have realistic distributions but violates the data constraint and
cannot be safely shared. Unit boundary tests remain useful and faster, but do not cover these
end-to-end procedures or contention.

Recommend the hybrid, subject to first measuring the complete generated workload and agreeing
on the unknown maxima and service objectives. Build in this order:

1. Collect only aggregate shape maxima and establish owners, limits inventory, release catalog,
   objectives and a versioned coverage map of README commands.
2. Build the deterministic generator, invariant checks and small API-created comparison;
   measure full seed, index, disk and archive sizes on the intended runner.
3. Implement independent backup/restore, export and doctor verification, boundary fixtures and
   per-release upgrade recipes; make missing coverage visible.
4. Add the concurrent load and latency/error measurements; calibrate timeouts without changing
   the predeclared objectives in response to failures.
5. Add external scheduling, watchdog, durable result/trend artifacts and alerts; run a full
   rehearsal and revise the cost budget from actual metering.

The rig cannot prove correctness for all inputs, detect every security or accessibility defect,
represent real data correlations, network partitions or every OS and hardware combination, or
predict unmeasured production latency. Controlled doubles do not validate third-party services.
It cannot guarantee recovery from physical disk loss or operator mistakes; off-host backup and
human recovery drills remain necessary. A finite synthetic maximum and a stale shape registry can
both fall behind an unreported host.
