# Door spans over OpenTelemetry, joined to an incoming `traceparent`

For ledger #5010. This is a design document only: no code, no dependency and no behavior change.
It ends in `## Choices for the hub`.

An operator runs gonk under agents that emit OpenTelemetry traces. Their traces show each call
to gonk as a client span, but gonk sends no spans, so a slow call cannot be split into network,
slot wait and evaluation inside one trace. Today they join gonk's access log to their traces by
hand. They asked for one **door span** per request, joined to an incoming W3C `traceparent`,
with the slot wait, the outcome and the budget as attributes. The access log stays their source
for totals either way.

## What was checked, and what was not

Checked on `main` at `0b760b5`, with the crate versions `Cargo.lock` pins, by reading their
sources in the cargo registry: `ikigai-core` 0.5.8, `ikigai-log` 0.15.1, `ikigai-wire` 0.7.0,
`ikigai-ipc` 0.7.0, `ikigai-quic` 0.7.0, `ikigai-web` 0.7.0 and `ikigai-store` 0.7.2. The
OpenTelemetry crates were read the same way, at the versions in the registry: `opentelemetry`
0.33.1, `opentelemetry_sdk` 0.33.1 and `opentelemetry-semantic-conventions` 0.33.1. None of them
is a dependency of gonk today, and this document adds none.

| Premise in the item | What main and the pinned crates say |
|---|---|
| gonk writes one access line per door request with `dur=`, `wait=`, `outcome=`, `principal=` (`src/access.rs`) | **Holds.** It is written through `ikigai_log::AccessLog` into one hash-chained segment in `gonk/log/`. The sample lines are in the module docs at `src/access.rs:17`. |
| `ikigai-wire`'s `TraceContext.trace_id` is a `u64` "near line 134" | **Holds, at another line.** In 0.7.0 it is `src/lib.rs:263–270`: `trace_id: u64` and `parent_span: Option<u64>`, documented "so a remote kernel can record into the caller's trace". |
| `Kernel::issue_traced` records a per-call tracer with its own span-id space | **Holds.** `TraceEvent::span` is a `u64` "unique within one traced resolution" (`ikigai-core` `src/kernel.rs:183`). It is a counter, not a random id, so it is not unique across traces. |
| The doors never record a cookie, header, token, form body or `content`, and record nothing that identifies an anonymous caller | **Holds.** These are `ikigai-log`'s own rules (`src/access.rs` module docs, "What is never written"). `Caller::Anonymous` carries no data. |
| Evaluation time is available to the door | **Does not hold.** The store emits one trace note, `wait` (`ikigai-store` `src/budget.rs:219`, `WAIT_NOTE`). It has no evaluation-time note. `dur − wait` is not evaluation time, because `dur` also covers rendering and cached reads. See section 4. |

Four more facts shape the design:

- **The cache key holds the capability's scopes and the request's arguments** (see
  `docs/design/shared-answers-by-scope.md`, section 1). So trace context must never ride as a
  scope or as an argument. Either one would split the cache per trace, and with a fresh trace id
  on every call, nothing would ever be served from cache again.
- **`IssueWith.trace = Some(..)` (wire v9) asks the server to return its spans**
  (`Reply::ResolvedTraced`). It is a request to record, not a label. A W3C context therefore
  cannot reuse that field without changing what the call does.
