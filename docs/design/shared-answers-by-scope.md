# Sharing cached ledger answers between callers who hold the same read scopes

For ledger #4820. This is a design note with one test file (measurements and premises) and no behavior
change: no cache key, default or endpoint moves. It ends in `## Decisions for Brian`.

## What was checked, and what was not

Checked on `main` at `20db016` with `ikigai-core` 0.5.8 and `ikigai-ledger` 0.27.2 (the
versions `Cargo.lock` pins), by reading their sources in the cargo registry and by running
`tests/shared_listing_4820.rs`.

Not checked:

- **The reporting operator's numbers.** "About half of the hub's evaluation time over 41 hours" is
  a measurement on a hub I cannot see, from an operator's report I did not read, on
  `ledger-v0.27.2`. Section 3 measures the mechanism on a scratch hub. It shows that the cost
  is real and linear in readers. It does not show what share of any production hub it is.
- **Item ledger #566.** Not in this repository and not read. Core's spike for ledger #4733 was read
  in the rework (ikigai-core PR 411, `docs/design/single-flight.md`); section 4 quotes it.

Revised after the first review of PR 492 (2026-12-09): the QUIC door and the rest of the HTTP
scopes (section 1), the per-person workspace scopes (section 2), two wrong security claims and a
stronger test (section 5), core's single-flight findings (option C), listeners (section 6) and
two decisions.

## 1. What is in the key today, and where

A cache key is three numbers (`ikigai-core` 0.5.8 `src/cache.rs`):

```rust
pub struct CacheKey {
    pub request: RequestId,   // content-addressed: target IRI + verb + arguments
    pub capability: u64,      // fingerprint of the capability's scope set
    pub scope: u64,           // fingerprint of the resolution chain; 0 for the plain chain
}
```

The principal is **not a fourth field**. It is one more scope in the capability, and the
capability fingerprint hashes every scope (`src/kernel.rs`, `capability_key`):

```rust
Some(scopes) => {
    crate::hashing::feed_u8(&mut hasher, 1);
    // `scopes` is a `BTreeSet`, so iteration is sorted ⇒ a stable fingerprint
    for scope in scopes {
        crate::hashing::feed_str(&mut hasher, scope);
    }
}
```

So the trace of one `/l/{ledger}` listing is:

| step | where | what it adds to the key |
|---|---|---|
| 1. The door computes the capability | `src/doors.rs`, `http_cap` → `http_scopes_for` | `Capability::scoped(http_scopes_for(..))`. These are the **scopes**, in order: the anonymous grant (loopback only); the door's **public-file reads** (`door.public`, ledger #3202) for loopback or signed-in callers; the session's grant from `http_proven_identity`, which adds the person's **workspace scopes** (`grants::workspace_grants`, writers; the read alone for a downgraded writer who saved) and, without a proof header, **per-person unproven markers** in place of the write scopes; the **foreign-navigation** filter to the read half (`admit::foreign_page_scopes`, ledger #880); the **anonymous SPARQL budget marker** when nobody is signed in (`budget::anonymous_marker`); a **per-session marker** on `/auth/…` paths only (`session_marker`); `PUBLIC_SITE_MARKER` on the public listener's auth paths; and `HTTP_DOOR_MARKER` on every request. |
| 2. The door mints the person into it | `src/doors.rs`, `http_cap`: `capability.with_principal(&who)` | One more scope, `urn:cap:principal:<person IRI>` (`PRINCIPAL_SCOPE_PREFIX`). This is **the principal**. It is minted on reads as well as writes. The doc comment above `http_cap` states the cost: "a principal partitions the cache". |
| 3. The door kernel renders the page | `doors::http_kernel`, `NoCache` | Nothing is stored here: the door kernel's own pages never cache. The page issues its reads to the hub under the same capability. |
| 4. The hub forwards | `src/doors.rs`, `Forward::invoke` → `self.hub.issue(request, inv.capability)` (or `issue_traced` when the access log tallies `wait=`) | The caller's capability goes through **unchanged**. The only rewrite is the anonymous SPARQL time budget (`Forward::request`). |
| 4a. (QUIC only) the transport stamps the caller | `ikigai-quic` 0.7.0 `src/lib.rs` near line 121: "**stamped** as the inline argument [`PRINCIPAL_ARG`] on every request, replacing anything a client sent under that name … it partitions the cache per client at the door". gonk's `Forward::request` (`src/doors.rs` near line 257) removes it only when `self.nobody` (the socket) or for `urn:plan:eval`. | One more **argument**, `principal=<client IRI>`, so the **request id** differs per client, not only the capability. |
| 5. The hub looks up its cache | core `src/kernel.rs`: `CacheKey::new(id, capability_key(capability)).in_scope(scope.fingerprint())` | `capability` = hash of all scopes **including the principal scope**. `scope` is the chain, `0` in the plain one. |
| 6. The ledger reads below | `ikigai-ledger` issues `urn:iki:store:graph-select` through the kernel under the invocation's capability | The same capability, so the store query is a second entry per principal (and each of the store's own sub-reads is another). |

