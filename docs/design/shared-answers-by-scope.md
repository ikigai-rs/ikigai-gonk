# Sharing cached ledger answers between callers who hold the same read scopes

Ledger item `default#4820`. This is a design note with one measuring test and no behavior
change: no cache key, default or endpoint moves. It ends in `## Decisions for Brian`.

## What was checked, and what was not

Checked on `main` at `20db016` with `ikigai-core` 0.5.8 and `ikigai-ledger` 0.27.2 (the
versions `Cargo.lock` pins), by reading their sources in the cargo registry and by running
`tests/shared_listing_4820.rs`.

Not checked:

- **The collaborator's numbers.** "About half of the hub's evaluation time over 41 hours" is
  a measurement on a hub I cannot see, from a layer entry I did not read, on
  `ledger-v0.27.2`. Section 3 measures the mechanism on a scratch hub. It shows that the cost
  is real and linear in readers. It does not show what share of any production hub it is.
- **Core's held spike (`#4733`) and `#566`.** Neither is in this repository, and I did not
  read them. Section 4 describes coalescing from the kernel's code alone.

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
| 1. The door computes the capability | `src/doors.rs`, `http_cap` | `Capability::scoped(http_scopes_for(..))`: the anonymous grant plus the signed-in grant. These are the **scopes**. |
| 2. The door mints the person into it | `src/doors.rs`, `http_cap`: `capability.with_principal(&who)` | One more scope, `urn:cap:principal:<person IRI>` (`PRINCIPAL_SCOPE_PREFIX`). This is **the principal**. It is minted on reads as well as writes. The doc comment above `http_cap` states the cost: "a principal partitions the cache". |
| 3. The door kernel renders the page | `doors::http_kernel`, `NoCache` | Nothing is stored here: the door kernel's own pages never cache. The page issues its reads to the hub under the same capability. |
| 4. The hub forwards | `src/doors.rs`, `Forward::invoke` → `self.hub.issue(request, inv.capability)` (or `issue_traced` when the access log tallies `wait=`) | The caller's capability goes through **unchanged**. The only rewrite is the anonymous SPARQL time budget (`Forward::request`). |
| 5. The hub looks up its cache | core `src/kernel.rs`: `CacheKey::new(id, capability_key(capability)).in_scope(scope.fingerprint())` | `capability` = hash of all scopes **including the principal scope**. `scope` is the chain, `0` in the plain one. |
| 6. The ledger reads below | `ikigai-ledger` issues `urn:iki:store:graph-select` through the kernel under the invocation's capability | The same capability, so the store query is a second entry per principal (and each of the store's own sub-reads is another). |

Two consequences:

- **Two people on one grant share nothing, at any depth.** Everything below step 5 is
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