- **gonk refuses a `gonk.` key it does not know** (`src/config.rs:100`: "A key under `gonk.`
  that this server does not know is an error, not a no-op"). `ikigai-log`'s own TOML config is
  `deny_unknown_fields` as well. This matters for downgrades (section 8).
- **An `ikigai-log` reader accepts a column it does not declare.** It parses it as an ordinary
  `key=value` column and, when it transrepts to RDF, writes it under the `logkey:` namespace
  with a `log:undeclaredKey` flag (`ikigai-log` `src/graph.rs:42`). Nothing is dropped or
  guessed. This matters for upgrades (section 8).

Not checked:

- **The cli's handling of `TRACEPARENT`.** The item says ledger #385 is not built.
  `ikigai-cli` is not in this checkout, and the cargo registry holds only its `ikigai-wire`
  crate, which has no W3C type. This design settles ledger #385's 128-bit question as option B
  (section 1).
- **`opentelemetry-otlp`.** It is not in the local registry, so its retry policy, its feature
  names and how its explicit settings rank against `OTEL_EXPORTER_OTLP_*` variables were not
  read. Build step 3 confirms each one, and its tests pin the parts this design relies on
  (section 5).
- **Whether `ikigai-web` runs the kernel issue on the task that ran `CapFn`.** The HTTP plan
  (section 3) needs a seam from the edge to the access line. Which seam is cheapest depends on
  this, and the `ikigai-web` item settles it.
- **The operator's tools.** No collector was run. The OTLP choices below follow the
  OpenTelemetry specification as written, not a measurement.

## 1. The id question

Three options were named in ledger #385, the cli and core item for honoring `TRACEPARENT`. This
design settles ledger #385's 128-bit question as **option B**:

| Option | What it means | Cost | Verdict |
|---|---|---|---|
| A. Widen `trace_id` to 128 bits | `TraceContext.trace_id: u128`, and parent ids to match | An incompatible change to wire v3/v9 layouts for every peer (Rust, ikigai-python, ikigai-ts, ikigai-dotnet, ikigai-clojure). The internal tracer's ids would also have to become random to be W3C ids. | Rejected: a breaking wire change for something only the door's edge needs. |
| **B. Carry the W3C ids alongside the internal ones** | A separate `W3cContext { trace_id: [u8; 16], parent_id: [u8; 8], sampled: bool }` travels beside, never inside, the internal `TraceContext`. The internal `u64` ids keep their meaning. | One new, optional value. On the wire it is an addition, negotiated by version (see below). No existing field changes. | **Recommended.** |
| C. Keep `u64`, never join, record the W3C id as an attribute | The door writes the caller's trace id in its line, and an analyst joins later | No span appears in the operator's trace, which is the whole request. | Rejected as the end state. It is what option B gives a host with export off, and it is useful there. |

Truncation is not an option: a bound refuses and never truncates, and a 64-bit prefix would
silently merge distinct traces.

**What option B means in gonk.** The door parses an incoming context into a `W3cContext`
(section 6). The door span gets a fresh **W3C span id**: 8 bytes from the OS random source,
redrawn if all zero. It is not core's span counter. It is drawn when the line is written, not by
the OpenTelemetry SDK's `IdGenerator`, because the line carries `span=` even when export is off
and in builds without the `otlp` feature (section 5), and the exported span must carry the same
id as the line. The door span's parent is the caller's
`parent_id`, and its trace id is the caller's `trace_id`, copied byte for byte. Core's internal
`TraceEvent` spans are not exported by this design, and their `u64` ids never appear in OTLP.
If they are exported later, each gets its own random W3C span id, kept in a map that lives for
one request. Core's counter is never reused as a W3C id.

**What the cli and core do to match:**

- **The cli** reads the `TRACEPARENT` environment variable, as the OpenTelemetry
  environment-carrier convention and ledger #385 say. It parses the value with the
  same strict parser (section 6) and sends the `W3cContext` with the call. This is a carrier
  for a caller's context, not configuration, so it does not break the no-environment-variables
  rule for configuration (section 5). The cli's own internal trace, `--trace` with its `u64`
  ids, is unchanged.
- **ikigai-wire** gets one backward-compatible addition, not a change. A protocol version
  (v12) appends a call variant that carries `IssueWith` plus `Option<W3cContext>`.
  `Call::for_peer` turns it into today's `IssueWith` for a peer below v12, as it already does
  for v7 and v8 peers. Against an older gonk, the join is lost and the call still succeeds.
  Wire v8 onward already promises this kind of compatibility (`ikigai-wire` `src/lib.rs:38`).
  The `W3cContext` type and its parser live in `ikigai-wire`, so the cli, core and every host
  share one parser.
- **ikigai-core** needs nothing for gonk's door span. Core's `u64` `TraceContext` stays what it
  is. (If core later wants its own spans in OTLP, that is its own item, under the rule above.)

**Our parser, or OpenTelemetry's?** The standard has a Rust implementation:
`opentelemetry_sdk`'s `TraceContextPropagator`, with `opentelemetry`'s `TraceId::from_hex` and
`SpanId::from_hex`. Our rule is not to reimplement a standard, so this was weighed. It loses for
this one job, for three reasons:

| | `TraceContextPropagator` (0.33.1) | A parser in `ikigai-wire` |
|---|---|---|
| Where it must run | Every face that parses or sends a context: the cli, gonk, and the wire mirrors in ikigai-python, ikigai-ts, ikigai-dotnet and ikigai-clojure. A Rust crate serves only the first two. | The same type and rules in each face, pinned by shared vectors (below) |
| Dependencies | `opentelemetry` and `opentelemetry_sdk` in `ikigai-wire`, which every Rust peer and the wasm builds depend on, for a 55-byte parse | None. `ikigai-wire` stays wasm-clean and dependency-light. |
| Strictness | Lenient where section 6 must refuse. It trims whitespace. The ids go through `u128::from_str_radix` and `u64::from_str_radix` with no length check (`opentelemetry` `src/trace_context.rs:122` and `:183`), so a short id such as `00-1-1-01`, or one with a leading `+`, parses. For a version above `00`, it does not check the 55-character shape. It reads `tracestate`, which this design drops. Its `Extractor::get` returns one value, so a repeated header cannot be seen. (Read from `src/propagation/trace_context.rs:63–121`, not run.) | Exactly section 6, and nothing else |

So the parser stays ours, in `ikigai-wire`, and is held to the standard by its test vectors, not
by its code. The W3C vectors (valid, uppercase, short ids, `+` prefix, all-zero ids, version
`ff`, a future version with a suffix, oversize, duplicates) are a **shared fixture file** in
`ikigai-wire`'s `tests/vectors/`. Every face copies the file and pins it under
`just vector-drift`, as faces already do for `ikigai-vocab`'s vectors. Where a value becomes an
OpenTelemetry id (the exporter, section 5), it is converted from the parsed bytes with
`TraceId::from_bytes` and `SpanId::from_bytes`, never parsed a second time.
The hub's lean was "no wire format changes". Option B changes no existing wire format. It adds
one negotiated variant, needed only for the socket and QUIC doors. The HTTP door needs no wire
change at all, which is why the build plan does HTTP first. The other way to avoid the addition
is an inline argument that the door strips before dispatch, which is weighed and rejected in
section 3.

## 2. Where the span is recorded

| Option | One record? | Verdict |
|---|---|---|
| **A. In the shared door line, with OTLP export as a reader of it** | Yes. The line gains `trace=`, `span=` and `parent=` columns (plus `eval=` and `budget=`, section 4). The exporter reads `log:Access` entries as they are appended and turns each into one span. A span holds nothing the line does not. | **Recommended.** |
| B. A direct OTLP exporter in the door, line unchanged | No. The span and the line would be two records of the same request, built from two code paths, and free to disagree on outcome, duration or principal. That is the "second private log" the ecosystem rule forbids. The line could not be joined to the trace either. | Rejected. |

**Why A, against the one-record rule.** The line stays the record of who did what. The span is
a *rendering* of the line into the operator's tracing system, in the same way the Turtle
transreption is a rendering of it into RDF. With export off, the line still carries `trace=`,
so an operator can join at analysis time with nothing exported. That is option C of section 1,
for free.

**How the exporter reads.** It is in-process: `ikigai_log::AccessLog::record` renders the same
`Entry` it just appended into one span and hands it to the OpenTelemetry SDK's bounded batch
processor (section 5). The exporter does not tail or
re-parse the segment file, so a sealed or rotated segment never delays it. Because it lives in
`ikigai-log`, any host writing door lines (the cli's door, a second host using gonk's identity
library) gets the same spans from the same columns.

**What A costs, and the answer to each cost:**

- *No line, no span.* With `destination = "off"`, there are no spans. A sampled-out poll
  (`AccessLog::sampling_polls`) has no line, so it has no span. This is intended: the span is
  a view of the record, and a quiet badge poll is not something the operator asked to see in
  their traces. A poll that fails or runs slow is written, so it is exported.
- *Millisecond times.* The line's `started` has millisecond precision and `dur=` is in
  milliseconds. The span inherits that (start = `started`, end = `started + dur`).
  Sub-millisecond spans show as 0 ms. The line could gain a finer duration column later, and
  the exporter would follow it.

## 3. Which doors, and how each carries context

| Door | How a caller passes context | Notes |
|---|---|---|
| HTTP | The `traceparent` header (and `tracestate`, which is dropped: section 6) | `ikigai-web` already lowercases header names and hands gonk's `CapFn` the whole `HttpRequest` (`ikigai-web` `src/lib.rs:125`). What is missing is a seam that carries the parsed context from the edge to the access line **without putting it in the capability**. Proposed: `ikigai-web` gains an `EdgeConfig::around_fn` that wraps the issue future, so gonk scopes a task-local around it, exactly as `access::tallied` scopes the `wait=` tally (`src/access.rs:661`). |
| QUIC | The wire v12 variant of section 1 | `ikigai-quic` decodes it and hands it to the host in the call's context. It is never stamped as an argument, as `principal` is (`ikigai-quic` `src/lib.rs` near line 121), because an argument is in the request id and so in the cache key. |
| Local socket | The wire v12 variant, through `ikigai-ipc` | The same as QUIC. The cli fills it from `TRACEPARENT`. |

**Rejected: an inline `traceparent=` argument that the door strips before dispatch.** It needs no
wire addition. But it puts a transport concern into the request's data, it depends on every door
and every forward remembering to strip it, and one forgotten strip splits the cache per trace.
That failure is silent: correct answers, no cache hits.

**With no incoming context:**

- **Default: no span.** The line has no `trace=`, and nothing is exported. The operator asked to
  see gonk *inside their traces*. A root span for every browser page view or anonymous read
  would be traffic nobody asked for, sent to a collector.
- **Opt in: new root traces at a ratio**, `gonk.trace.roots` (section 5). Each gets a fresh
  random 16-byte trace id. This is for an operator who wants gonk's own latency in their tracing
  tool even for calls their agents did not instrument.

**An anonymous HTTP caller's `traceparent` is ignored** (recommended; it is a hub choice). A
trace id is chosen by the caller, and browser instrumentation often keeps one trace for a whole
session. Recording it on the line of an anonymous request would give that person a correlator
across requests: an identifier the doors promise not to keep. The operator's agents
authenticate (socket owner, QUIC client certificate, passkey), so honoring context only for
authenticated callers costs them nothing. An anonymous request therefore gets neither a
`trace=` column nor a span, and is never a root at the opt-in ratio either.

## 4. The span

**Name:** `{door} {verb}`, for example `http source`, `quic sink` or `socket meta`. OpenTelemetry
says a span name must be low-cardinality. The resource is an attribute, not part of the name.
For HTTP, the semantic conventions' `{method} {http.route}` would need an HTTP route, which
gonk's kernel-level line does not have (the edge maps a path to an IRI). The door and verb are
the stable pair.

**Kind:** `SERVER`.

**Start and end:** the line's `started` and `started + dur`. `dur` runs from the door's issue to
its answer, so the network part of the caller's client span is what is left outside it.

**Status:** `UNSET` when `outcome=ok`. `ERROR` for an outcome the server caused: core's
`Error::kind` tokens `endpoint`, `timeout`, `unavailable`, `depth-exceeded` and `gave-up`
(`ikigai-core` `src/error.rs:973`). `UNSET` for one the caller caused (`denied`, `refused`,
`not-found`, `unresolved`, `gone`, `invalid-argument`, `missing-argument`, `conflict`,
`unsupported`, `over-budget`, `retry-after`), following OpenTelemetry's rule that a 4xx on a
server span is not an error. A token added to core later maps to `ERROR` until it is
classified, so nothing is hidden by default.

**Attributes**, each the rendering of one line column. The mapping follows **OpenTelemetry
semantic conventions 1.42.0**, the release `opentelemetry-semantic-conventions` 0.33.1 generates
(its `SCHEMA_URL` is `https://opentelemetry.io/schemas/1.42.0`). The exporter sets that schema
URL on its instrumentation scope and takes every name from the crate's constants, never from a
string typed in ikigai code, so a rename shows up as a compile error on the crate upgrade. In
1.42.0, `rpc.system.name`, `rpc.method`, `http.response.body.size` and `enduser.id` are still
experimental (behind the crate's `semconv_experimental` feature). `error.type`,
`network.protocol.name` and `service.*` are stable.

| Attribute | From the line | Semantic convention (1.42.0) |
|---|---|---|
| `rpc.system.name` = `ikigai` | constant | `rpc.system.name` (no registered value; a custom value is allowed). Not `rpc.system`, which 1.42.0 deprecates in its favor. |
| `rpc.method` | `verb` | `rpc.method` |
| `ikigai.door` | `door` (`http`, `socket`, `quic`) | none; for HTTP, `network.protocol.name` = `http` is also set |
| `ikigai.resource` | subject, **folded** (below) | none. Not `url.full` or `url.path`: the subject is an IRI the route resolved to, not the URL that was sent. |
| `ikigai.outcome` | `outcome` | `error.type` is also set, to the same token, when the outcome is not `ok` |
| `ikigai.wait_ms` | `wait` (absent when the line has none) | none; nothing in the conventions covers queueing for an evaluation slot |
| `ikigai.eval_ms` | `eval`, a new column, **only once the store reports it** | none |
| `ikigai.budget_ms` | `budget`, a new column: the SPARQL time budget the request ran under, when one was stamped (`crate::budget`) | none |
| `ikigai.response.bytes` | `bytes` | `http.response.body.size` on the HTTP door only, where it is the body length (not the bytes on the wire, which the door cannot see) |
| `ikigai.cache` | not set by this design | reserved |

**Evaluation time is not invented.** No store note reports it today. The attribute and the
`eval=` column wait for an `ikigai-store` item that adds an `eval` trace note beside `wait`,
summed by `ikigai-log` as `WaitTally` sums `wait`. Until then, the span shows the whole duration
and the wait, and the operator reads "the rest" as evaluation plus rendering. That is honest
about what it does not split.

**Folding the resource, so cardinality stays bounded.** The full subject stays on the line. The
span gets a folded form, with every place where an unbounded value appears replaced by a
placeholder:

- an item number: `urn:iki:ledger:default:item:4820` → `urn:iki:ledger:default:item:{n}`
- a ledger name past the ones configured in `gonk.http.ledger` and the hub's bound ledgers:
  `{ledger}`
- a key, a hash, a session, a content id or any path segment after a browse root's name:
  `{key}`, `{hash}`, `{path}`
- the query (`q=`): never in the span

Folding is a fixed list of IRI shapes (in gonk, beside the routes that mint them), tested by
asserting that every route the door serves folds to a form with no digit run longer than four
and no segment from a request. An IRI that matches no shape folds to its scheme and first
segment (`urn:iki:{rest}`). A new route that forgets to declare its fold is under-described,
never over-counted.

**Never an attribute:**

- anything on `ikigai-log`'s never-written list: a cookie, an `Authorization` header, a session
  or wire token, a form body, the `content` argument, or any argument `is_withheld` names
- the request's arguments (`q=`) in any form
- the principal of an anonymous caller. There is nothing to send, and the span has no
  `enduser.id`.
- an authenticated principal also stays out by default. `enduser.id` is sent only under
  `gonk.trace.principal = true`, because the collector is a third party in the operator's
  stack, outside the log's owner-only `urn:cap:log:read`.
- an address, a port, a user agent or a fingerprint (`client.address`, `user_agent.original`
  and friends are never set)
- the `tracestate` the caller sent (section 6)

**Resource attributes:** `service.name` = `ikigai-gonk` and `service.version` = the binary's
version. `service.instance.id` is not set by default, so no host identifier leaves the machine.
An operator who needs one names it in config.

## 5. Configuration

Off by default. Keys under `gonk.` in the shared `config.toml`, in the line grammar every other
gonk key uses. No environment variables configure it. `OTEL_EXPORTER_OTLP_ENDPOINT` and the other
`OTEL_*` variables are deliberately **not** read: one setting has one spelling.

```toml
# gonk.trace.endpoint = "http://127.0.0.1:4318"  # an OTLP collector; unset (the default), no export
# gonk.trace.protocol = "http/protobuf"          # or "grpc"; http/protobuf is the default
# gonk.trace.roots = 0.0                          # share of context-less authenticated requests
                                                  # that start a new trace (0.0 to 1.0; default 0)
# gonk.trace.principal = false                    # send enduser.id for an authenticated caller
# gonk.trace.queue = 2048                         # spans held for export before new ones are dropped
```

- **Joining in the line is not configured.** When the access log is on, a valid context from an
  authenticated caller is always written as `trace=`/`parent=` (with gonk's `span=`), whether or
  not anything is exported. It costs a few dozen bytes, and it is what makes the log joinable.
  This changes the default record, so it is choice 14.
- **Sampling is parent-based**, and the SDK decides it: `opentelemetry_sdk`'s
  `Sampler::ParentBased` wrapping `Sampler::TraceIdRatioBased(gonk.trace.roots)`. An incoming
  context with `sampled` = 0 is written on the line and not exported. One with `sampled` = 1 is
  exported. A new root is exported as `TraceIdRatioBased` decides: it compares bits of the trace
  id against a threshold set by the ratio (in 0.33.1, the low 63 bits of the id's last 8 bytes
  against `ratio × 2^63`, `src/trace/sampler.rs:400`), so the same trace id always gets the same
  decision.
- **`protocol = "http/protobuf"` by default**, because it needs no gRPC stack and a collector's
  4318 port accepts it. `grpc` is listed because operators ask for it. The build may ship only
  `http/protobuf` at first and refuse `grpc` with a message, per the unknown-value rule.

**Export uses the standard crates; only the rendering is ours.** Build step 3 does not write an
exporter, a queue, a batcher or a retry loop. It uses:

- **`opentelemetry_sdk`**: `BatchSpanProcessor` for the bounded queue and batching, and the
  `ParentBased` and `TraceIdRatioBased` samplers above.
- **`opentelemetry-otlp`**: its `http/protobuf` span exporter, with the timeout and retry it
  provides.
- **`opentelemetry-semantic-conventions`**: every attribute name in section 4.

The ikigai code is two pieces. One is the **entry-to-span rendering**: it builds the SDK's
`SpanData` from an `Entry`, with the trace id, parent id and span id from the line's columns, and
explicit start and end times from `started` and `started + dur`. The other is the **resource
fold** of section 4. The rendering hands the finished `SpanData` to
`BatchSpanProcessor::on_end`. It does not start the span through an SDK `Tracer`, for two
reasons. In 0.33.1, `SpanBuilder` has no field for a span id, so the SDK would draw an id that
differs from the line's `span=`. And a span is built from a record that already exists, so
nothing is timed twice. The sampler is called directly through `ShouldSample::should_sample`
before the rendering, so a span that is not sampled is never built.

**The `OTEL_*` variables cannot leak in.** In 0.33.1, `BatchConfigBuilder::default()` reads the
`OTEL_BSP_*` variables (`src/trace/span_processor.rs:1088`). So the build sets every field
explicitly from gonk's keys or from fixed values. Step 3's tests set each `OTEL_BSP_*` and
`OTEL_EXPORTER_OTLP_*` variable and check that nothing changes.

**When the collector is down, a request never fails or slows:**

- The door's only work is the processor's `on_end`, which is a non-blocking `try_send` into a
  bounded queue of `gonk.trace.queue` spans (`src/trace/span_processor.rs:818`). The processor
  exports on its own thread. When the queue is full, the **new** span is dropped.
- The other settings are the SDK's documented defaults, set explicitly: batches of 512, a
  scheduled delay of 5 s, and an export timeout of 30 s (0.33.1's
  `OTEL_BSP_*_DEFAULT` constants). Retry and backoff are `opentelemetry-otlp`'s. A batch that
  still fails is dropped and counted. Spans are never written to disk: the line is the durable
  record, and a span can be rebuilt from it.
- **Drops are counted and shown, not logged per drop.** In 0.33.1 the processor's own drop count
  is private (`dropped_spans_count`, `src/trace/span_processor.rs:494`). It is reported only
  through the SDK's internal log, on the first drop and at shutdown. So `ikigai-log` counts at
  its two edges. It counts the spans it hands to `on_end`, and it wraps the OTLP exporter in a
  counting `SpanExporter` that sees each batch and whether the batch succeeded. Queue drops are
  the spans handed over that never reached the exporter, less the ones still queued, at most
  `gonk.trace.queue`. Step 3 also drafts an upstream proposal for a public drop counter, for
  the project owner to file; our workers file nothing outside the ikigai-rs organization. The
  subtraction is the design either way. If the owner files the proposal and it is accepted, a
  later item swaps the subtraction for the public counter.
- The Dashboard's System tab (`src/operator.rs`) shows
  `trace export: sent N, dropped M (queue full), failed K (collector unreachable since …)`.
  The first failure after a success writes one line to stderr, and recovery writes one more.
  The access log never gets a line about the exporter, which is not a door request.

## 6. Trust: the incoming `traceparent`

An incoming `traceparent` is data the caller supplied. It can be wrong, hostile or huge.

**Parsing is strict, per W3C Trace Context Level 1, section 3.2:**

- The header (or wire value) is at most **256 bytes**. Anything longer is no context, and the
  rest is not read.
- The version is 2 lowercase hex digits. `ff` is invalid. For `00` the value is exactly 55
  characters: `00-{32 hex}-{16 hex}-{2 hex}`. For a higher version, the first 55 characters
  must have that shape and be followed by nothing or by `-`, as the specification says.
- Hex is **lowercase only**, each field exactly its width (32, 16 and 2 digits), with no sign,
  no surrounding whitespace and no other separator. An all-zero trace id or parent id is invalid. Of the flags, only
  bit 0 (`sampled`) is read. The other bits are ignored, never echoed.
- More than one `traceparent` header is invalid.
- **Any invalid value is treated as no context, never as an error.** The request is served
  exactly as if the header were absent: no `4xx`, no line column, no span. A count of refused
  values appears beside the export counters on the System tab, so a misconfigured client is visible.

**The context influences the trace and nothing else:**

- It never enters the capability, the request, its arguments, the cache key, the store's
  budget, admission, sampling of the access log or any routing decision. It is held in the
  task-local (HTTP) or the call context (wire) and read only by the line writer.
- Its effect on output is bounded and fixed: three columns of fixed length on the line, and one
  span of fixed shape. A caller can make gonk export a span for each authenticated request it
  sends with `sampled` = 1. The queue bound caps that, and a caller who can make requests can
  already make lines.
- gonk does not send it onward. Hub reads to mounted peers (`gonk.mount`) carry no W3C context in
  this design. Propagating it to mounts is a later item, after wire v12 exists.

**`tracestate` is dropped.** It is vendor state of up to 32 entries. gonk does not propagate
context onward, and it is not a vendor that reads any entry. Keeping it would mean storing and
re-emitting arbitrary caller text, up to 512 bytes, on every span, for no reader. W3C allows a
participant that does not propagate to discard it. The span's `trace_state` is empty.

## 7. Cost

**Off (the default):** the same as today. With no `gonk.trace.endpoint`, there is no batch
processor, no exporter thread and no queue. A build without `ikigai-log`'s `otlp` feature has
none of the OpenTelemetry crates linked at all. The HTTP edge's only added work is one header lookup in a vector it already
holds (`HttpRequest::header`), and only when the caller is authenticated. With no
`traceparent`, that is one failed string compare per header. On the wire doors, a pre-v12 call
carries nothing, and a v12 call with `None` costs one byte. The line gains no column when there
is no context. The access-cost example (`examples/access-cost.rs`) measured about 1 µs per line
for the line itself (`src/access.rs`, at `struct Timed`). The item that builds this repeats that
measurement and must show the off case inside its noise.

**On, with context:** parsing a 55-byte value (under a microsecond), 8 random bytes for the span
id, three more columns on the line (about 80 bytes), the sampler's decision, and, for a sampled
span, rendering one `SpanData` (a handful of attributes) and the processor's `try_send`. Encoding
to OTLP protobuf and the network happen on the processor's own thread, off the request path. The item's measurement also reports this case.

**What keeps the off case free:** the exporter exists only when configured, the context is parsed
only when the header or field is present and the caller is authenticated, and no tracer is
installed on any kernel for this. The door span is built from the line, not from a `Tracer`, so
the hub keeps its untraced cached-read path (`src/access.rs`, "One tracer, on each logged DOOR
kernel, never the hub's").

## 8. Upgrade from older versions

What persists:

- **Config lines** `gonk.trace.*` in `config.toml`.
- **New line columns** `trace=`, `span=`, `parent=`, and later `eval=` and `budget=`, in sealed,
  hash-chained segments that outlive the binary.

How older software treats them:

| Reader | Behavior |
|---|---|
| An older gonk, given `gonk.trace.*` keys | **Refuses to start**, naming the key: the existing unknown-key rule (`src/config.rs:100`). This is the rule working as intended, since a silently ignored trace setting would look as if it were in effect. A downgrade means removing the keys first, and the CHANGELOG entry says so. (The alternative, a separate `gonk.trace.toml` an older gonk never reads, is listed as a choice.) |
| An older gonk, reading segments a newer one wrote (`urn:log:<segment>`, `urn:log:verify`) | Parses the new columns as ordinary `key=value` columns. The hash chain covers the line text, so verification is unaffected. A transreption made with an older `ikigai-log` puts them under `logkey:` with `log:undeclaredKey` (never dropped, never guessed). Once the `ikigai-log` release that declares them is in use, they are `log:` properties. |
| An older log reader (`grep`, a script) | Sees three more `key=value` columns at the end of the line. The grammar is unchanged. |
| An older cli (wire < v12) against a newer gonk | Sends no W3C context and gets no join. Nothing else changes. |
| A newer cli against an older gonk | `for_peer` drops the context. The call succeeds, unjoined. |

No stored data is migrated. Nothing about the store, `clients.json` or sessions changes.

## 9. The build plan

In order. A step that needs a crate release before gonk can use it says so.

| # | Repository | Item | Done means | Release first? |
|---|---|---|---|---|
| 1 | ikigai-wire (in ikigai-cli) | `W3cContext` and its strict parser (section 6), with no wire change yet and no new dependency. The parser is ours, not `TraceContextPropagator`, for the reasons in section 1. | The type and `parse`/`format`. The W3C vectors (valid, uppercase, short ids, `+` prefix, whitespace, all-zero ids, version `ff`, future version with suffix, oversize, duplicates) live in a shared fixture file under `tests/vectors/`, which `just vector-drift` pins in every face. The crate still builds for wasm. `cargo test` is green. | **Yes**, an ikigai-wire release |
| 2 | ikigai-log | Declare `trace`, `span`, `parent`, `budget`, `eval` in the vocabulary; `Access::trace(W3cContext, span)`, `Access::budget_ms`, `Access::eval_ms`; a round-trip test that the columns parse and transrept as `log:` properties | An older reader's behavior is unchanged (a test reads a new line with the old parser path); the never-written rules still hold | **Yes**, an ikigai-log release |
| 3 | ikigai-log | An optional `otlp` feature, **native only**: it and its dependencies sit under `cfg(not(target_family = "wasm"))`, so ikigai-log's wasm face is unchanged. It uses `opentelemetry_sdk` (`BatchSpanProcessor`; the `ParentBased` and `TraceIdRatioBased` samplers), `opentelemetry-otlp` (the `http/protobuf` exporter and its retry) and `opentelemetry-semantic-conventions` (attribute names, 1.42.0 or the release the pinned crate generates). The ikigai code is only the entry-to-span rendering (section 4's table, explicit start and end from the line), the resource fold's hook, and the counting exporter wrapper (section 5). The step also **drafts**, in its own pull request description, an upstream proposal for the project owner to file: an issue on the `open-telemetry/opentelemetry-rust` repository asking that `BatchSpanProcessor` expose its dropped-span count publicly (an accessor or an SDK metric, beside the private `dropped_spans_count`), because a host that must show drops today has to subtract at its edges. The step does not file it, and nothing in the step waits on it: the counting wrapper ships whether or not the proposal is filed or accepted. The exporter's socket is ambient network access, so ikigai-log, an adopted connector under the ambient gate, marks it with an `// ambient: net:` exception comment. **API boundary:** gonk reads its own `gonk.trace.*` keys and passes them to ikigai-log as a struct (endpoint, protocol, roots ratio, queue size, principal flag). ikigai-log's `log.toml` and its `deny_unknown_fields` tables are untouched. | Off when not configured (no processor, no thread, no queue); a test with a stopped collector shows no request waits; drops counted; a span's attributes are a subset of its line's columns; setting every `OTEL_BSP_*` and `OTEL_EXPORTER_OTLP_*` variable changes nothing; the wasm build passes with the feature requested | **Yes**, an ikigai-log release |
| 4 | ikigai-web | `EdgeConfig::around_fn`, or the cheapest seam that lets a host scope a per-request value from `HttpRequest` around the issue (and first confirms whether the issue runs on the edge's task) | A test where a host-scoped task-local set from a header is visible to an endpoint, and absent from the cache key | **Yes**, an ikigai-web release |
| 5 | ikigai-gonk | HTTP door: parse `traceparent` for authenticated callers, write `trace=`/`span=`/`parent=` and `budget=`; `gonk.trace.*` keys; the resource fold with its route test; the counters on the Dashboard's System tab | Tests: valid, invalid, anonymous (ignored), cache hit rate unchanged with varying trace ids; `examples/access-cost.rs` re-measured, with off inside the noise | No (it consumes 1 to 4) |
| 6 | ikigai-wire (in ikigai-cli) | Wire v12: the appended call variant carrying `IssueWith` plus `Option<W3cContext>`, and `for_peer` downgrade. The mirrors in every face (ikigai-python, ikigai-ts, ikigai-dotnet, ikigai-clojure) take the `W3cContext` type and the shared vectors from step 1. Each may ship the v12 variant itself later: a face that stays below v12 is downgraded by `for_peer` and loses only the join. | Encoding pinned by a byte test, as `IssueWith`'s is; a v11 peer is never sent it | **Yes**, an ikigai-wire release, then ikigai-ipc and ikigai-quic releases that hand the context to the host |
| 7 | ikigai-cli | Read `TRACEPARENT`, parse with 1, send with 6 | `TRACEPARENT=… iki get …` against gonk writes the caller's trace id on gonk's line | Yes, a cli release, for users |
| 8 | ikigai-gonk | Socket and QUIC doors take the context from 6 | The same tests as 5, per door | No |
| 9 | ikigai-store (optional) | An `eval` trace note beside `wait`; ikigai-log sums it like `WaitTally` | The `eval=` column and `ikigai.eval_ms` appear; until then they are absent, never derived | Yes, ikigai-store, then ikigai-log |

ikigai-core has no step: the door span does not touch core's tracer, and core's `u64` ids stay as
they are.

Steps 1 to 5 deliver the operator's case for HTTP callers. Steps 6 to 8 extend it to the cli and
the wire doors. Step 9 completes the split of "slot wait and evaluation".

## Accessibility

This document changes no output. Step 5 adds export counters to the Dashboard's System
tab (`src/operator.rs`). That item follows [ACCESSIBILITY.md](../../ACCESSIBILITY.md) and carries its own
accessibility table.

## Choices for the hub

Each of these is a decision the owner should confirm or overturn:

1. **The id question: option B**, carrying the W3C 128-bit trace id and 64-bit parent id
   alongside the internal `u64` ids, never truncating and never widening (section 1).
2. **The wire addition for the socket and QUIC doors:** a negotiated v12 call variant. It changes
   no existing format and is dropped for older peers. The alternative is no wire change at all,
   with HTTP only and the cli unjoined. The stripped inline argument is rejected (section 3).
3. **The span is a reader of the door line** (option A of section 2), and the exporter lives in
   `ikigai-log`, not in gonk.
4. **No context means no span by default.** New roots are opt-in by ratio (`gonk.trace.roots`).
5. **An anonymous caller's `traceparent` is ignored entirely**: no column, no span, no root
   (section 3).
6. **`tracestate` is dropped** (section 6).
7. **The authenticated principal is not exported by default** (`gonk.trace.principal = false`).
8. **The span name is `{door} {verb}`, the attributes use the `ikigai.*` namespace** where no
   convention exists, and the resource is folded with the rule of section 4.
9. **Evaluation time waits for a store note** (build step 9), rather than being shown as
   `dur − wait`.
10. **The configuration is keys in `config.toml`**, so an older gonk refuses to start while they
    are present, rather than a separate `gonk.trace.toml` that an older gonk would silently
    ignore (section 8).
11. **`OTEL_*` environment variables are not read.** `TRACEPARENT` is read by the cli only, as a
    carrier for a caller's context, not as configuration.
12. **`http/protobuf` is the first protocol.** `grpc` is refused until it is built.
13. **The build order of section 9**, with HTTP (steps 1 to 5) first.
14. **The default access line gains `trace=`, `span=` and `parent=` columns** whenever an
    authenticated caller sends a valid context, even with export off and with no
    `gonk.trace.*` key set (section 5). This changes the default record: it makes the log
    joinable at analysis time for free, at a few dozen bytes per such line. The alternative is
    to write the columns only when `gonk.trace.endpoint` is set.
15. **Export is built on the OpenTelemetry crates** (`opentelemetry_sdk`, `opentelemetry-otlp`,
    `opentelemetry-semantic-conventions`) in an `ikigai-log` feature that is native only, while
    the `traceparent` parser stays our own in `ikigai-wire`, held to shared W3C vectors
    (sections 1 and 5).