**The QUIC door** (`src/quic.rs`, the minter near line 1168) does the same as steps 1 and 2
with the client's IRI, `urn:iki:host:gonk:client:<fingerprint>`, minted as the principal scope;
and `ikigai-quic` also stamps it as the `principal` argument (step 4a). Core's `Request::id`
(`src/request.rs`, `id_skipping`) hashes **every** argument, so the request half of the key
differs per client as well. `tests/shared_listing_4820.rs`
(`the_quic_principal_argument_splits_the_request_identity`) pins it. Any option that shares
must therefore also do one of: leave `principal` out of a declared read's request identity
(`Request::fingerprint_without(PRINCIPAL_ARG)` exists already), or have `Forward::request`
drop the argument for every hub read as it does for the socket. The second is a gonk-only
change, and the argument's own doc says it is "kept while a host still reads it"; gonk has read
the scope since its 0.1.93 adoption. Note also that the README sentence the item quotes ("a
principal is part of the cache key at every depth", `README.md` line 2962) sits in the section
"From another machine, over QUIC" and describes this stamped argument as much as the scope.

Two consequences:

- **Two people on one grant share nothing, at any depth, on either door.** Everything below step 5 is
  issued under the same capability, so every layer of the answer is partitioned.
- **Nothing in the key says why the principal is there.** Core partitions by the whole
  capability because a hit is served *before* the endpoint runs, so an endpoint that reads
  the principal could otherwise be answered with another person's bytes. The partition is a
  safe default, not a statement that the listing depends on the person.

The golden threads are not partitioned. A write cuts a thread for every key hanging from it,
which is why one write invalidates every reader's copy at once (push design, fifth fact).

## 2. What the principal protects

Which answers' **bytes** depend on `Capability::principal()` or `acts_as`? Found by reading
every use of them in `ikigai-ledger` 0.27.2 and in `src/`. Most uses are on writes, which are
never cached, so they matter to this question only if a read shares their code path.

Reads whose bytes depend on who asks:

| resource | depends on principal? | depends on scopes? | evidence |
|---|---|---|---|
| `urn:iki:ledger:{l}:next` with `waiter=` and a standing offer | **yes**: an item offered to another waiter is left out unless `waiter=` and the capability's principal match the offer | yes | `ikigai-ledger` `endpoints.rs` (`wait::exclude_offered(&mut set, &offers, waiter, inv.capability.principal())`) and `endpoints/wait.rs` `exclude_offered`. Without `waiter=`, or with no standing offer, the principal is not read. |
| `urn:iki:ledger:{l}:claim` take, renew, release, and a waiter's place (`wait.rs`) | **yes**, but these are **writes** (Sink, Delete) and are never cached; listed because they share the principal-reading code and must stay out of any declaration | yes | `endpoints.rs`: `let caller = inv.capability.principal()` in the claim handlers; `endpoints/wait.rs` |
| a claim's notes (`…:note` read side) | **yes**: "only the notes addressed to the CALLER'S claim"; another principal is `Denied` | yes | `endpoints/note.rs`: `if !inv.capability.acts_as(principal)`. This is the "viewer's own channel". |
| the dispatcher's private cursor (`src/dispatch.rs`) | **yes**: a private cursor per principal | yes | `src/dispatch.rs`: `let principal = match inv.capability.principal()`. |
| the passkey door's `session` answer | **yes**: it is this person's and this session's | no | `src/web.rs`, `PasskeyDoor::invoke`. Not a ledger read, and already uncacheable by nature. |
| refusal pages (`Denied`) | **the wording**: "sign in" or "ask for a grant", chosen by `principal().is_some()` | the refusal itself | `src/web.rs` `require_read`, `src/refusal.rs` `kind`, `src/views_page.rs`. A refusal is not an answer to share; see risk R3. |
| layers page greeting | **yes**: `viewer()` names the person | yes | `src/layers_view.rs` `viewer`. |
| the access log, and `principal=` on a write | **yes**, by design | no | `src/access.rs`, `src/mount.rs` (reads record no principal since ledger #4560). Attribution is not a cached byte. |

Reads whose bytes depend **only on the scopes held** (no `principal()` or `acts_as` anywhere
on their path in 0.27.2):

| resource | depends on principal? | depends on scopes? | evidence |
|---|---|---|---|
| `urn:iki:ledger:{l}:items` (the `/l/{ledger}` list) | no | yes: `require_read` checks `cap_read` and the graph read scope | `ikigai-ledger` list handler; no use of `principal` in `endpoints.rs` outside claim, next and write paths. |
| `urn:iki:ledger:{l}:count` | no | yes | same |
| `urn:iki:ledger:{l}:counts` (the chart series) | no | yes | same; `tests/dashboard_2542.rs` shows it hanging on the ledger's graph thread |
| `urn:iki:ledger:{l}:next` without `waiter=` | no, when there is no offer; **yes** when an offer exists, see above | yes | `exclude_offered` returns early with no offers |
| `urn:iki:ledger:{l}:item:{id}` and `:history` | no | yes | no principal use in the read path |
| `urn:iki:ledger:{l}:doctor`, `ledgers`, `policy:{name}`, `lifecycle:{name}` | no | yes | no principal use |
| gonk's `urn:iki:gonk:fragment:items:{l}`, `:facet:ledger:{l}`, `:rev:ledger:{l}`, the dashboard chart and agents fragments | no (their bytes), unless a page chrome names the viewer | yes | `src/web.rs`; the page header's "signed in" state reads `principal().is_some()` and is **page** chrome, not the hub read below it. See R2. |

One table cell is a judgment, not a proof: **named-ledger grants per identity.** A
"per-identity grant on a named ledger" (`grants.json`) changes the **scopes**, not the
principal. Two people with different grants hold different scope sets, so they land in
different keys under every option below. That is the property the security argument
(section 5) rests on, and `tests/shared_listing_4820.rs` does not yet test it (it is the first
test the build item adds).

**The per-person workspace scopes are a false premise for option A as first written.** Every
signed-in writer holds `urn:cap:ui:workspace:read:person:{id}` and
`urn:cap:ui:workspace:write:person:{id}` (`grants::workspace_grants`, added in
`http_proven_identity`), and a request without a proof header holds per-person unproven
markers for them instead. This is not a leak: the keys differ. But it means **two writers on one
grant never hold equal scope sets**, so dropping only the principal scope saves nothing for
them, and the reported case (one person under one passkey on a busy hub) is likely a writer.
The first version of the test missed it because it built capabilities with `grants_for_all`
and never through `http_cap`. `two_writers_on_one_grant_never_hold_equal_scope_sets_even_without_the_principal`
now pins it: through `http_cap`, signed and cookie-only, the two writers' sets differ in those
scopes and nothing else. `two_read_only_people_on_one_grant_hold_equal_scope_sets_without_the_principal`
shows the case A as written does save.

How writers could share (a proposal, section 4 option A2): **`Forward` attenuates the
workspace scopes, and their unproven markers, away on a hub read whose target is not under
`urn:iki:ui:workspace:`**. Why that is safe:

1. It only **narrows** the capability (`Capability::scoped` of a subset). A narrower capability
   can be refused where the wider one passed, never the reverse, so no read gains authority.
2. Nothing outside the workspace store reads those scopes: they name one store's partitions
   (`workspace_store::READ`/`WRITE`), and a ledger, browse or store read requires none of them.
   If one did, attenuating would produce a `Denied`, visible in tests, not a leak.
3. The key stays the **whole remaining scope set**, never a chosen subset. That matters because
   an answer may depend on read scopes beyond its own ledger: ledger JSON's cross-ledger link
   enrichment (`ikigai-ledger` `endpoints/across.rs`) reports what the caller may read on the
   other ledger. Two callers with the same `default` grant but different grants elsewhere must
   stay apart, and only the whole set guarantees that.

The cost: a workspace read nested inside a non-workspace hub read would lose its scope. None
exists today (the workspace store is bound in the page space, not the hub); the test in section
5 should hold that. This was checked at `20db016`; `main` has since added
`src/workspace_page.rs`, so the build should recheck it.

I did not find a "mine" filter in `src/` (a search for `mine` and `"me"` finds none that
reads a capability). If the hub has one, it is not in this tree.

## 3. What it costs

`tests/shared_listing_4820.rs` builds a scratch hub (`compose` over an in-memory
`DurableStore`) with one ledger of 20 items, and the HTTP door's kernel over it. N reader
capabilities hold the **same** grant: `grants_for_all(["default"], Authority::Read)`. Under
"today" each also names a different person through `Capability::with_principal`. Under
"scopes only" none names anyone, which is exactly what sharing by scope set would key as.

Each round, a root writer appends one item, then every reader loads `/l/default` through
`Kernel::issue_traced` on the door kernel, with a tracer on the hub counting the invocations
it computed rather than served (`TraceEvent::cache_hit == false`). The first load of each
reader warms; the table is the mean of 10 write rounds. Run:

```
cargo test --test shared_listing_4820 -- --nocapture --test-threads=1
```

Debug build (`cargo test`, unoptimized, on an Apple-silicon (arm64) macOS laptop-class machine; an optimized run did not finish inside this
spike's time limit, so **read the milliseconds as relative, not absolute**; the counts are
build-independent):

| N | key | hub queries / write | hub evaluations computed / write | load ms / write (wall, whole page) |
|---|---|---|---|---|
| 1 | principal in key (today) | 8.0 | 14.8 | 223.9 |
| 1 | scopes only | 8.0 | 14.8 | 225.2 |
| 2 | principal in key (today) | 16.0 | 29.6 | 453.7 |
| 2 | scopes only | 8.0 | 14.8 | 255.5 |
| 5 | principal in key (today) | 40.0 | 74.0 | 1,174.1 |
| 5 | scopes only | 8.0 | 14.8 | 344.7 |
| 10 | principal in key (today) | 80.0 | 148.0 | 2,428.0 |
| 10 | scopes only | 8.0 | 14.8 | 493.3 |

Rows are the mean of 10 write rounds on one run; the milliseconds include noise the counts
do not.

Reading it:

- **Linear in readers, exactly.** Eight store queries per reader per write: the listing is
  eight distinct reads at the hub, and all eight are recomputed once per person. N = 5 is 40
  queries for one change of one ledger.
- **With the principal out of the key, the hub's cost is flat.** The same readers cost eight
  queries per write whatever N is. The wall time still rises with N because the **door's
  page render never caches** (`NoCache`): each reader's page is composed again from the
  shared hub answers. That floor is not what this note moves.
- **This is one page.** It does not reproduce the reporting operator's 41-hour share, which comes
  from their traffic (page mix, poll rates, write rate). It does show the shape they
  report: a second reader on the same grant costs the first reader's recompute again.

## 4. Options

Savings are at N = 5 on the measured listing: 40 hub queries per write today.

**A. Key scope-only answers by the scope set; leave the rest alone.**

- Changes: core gains a way for an endpoint to declare that its answer does not depend on the
  principal (a flag on its description, default **off**). For a declaring endpoint the kernel
  fingerprints the capability **without** its principal scope. Ledger declares it on the
  scope-only reads in section 2. Gonk changes nothing in its key code.
- It must also, for the QUIC door, leave the stamped `principal` argument out of a declared
  read's identity, or have `Forward` drop it on hub reads (section 1). Without that, two QUIC
  clients on one grant still share nothing.
- Risks: a wrong declaration serves one person's bytes to another (R1). A new principal-reading
  code path under a declared endpoint silently breaks it (R4). **A declared answer that
  contains a sub-answer reading the principal leaks it** (R5): the top answer's bytes include
  the sub-answer's, and a hit on the top answer is served without running anything below.
  So a declaration must hold for **everything below it**, or be enforced (section 5).
- Saves: 40 → 8 queries per write at N = 5 (5×), for the declared reads and **read-only**
  callers only. For writers it saves nothing as written (section 2).

**A2. A, plus `Forward` attenuating the workspace scopes away on non-workspace hub reads.**

- Changes: gonk only, on top of A: section 2's attenuation.
- Risks: a nested workspace read would lose its scope (none exists).
- Saves: the same 5× for writers on one grant as for readers.

**B. Compute once per scope set; keep attribution in the access log only.**

- Changes: drop the principal from the capability on reads entirely, so every read keys by
  scopes. Writes keep it.
- Risks: breaks every read that needs the person (claim, a claim's notes, the dispatcher's
  cursor, the passkey session, offers). Each would have to be reissued as a write-shaped or
  principal-carrying call. This is a contract change to the capability model, not an
  optimization.
- Saves: the same 5× as A, plus the same on every other read, at the price of all of the above.
  Not recommended.

**C. Coalesce identical concurrent misses** (core's held spike for ledger #4733, ikigai-core
PR 411, open; and ledger #566, not read).

- What PR 411 found: a prototype behind `Kernel::with_single_flight` (off by default, about 100
  lines) keys flights by (cache key, depth). A follower waits for the leader and then **looks
  the cache up again as an ordinary request**, so it is served only what the cache kept, and
  "an error is shared only if it would have been cached" holds by construction. A cut during the
  flight makes waiters miss and evaluate afresh; cancel and panic release waiters (tested).
  **"Different grants: different key, never coalesced. Tested."** Measured: N identical misses
  become one evaluation; behind a 2-slot store cap, six go from 213/321 ms (p50/p99) to 107 ms.
  The cost: a waiter on an answer that is never stored waits for the leader, then evaluates,
  about 2× its latency; and a waiter's own deadline is not honored yet. PR 411 recommends not
  making it a default until an access log shows bursts of identical misses on one grant.
- Changes: core's prototype, made shippable (bounded wait).
- Risks: as PR 411 lists. Since a follower is served by a cache lookup under its own key, it
  can never receive more than the cache would give it, so C inherits A's partition exactly.
- Saves: **only requests that overlap in time.** With a shared key (A), two people who open the
  page in the same second share one computation, and the later ones are hits anyway. Without a
  shared key, coalescing saves nothing for N distinct principals: their keys differ, so each
  one is a separate miss. It is worth doing for hot single-caller keys (one person's tabs) and
  as a complement to A, not as an alternative.

**D. Partition sharing, as the push design frames it** (`push-at-the-door.md`, open question
1: "viewers with identical scopes share a partition, with the principal kept out of the cache
key").

- Changes: the kernel keys by scope set for every read, with endpoints that read the principal
  opting **out**. It is A with the default flipped.
- Risks: the default is unsafe: a new endpoint that reads the principal is wrong until someone
  remembers to opt it out. It also changes what a cut event may name: the push design's
  per-viewer partition becomes per scope set.
- Saves: the same as A for the listing, plus every read nobody has declared yet. Worth
  revisiting only after A has run for a while and the declarations are complete.

**E. Leave it; lower the cost of a miss.**

- Changes: nothing in keying. Cut work per write: per-ledger threads for counts (ledger #3201,
  already in flight), or recompute the eight reads cheaper.
- Risks: none to correctness. The cost stays linear in readers.
- Saves: a cheaper miss helps every N, but the factor in N stays. Halving the miss cost at N = 5
  is 40 → 20; A is 40 → 8. They compose.

**Recommendation: A with the QUIC argument handled, plus A2 for writers, with declarations
enforced by attenuation (section 5); then C on the shared key; then D if the declarations turn
out complete.**
E continues independently.

## 5. The security argument for A

Claim: **no caller receives bytes computed under a grant wider than their own.**

1. The shared key is the sorted scope set minus the principal scope (and, under A2, minus the
   workspace scopes on non-workspace hub reads, which `Forward` removes from the capability
   itself, not only from the key). Two callers get the same key only if their remaining scopes
   are **equal sets**. `capability_key` hashes every scope, length-prefixed, BLAKE3, so a
   collision between a narrower grant and a wider one is negligible (the key is a 64-bit
   truncation of the BLAKE3 hash), not impossible.
2. An entry is stored only under the capability it was computed under. Under A that is
   (scopes, principal P). Another caller Q with the same scopes is served the bytes computed for
   P. They are a function of (request, scopes) **only if nothing that produced them read the
   principal**: not the declared endpoint, and not anything below it.
3. **Equality of the whole key is the only guard on a hit.** The first version of this note said
   the floor check stops Q being served what Q could not have asked. That overstates it. Ledger
   reads declare only the family `urn:cap:ledger:read:*` as their floor (`ikigai-ledger`
   `endpoints.rs`, `CAP_READ`); the exact per-ledger check runs **inside** `invoke`, which a
   hit skips. So a key that dropped one scope too many would serve a caller with no grant on
   that ledger. That is why the key must be the whole remaining set, never a chosen subset.
4. A principal-reading endpoint is never declared, so it keeps the full capability in its key.
5. **A declaration must hold for everything below it.** The first version said a declared
   endpoint over a non-declared one is "correct, but only partly saved". That is wrong: if the
   declared answer's bytes include a sub-answer that reads the principal, sharing the top answer
   leaks the sub-answer. Two ways to make it hold:
   - **Rule**: declare only endpoints whose whole sub-request tree is declared, and check it in
     a conformance test. Cheap; it relies on every future sub-request being declared too.
   - **Enforce** (recommended): invoke a declared endpoint under the capability **with the
     principal attenuated away** (and, on QUIC, with the `principal` argument removed). Then
     nothing below can read who asked, because it is not there, and the shared bytes are by
     construction those of "nobody with these scopes". This is exactly the variant section 3
     measured ("scopes only"). What it breaks: any sub-request below a declared read that needs
     the person gets `None` from `principal()` and an `acts_as` check fails, which surfaces as a
     visible refusal or a principal-free answer, not a leak. Today none of section 2's
     scope-only reads has such a sub-request. A write below a read would lose its author; reads
     do not write today (a script read that sinks is not a ledger read and is not declared).

Residual risks:

- **R1: a wrong declaration.** Under "enforce", a wrong declaration gives a principal-free answer,
  not another person's bytes. Under "rule", it leaks.
- **R2: the page is not the answer.** A page renders `signed_in`, a name or a refusal from the
  principal. The door's page is `NoCache`, so only the hub reads below it are shared.
- **R3: a cached refusal.** A refusal wording chosen by `principal().is_some()` must never be
  stored under a key without the principal. Refusals stay undeclared, or are not stored.
- **R4: drift.** The conformance suite should list the declared endpoints.
- **R5: nested principal reads.** Point 5 above.
- **R6: timing.** A hit is served in about a microsecond, a miss in milliseconds (PR 411: a hit
  about 700 ns, a miss about 114 µs on an instant endpoint; the listing is tens of ms). Under A,
  Q can tell whether **someone with exactly Q's scopes** read this request since the last cut.
  Q learns nothing about principals on other scope sets (different key, so their reads never warm
  Q's entry). On a shared grant this is a real, small signal: "someone on my grant looked at
  ledger L's listing in the last few seconds". Today the same signal exists between two tabs of
  one person only. If that matters for a grant, it must not be shared (decision 10).

**The tests that would prove it** (the build item's, not this spike's; the first three premises
are already in `tests/shared_listing_4820.rs`):

- **Different scopes, same request.** `reader_a`: read `default` and `beta`, principal A;
  `reader_b`: read `default` only, principal B. Warm as A, ask as B, and the other way round:
  B never sees `beta` rows (from cross-ledger enrichment too). A third principal C with A's
  exact scopes is a hit, byte-equal to A's.
- **Two writers and two read-only people through `http_cap`**, never `grants_for_all`: the
  read-only pair shares; the writer pair shares only under A2; a writer and a reader never
  share; a writer's workspace read still works after A2.
- **A QUIC pair**: two client certificates on one grant, through `quic::dispatch` and gonk's
  minter, ask the same listing; one evaluation, byte-equal answers, and each access-log line
  still names its own client.
- **A declared endpoint over a sub-request that reads the principal**: a test endpoint declared
  principal-independent that issues a child which returns `principal()`. Under "enforce" both
  callers get the principal-free answer; under "rule" the conformance check refuses the
  declaration. The test fails if P's name ever reaches Q.
- **A listener under each principal** (`Kernel::listen`): A and B on one grant each register;
  a write cuts the shared entry; both hear it (section 6), and neither hears a cut of an entry
  only the other's scope set holds.
- **Each principal-reading endpoint** in section 2's first table: same scopes, different bytes,
  never served across.

## 6. What moves

| change | repository | persisted shape? | public contract? |
|---|---|---|---|
| a "principal-independent" declaration on an endpoint description; the kernel keys a declaring endpoint by the capability without its principal scope and **invokes it with the principal attenuated away** | `ikigai-core` | no: the cache is in memory; the key's content changes, not its shape | **yes, additive**: a new field on the endpoint description (`describe`). Default off. |
| leave `principal` out of a declared read's request identity (`fingerprint_without`), if gonk does not drop it | `ikigai-core` | no | no |
| `Kernel::listen` keys `Hearing::OwnReads` by `capability_key(capability)` (`kernel.rs` near line 6106). A key without the principal changes which listeners hear a cut: a listener registered under (scopes, P) is in P's partition today and would not hear the shared entry's cut unless `OwnReads` uses the same principal-free fingerprint for declared entries. Which listeners and push relays hear a cut moves with the key. | `ikigai-core` | no | behavior of `listen`, which hosts rely on; needs its own test |
| coalescing of identical in-flight misses (PR 411's prototype, with a bounded wait) | `ikigai-core` | no | no |
| declare the scope-only reads in section 2 | `ikigai-ledger` | no | the descriptions gain the flag |
| `Forward::request` drops `principal` on hub reads; `Forward` attenuates the workspace scopes on non-workspace hub reads (A2) | `ikigai-gonk` | no | no; the README sentence changes |
| the tests in section 5; a conformance entry for the declared set | `ikigai-gonk` (copy in ikigai-ledger) | no | no |
| the push design's per-viewer partition becomes per scope set | `ikigai-gonk` | no | `Cut` events' `invalidated` names an entry several viewers share. Needs its own note |

Gonk's `http_cap` does not change. The README sentence in the QUIC section changes only when A
lands: "…except for answers a ledger declares independent of who asks".

## Decisions for Brian

1. Is the premise worth acting on without the hub's own numbers? Section 3 shows the mechanism
   (linear in readers); it cannot show the 41-hour share. Ask the reporting operator for the access-log
   extract, or proceed on the mechanism alone?
2. Recommended: option A (opt-in declaration, default off). Accept, or prefer D (opt-out)?
3. Option B (drop the principal from every read): reject? I recommend rejecting it.
4. Where does the declaration live: on the endpoint description in `ikigai-core` (public,
   additive), or only inside the ledger crate? I recommend core.
5. Which ledger reads may be declared first: `items`, `count`, `counts`, `item:{id}`, `history`,
   `doctor`, `ledgers`, `policy`, `lifecycle`; `next` only when no offer stands? I recommend all
   but `next`.
6. Coalescing (ledger #4733, ledger #566): build it with A, or keep it separate? I recommend
   separate, after A, as PR 411 itself recommends waiting for burst data.
7. May the door's page render stay uncached, its cost the floor section 3 shows?
8. Should the README's cache-key sentence change in the same PR as A, with section 5's tests
   landing first?
9. **The QUIC `principal` argument**: drop it in gonk's `Forward::request` on hub reads (gonk
   only; gonk reads the scope), or have core leave it out of a declared read's identity? I
   recommend dropping it in `Forward`.
10. **Workspace scopes**: let writers on one grant share (A2: `Forward` attenuates the workspace
    scopes on non-workspace hub reads), or share only between read-only people? I recommend A2,
    with the timing signal (R6) accepted for a shared grant.
11. Declarations: enforce by invoking with the principal attenuated away, or rely on a
    conformance rule over the whole sub-request tree? I recommend enforce.
