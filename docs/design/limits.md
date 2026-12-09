# Every hard limit across the stack, the orderings between them, and what does not hold

Design spike and audit (ledger #4835). Nothing here changes behavior. Versions read are the
ones `Cargo.lock` pins at this commit: ikigai-core 0.5.8, ikigai-store 0.7.2, ikigai-ledger
0.27.2, ikigai-layers 0.14.1, ikigai-compress 0.7.0, and the ikigai-cli crates ikigai-wire,
ikigai-ipc, ikigai-quic and ikigai-web 0.7.0 (read from the pinned published sources, not each
repository's `main`; a bump can move any value below). One pass: the inventory is complete for
the size, count, depth and time limits on the **data path** (frames, bodies, answers,
archives, decompression, store loads) and a sample, flagged as such, elsewhere.

**Status of claims.** *Reproduced* means a test in `tests/limits_4835.rs` ran and the output is
quoted. *Unconfirmed* means read from code and not run; those are listed apart. Where a
caller's exact refusal sentence was not captured, the cell says "not captured" rather than
guess.

## 1. Inventory

Columns: limit (crate, file) | value | bounds | caller sees at the limit | changeable by | crossed by a test.

### Wire and doors (ikigai-wire, -ipc, -quic, -web)

| Limit | Value | Bounds | Caller sees | Changeable | Test crosses it |
| --- | --- | --- | --- | --- | --- |
| `MAX_FRAME` (wire `lib.rs`) | 64 MiB | one wire frame | not captured | no | ikigai-ipc tests |
| `MAX_CHUNK` (wire `stream.rs`) | 256 KiB | one chunk of a v10+ streamed body | not captured | no | ikigai-wire |
| `ikigai_ipc::MAX_UPLOAD` / `ikigai_quic::MAX_UPLOAD` | 64 MiB (`DEFAULT_STREAM_MEMORY`) | the part of a streamed upload a door holds before the answer is written | `OverBudget` (quic doc) | `Limits::with_max_upload` (ipc) | ikigai-quic tests |
| `INLINE_BODY_BOUND` (ipc, quic `stream.rs`) | `MAX_FRAME` − 64 KiB | an inline body to a peer older than v10 | `OverBudget` (ipc doc) | no | not captured |
| `MAX_MESSAGE` (quic `lib.rs`) | 64 MiB | one QUIC message | not captured | no | not captured |
| `MIN_PROTOCOL_VERSION` / `PROTOCOL_VERSION` | 7 / 11 | oldest peer a door talks to | not captured | no | yes |
| `ipc::MAX_CONNECTIONS` | 128 | concurrent socket connections | turned away past the cap | `Limits` | yes |
| `ipc::IDLE_TIMEOUT`, `HELLO_TIMEOUT` | 600 s, 10 s | an idle connection, a silent one | connection closed | `Limits` | yes |
| `ipc::DEFAULT_TIMEOUT` | 300 s | one client call | timeout | client | yes |
| `quic::MAX_CALLS_PER_CONNECTION` | 16 | concurrent calls on a connection | not captured | no | not captured |
| `quic::DEFAULT_IDLE_TIMEOUT`, `LIVENESS_TIMEOUT` | 300 s, 15 s | idle, liveness | closed | config | gonk `quic_keepalive_1378` |
| gonk `quic::MAX_CONNECTION_AGE` | 10 min | one QUIC connection's life | reconnect | no | `quic_redial_1287` |
| `web::DEFAULT_MAX_BODY_BYTES` | 1 MiB | an HTTP request body held in memory | 413-class refusal | `--max-body` | web tests |
| `web::MAX_HEAD`, `MAX_HEADER_BLOCK`, `MAX_HEADER_VALUE`, `MAX_HEADER_LINES` | 64 KiB, 16 KiB, 4 KiB, 32 | request head and headers | refusal | no | web tests |
| `web::DEFAULT_MAX_CONNECTIONS` | 256 | HTTP connections | not captured | config | yes |
| `web` header/body/write timeouts | 10 s / 30 s / 30 s | slow-loris bounds | closed | config | yes |
| `web::upload` min rate, grace, spill | 16 KiB/s, 30 s, 4 GiB all-uploads | streamed HTTP upload | closed / refused | `http.upload*` | web tests |
| `web::stream::MAX_WHOLE` | 64 MiB | a streamed answer an HTTP door collects whole | not captured | no | not captured |
| `web::push` subscriptions, heartbeat, idle | 64, 15 s, 10 min | server push | refused / closed | config | yes |

### Core, compress, store

| Limit | Value | Bounds | Caller sees | Changeable | Test crosses it |
| --- | --- | --- | --- | --- | --- |
| `DEFAULT_STREAM_MEMORY` (core `run.rs`) | 64 MiB | a run's collected bytes, base and default ceiling | `OverBudget … at least N needed` | host `with_stream_memory`; grant `urn:cap:stream:memory:<n>` up to the ceiling | gonk `backup.rs` (restore past 64 MiB) |
| gonk `STREAM_MEMORY_BASE` / `_CEILING` | 64 MiB / 1 GiB | same, as gonk configures it | same | host only | `a_gzip_backup_past_the_default_stream_budget_restores` |
| `DEFAULT_STREAM_SPILL` (core) | 1 GiB | spill of a stream to disk | not captured | host | not captured |
| `DEFAULT_MAX_DEPTH` (core `kernel.rs`) | 64 | nested requests | typed refusal | host | yes |
| `MAX_DECLARATION_DEPTH/NODES/TEXT` | 48, 65,536, 16 MiB | a declared composition | refusal | no | yes |
| `idempotency::MAX_LEN` | 256 | an idempotency key | refusal | no | yes |
| `compress::DEFAULT_MAX_BYTES` / `MAX_BYTES_CEILING` | 64 MiB / 1 GiB | decompressed size | refused, never truncated | `max-bytes` argument up to the ceiling | yes (gonk restore) |
| `store::budget::DEFAULT_BUDGET` / `DEFAULT_CEILING` | 5 s / 120 s | one SPARQL evaluation | typed `Timeout` | grant `urn:cap:store:budget:<ms>` up to the ceiling | `store_budget_4810` |
| `store` answer base / ceiling (`DEFAULT_MAX_ROWS/BYTES`, `CEILING_MAX_ROWS/BYTES`) | 100,000 rows, 16 MiB / 10,000,000 rows, 1 GiB | one SPARQL answer | refused, never truncated | grants `urn:cap:store:answer:<rows>` and `:bytes:<n>` | gonk `backup.rs` |
| `store::limits::MAX_LOAD_BYTES` | 256 MiB | one `urn:iki:store:load` | refusal | `with_max_load_bytes` | `a_dump_past_the_stores_default_load_cap_restores` |
| `MAX_SPARQL_BYTES`, `MAX_SPARQL_NESTING`, `MAX_SCAN_BRANCHES`, `STACK_BASE/PER_BYTE` | 1 MiB, 64, 64, 16 MiB + 512 B/byte | query size, nesting, thread stack | typed refusal | no | gonk `sparql_depth_915` |
| `MAX_JOIN_OPERANDS`, `MAX_ALGEBRA_NODES` | 32, 1024 | query algebra | refusal | no | store tests |
| `MAX_SCOPED_COPY_QUADS` | 250,000 | a scoped copy | refusal | no | `store_copy_bound_2923` |
| `MAX_RDF_NESTING` | `ikigai_rdf::MAX_TURTLE_NESTING` | Turtle nesting | refusal | no | store tests |

### Ledger and layers

| Limit | Value | Bounds | Changeable | Test crosses it |
| --- | --- | --- | --- | --- |
| `ledger::MAX_NAME`, `MAX_KEY`, `alias::MAX_SCHEME/VALUE` | 64, 256, 32/256 | names, keys, aliases | no | ledger tests |
| `ledger::MAX_LEASE_MS` | 366 days | a claim lease | no | yes |
| `ledger::model::VALUES_BUDGET`, `COMPLETE_BY_PAGE` | 256 KiB, 500 | VALUES clause size; completion page | no | not captured |
| `layers::feed::MAX_EVENTS`, `endpoints::DEFAULT_LIMIT/MAX_LIMIT` | 1000, 100/1000 | feed events, page size | caller `limit` up to max | `layers_page_1675` |
| `layers::config` entry max (default/max/all-entries) | 16 KiB / 1 MiB / 16 MiB | one layer entry; entries body | config | layers tests |
| `layers::channel::MAX_JSON_DEPTH`, `MAX_TURTLE_DEPTH` | 64, nesting | JSON/Turtle depth | no | layers tests |
| `layers::gateway::MAX_MESSAGE/ARGUMENT_NAME/MEDIA_TYPE`, `tuplespace::MAX_SUBJECT`, `name` | 4000, 64, 255, 512, 24/48 | gateway and name fields | no | layers tests |

### gonk (this repository)

| Limit | Value | Bounds | Changeable | Test crosses it |
| --- | --- | --- | --- | --- |
| `backup::JOB_BUDGET_MS` | 120 s | scheduled backup's SPARQL/dump time | no (store ceiling) | `the_scheduled_backup_holds_a_budget_grant…` |
| `backup::JOB_ANSWER_ROWS_MAX` / `_BYTES_MAX` | 10,000,000 / 1 GiB | scheduled backup's dump | no (store ceiling) | yes |
| `backup::RESTORE_MAX_BYTES` (private) | 1 GiB | expanded N-Quads of a restore; the restored store's load cap | no | compile-time asserts; `a_dump_past_the_stores_default_load_cap_restores` |
| `backup::ARCHIVE_MAX_BYTES` | 2 GiB | an archive read, copied or served; "backup archive exceeds the N-byte limit" (`OverBudget`) | no | `archive_source_refuses_one_byte_over_its_stated_bound` (a sparse file, the bound only) |
| `backup::ARCHIVE_CHUNK` | 64 KiB | a download's read size | no | yes |
| `backup/chunked` `CHUNK_BYTES`, `CHUNK_ROWS`, `MANIFEST_BYTES` | 64 MiB, 100,000, 16 MiB | one snapshot piece, its quads; the manifest (and 100,000 pieces) | no | yes |
| chunked restore piece read | 2 × `CHUNK_BYTES` = 128 MiB | one gzip piece | no | partly |
| `backup/export` `WINDOW_ROWS/BYTES`, `CHUNK_BYTES`, `EXPORTS_IN_FLIGHT` | 100,000, 16 MiB, 64 KiB, 2 | one window of a graph export; concurrent exports (a third: `RetryAfter`) | caller's answer grants lower the window | `export_graph_3649` |
| `dispatch` `MAX_ITEMS`, `MAX_FACTS`, `MAX_ANSWER` | 10,000, 262,144, 8 MiB | a dispatcher's read | no | `dispatch_3712` |
| `dispatch/cursors` | 128 scopes, 65,536 records, 262,144 hashes, 32 MiB file, 30 d, 15 min, 4 pending | cursor state | no | partly |
| `render` `MAX_CHUNK_BYTES/DEPTH`, `MAX_MARKDOWN_BYTES/DEPTH/TAGS` | 1 MiB, 16, 256 KiB, 13, 4000 | a rendered page | no | `render_depth_880` |
| `sparql` `MAX_NESTING`, `MAX_QUERY_BYTES` | 64, 32 KiB | a query a caller sends gonk | no | `sparql_depth_915` |
| `budget` anonymous SPARQL budget default/max; runs per minute; model calls per hour | 1 s / 5 s; 30; 2,000 | anonymous callers | config | `anonymous_*` |
| `operator::MAX_ROWS`, `MAX_LINE_CHARS` | 200, 300 | operator panels | no | yes |
| `agents` panel deadline, active window, all-rows | 10 s, 30 d, 50 | agents panel | no | `agents_deadline_3678` |
| `mirror` `MAX_PAGES`, `MAX_LISTING_BYTES`, `PAGE`, releases/handbacks/evidence | 100, 128 MiB, 1000, 3/3/20 | a mirror pull | no | partly |
| `onboard` `MAX_ENTRIES`, `MAX_KINDS`, `INVITE_HOURS` | 10,000, 8, 24 | onboarding | no | `onboard_2009` |
| `git_object` `CHANGED_FILES_SHOWN`, `MESSAGE_READ` | 50, 64 KiB | commit page | no | partly |
| `config` `SOCKET_PATH_LIMIT`, backup keep/every | 104, 5, 24 h | socket path length; rotation | config | yes |
| `ui_retry` limit/base/max; read attempts, time | 90 s, 1 s, 1 h; 4, 3 s | page retry | config | yes |
| `queue::PARALLEL_READS`, `BADGE_*` | 8, 10 s | review queue | no | `queue.rs` |
| `constraint`, `lapse`, `sensor`, `schedule` minimum/default periods | 60 s/15 min, 1 s, 15 min | timers | config | yes |

Not read this pass: the limits inside ikigai-script, -fs, -browse, -repo, -engine and the other
crates gonk links (outside the repositories named). Values marked "not captured" were not
chased to their exact message.

## 2. Orderings

An ordering is an inequality the documented behavior needs. "Holds" is today's status; "checked by" is what fails the build or CI if it breaks.

| # | Ordering (what must hold) | Holds today | Checked by |
| --- | --- | --- | --- |
| O1 | Dump a backup may write (`JOB_ANSWER_BYTES_MAX`) ≤ restore's expanded bound (`RESTORE_MAX_BYTES`) | yes (1 GiB = 1 GiB) | compile-time assert, `backup.rs` |
| O2 | `RESTORE_MAX_BYTES` = `compress::MAX_BYTES_CEILING` | yes | compile-time assert |
| O3 | `STREAM_MEMORY_CEILING` ≥ `RESTORE_MAX_BYTES` | yes | compile-time assert |
| O4 | `JOB_ANSWER_BYTES_MAX` = store `CEILING_MAX_BYTES`; `JOB_BUDGET_MS` = store ceiling | yes | unit test pins the grant literals |
| O5 | restored store load cap = `RESTORE_MAX_BYTES` (> store's 256 MiB default) | yes | test `store.max_load_bytes()`; `a_dump_past…` |
| **O6** | gzip of the largest dump a backup may write ≤ the byte budget the restore reads the archive under (`STREAM_MEMORY_CEILING`) | **no** for incompressible data (see F1) | nothing |
| **O7** | `ARCHIVE_MAX_BYTES` (2 GiB) ≤ the byte budget a restore/download collects under (1 GiB) | **no** (see F2) | nothing |
| O8 | `ARCHIVE_MAX_BYTES` ≥ gzip framing over `RESTORE_MAX_BYTES` | yes (2 GiB ≫ 1 GiB + framing) | the doc comment only |
| O9 | chunked piece (`CHUNK_BYTES` 64 MiB of N-Quads) ≤ piece read cap (2 × 64 MiB) | yes | runtime check, no cross-constant test |
| O10 | chunked piece (64 MiB) ≤ `STREAM_MEMORY_BASE` (64 MiB) | holds with zero margin (equal) | nothing |
| O11 | export window (16 MiB, 100,000) ≤ the caller's store answer base (16 MiB, 100,000) | yes (equal; an operator-lowered grant narrows it by design) | `export_graph_3649` |
| O12 | restore upload over the socket (`ARCHIVE_MAX_BYTES` 2 GiB) vs `ikigai_ipc::MAX_UPLOAD` 64 MiB (door-held part) and `INLINE_BODY_BOUND` 64 MiB − 64 KiB (peers older than v10; `MIN_PROTOCOL_VERSION` is 7) | **unconfirmed** (see U1, U2) | nothing; `tests/backup.rs` restores in-process, not through the socket |
| O13 | `dispatch::MAX_ANSWER` (8 MiB) ≤ the store answer base (16 MiB) a scoped dispatcher reads under | yes | nothing |
| O14 | `render::MAX_MARKDOWN_DEPTH` = `MAX_CHUNK_DEPTH` − 3 | yes | const expression |
| O15 | gonk `sparql::MAX_QUERY_BYTES` (32 KiB) ≤ store `MAX_SPARQL_BYTES` (1 MiB); `MAX_NESTING` = store's 64 | yes | not captured |
| O16 | `web::DEFAULT_MAX_BODY_BYTES` (1 MiB) vs a ledger body / `layers` `MAX_ENTRY_MAX` (1 MiB) | holds with zero margin | nothing |

## 3. Procedures (gonk README)

Order is the order bytes pass the limits; the smallest is the real bound.

| Procedure | Limits, in order | Smallest = real bound | README states it? |
| --- | --- | --- | --- |
| Backup (scheduled, single file) | store budget 120 s → answer 10M rows / 1 GiB N-Quads → gzip → archive on disk | 1 GiB of N-Quads or 10M quads | yes ("Per-graph backups past 1 GiB") |
| Restore (documented pipe, socket) | `ARCHIVE_MAX_BYTES` 2 GiB → door upload (64 MiB held, streamed beyond) → run byte budget 1 GiB (root) → decompress ≤ 1 GiB → load cap 1 GiB | 1 GiB of **archive** when the restore collects it (F2), not the 2 GiB the doc comment states; through a peer older than v10, 64 MiB − 64 KiB (U1) | the README states 1 GiB of N-Quads, not the archive |
| Restore of scripts | same as restore, decompress to JSON ≤ 1 GiB, then the script library's own limits | the script library's (not read) | "existing scripts size limits still apply" |
| Chunked backup | per piece 64 MiB / 100,000 quads, manifest 16 MiB / 100,000 pieces | a single quad line over 64 MiB or the caller's answer base (16 MiB) is refused | yes |
| Chunked restore | piece read 128 MiB → gunzip ≤ piece bytes → parse → bulk loader (128 MB, 2 threads) | piece 64 MiB | yes |
| Upgrade (`upgrade.rs`, backup beside config) | none beyond file sizes | no data-path limit read | n/a |
| Doctor | ledger query bounds (store answer base 100,000 rows / 16 MiB for a scoped caller) | the base | not stated per page |
| Export of one graph | window 100,000 quads / 16 MiB, 2 concurrent, caller's time budget per window | the window (an operator's lowered grant lowers it) | yes ("no ceiling beyond the per-window bounds") |
| Download of an archive | `ARCHIVE_MAX_BYTES` 2 GiB, 64 KiB reads, HTTP/socket door streams | 2 GiB | yes |
| Largest read a page makes | store answer base 100,000 rows / 16 MiB; `dispatch::MAX_ANSWER` 8 MiB; `render` 1 MiB chunks; `web` 64 MiB whole-answer | the render chunk (1 MiB) per chunk, 16 MiB per query | partly |

## 4. Reproductions

Run: `cargo test --test limits_4835`. The tests are `#[should_panic]` with the finding's title; they pass while the defect stands and fail when it is fixed.

**F1. The largest archive a backup can write does not fit the restore's byte budget.**
O6. The compile-time assertions compare the dump (1 GiB of N-Quads) with the restore's
*expanded* bound, but the restore also collects the *compressed* archive, and gzip of
incompressible data is larger than its input. Test:
`the_largest_archive_a_backup_can_write_fits_the_restore_budget`. Output: "an archive of an
incompressible 1 GiB dump is 1073914919 bytes, the restore's byte budget is 1073741824" (the
overhead is measured on 16 MiB of random bytes and scaled, so the figure is an estimate; the
sign of the difference is not). Realistic N-Quads compress by several times, so this needs a dataset of mostly
incompressible literals (embedded binary) at the 1 GiB bound.

**F2. `ARCHIVE_MAX_BYTES` is 2 GiB; the byte budget it must fit is 1 GiB.**
O7. `check_restore_size` admits a gzip archive up to 2 GiB and the doc comment says so, but a
run collects at most `STREAM_MEMORY_CEILING` (1 GiB) for root and 64 MiB for anyone else.
Test: `the_archive_bound_is_within_the_byte_budget_the_restore_reads_under`; output:
"ARCHIVE_MAX_BYTES is 2147483648, STREAM_MEMORY_CEILING is 1073741824". This reproduces
the *ordering*; that a 1–2 GiB archive is in fact refused at the budget rather than the bound
was not run (it needs a 1 GiB+ body through a socket) and is U2.

### Unconfirmed

- **U1.** Through a peer older than wire v10 (`MIN_PROTOCOL_VERSION` is 7), the restore's
  upload goes inline in one frame, so an archive over `MAX_FRAME` − 64 KiB (64 MiB − 64 KiB)
  is refused `OverBudget`, whatever the README's 1 GiB. Read in `ikigai-ipc` `stream.rs`; not
  run, because it needs an old client.
- **U2.** On v10+ the upload streams and the endpoint reads it with `inline_arg`, which core
  collects under the run's budget; whether that budget is 1 GiB for the socket's root caller
  end to end, and what a 1–2 GiB archive sees, was not run.
- **U3.** `README` says restore of a snapshot piped over the socket; only in-process restores
  are tested (`tests/backup.rs`). No test crosses the socket for an archive past 64 MiB.

## 5. What would hold each line

| Ordering | Cheapest check |
| --- | --- |
| O6 | a compile-time assertion in `backup.rs`: `ARCHIVE_MAX_BYTES` (or the gzip worst case of `JOB_ANSWER_BYTES_MAX`) `<= STREAM_MEMORY_CEILING`; both are visible to one crate |
| O7 | the same assertion, `ARCHIVE_MAX_BYTES <= STREAM_MEMORY_CEILING` |
| O10, O11, O13, O15, O16 | a const assertion where both constants are visible (gonk-side pairs), otherwise a test that reads the dependency's public constant |
| O12 | one test through the real socket: seed an archive past 64 MiB, `sink urn:iki:gonk:restore` over `ikigai-ipc` at the current protocol version, and again with a v9 client |
| O8, O9 | compile-time assertions |

## 6. Would fixing change anything persisted?

- **F1:** only a bound moves (or a check is added): nothing persisted changes; archives on disk stay readable.
- **F2:** lowering `ARCHIVE_MAX_BYTES` to the budget changes only which archives are refused;
  archives on disk are untouched. Raising the budget instead would raise memory a restore
  holds, which is what the budget protects.
- **U1/U2:** no stored format involved.
