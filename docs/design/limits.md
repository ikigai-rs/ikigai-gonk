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
| `MAX_FRAME` (wire `lib.rs`) | 64 MiB | one wire frame; every collected body (an answer, or an upload from a client that does not stream) | `over budget: the answer is 68157440 bytes, past the 67108864-byte frame a collected answer travels in; a wire v10 client streams it` (`OverBudget`; ikigai-wire `stream.rs:728`; **captured** by `limits_4835`) | no | ikigai-wire doc test of `encode_reply_for_peer`; `limits_4835` through a real socket |
| `MAX_CHUNK` (wire `stream.rs`) | 256 KiB | one chunk of a v10+ streamed body | not captured | no | ikigai-wire |
| `ikigai_ipc::MAX_UPLOAD` / `ikigai_quic::MAX_UPLOAD` | 64 MiB (`DEFAULT_STREAM_MEMORY`) | the part of a streamed upload a door holds before the answer is written | `OverBudget` (quic doc) | `Limits::with_max_upload` (ipc) | ikigai-quic tests |
| `INLINE_BODY_BOUND` (ipc, quic `stream.rs`) | `MAX_FRAME` − 64 KiB (67043328) | an upload a door takes inline for a peer older than v10 | `over budget: the body is larger than the 67043328 bytes this peer takes inline (a wire v10 peer streams it)` (ikigai-wire `stream.rs:822`, `read_bounded`; read from code, not run) | no | not captured |
| `MAX_MESSAGE` (quic `lib.rs:80`) | 64 MiB | one QUIC message: a pre-v10 call, a v10+ call that is not a stream, and every reply read by the client | no sentence on the server: `read_call` returns `None` and drops the stream (`lib.rs:1206`). The client's `read_to_end(MAX_MESSAGE)` fails with quinn 0.11's `ReadToEndError::TooLong`, which displays "stream too long", passed through unchanged (`lib.rs:~2775`) | no | not captured |
| `MIN_PROTOCOL_VERSION` / `PROTOCOL_VERSION` | 7 / 11 | oldest peer a door talks to | not captured | no | yes |
| `ipc::MAX_CONNECTIONS` | 128 | concurrent socket connections | turned away past the cap | `Limits` | yes |
| `ipc::IDLE_TIMEOUT`, `HELLO_TIMEOUT` | 600 s, 10 s | an idle connection, a silent one | connection closed | `Limits` | yes |
| `ipc::DEFAULT_TIMEOUT` (`lib.rs:974`; the cli's `ipc.timeout`) | 300 s | one client call, **including a restore's whole duration**: the engine holds the socket's read deadline while the server decompresses and loads | timeout (text not captured) | `connect_with_timeout`, `ipc.timeout` | yes (ikigai-ipc, gonk `ledger_479_wire_desync`); never against a long restore |
| `ipc::DEFAULT_DESCRIBE_TIMEOUT` (`lib.rs:997`) | 30 s | one self-description call: `Meta` and `Entries` | the call times out and the connection is spent | `describe.timeout` | `ledger_479_wire_desync` |
| `quic::MAX_CALLS_PER_CONNECTION` | 16 | concurrent calls on a connection | not captured | no | not captured |
| `quic::DEFAULT_IDLE_TIMEOUT`, `LIVENESS_TIMEOUT` | 300 s, 15 s | idle, liveness | closed | config | gonk `quic_keepalive_1378` |
| gonk `quic::MAX_CONNECTION_AGE` | 10 min | one QUIC connection's life | reconnect | no | `quic_redial_1287` |
| `web::DEFAULT_MAX_BODY_BYTES` | 1 MiB | an HTTP request body held in memory | 413-class refusal | `--max-body` | web tests |
| `web::MAX_HEAD`, `MAX_HEADER_BLOCK`, `MAX_HEADER_VALUE`, `MAX_HEADER_LINES` | 64 KiB, 16 KiB, 4 KiB, 32 | request head and headers | refusal | no | web tests |
| `web::DEFAULT_MAX_CONNECTIONS` | 256 | HTTP connections | not captured | config | yes |
| `web` header/body/write timeouts | 10 s / 30 s / 30 s | slow-loris bounds | closed | config | yes |
| `web::upload` min rate, grace | 16 KiB/s, 30 s | a streamed HTTP upload's slowest rate | closed | the host, through `Uploads::min_rate`; in the cli binary through `http.upload_min_rate` and `http.upload_grace`. ikigai-web has no spill default (the `4 << 30` in its docs is an example) | web tests |
| `web::stream::MAX_WHOLE` (`stream.rs:66`) | 64 MiB (`DEFAULT_STREAM_MEMORY`) | a streamed body that must settle whole (an envelope, a redirect, a replay whose length hint was wrong) | `OverBudget`: `the body is larger than the 67108864-byte collect bound (at least N bytes)` (ikigai-core `body.rs:231`, read from code, not run) | no | not captured |
| `web::push` subscriptions, heartbeat, idle | 64, 15 s, 10 min | server push | refused / closed | config | yes |

### Core, compress, store

| Limit | Value | Bounds | Caller sees | Changeable | Test crosses it |
| --- | --- | --- | --- | --- | --- |
| `DEFAULT_STREAM_MEMORY` (core `run.rs`) | 64 MiB | a run's collected bytes, base and default ceiling | `OverBudget … at least N needed` | host `with_stream_memory`; grant `urn:cap:stream:memory:<n>` up to the ceiling | gonk `backup.rs` (restore past 64 MiB) |
| gonk `STREAM_MEMORY_BASE` / `_CEILING` | 64 MiB / 1 GiB | same, as gonk configures it | same | host only | `a_gzip_backup_past_the_default_stream_budget_restores` |
| `DEFAULT_STREAM_SPILL` (core) | 1 GiB | spill of a stream to disk | not captured | host | not captured |
| `DEFAULT_MAX_DEPTH` (core `kernel.rs`) | 64 | nested requests | typed refusal | host | yes |
| `DEFAULT_FAILURE_CEILING` (core `kernel.rs:315`) | 300 s | how long a failed result may be remembered | not captured | host | not captured |
| `MAX_FORWARDS` (core `forward.rs:52`), `alias::DEFAULT_MAX_HOPS` (`alias.rs:176`, the same bound for alias hops) | 8 | forwarding / alias chain length | typed refusal | `max_hops` (alias) | not captured |
| `MAX_DECLARATION_DEPTH/NODES/TEXT` | 48, 65,536, 16 MiB | a declared composition | refusal | no | yes |
| `idempotency::MAX_LEN` | 256 | an idempotency key | refusal | no | yes |
| `compress::DEFAULT_MAX_BYTES` / `MAX_BYTES_CEILING` | 64 MiB / 1 GiB | decompressed size | refused, never truncated | `max-bytes` argument up to the ceiling | yes (gonk restore) |
| `store::budget::DEFAULT_BUDGET` / `DEFAULT_CEILING` | 5 s / 120 s | one SPARQL evaluation | typed `Timeout` | grant `urn:cap:store:budget:<ms>` up to the ceiling | `store_budget_4810` |
| `store` answer base / ceiling (`DEFAULT_MAX_ROWS/BYTES`, `CEILING_MAX_ROWS/BYTES`) | 100,000 rows, 16 MiB / 10,000,000 rows, 1 GiB | one SPARQL answer | refused, never truncated | grants `urn:cap:store:answer:<rows>` and `:bytes:<n>` | gonk `backup.rs` |
| `store::limits::MAX_LOAD_BYTES` | 256 MiB | one `urn:iki:store:load` | refusal | `with_max_load_bytes` | `a_dump_past_the_stores_default_load_cap_restores` |
| `MAX_SPARQL_BYTES`, `MAX_SPARQL_NESTING`, `MAX_SCAN_BRANCHES`, `STACK_BASE/PER_BYTE` | 1 MiB, 64, 64, 16 MiB + 512 B/byte | query size, nesting, thread stack | typed refusal | no | gonk `sparql_depth_915` |
| `text::WRITER_BYTES` (store `text.rs:77`) | 15,000,000 | the text index writer's memory | nothing: a memory budget for the text index writer, not a refusal | no | not captured |
| `MAX_JOIN_OPERANDS`, `MAX_ALGEBRA_NODES` | 32, 1024 | query algebra | refusal | no | store tests |
| `MAX_SCOPED_COPY_QUADS` | 250,000 | a scoped copy | refusal | no | `store_copy_bound_2923` |
| `MAX_RDF_NESTING` | `ikigai_rdf::MAX_TURTLE_NESTING` | Turtle nesting | refusal | no | store tests |

### Ledger and layers

| Limit | Value | Bounds | Caller sees | Changeable | Test crosses it |
| --- | --- | --- | --- | --- | --- |
| `ledger::MAX_NAME`, `MAX_KEY`, `alias::MAX_SCHEME/VALUE` | 64, 256, 32/256 | names, keys, aliases | not captured | no | ledger tests |
| `ledger::MAX_LEASE_MS` | 366 days | a claim lease | not captured | no | yes |
| `ledger::model::VALUES_BUDGET`, `COMPLETE_BY_PAGE` | 256 KiB, 500 | VALUES clause size; completion page | not captured | no | not captured |
| `layers::feed::MAX_EVENTS`, `endpoints::DEFAULT_LIMIT/MAX_LIMIT` | 1000, 100/1000 | feed events, page size | not captured | caller `limit` up to max | `layers_page_1675` |
| `layers::config` entry max (default/max/all-entries) | 16 KiB / 1 MiB / 16 MiB | one layer entry; entries body | not captured | config | layers tests |
| `layers::channel::MAX_JSON_DEPTH` (`channel.rs`) | 64 | JSON nesting depth | not captured | no | layers tests |
| `layers::rdf::MAX_TURTLE_DEPTH` (`rdf.rs:185`, = `ikigai_rdf::MAX_TURTLE_NESTING`; `channel.rs` only re-exports it) | 64 | Turtle nesting depth | not captured | no | layers tests |
| `layers::gateway::MAX_MESSAGE/ARGUMENT_NAME/MEDIA_TYPE`, `tuplespace::MAX_SUBJECT`, `name` | 4000, 64, 255, 512, 24/48 | gateway and name fields | not captured | no | layers tests |

### gonk (this repository)

| Limit | Value | Bounds | Caller sees | Changeable | Test crosses it |
| --- | --- | --- | --- | --- | --- |
| `stack::THREAD_STACK_BYTES` (`src/stack.rs:65`) | 64 MiB | a worker thread's stack | not captured | no | not captured |
| `identity::LOG_READ_MAX` (`identity.rs:2125`) | 1 MiB | the log read for an identity page | not captured | no | not captured |
| `feeds_join::MAX_FETCH_BYTES` (`feeds_join.rs:80`) | 256 KiB | one fetched `layers.json` / certificate | not captured | no | not captured |
| `views::MAX_DECLARATION_BYTES` (`views.rs:77`) | 256 KiB | one view declaration | not captured | no | not captured |
| `layers_view::MAX_FILE_BYTES` (`layers_view.rs:264`) | 1 MiB | one file the layers view reads | not captured | no | not captured |
| `backup::JOB_BUDGET_MS` | 120 s | scheduled backup's SPARQL/dump time | not captured | no (store ceiling) | `the_scheduled_backup_holds_a_budget_grant…` |
| `backup::JOB_ANSWER_ROWS_MAX` / `_BYTES_MAX` | 10,000,000 / 1 GiB | scheduled backup's dump | not captured | no (store ceiling) | yes |
| `backup::RESTORE_MAX_BYTES` (private) | 1 GiB | expanded N-Quads of a restore; the restored store's load cap | not captured | no | compile-time asserts; `a_dump_past_the_stores_default_load_cap_restores` |
| `backup::ARCHIVE_MAX_BYTES` | 2 GiB | an archive read, copied or served; "backup archive exceeds the N-byte limit" (`OverBudget`) | `backup archive exceeds the {max}-byte limit` (`OverBudget`, `src/backup.rs:1640`) | no | `archive_source_refuses_one_byte_over_its_stated_bound` (a sparse file, the bound only) |
| `backup::ARCHIVE_CHUNK` | 64 KiB | a download's read size | not captured | no | yes |
| `backup/chunked` `CHUNK_BYTES`, `CHUNK_ROWS`, `MANIFEST_BYTES` | 64 MiB, 100,000, 16 MiB | one snapshot piece, its quads; the manifest (and 100,000 pieces) | "a single quad exceeds the chunk's answer bound"; "too many snapshot pieces" (`chunked.rs:351,425`) | no | yes |
| chunked restore piece read | 2 × `CHUNK_BYTES` = 128 MiB | one gzip piece | `invalid`: "manifest piece exceeds the format's bounds" (manifest) or the piece check (`src/backup/chunked.rs:450`) | no | partly |
| `backup/export` `WINDOW_ROWS/BYTES`, `CHUNK_BYTES`, `EXPORTS_IN_FLIGHT` | 100,000, 16 MiB, 64 KiB, 2 | one window of a graph export; concurrent exports (a third: `RetryAfter`) | "A quad too large for a window, a window past the time budget, …" (`export.rs:180`), a third export `RetryAfter` | caller's answer grants lower the window | `export_graph_3649` |
| `dispatch` `MAX_ITEMS`, `MAX_FACTS`, `MAX_ANSWER` | 10,000, 262,144, 8 MiB | a dispatcher's read | not captured | no | `dispatch_3712` |
| `dispatch/cursors` | 128 scopes, 65,536 records, 262,144 hashes, 32 MiB file, 30 d, 15 min, 4 pending | cursor state | not captured | no | partly |
| `render` `MAX_CHUNK_BYTES/DEPTH`, `MAX_MARKDOWN_BYTES/DEPTH/TAGS` | 1 MiB, 16, 256 KiB, 13, 4000 | a rendered page | not captured | no | `render_depth_880` |
| `sparql` `MAX_NESTING`, `MAX_QUERY_BYTES` | 64, 32 KiB | a query a caller sends gonk | not captured | no | `sparql_depth_915` |
| `budget` anonymous SPARQL budget default/max; runs per minute; model calls per hour | 1 s / 5 s; 30; 2,000 | anonymous callers | not captured | config | `anonymous_*` |
| `operator::MAX_ROWS`, `MAX_LINE_CHARS` | 200, 300 | operator panels | not captured | no | yes |
| `agents` panel deadline, active window, all-rows | 10 s, 30 d, 50 | agents panel | not captured | no | `agents_deadline_3678` |
| `mirror` `MAX_PAGES`, `MAX_LISTING_BYTES`, `PAGE`, releases/handbacks/evidence | 100, 128 MiB, 1000, 3/3/20 | a mirror pull | not captured | no | partly |
| `onboard` `MAX_ENTRIES`, `MAX_KINDS`, `INVITE_HOURS` | 10,000, 8, 24 | onboarding | not captured | no | `onboard_2009` |
| `git_object` `CHANGED_FILES_SHOWN`, `MESSAGE_READ` | 50, 64 KiB | commit page | not captured | no | partly |
| `config` `SOCKET_PATH_LIMIT`, backup keep/every | 104, 5, 24 h | socket path length; rotation | not captured | config | yes |
| `ui_retry` limit/base/max; read attempts, time | 90 s, 1 s, 1 h; 4, 3 s | page retry | not captured | config | yes |
| `queue::PARALLEL_READS`, `BADGE_*` | 8, 10 s | review queue | not captured | no | `queue.rs` |
| `constraint`, `lapse`, `sensor`, `schedule` minimum/default periods | 60 s/15 min, 1 s, 15 min | timers | not captured | config | yes |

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
| O6 | gzip of the largest dump a backup may write ≤ the byte budget the restore reads the archive under (`STREAM_MEMORY_CEILING`) | **no, in theory only**: needs random bytes at the 1 GiB bound; N-Quads never compress that badly (folded into F2) | nothing |
| **O7** | `ARCHIVE_MAX_BYTES` (2 GiB) ≤ the byte budget a restore collects under (1 GiB) | **no** (F2) | nothing |
| O8 | `ARCHIVE_MAX_BYTES` ≥ gzip framing over `RESTORE_MAX_BYTES` | yes (2 GiB ≫ 1 GiB + framing) | the doc comment only |
| O9 | chunked piece (`CHUNK_BYTES` 64 MiB of N-Quads) ≤ piece read cap (2 × 64 MiB) | yes | runtime check, no cross-constant test |
| O10 | chunked piece (64 MiB) ≤ `STREAM_MEMORY_BASE` (64 MiB) | holds with zero margin (equal) | nothing |
| O11 | export window (16 MiB, 100,000) ≤ the caller's store answer base (16 MiB, 100,000) | yes (equal; an operator-lowered grant narrows it by design) | `export_graph_3649` |
| **O12** | An archive `urn:iki:gonk:restore` admits (≤ 1 GiB of budget, ≤ `ARCHIVE_MAX_BYTES`) must cross the documented path `ikigai --connect SOCK -c 'source X \| sink Y'`, i.e. fit `MAX_FRAME` (64 MiB) | **no** (F0, reproduced) | nothing; `tests/backup.rs` restores in-process |
| O12b | The same upload to a peer older than wire v10 fits `INLINE_BODY_BOUND` (64 MiB − 64 KiB) | no, the same bound minus 64 KiB; subsumed by O12 | nothing |
| O13 | `dispatch::MAX_ANSWER` (8 MiB) ≤ the store answer base (16 MiB) a scoped dispatcher reads under | yes | nothing |
| O14 | `render::MAX_MARKDOWN_DEPTH` = `MAX_CHUNK_DEPTH` − 3 | yes | const expression |
| O15 | gonk `sparql::MAX_QUERY_BYTES` (32 KiB) ≤ store `MAX_SPARQL_BYTES` (1 MiB); `MAX_NESTING` = store's 64 | yes | not captured |
| O16 | `web::DEFAULT_MAX_BODY_BYTES` (1 MiB) vs a 1 MiB layer entry (`MAX_ENTRY_MAX`) once JSON framing is added | **unconfirmed** (U5): not reproduced | nothing |
| O17 | The duration of a restore (decompress up to 1 GiB, bulk load) ≤ `ipc.timeout` (`DEFAULT_TIMEOUT`, 300 s) the client holds on the socket | **unconfirmed** (U4) | nothing |

## 3. Procedures (gonk README)

Order is the order bytes pass the limits; the smallest is the real bound.

| Procedure | Limits, in order | Smallest = real bound | README states it? |
| --- | --- | --- | --- |
| Backup (scheduled, single file) | store budget 120 s → answer 10M rows / 1 GiB N-Quads → gzip → archive on disk | 1 GiB of N-Quads or 10M quads | yes ("Per-graph backups past 1 GiB") |
| **Restore** (documented pipe, `ikigai --connect`) | `ARCHIVE_MAX_BYTES` 2 GiB → **`MAX_FRAME` 64 MiB (collected answer / collected upload)** → run byte budget 1 GiB → decompress ≤ 1 GiB → load cap 1 GiB; and `ipc.timeout` 300 s over all of it | **64 MiB of archive, on every peer version** (F0). The cli never streams a pipe | no: the README states 1 GiB of N-Quads, nothing about the frame |
| **Restore of scripts** | the same pipe, then the script library's own limits | **64 MiB of archive** (F0), then the script library's (not read) | no ("existing scripts size limits still apply") |
| Chunked backup | per piece 64 MiB / 100,000 quads, manifest 16 MiB / 100,000 pieces | a single quad line over 64 MiB or the caller's answer base (16 MiB) is refused | yes |
| Chunked restore | piece read 128 MiB → gunzip ≤ piece bytes → parse → bulk loader | piece 64 MiB (in-process by `content=` name; no pipe) | yes |
| Upgrade (`upgrade.rs`) | none beyond file sizes | no data-path limit read | n/a |
| Doctor | ledger query bounds (store answer base 100,000 rows / 16 MiB for a scoped caller) | the base | not stated per page |
| Export of one graph | window 100,000 quads / 16 MiB, 2 concurrent, caller's time budget per window | the window | yes |
| **Download of an archive** over the socket (`source …:backup:archive:NAME`) | `ARCHIVE_MAX_BYTES` 2 GiB, 64 KiB reads → **`MAX_FRAME` 64 MiB when the cli collects the answer** | **64 MiB** through `ikigai --connect` (`source` alone at 65 MiB reproduced; the hub's run). Over HTTP the door streams it (`ArchiveFile` is a replay) | no |
| Largest read a page makes | store answer base 100,000 rows / 16 MiB; `dispatch::MAX_ANSWER` 8 MiB; `render` 1 MiB chunks; `web` `MAX_WHOLE` 64 MiB | the render chunk (1 MiB) per chunk, 16 MiB per query | partly |

## 4. Reproductions

Run: `cargo test --test limits_4835`. The tests are `#[should_panic]` with the finding's title; they pass while the defect stands and fail when it is fixed.

**F0 (most severe). The documented restore is bounded by the 64 MiB wire frame on every peer version.**
O12. The `ikigai --connect` engine is `Engine` over `IpcResolver` (ikigai-cli `crates/ikigai-ipc/src/lib.rs`, `impl Resolver for IpcResolver`). It implements only the collected methods (`issue`, `issue_as`, `issue_as_in_run`). The `Resolver` defaults that carry a body (`issue_body_as_in_run`, `issue_attached_in`; ikigai-engine `crates/ikigai-resolve/src/lib.rs`) collect it and send it by value, and nothing in the cli calls `issue_streamed`. So a wire v10 peer's streaming is never used by the cli: restore, restore of scripts and the download of an archive are all bounded by `MAX_FRAME`, whatever the 1 GiB the README and `ARCHIVE_MAX_BYTES` say. This is the case ikigai-gonk PR 489 (restore by name, in rework) addresses; the defect it leaves is that the cli does not stream a pipe.
Test: `the_documented_restore_pipe_is_bounded_by_the_wire_frame` (`tests/limits_4835.rs`): an `ikigai_engine::Engine` over `ikigai_ipc::connect`, against a kernel served with `ikigai_ipc::serve_on` on a socket under `/tmp/<8 chars>/`, running `source urn:test:archive | sink urn:test:restore` with a 65 MiB body. Output:
`the documented restore pipe refused a 65 MiB body: Err("over budget: the answer is 68157440 bytes, past the 67108864-byte frame a collected answer travels in; a wire v10 client streams it")`.
The hub's run, over a real socket, found 63 MiB passes and 65 MiB fails for both `source` alone and `source X | sink Y`. Smallest fix: the cli streams a pipe (`issue_streamed` from the engine for a `source | sink`), or restore by name (`content=` a server-side name, PR 489) so the bytes never cross the wire. Persisted: nothing changes.

**F2. `ARCHIVE_MAX_BYTES` is 2 GiB; the byte budget a restore collects under is 1 GiB (and an incompressible 1 GiB dump's gzip is larger than 1 GiB).**
O7 (and O6, theoretical). `check_restore_size` admits a gzip archive up to 2 GiB and the doc comment says so, but a run collects at most `STREAM_MEMORY_CEILING` (1 GiB) for root and 64 MiB for anyone else. Test: `the_archive_bound_is_within_the_byte_budget_the_restore_reads_under`; output: "ARCHIVE_MAX_BYTES is 2147483648, STREAM_MEMORY_CEILING is 1073741824". The earlier F1 (gzip of an incompressible 1 GiB dump is about 1 GiB + 170 KiB, over the budget, test `the_largest_archive_a_backup_can_write_fits_the_restore_budget`) is **re-rated theoretical** and folded in here: gzip of random bytes expands, but N-Quads never compress that badly, so no real backup is near it. Smallest fix: a restore-only check (`check_restore_size` refuses an archive over the byte budget the restore will collect under). Prefer that to lowering `ARCHIVE_MAX_BYTES`, which also protects the **streamed downloads and copies** of archives (`ArchiveFile`, the copy that rotates archives), where a 1–2 GiB archive that a backup wrote must stay servable. Persisted: nothing; archives on disk are untouched.

### Unconfirmed

- **U1 (superseded by F0).** The pre-v10 inline path (`INLINE_BODY_BOUND`) is a second, smaller frame bound on the same upload; F0 shows the bound is the frame on every version.
- **U2.** What a 1–2 GiB archive sees at the byte budget once the frame is out of the way (needs a streamed body over a socket; the cli cannot send one).
- **U3.** QUIC: the sentence a client sees at `MAX_MESSAGE` was not captured.
- **U4.** O17: whether a restore of a near-1 GiB archive finishes within `ipc.timeout` (300 s). Not run: it needs a 1 GiB archive, and F0 already refuses past 64 MiB.
- **U5.** O16: a 1 MiB body against a 1 MiB layer entry with JSON framing. Not reproduced.

## 5. What would hold each line

| Ordering | Cheapest check |
| --- | --- |
| O12, O12b | the `limits_4835` test, once fixed, with a restore through `ikigai_engine::Engine` over `ikigai_ipc::connect` at an archive past 64 MiB (and again at a pre-v10 client) |
| O6, O7 | a compile-time assertion in `backup.rs`: `ARCHIVE_MAX_BYTES <= STREAM_MEMORY_CEILING`, or a restore-only check in `check_restore_size` plus a test of it |
| O17 | a test through the socket with a slowed restore against a short `ipc.timeout` |
| O10, O11, O13, O15, O16 | a const assertion where both constants are visible (gonk-side pairs), otherwise a test that reads the dependency's public constant |
| O8, O9 | compile-time assertions |

## 6. Would fixing change anything persisted?

- **F0:** no. A streamed or by-name restore reads the same archives; nothing stored changes.
- **F2:** only which archives are refused changes; archives on disk are untouched. Raising the budget instead would raise the memory a restore holds, which is what the budget protects.
- **U-items:** no stored format involved.
