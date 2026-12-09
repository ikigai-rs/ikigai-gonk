# A per-ledger revision that costs the same at any poll rate

Ledger item `default#4822`, a design spike. This note changes no token, no endpoint and nothing
a write stores. It adds a bench (`benches/ledger_rev.rs`), its results
(`benches/results/ledger_rev-4822.csv`), and the decisions below.

## The claim, and what held

A collaborator measured a busy hub on `ledger-v0.27.2`: 21 ledgers checked every 15 seconds,
with a miss costing about 1.9 s on a ledger of about 4,500 items. The report is in a layer
entry and is not copied here. Their hub's numbers are not reproduced here: this note measures
gonk's own token on this machine.

What held:

- **A miss grows with the ledger.** The first poll after a write re-runs both reads behind the
  token (`count` with `status=all`, and `items` with `-modified`, `limit=1`). That costs 8
  store requests and time roughly in proportion to the ledger's size: about 10 ms at 100 items,
  36 ms at 1,000, 157 ms at 5,000 and 319 ms at 10,000 (table below).
- **A warm poll is cheap**, about 0.04 ms with no store request, whatever the size.

What did not hold, or not here:

- **A miss is per ledger, not per store.** Since ledger #4139, `items` and `count` hang from the
  ledger's own graph thread (`cached_in_ledgers` in `ikigai-ledger` 0.27.2). A write to one
  ledger leaves every other ledger's token warm, with no store request (the last row of the
  table). A page watching 21 ledgers pays one miss per ledger that was WRITTEN, not 21.
- **1.9 s is not a 4,500-item miss on this machine.** The bench's miss at 5,000 items is 157 ms,
  about a twelfth of it. A busier store (concurrent writers, a larger graph in other ledgers, a slower disk)
  could cost more. The gap is not explained here, and the bench is the way to compare.

## 1. Today's token, measured

`cargo bench --bench ledger_rev` (see `benches/README.md`). One persistent `DurableStore` in a
temporary directory per row. Items filed through the hub with `append`, as the CLI files them.
Polls go through the HTTP door kernel over the hub, as a reader holding only `read:{L}`, exactly
as `tests/page_rev_4682.rs` asks. "warm" is 50 polls with no write between them. "cold" is a
write (one `append`) and then one poll, repeated 7 times. Every cold round checks that the
token moved. Store requests are counted from the hub's tracer (`urn:iki:store:*` targets).

Machine: Apple silicon laptop, macOS (Darwin 27.2), `bench` profile (optimized), Rust stable,
run once on 2026-12-09 while nothing else was building.

| endpoint | items per ledger | warm median (max), ms | cold after one write, median (max), ms | store requests, cold |
|---|---:|---:|---:|---:|
| `/l/{L}/rev` | 100 | 0.038 (0.063) | 9.8 (10.0) | 8 |
| `/l/{L}/rev` | 1,000 | 0.036 (0.054) | 35.7 (35.9) | 8 |
| `/l/{L}/rev` | 5,000 | 0.037 (0.076) | 156.8 (158.2) | 8 |
| `/l/{L}/rev` | 10,000 | 0.037 (0.071) | 319.4 (328.2) | 8 |
| `/rev/ledgers`, 20 ledgers, write to one | 200 each | 0.99 (1.06) | 14.8 (14.9) | 8 |
| `/l/{idle L}/rev` after a write to ANOTHER ledger | 200 | | 0.064 (0.067) | 0 |

Warm rows: 50 samples, with 0 store requests in every one. Cold rows: 7 samples. A 4,500-item
miss, interpolated, is about 140 ms here, against the 1.9 s reported.

Reading it:

- Warm `/l/{L}/rev` is two kernel cache hits at every size: flat.
- Cold `/l/{L}/rev` is linear in the ledger's size. `count` over `status=all` and the
  `-modified` ordering both walk every item in the graph. `limit=1` does not make the ordering
  cheap.
- `/rev/ledgers` joins 20 `ledger_rev`s. Warm, it is 40 cache hits. After one write to one
  ledger it pays ONE ledger's miss, because the other 19 stay cached.