Debug build (`cargo test`, unoptimized; an optimized run did not finish inside this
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
- **This is one page.** It does not reproduce the collaborator's 41-hour share, which comes
  from their traffic (page mix, poll rates, write rate). It does show the shape they
  report: a second reader on the same grant costs the first reader's recompute again.

## 4. Options

Savings are at N = 5 on the measured listing: 40 hub queries per write today.

**A. Key scope-only answers by the scope set; leave the rest alone.**

- Changes: core gains a way for an endpoint to declare that its answer does not depend on the
  principal (a flag on its description, default **off**). For a declaring endpoint the kernel
  fingerprints the capability **without** its principal scope. Ledger declares it on the
  scope-only reads in section 2. Gonk changes nothing in its key code.
- Risks: a wrong declaration serves one person's bytes to another (R1). A new principal-reading
  code path under a declared endpoint silently breaks it (R4). The principal still travels at
  depth, so a declared endpoint that calls a non-declared one below it stays partitioned
  there: correct, but only partly saved.
- Saves: 40 → 8 queries per write at N = 5 (5×), for the declared reads only.

**B. Compute once per scope set; keep attribution in the access log only.**

- Changes: drop the principal from the capability on reads entirely, so every read keys by
  scopes. Writes keep it.
- Risks: breaks every read that needs the person (claim, a claim's notes, the dispatcher's
  cursor, the passkey session, offers). Each would have to be reissued as a write-shaped or
  principal-carrying call. This is a contract change to the capability model, not an
  optimization.
- Saves: the same 5× as A, plus the same on every other read, at the price of all of the above.
  Not recommended.

**C. Coalesce identical concurrent misses** (core's held spike `#4733`, and `#566`, which I
did not read).

- Changes: a miss in flight is registered under its key; a second identical request waits for it
  instead of computing. Core 0.5.8 has no such table (a search of `kernel.rs` and `cache.rs` for
  single-flight, coalescing and in-flight tracking finds only a test about a cut during an
  in-flight invocation).
- Risks: a waiter inherits the first caller's failure, deadline and cancellation. The key must
  carry the same partition as the cache key, or a coalesced answer crosses scopes.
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

- Changes: nothing in keying. Cut work per write: per-ledger threads for counts (`default#3201`,
  already in flight), or recompute the eight reads cheaper.
- Risks: none to correctness. The cost stays linear in readers.
- Saves: a cheaper miss helps every N, but the factor in N stays. Halving the miss cost at N = 5
  is 40 → 20; A is 40 → 8. They compose.

**Recommendation: A, then C on the shared key, then D if the declarations turn out complete.**
E continues independently.

## 5. The security argument for A

Claim: **no caller receives bytes computed under a grant wider than their own.**

1. The shared key is the sorted scope set minus the principal scope. Two callers get the same
   key only if their remaining scopes are **equal sets**. Today's fingerprint already makes this
   true of the whole set (`capability_key` hashes every scope, length-prefixed, BLAKE3), so a
   narrower grant never collides with a wider one. A removes exactly one element of the set
   and nothing else.
2. An entry is stored only under the capability it was computed under. Under A that capability
   is (scopes, principal P). Another caller Q with the same scopes is served the bytes
   computed for P. The bytes are a function of (request, scopes) **only if the endpoint is
   declared independent of the principal**; the claim stands or falls on that declaration
   (R1).
3. The kernel checks the capability floor before the hit is served. Q's own capability
   must pass the endpoint's declared floor, so Q cannot be served what Q could not have
   asked. This holds today and is unchanged.
4. A principal-reading endpoint is never declared, so it keeps the full capability in its key
   and nothing about it changes.

Residual risks:

- **R1: a wrong declaration.** The only way A leaks. Mitigated by the test below, run over every
  declared endpoint, and by making the default "not declared".
- **R2: the page is not the answer.** A page renders `signed_in`, a name or a refusal from the
  principal. The door's page is `NoCache`, so only the **hub reads below it** are shared. The
  test must also assert that a page composed from shared reads still names the right person.
- **R3: a cached refusal.** A refusal wording chosen by `principal().is_some()` must never be
  stored under a key without the principal. Refusals stay un-declared, or are not stored.
- **R4: drift.** A later change makes a declared endpoint read the principal. The conformance
  suite (`tests/conformance.rs` pins the catalogs) should list the declared endpoints so a
  review sees the set change.

**The test that proves it**: two principals, different scopes, one named ledger, the same
request.

- `reader_a`: scopes read `default` and read `beta`, principal A. `reader_b`: scopes read
  `default` only, principal B.
- Warm the cache as `reader_a` on `urn:iki:ledger:default:items`, then ask the same request as
  `reader_b`. `reader_b` gets a hit or a compute, and in neither case bytes that mention `beta`
  graph rows. Repeat in the other order (narrow first, then wide).
- The same request as a **third** principal C holding exactly `reader_a`'s scopes is a hit
  (the saving) and is byte-equal to A's.
- For each endpoint in section 2's principal table: two principals with the same scopes get
  **different** bytes, and a cache hit never serves one to the other.
- Property form: for every declared endpoint, answer(scopes, P) == answer(scopes, Q) for two
  principals, asserted on the bytes.

`tests/shared_listing_4820.rs` already holds the premise for the listing
(`two_people_on_one_grant_get_the_same_listing_bytes`) and the counts.

## 6. What moves

| change | repository | persisted shape? | public contract? |
|---|---|---|---|
| a "principal-independent" declaration on an endpoint description; the kernel keys by the capability without its principal scope for a declaring endpoint | `ikigai-core` | no: `CacheKey` is `Serialize`, but the cache is in memory and the key's *content* changes, not its shape. Core's own `Capability` shape is unchanged. | **yes, additive**: a new field on the endpoint description (`describe`), visible to `?description` and to any host that lists contracts. Default off, so nothing changes until declared. |
| declare the scope-only reads in section 2 | `ikigai-ledger` | no | the ledger's descriptions gain the flag; behavior of every answer unchanged |
| coalescing of identical in-flight misses, keyed as the cache | `ikigai-core` | no | no |
| tests: two principals, different scopes; conformance entry for the declared set | `ikigai-gonk` (with a copy in ikigai-ledger) | no | no |
| the push design's per-viewer partition becomes per scope set | `ikigai-gonk` | no | `Cut` events' `invalidated` names an entry; shared entries mean one name serves several viewers. Needs its own note |

Gonk's `http_cap` and the README sentence "a principal is part of the cache key at every depth"
change only when A lands: the sentence becomes "…except for answers a ledger declares
independent of who asks".

## Decisions for Brian

1. Is the premise worth acting on without the hub's own numbers? Section 3 shows the mechanism
   (linear in readers); it cannot show the 41-hour share. Ask the collaborator for the access-log
   extract, or proceed on the mechanism alone?
2. Recommended: option A (opt-in declaration, default off). Accept, or prefer D (opt-out
   default) despite the safer-default cost?
3. Option B (drop the principal from every read): reject? I recommend rejecting it.
4. Where does the declaration live: on the endpoint description in `ikigai-core`
   (public contract, additive), or only inside the ledger crate? I recommend core.
5. Which ledger reads may be declared first: `items`, `count`, `counts`, `item:{id}`, `history`,
   `doctor`, `ledgers`, `policy`, `lifecycle`; and `next` only when no offer stands?
   I recommend all but `next` in the first release.
6. Coalescing (`#4733`, `#566`): build it with A, on the shared key, or keep it a separate item?
   I recommend a separate item after A.
7. May the door's page render stay uncached, with its cost left as the floor that
   section 3 shows?
8. Should the README's cache-key sentence change in the same PR as A, and the
   `shared_listing_4820` test gain the two-scope security test first?