- At a 15-second poll, a ledger that takes a write every 15 seconds pays its miss on every
  poll. The cost per check is (number of ledgers written since the last check) × (one miss at
  that ledger's size). The poll rate sets how often that happens, and the write rate caps it.

## 2. The options

### A. A counter in memory per ledger, joined with a process epoch

gonk keeps `HashMap<ledger, u64>` and a process epoch (a random 64-bit number chosen at start).
The token becomes `{epoch}.{counter}`. The counter moves whenever the ledger's own graph thread
is cut. gonk would see that through a root listener on the hub (`Kernel::listen`, as
`mirror::spawn_listener` already does), matching `urn:iki:store:graph-update:{graph}` and the
store-wide `update`/`load` threads (a store-wide cut moves every counter).

- **Cost per poll:** a map lookup under a lock. No store request. Estimated under 0.01 ms (the
  browse token, `browse_rev`, already answers the same way from `watch::Epochs`).
- **Cost per write:** one listener event per cut, and one atomic increment. Nothing stored.
- **Every write?** Yes, for every write that cuts the ledger's graph thread or a store-wide
  thread. That includes comments, labels, links, claims, offers, sweeps and lease renewals:
  every ledger write goes through the store, and the store cuts the thread of the graph it
  wrote. A write that changes nothing the reader sees (a lease renewal) still moves it. Today's
  token only moves when `modified` or the count moves.
- **Only on a write?** Yes, with one exception: a store-wide `update` or `load` (a migration or
  a bulk load) moves EVERY ledger's counter. That is a false "changed" once, which is the
  right side to err on.
- **Across a restart:** yes, as a change. The epoch is new, so every token differs once.
  ⚠ `/rev/feed` does NOT do this today, despite the item's premise. `LayersView::mark` counts
  its epoch from 0 in every process. `FeedsRev` folds in `Arc::as_ptr(&view)`, a heap address,
  which a restart can repeat. That is a gap in `/rev/feed`, and a random epoch at start
  closes it there too.
- **Across a restore from backup:** yes. A restore (`src/backup.rs`, `Restore`) builds a NEW
  store directory, and gonk then starts on it. That is a restart.
- **A second process serving the same store:** no. A counter in one process's memory never
  sees another process's writes. Today that is moot. `DurableStore::open` admits one writer
  process, and a second process opens the store shared and read-only
  (`open_shared_declaring`), so nobody else writes the ledgers. The day two writers exist,
  this option is wrong.
- **What it misses:** a cut gonk's listener does not hear, if the listener falls behind or is
  dropped. The listener must move every counter if it drops events (a lag is "everything
  changed").

### B. A counter stored in the ledger's graph, moved inside every write's own update

A triple `<urn:iki:ledger:{L}> ldg:revision N` that every ledger write increments in the same
SPARQL UPDATE that does the write, as `append` already does for the item number
(`append_update`, "ONE statement, so the number cannot be allocated twice").

- **Write paths that must carry it** (ikigai-ledger 0.27.2): append, comment, label and
  unlabel, link and unlink, claim, release, renew, offer, close and the other transitions,
  sweep, edit, delete and session summaries (these go to the separate session graph, so they
  would need a second triple or would not count). Every one is an UPDATE in ikigai-ledger.
  Writes that bypass the endpoints, and so would NOT move it:
  - a store-level `load` (an import, or `ikigai-gonk`'s migration of browse quads, which
    writes the browse graph and not a ledger, so it does not matter there);
  - a raw `urn:iki:store:update` from an operator holding `store:write`;
  - a restore. It copies the counter as data, so a restored store answers the counter it had
    at the backup. A page that saw a later number sees the number go BACK. That is a change
    to an equality client, but a client comparing `>` would miss it.
- **Cost per write:** one more triple deleted and inserted in a statement the write already
  makes. The `append` path shows this is cheap, but it is not measured here for every path.
- **Cost per poll:** one narrow read of one triple in one graph, cached on that graph's thread.
  Cold, it is a single-triple pattern match, not a listing: estimated well under 1 ms at any
  size. It still pays one store request per written ledger.
- **Every write?** Only every write made through ikigai-ledger, if every write path is changed
  and stays changed. A new write path that forgets the triple is a silent stale token.
- **Across a restart:** it carries the same number, and that is correct, because nothing
  changed.
- **Across a restore:** it can go backward (above).
- **A second process:** yes, because the counter is in the store.

### C. `modified_since` (ledger #4738, ikigai-ledger PR 168, open)

The page asks "items modified since T", where T is the time of its last poll.

- **Cost per poll:** a filtered read. Without an index on `dcterms:modified` it walks the
  ledger like today's `-modified` ordering, so its miss is about the cold row of the table.
  It is cacheable only per distinct T, and T moves on every poll, so every poll is a miss.
  That is WORSE than today at any poll rate, unless the ledger gains a `modified` index.
- **Every write?** The same blind spot as today: a write that does not stamp `modified` (a
  backdated import, ledger #2928) is invisible.
- **Restart, restore, second process:** it reads stored data, so all three are seen, except
  backdated stamps.
- **Promise:** it answers WHAT changed, not WHETHER. It is the right second read after the
  token moves. It is the wrong token.

### D. Push (`docs/design/push-at-the-door.md`)

The door relays hub cuts as server-sent events, and the page stops polling.

- **Cost:** no poll. One stream per page, and one relayed cut per write.
- **Every write?** Every cut of a thread the page's fragment hangs from. That is the same set
  as option A.
- **Restart and restore:** the stream drops, and the page reconnects and redraws. That is
  correct.
- **A second process:** no, for the same reason as A.
- **Promise:** it removes the cost of the question. It is a larger build (a door cache, a cut
  relay, `urn:cap:kernel:listen` on sessions, cacheable Dashboard fragments) and it does not
  serve non-browser pollers (the starter's tools, `default#3200`). Those still need a token.

### The four side by side

| | A. memory counter + epoch | B. stored counter | C. `modified_since` | D. push |
|---|---|---|---|---|
| warm poll | ~0 (map read) | ~0 (cache hit) | miss every poll | no poll |
| cold poll | ~0 | one 1-triple read | ≈ today's cold row | no poll |
| cost per write | an increment | one more triple in the write | none | a relayed event |
| moves on every write | yes (every cut) | only writes through ikigai-ledger | only `modified`-stamping writes | yes (every cut) |
| moves only on a write | yes (and once on a store-wide load) | yes | yes | yes |
| restart | reads as a change | same number (correct) | correct | reconnect |
| restore | reads as a change | may go backward | correct | reconnect |
| second process on the store | no | yes | yes | no |
| persisted change | none | a new triple per ledger | none | none |
| lands in | gonk | ikigai-ledger and gonk | ikigai-ledger and gonk | gonk, ikigai-web, ikigai-ui |

## 3. The token's shape, and who reads it

Today: `{total}.{number}.{modified}`, or `{total}` for an empty ledger. `/rev/ledgers` joins
them as `name=token;…`.

Who reads it, in this repository:

- `web/gonk.js` (the ledger, item, lifecycle, doctor, label-group, `/l` and stalled pages, and
  the Queue badge) compares only for EQUALITY. It stores the first answer, and a different
  answer is news (`if (rev === pageRev) return;`). It parses nothing.
- `tests/page_rev_4682.rs` asserts the `{total}.{number}.` prefix in one test
  (`commented.starts_with("4.1.")`). That is a test of today's shape, and it would change with it.
- The starter's tools and the JSON token of #4738 are not in this repository, and this note did
  not read them. ⚠ If either splits on `.` to read a total or a number, a new shape breaks it.
  Decision 3 asks.

How an old client behaves when the shape changes: an equality client sees one change (the
first poll after the upgrade answers a different string) and redraws once. After that it works
as before. A parsing client reads garbage. To keep a parser working, keep today's three parts
and APPEND the new part (`{total}.{number}.{modified}.{epoch}-{counter}`). That makes the token
no cheaper, though, because the first three parts are the expensive reads. The cheap token has
to drop them. So: drop them, and give any parser the facts it wants in a separate read (the
`count` and `items` it already has).

## 4. Where the code lands

The recommendation, option A, lands in **gonk only**: a listener on the hub, a per-ledger
counter map in `Web`, a random epoch chosen at start, and `ledger_rev` answering
`{epoch}.{counter}`. `/rev/ledgers` and `/rev/stalled` are unchanged in shape, because they
join `ledger_rev`. **Nothing persisted changes**, so no upgrade section is needed for A. A store
written by any older release serves it, because the counter starts at 0 under a fresh epoch on
every start.

If option B is chosen instead, it lands in **ikigai-ledger** (every write path, and a read for
the counter) and in **gonk** (the token reads it), and it changes what a write stores. Then:

### Upgrade from older versions (option B only)

A store written by an older release has no `ldg:revision` triple. The first read answers
"absent". The token must then fall back to today's two reads (or to `0` plus a one-time
marker), and the first write after the upgrade inserts the triple at 1. An older release
writing to an upgraded store (a downgrade) would leave the counter still. Option B requires
every writer to be new, and the store says nothing about which release last wrote it.

## Recommendation

**Option A**, the counter in memory, moved by a root listener on the hub's cuts and joined
with a random process epoch. It makes a warm or a cold poll a map read at every ledger size and
every poll rate. It moves on every write the ledger's caches already hear, and reads a restart
or a restore as a change. It persists nothing and lands in gonk alone. Its one gap, a second
writer process, does not exist today. It also carries over unchanged to push (D), whose relay
listens to the same cuts. The same random epoch should be applied to `/rev/feed`, which
lacks it today.

## Decisions for Brian

1. Adopt option A (an in-memory per-ledger counter moved by hub cuts, with a random process
   epoch) as the next build, yes or no?
2. May the token's shape change to `{epoch}.{counter}`, dropping `{total}.{number}.{modified}`,
   yes or no?
3. Do the starter's tools or #4738's JSON token PARSE the ledger token, or only compare it?
   (If they parse it, answer 2 is "append, don't replace".)
4. Should a lease renewal (a write nobody sees on the page) move the token, as option A would?
   Yes costs one redraw check per renewal, and no needs a filter on what the listener hears.
5. Fix `/rev/feed`'s restart gap (its epoch restarts at 0) in the same build, yes or no?
6. Is the reporter's 1.9 s worth a follow-up with their access log and store size, given that
   this bench measures a 5,000-item miss well below it?
