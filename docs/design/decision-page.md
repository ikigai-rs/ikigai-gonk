# One page of everything waiting for your decision

Design spike (ledger #5257), from the T3 Code research (ledger #5244,
[`docs/research/t3-code-2026-12.md`](../research/t3-code-2026-12.md), idea 2). It proposes one
page, `/decision`.

**Status.** Accepted by Brian on 2026-12-26, with two corrections that this document now states
where they apply: (1) a question waits for a role, never a named person; (2) the page shows two
groups, "Needs a person" and then "Waiting for review". Build step 1 (ledger #5268) is built:
`/decision` and `urn:iki:gonk:decision`, with the hand-back and `needs-person` parts, in
`src/decision.rs`. Build step 2 (ledger #5269) is built: the Queue row and part,
`/decision/rows`, `/rev/decision` and the scroll hold in `web/gonk.js`. Question rows are a later
step.

The page lists what waits for the signed-in
reader's decision across every ledger they may read and the review Queue, most urgent first. It
links each row to the page where that decision is already made, and it adds no way to approve
anything.

## How this was read

- **gonk** was read at `main` = `bffcf11`. The item's claims were read at `940b904`. Between the
  two, only three design or research documents were added and three clippy lines changed
  (`git diff --stat 940b904 bffcf11`), so every claim below holds at both. Crates are as
  `Cargo.lock` pins them: ikigai-ledger 0.28.1 and ikigai-browse 0.25.2.
- **Ledger #5246** (the "asks a person" state) and **ledger #5250** (the inbox sketch) were
  **not read**. This spike has no access to the hub's ledger, so it uses only what #5257's body
  says about them. Section 7 and the decisions say where that matters.
- **Measured:** the reads the page would make, over 20 ledgers of 250 and of 2,500 items each
  (section 5). The program is in the pull request. Everything else here comes from reading the
  source. The build items (section 12) are where each claim gets a test.

## 1. Resource map

The page holds **no state of its own**. Every row is composed on each request, from names that
exist today, under the reader's own capability. The reader comes from the capability's
authenticated principal, as with the dispatcher view (README "The dispatcher can read changes
since its last acknowledged look"). No argument and no cookie names a person.

### Proposed names (all composed)

| Name | Door | Holds state? | How it is made |
|---|---|---|---|
| `urn:iki:gonk:page:decision` at `/decision` | HTTP | No | The page: the frame, a summary sentence, a sentence that says how rows are ordered, what was read, a section for each part that could not be read, and the rows. It is complete HTML with scripts off. |
| `urn:iki:gonk:fragment:decision` at `/decision/rows` | HTTP | No | The same body without the frame. This is what `web/gonk.js` swaps on a live update, as `/l/{L}/items` does for a ledger page. |
| `urn:iki:gonk:fragment:rev:decision` at `/rev/decision` | HTTP | No | The page's change token: each readable ledger's `/l/{L}/rev` token (an in-memory counter, ledger #5080) joined with the Queue badge's validator. It has the same shape as `/rev/ledgers` and asks the store nothing. |
| `urn:iki:gonk:decision` | HTTP (`/decision?as=application/json`, and the IRI in the HTTP door's kernel) as built in step 1; socket and QUIC later | No | The same rows and parts as data: `{schema, as_of, label, summary, ledgers, parts[], rows[]}`. It exists for a later notifier (section 8), and the page renders from the same function. |
| `urn:iki:gonk:decision:part:ledger:{ledger}` | (internal) | No | One ledger's rows and that ledger's outcome (`read`, or `not read` with a sentence). It is a function, not a route. It is named here so a test can address one part. |
| `urn:iki:gonk:decision:part:source:queue` | (internal) | No | The Queue's summary row and its outcome (`read`, `counting`, or `not read`). |

A row has no IRI. Its key is derived as `{kind}` + the item IRI (or `queue`) + the time it
began waiting. That is enough for a notifier to tell a new row from one it has seen, without
gonk keeping any record of what anyone saw.

### Existing names it reads (each under the reader's capability)

| Name | Holds state? | Used for |
|---|---|---|
| `readable_ledgers` (`src/web.rs:724`), from the configured ledgers and `require_read` | No (composed from config and the grant) | The set of ledgers. A ledger outside the grant is never named, and it is left out of every count. |
| `urn:iki:ledger:{ledger}:next excluded=all limit=1` | No (composed from the ledger graph) | Items **awaiting the dispatcher**: the exclusion reason `awaiting-dispatcher` (ikigai-ledger `select.rs:621-627`). It also gives **what blocks what**: every `Blocked` / `BlockedAcross` exclusion lists its open blockers by number (`select.rs:187-198`). |
| `urn:iki:ledger:{ledger}:items labels=needs-person omit=body comments=none limit=0` | No | Items labeled **`needs-person`** (the label is configurable, decision D3). |
| The item's graph face, `ledger:awaitingAt` | **Yes, in the ledger** (existing) | When a hand-back started waiting (`vocabulary.ttl:707-711`). The JSON face does not carry it (`json.rs:384-390` has `awaiting` only), so the page reads it from the ledger's graph: as built, one `urn:sparql:select` per ledger under the reader's read grant on that graph, for every item with an `awaiting` value. |
| `urn:iki:gonk:fragment:queue-depth` (`/queue/depth`), the Queue badge's counts | No (it caches the browse findings listing per root, keyed by root epochs) | The Queue's one summary row: the pending serious findings and their severities. |
| The grant's scopes: `urn:cap:ledger:close:{ledger}`, `urn:cap:ledger:write:{ledger}`, `urn:cap:annotate` | Yes, in `grants.json` (existing) | Whether a waiting thing is the reader's to decide (section 2). |

**What must be held, and why: nothing new for the first build.** One later addition holds
state, and it belongs in the ledger, not on this page: the time a label was added (decision
D5). No person is ever stored as the value of `ledger:awaiting` (correction 1). The page caches nothing itself. The kernel already caches each read per
principal (README "a principal is part of the cache key at every depth"), and a repeat read of
an unchanged ledger costs about 0.2 ms for all 20 ledgers (section 5).

## 2. What counts as waiting for a person

A decision waits for a **role** (a grant), never a named person (correction 1). Every source
below names a role. So the page shows what the reader **may** decide, and words each row that
way. It never claims a decision is the reader's alone.

**One grant rule for every item row, as built.** A row is shown when the reader holds
`urn:cap:ledger:close:{L}` or `urn:cap:ledger:write:{L}` (which covers close). That holds for a
hand-back, a `needs-person` item and, later, a question. A `needs-person` item is labeled once it
is reviewed and only a person's word is missing, and that word is a close.

| Source (exists today?) | How it is read | Waiting for **me** | Waiting for **someone** | What is missing |
|---|---|---|---|---|
| **A hand-back awaiting its dispatcher** (yes: `ledger:awaiting` = `urn:iki:ledger:awaiting:dispatcher`, set by `comment handback=true`) | `next excluded=all`, reason `awaiting-dispatcher` | The reader holds `urn:cap:ledger:close:{L}` (or `write:{L}`, which covers it). The dispatcher is "whoever holds close" (ikigai-ledger `lib.rs:101-104`). The row says "You may decide: you can close items in {L}." | Readers who may read L but not close in it. Their rows are **not shown** (decision D2). | Nothing records who dispatched an item. When several people hold close on L, each sees the row. That is intended: the hand-back waits for the role, and anyone holding it may decide (correction 1). |
| **The label `needs-person`** (in use, but not a documented convention: it appears as the example `gonk.ledger.lapse.label = "default needs-person"`, `src/lapse.rs:44-49`, and in tests) | `items labels=needs-person status=open` | The reader holds `urn:cap:ledger:close:{L}` or `write:{L}`, the hand-back's rule. The row says "You may decide: you can close items in {L}." | Readers without close or write on L. Not shown (D2). | A label cannot name a person. Gonk also does not record when a label was added, so the row says "filed {date}" rather than "waiting since" (D5). A lapse sweep configured with this label also puts lapsed claims here, which is intended: a person must look. |
| **An unanswered Queue entry** (yes: a finding in `state=pending`, `urn:repo:{repo}:findings`) | The Queue badge's counts, as **one** summary row that links to `/queue` | The reader holds `urn:cap:browse:read:*` and `urn:cap:annotate`, the grant the Queue's publish needs (`src/queue.rs:28-31`). | Readers who may read the Queue but not decide in it. The row is shown without a call to act: "12 findings wait; deciding needs the annotate grant." (D2) | No reviewer is assigned to a finding. The Queue is per root and per grant, never per person (`src/queue.rs`). |
| **A question an agent asked** (no: proposed by ledger #5246, not read here) | Not yet | The question waits for a role, never a named person (correction 1): anyone with a principal and `close:{L}` or `write:{L}` may answer it, the same rule as a hand-back row. | Readers without close or write on L. Not shown (D2). | The page needs from #5246: when it was asked, which item it blocks, and where to answer. There is no `awaiting_principal`: the question names no addressee. |

Not counted as waiting for a person: a claimed item (a worker holds it), a deferred item, an
item blocked only by other items, a stalled claim (the Dashboard's Stalled tab, unless the lapse
label puts it here), and an inquiry (`/inquiry/view/name/pending` belongs to one configured
owner, `src/inquiry.rs`; decision D7).

## 3. Order

**Two groups, in this order** (correction 2). First "Needs a person": questions, then items
labeled `needs-person`. Then "Waiting for review": hand-backs. Each group has its own heading,
and an empty group is left out when the other has rows. An item that is both labeled and handed
back is listed once, in the first group. Why: on the hub's own ledger the page would show 47
hand-backs and one `needs-person` item, and one ranked list would bury the one under the 47.

Inside each group, rows are ranked by three facts each item already states, in this order:

1. **Blocks open work:** more first. For a hand-back or a `needs-person` item, this is the
   number of this ledger's open items that list it as a blocker, counted from the same
   `next excluded=all` read (`Blocked(Vec<i64>)` and `BlockedAcross.here`). For a question
   (after #5246), the claimed item it holds up counts as 1.
2. **Priority:** 0 first, then 1 to 4, and unset after 4. Unset is not 4 (`json.rs:335`).
3. **Waited longest:** oldest first. For a hand-back this is `ledger:awaitingAt`. For a label it
   is the filing date, until D5 adds a label time. For the Queue row it is the oldest pending
   finding.

Ties are broken by ledger name, then item number, so the order is stable between polls.

The Queue's summary row has no priority of its own. It ranks as priority 0 while a critical
finding is pending, 1 while a major one is, and 2 otherwise (decision D4).

**Why the first row is first, in words, on the page.** A sentence under the heading says the
rule: "Most urgent first: what blocks other open work, then priority, then the earliest date."
Each row then ends with a line that says why it is where it is, built from the fact that decided
its place:

- "First because it blocks 3 open items."
- "Priority 0, filed before the oldest Queue finding."
- "No priority set; ranked by how long it has waited."

**What it does not rank by:** who is waiting or who decides. No figure about how fast anyone
decides appears anywhere: no median time to decide, no per-person count, no streak. "Waiting
since" is a fact about the item, and it is shown as a date and a duration only.

**A known undercount, until build item 3.** `next` gives an item one exclusion reason. A claimed
item that is also blocked shows as `Claimed`, so its blocker is not counted. Build item 3 adds a
blocking count to ledger rows, which removes this.

## 4. Many ledgers

- The page's set of ledgers is `readable_ledgers(web, capability)`, the same set the header's
  ledger menu and the Dashboard use. Every read is issued under the reader's own capability, and
  a ledger the grant cannot read is never asked for.
- **No trace of an unreadable ledger.** It is not named, not counted ("Read: the 20 ledgers you
  may read" counts readable ones only) and not reported as a failed part. A ledger the grant can
  read but whose store read fails **is** a failed part, by name (section 6). That reveals
  nothing, because the reader may read it.
- The frame's own notice ("Some sections are hidden: your grant does not include them.",
  `src/web.rs:1040`) is generic and names nothing. It stays as it is.
- The page never takes a `ledgers=` or `projects=` argument. A union page names the ledgers it
  left out ("Left out, because this grant cannot read …", `src/web.rs:2749-2876`). That is right
  when the reader typed the names, and wrong for a page every person shares (section 7).
- **One known trap.** `urn:iki:ledger:ledgers` fails as a whole when a ledger is granted at the
  ledger level but not at the store level (ikigai-ledger `endpoints.rs:10012-10049`). The page
  therefore does not take its ledger set from that inventory. It uses `readable_ledgers` and
  reads each ledger on its own.

## 5. Cost

### What was measured

The program, `waiting_cost_scratch` (in the pull request description, not committed), files
items through the hub into a persistent `DurableStore` in a temporary directory, across 20
ledgers. Every 50th item is labeled `needs-person`, every 50th item from the 25th on is handed
back (`comment handback=true`), and every 10th has priority 1. It then reads, as a scoped reader
holding read grants on the 20 ledgers, through the hub:

- **cold:** after one comment to every ledger, so no ledger's cached answer survives. Median and
  maximum of 3 rounds.
- **warm:** the same read again with nothing written. Median and maximum of 9.

Each row is the **sum over all 20 ledgers** unless it says "one read". The machine was an 11th
Gen Intel Core i7-11800H on Linux 7.2.15, with `rustc 1.100.1` and the release profile, on
2026-12-24.

| Read | 5,000 items (20 × 250), cold median (max) | warm median | 50,000 items (20 × 2,500), cold median (max) | warm median | Answer bytes at 5,000 / 50,000 |
|---|---|---|---|---|---|
| `next excluded=all limit=1`, ×20 (hand-backs, and what blocks what) | 646.6 (711.3) ms | 0.2 ms | 3,823.0 (3,835.6) ms | 0.2 ms | 107,460 / 922,040 |
| `items labels=needs-person limit=0`, ×20 | 467.8 (492.4) ms | 0.2 ms | 1,659.1 (1,702.6) ms | 0.2 ms | 64,240 / 629,540 |
| `items ledgers=<all 20> labels=needs-person`, one union read | 460.7 (467.6) ms | 0.0 ms | 1,643.1 (1,649.4) ms † | 0.0 ms | 62,761 / 314,122 † |
| `urn:iki:ledger:ledgers` (the inventory, with counts), one read | 540.9 (616.1) ms | 0.0 ms | 2,335.3 (2,389.7) ms | 0.0 ms | 2,125 / 2,185 |
| *Rejected:* `items status=open` in pages of 500, scanning for `awaiting`, ×20 | 967.7 (977.6) ms | 1.0 ms | 29,213.7 (29,530.1) ms | 29,159.0 ms ‡ | 3,056,000 / 30,701,640 |

Filling the store took 73 s for 5,000 items and 809 s for 50,000.

† **The union read is cut short at 50,000 items.** `limit=0` means at most 500 rows
(`endpoints.rs:2471`), and the 20 ledgers held 1,000 labeled items, so the one union answer
carries half the rows that the 20 separate reads carry. Its time is therefore not comparable at
that size.

‡ **The scan's warm repeat cost as much as its cold read** at 50,000 items, while at 5,000 the
repeat took 1.0 ms. So answers that large were not served from the kernel's cache. Why was not
investigated, because the scan is rejected either way.

Existing measurements this design relies on, not re-run here:

- `/rev/ledgers` over 20 ledgers: 0.021 ms warm and 0.036 ms after a write, with 0 store
  requests (`benches/results/ledger_rev-5080-after.csv`, ledger #5080). `/rev/decision` is the
  same join plus one cached validator.
- The Queue badge on a copy of the live dataset (48 roots, 3,600 pending findings): 5 ms after
  no change, 13.3 to 13.6 s cold after a restart, and about 0.85 s for each root that moves
  (README "The review Queue", measured 2026-10-09). That is ikigai-browse's listing loading every
  finding to keep one repository's.

### What the page costs

- **A full build, cold** (after a restart, or after every ledger changed at once): the
  hand-back read plus the label read for each ledger. That is about **1.1 s at 5,000 items**
  (646.6 + 467.8 ms) and **5.5 s (3,823.0 + 1,659.1 ms) at 50,000**. The Queue row is not waited for: while the
  badge is still counting, the part says "still counting" (section 6).
- **A poll that finds nothing changed:** `/rev/decision`, about 0.04 ms, with no store read. The
  page does not rebuild.
- **A poll after one ledger changed:** only that ledger's two reads are cold. The other 19 hit
  the kernel's cache (0.2 ms for all 20 together, measured warm). On average a cold ledger costs
  **56 ms at 250 items** and **274 ms at 2,500 items**. These figures are the measured
  20-ledger sums divided by 20. A ledger with many more items than the rest costs more than its
  share.
- **The hub today** (one ledger with over 900 open items) sits between the two measured sizes.
- **Several readers:** the kernel's cache is per principal, so two people with the page open each
  pay their own cold read once per change. Nothing else grows with readers.
- **The union read is no cheaper.** One `items ledgers=…` read costs what 20 separate reads cost.
  It answers for all ledgers or none, so it cannot name one failed part, and it drops ledgers
  the grant cannot read without saying so (`endpoints.rs:2069-2079`). The page reads ledgers one
  at a time.
- **The scan is rejected.** Finding hand-backs by paging every open item costs 1.5 times the
  `next` read at 5,000 items and 7.6 times at 50,000 (29.2 s). It sends 28 to 33 times the bytes,
  and it misses the cache even when nothing changed.
- **`next` is the larger half** at both sizes, because it ranks and explains the whole ledger to
  answer one question. Build item 3 (an `awaiting=` filter and a blocking count on `items` rows)
  is there to remove that cost. A 5.5 s cold build at 50,000 items happens only after a restart or
  when every ledger changed at once. Until build item 3, the page's first answer after a restart is
  slow at that size, and this document says so rather than hiding it.

### How it stays current without recomputing everything

1. The page carries `data-rev-src="/rev/decision"`. `web/gonk.js`'s existing `pagePoll()` asks
   for the token every 15 s while the tab is visible, and at once when the tab becomes visible
   again (`web/gonk.js:632-690`).
2. If the token is unchanged, nothing happens.
3. If it moved, the page asks for `/decision/rows`. Building those rows re-issues every part's
   reads, but only the ledgers whose token moved miss the kernel's cache. The page keeps no memo
   of its own.
4. Build item 3 (an `awaiting=` filter on `items`) replaces the `next` read with a filtered
   listing, which is expected to cost about what the label read costs. The build item measures
   that rather than this document estimating it.

## 6. When part of it fails

Each ledger and the Queue is a **part**. Each part ends in one of these outcomes:

- `read`, with its rows (possibly none)
- `counting`: only the Queue, while its badge is cold after a restart
- `not read`, with a sentence: the store's refusal, a time limit, or a grant that turned out
  too narrow at the store level

The page then says one of four things, and never shows an empty page that means "could not
read":

| Parts | Summary sentence | Then |
|---|---|---|
| All `read`, no rows | "Nothing waits for your decision." | "Every part was read: the 20 ledgers you may read and the review Queue, as of 14:02." |
| All `read`, some rows | "5 things wait for you." | The rows |
| Some `not read` or `counting` | "3 things wait for you, from the parts that could be read." | A section headed "2 parts could not be read" that names each part and its sentence and says the list may be missing rows from them, then the rows. |
| None `read` | "Nothing could be read, so this page cannot say whether anything waits for you." | Each part's sentence. There is no "Nothing waits" sentence anywhere on such a page. |

- The answer is HTTP 200 in all four cases, because the page answered. The JSON face carries
  `parts[]` with each part's outcome, so a client can tell "none" from "unknown".
- A part that fails is tried again on the next poll whose token moved, and on "Check again".
- A part whose outcome changes ("ops could be read again") is announced once through `#status`,
  the page's polite live region. Focus does not move.
- Each part's reads are bounded by the store's own time budget. **As built in step 1, the
  ledgers are read one after another**, not at once, so a slow ledger delays the whole page by up
  to its budget; it does not stop the other ledgers from being read and listed.
- **As built in step 1**, a part is `read`, `partly read` or `not read`. A gap is a clause in
  words: a read the store refused, a read past the reader's time budget, an answer too large, a
  store that is unavailable, a ledger whose `blocks` links form a cycle (its hand-backs are then
  not read, and its labeled items still are), items an answer counted that the page could not
  list, and items nothing could read. The store's own error text is never shown. The all-clear is
  said only when every part was read in full.

## 7. Overlap

| Existing | What it is | Why it is not this page |
|---|---|---|
| **Dashboard** (`/dashboard`: Ledgers, Agents, Stalled, Cache, System; `src/dashboard.rs:91-101`) | Counts and charts of work per ledger, holders' activity, stalled claims, and host health | It describes the work, not the decisions waiting in it. It lists no hand-backs and no Queue entries. The Agents tab counts per holder, which this page must not do. |
| **Views and saved filters** (`/view/{name}`, `/views`; README "saved page filters") | A shared name for one resource with fixed arguments. A saved filter of `/l/{L}` can take `ledgers=` and `labels=needs-person`. | It does about a third of this. **Recommended today, with no code:** save `/l/default?ledgers=…&labels=needs-person&sort=priority` as a view, for the `needs-person` part. It cannot show hand-backs (no `awaiting=` filter on `items` or the ledger page), cannot include the Queue, cannot check the close grant ledger by ledger, and cannot rank by blocking. A shared view that names ledgers also **leaves a trace**: a union page names the ledgers the reader cannot read ("Left out, because this grant cannot read …"), and views are one shared declaration, not one per person. So a saved view fails question 3 for a mixed audience. |
| **`next`** (`urn:iki:ledger:{L}:next`) | The ready set, ranked, for a worker to take | It is the opposite set. It **excludes** what waits on a person (awaiting, claimed, blocked). This page reuses `next`'s exclusion list as its source, and does not compete with its ranking. |
| **The dispatcher view** (`/l/{L}/dispatch`, ledger #3712) | Changes since the reader's last acknowledged look, per ledger, with a cursor held per reader | It is a feed of changes, not the current list. It holds per-reader state, which this page does not. They fit together: this page says what waits now, and the dispatcher view says what changed since you last looked. |
| **The Queue** (`/queue`) | Review findings, one root at a time, with publish and decline | This page shows the Queue as one row and links there. The decision stays on `/queue`. |
| **The inbox sketch** (ledger #5250, **not read here**) | Per #5257's body: an inbox | It could not be compared in detail. The line this design draws is that a row here leaves when the **decision is made**, never when it is **read**, and the page holds no read state. If #5250 keeps read or unread state, it should take its rows from `urn:iki:gonk:decision` rather than keep a second list. Decision D8. |

**Would a saved view do most of it?** No. It covers the label part and none of the hand-backs,
which are most of what waits for the hub. Save the view now as a stopgap (it needs no build),
and build the page.

## 8. Later, not now: notifications to a phone

This page must give a future notifier four things, and this design provides each one:

1. **A cheap way to know something changed:** `/rev/decision` (no store read).
2. **Rows with stable keys:** `{kind}` + item IRI + the time it began waiting. A notifier can tell
   new rows from rows it has seen, keeping that record itself, so gonk holds no per-person
   "notified" state.
3. **Parts with outcomes,** so that "could not read" never becomes silence or a false "all
   clear".
4. **Rows whose text can be cut down:** kind, ledger, number and a link, without the title. What
   goes to a push service (and so to a third party) is the notifier's decision, not this page's.

Delivery, push services, quiet hours and any bearer token for a phone stop here.

## 9. Mock-up

Rendered with gonk's own `tokens.css` and `gonk.css` (taken from a scratch `ikigai-gonk serve`)
and a page-local stylesheet of about 15 rules, in Chrome for Testing 156 headless, at 320 and
1280 CSS pixels. The rows are invented. The question row shows how a #5246 question would look
and is not buildable before it.

### The page with rows

| | Light | Dark |
|---|---|---|
| 320 px | ![The page at 320 px in the light theme: heading "Waiting for your decision", "5 things wait for you", the ordering sentence, what was read, and five numbered rows. Each row has a link, a line naming its kind, ledger, priority and wait, and a line saying why it is in its place.](decision-page/full-light-320.png) | ![The same page at 320 px in the dark theme.](decision-page/full-dark-320.png) |
| 1280 px | ![The page at 1280 px in the light theme, with the same five rows on single lines.](decision-page/full-light-1280.png) | ![The same page at 1280 px in the dark theme.](decision-page/full-dark-1280.png) |

### Nothing waits (every part was read)

| | Light | Dark |
|---|---|---|
| 320 px | ![The empty page at 320 px in the light theme: "Nothing waits for your decision." followed by "Every part was read: 20 ledgers you may read and the review Queue, as of 14:02."](decision-page/empty-light-320.png) | ![The empty page at 320 px in the dark theme.](decision-page/empty-dark-320.png) |
| 1280 px | ![The empty page at 1280 px in the light theme.](decision-page/empty-light-1280.png) | ![The empty page at 1280 px in the dark theme.](decision-page/empty-dark-1280.png) |

### Partly failed (one ledger and the Queue could not be read)

| | Light | Dark |
|---|---|---|
| 320 px | ![The partly failed page at 320 px in the light theme: "3 things wait for you, from the parts that could be read", then a section headed "2 parts could not be read" naming ledger ops and the review Queue with a reason for each, then three rows.](decision-page/partial-light-320.png) | ![The partly failed page at 320 px in the dark theme.](decision-page/partial-dark-320.png) |
| 1280 px | ![The partly failed page at 1280 px in the light theme.](decision-page/partial-light-1280.png) | ![The partly failed page at 1280 px in the dark theme.](decision-page/partial-dark-1280.png) |

### The same page as text (what a screen reader meets, in order)

⚠ **This is the original proposal**, before the two corrections and before step 1 was built. It
shows one list and a "may do it" sentence for a named role that the built page does not use. The
built page (step 1) has two groups, each under its own heading, and its own sentences, listed with
their tests in `ACCESSIBILITY.md` ("Decision page sentences"); in short:

```text
  Heading 1: Waiting for your decision
  3 things wait for you.
  Most urgent first: what blocks other open work, then priority, then the earliest date.
  Each row links to the page where you decide.
  Every part was read: the 2 ledgers you may read, as of Dec 26, 14:02 UTC. · link "Check again"
  Heading 2: Needs a person
  Ordered list, 1 item:
   1. link "Decide ops#4990: Renew the Apple Developer certificate"
      Labeled needs-person · ledger ops · priority 0 · filed Nov 30, 09:00 UTC (26 days ago),
      label date not recorded
      The only row in this group. You may decide: you can close items in ops.
  Heading 2: Waiting for review
  Ordered list, 2 items:
   1. link "Close or send back #812: Seed the T3 adapter repository"
      Hand-back waiting for its dispatcher · ledger default · priority 1 · blocks 3 open items ·
      waiting since Dec 22, 09:14 UTC (4 days ago)
      First because it blocks 3 open items. You may decide: you can close items in default.
   2. link "Close or send back #5198: Move to ikigai-store 0.7.3"
      Hand-back waiting for its dispatcher · ledger default · no priority ·
      handed back, date not recorded; filed Dec 20, 18:02 UTC (6 days ago)
      Blocks no open item in its ledger, so it comes after the rows that do.
```

The original proposal:

```text
[skip link] Skip to content
[banner] gonk · Ledgers · Decisions (current page) · Queue · Dashboard · Signed in as Brian
[status region, polite, empty until something changes]
[main]
  Heading 1: Waiting for your decision
  5 things wait for you.
  Most urgent first: what blocks other open work, then priority, then the longest wait.
  Each row links to the page where you decide.
  List "What was read": Read: the 20 ledgers you may read, and the review Queue.
                        As of 14:02 · link "Check again"
  Ordered list, 5 items:
   1. link "Close or send back #812: Seed the T3 adapter repository"
      Hand-back waiting for its dispatcher · ledger default · priority 1 ·
      waiting since Dec 22, 09:14 (2 days)
      First because it blocks 3 open items. You may decide: you can close items in default.
   2. link "Answer the question on #5301: Which port should the adapter default to?"
      Question from worker gonk-worker-3 · ledger default · asked Dec 24, 11:40 (2 hours)
      Blocks 1 claimed item: the worker is waiting for the answer. (Arrives with ledger #5246.)
   3. link "Do #4990: Renew the Apple Developer certificate"
      Labeled needs-person · ledger ops · priority 0 · filed Nov 30 (label date not recorded)
      Priority 0, filed before the oldest Queue finding. Anyone who can write to ops may do it.
   4. link "Decide 12 findings in the review Queue"
      Review Queue · 3 critical, 9 major · oldest found Dec 20
      Ranked as priority 0: a critical finding is pending.
   5. link "Close or send back #5198: Move to ikigai-store 0.7.3"
      Hand-back waiting for its dispatcher · ledger default · no priority ·
      waiting since Dec 23, 18:02 (20 hours)
      No priority set; ranked by how long it has waited.
```

In the partly failed page, a section with the heading "2 parts could not be read" comes before
the list, and each failed part is a sentence beginning with its name. The section's left border
uses the danger color, but the heading and the sentences carry the whole meaning.

## 10. Accessibility

The page follows [ACCESSIBILITY.md](../../ACCESSIBILITY.md) and adds no new widget. It is
headings, one ordered list of links and sentences, and the existing status region.

- **320 px, no sideways scroll.** Rows are blocks of wrapping text, not a table. Titles and
  ledger names wrap anywhere (`overflow-wrap: anywhere`, as `.title` and `.badge.blocked` do).
  The mock-up was rendered at 320 px. A browser test asserts it (build item 2).
- **Keyboard alone.** Every row's one control is its link, in reading order. There are no
  shortcuts, no roving focus and no custom widgets. "Check again" is a link. Targets are at least
  24 px high (WCAG 2.2 SC 2.5.8, as `.addons a`).
- **Scripts off.** The page is complete server-rendered HTML. It is "as of" its load, and says
  the time, and "Check again" is a plain link to `/decision`. Signing in needs JavaScript and a
  passkey (ACCESSIBILITY.md, known limitation). A session signed in earlier keeps its cookie, so
  the page then works with scripts off. A signed-out reader sees what the anonymous grant reads,
  usually nothing, worded as "Nothing waits for your decision among the ledgers you may read
  signed out. Sign in to see yours." That sentence never claims more.
- **Status in words, not only color.** Each row names its kind in words ("Hand-back waiting for
  its dispatcher", "Labeled needs-person", "Review Queue"). A failed part is a heading and a
  sentence. Color only repeats what the words say.
- **A live update never moves the focus or the row being read.** The existing `pageBusy()`
  (`web/gonk.js:496-507`) holds a redraw while focus is inside the region or a text input was
  edited, and announces once that changes are waiting. This page adds one more hold: **while the
  reader has scrolled past the first row**, an update is held and announced ("The list changed.
  Check again to see it.") rather than swapped, so a row inserted above never pushes the row being
  read. A swap happens on its own only at the top of the page with focus outside the list.
  Announcements go to `#status` (polite) and never take focus.
- **Times** are `<time datetime="…">` with an absolute date and a duration in words ("Dec 22,
  09:14 (2 days)"), never a duration alone.
- **Themes.** Only existing tokens are used (`--fg`, `--muted`, `--rule`, `--surface`,
  `--danger`, `--accent`), so auto, light, dark and high contrast hold the palette's measured
  contrast floor (`tests/shared_ui_2834.rs`). High contrast was not rendered for the mock-up.
- **Not tested, and said so:** no screen reader, magnifier, speech input, switch access or
  braille display has been used on gonk (ACCESSIBILITY.md). This page does not change that, and
  build item 2 records it as Blocked unless someone runs one.

## 11. Decisions for Brian

| # | Decision | Recommendation | Before #5246? |
|---|---|---|---|
| D1 | How does gonk learn **which person** a decision waits for? | **Decided otherwise (correction 1):** it does not. A question waits for a role, never a named person: anyone with a principal and `close:{ledger}` or `write:{ledger}` may answer it. There is no `awaiting_principal`, and build item 5 is dropped. The page shows what the reader *may* decide and says so on each row. | Yes |
| D2 | Show things the reader can see but **may not** decide (hand-backs in a ledger they only read)? | No. The page is about the reader's decisions. The one exception is the Queue row, shown without a call to act, because the Queue is the same for everyone who reads it. | Yes |
| D3 | Which label means "needs a person"? | `needs-person`, as the lapse example already uses it, held in one config key, `gonk.decision.label`, default `needs-person`, so a host that uses another word can say so. A ledger crate convention can come later if a second consumer wants it. | Yes |
| D4 | How does the Queue rank against items? | As one summary row: priority 0 while a critical finding is pending, 1 for major, 2 otherwise. It is never one row per finding, because the Queue's own page is where findings are read. | Yes |
| D5 | "Waiting since" for a label | Show "filed {date}" and say "label date not recorded" until ikigai-ledger records when a label was added. Ask for that only if the order proves wrong in use. | Yes |
| D6 | Blocking before priority? | Yes. A decision that unblocks open work frees the most work. Each row says why it is where it is, so a surprising order is explained on the page. | Yes |
| D7 | Include inquiries (`/inquiry/view/name/pending`)? | Not in the first build. They belong to one configured owner, so add them as a part only for that owner, if the owner asks. | Yes |
| D8 | Relation to the inbox sketch (#5250) | One list. Read state, if #5250 wants it, sits on top of `urn:iki:gonk:decision`, never as a second queue. To be checked against #5250 itself, which was not read here. | Yes |
| D9 | A count in the header ("Decisions 5") | Not in the first build. It would be polled on every page, which is the cost the Queue badge already shows. Revisit with notifications. | Yes |
| D10 | Save the `needs-person` view now? | Yes, as a stopgap, for the hub's own ledgers only. It names ledgers, so do not share it with readers who hold different grants. | Yes, no build |

**Buildable before #5246:** build items 1 to 4: the page, hand-backs, `needs-person`, the Queue
row, live updates, and the ledger's `awaiting=` filter. **After #5246:** item 6, question rows.
Item 5 is dropped (correction 1).

## Upgrade from older versions

Step 1 (ledger #5268) is built; for it:

- **Nothing persisted changes.** The page holds no state, writes nothing, and adds no file under
  the data home. A downgrade removes `/decision` (404) and loses nothing.
- **Config:** `gonk.decision.label` (D3) is optional, with a default of `needs-person`. An older
  gonk refuses an unknown config key ("unknown config key(s)"), so remove the line before a
  downgrade.
- **Later, not built yet: ikigai-ledger's `awaiting=` filter and the JSON face's `awaiting_at`**
  (build item 3) would be additions to schema 1, read with `#[serde(default)]`. A client written for 0.28 reads the new
  document unchanged. A request using `awaiting=` against an older ledger is refused as an
  undeclared argument (ledger #5187's rule), never silently ignored, so it cannot return the
  wrong set.
- **Bookmarks:** `/decision` is new, and no existing route moves.

## 12. Draft build items, in order

One repository each.

| # | Repository | Item | Acceptance test |
|---|---|---|---|
| 1 (built, ledger #5268) | ikigai-gonk | `/decision` (`urn:iki:gonk:page:decision`) and `urn:iki:gonk:decision` (JSON), with the hand-back and `needs-person` parts over `readable_ledgers`, the grant checks of section 2, the two groups and the order and "why" lines of section 3, the four summaries of section 6, and `gonk.decision.label` | A Rust test with three ledgers: `a` (reader holds close), `b` (read only), `c` (no grant). (1) A hand-back in `a` is listed and one in `b` is not. (2) The body of the HTML and the JSON never contains `c`, and the ledger count says 2. (3) A fixture of four items is listed in the order of section 3, and the first row's line names its reason. (4) When the store refuses reads for `b`, the page lists `a`'s rows and a part naming `b`. When every part fails, the page has no "Nothing waits" sentence. (5) With no rows and every part read, it says "Nothing waits for your decision." (6) No sentence on the page or in the JSON contains a duration per person or a count per person (asserted on the fixture). |
| 2 | ikigai-gonk | The Queue part from the badge's counts, `/rev/decision`, `/decision/rows`, and the scroll hold in `web/gonk.js`; the page in `examples/axe_site.rs`; ACCESSIBILITY.md and README rows | A browser test `tests/browser/decision_5257.mjs` at 320 and 1280 px, in every theme, with scripts on and off: no sideways scroll; every control is reached by Tab in reading order; after a write to one ledger, the list updates when focus is outside it at the top, and is held and announced (focus unchanged, the read row's position unchanged) when the reader has scrolled; with the Queue cold, the part says "still counting". CI axe passes on the anonymous page. A Rust test shows `/rev/decision` makes no store request. |
| 3 | ikigai-ledger | `items awaiting=any\|dispatcher\|none`; `awaiting_at` on the JSON face; a `blocking` count (open items in this ledger it blocks) on `items` and `next` rows | Ledger tests: `awaiting=dispatcher` lists exactly the handed-back items, before and after a rejecting comment and a close; `awaiting_at` equals `ledger:awaitingAt`; a claimed item that is also blocked counts toward its blocker's `blocking`; an older client's document still reads (`#[serde(default)]`). |
| 4 | ikigai-gonk | Move to the ledger release from item 3: the hand-back part reads `items awaiting=dispatcher`, and the blocking count comes from rows | The page's order fixture from item 1 still passes, plus the claimed-and-blocked case. The measurement program from this document's pull request is re-run at 20 × 250 and 20 × 2,500 and its table is put in the pull request. |
| 5 | (dropped) | A question waits for a role, never a named person (correction 1): no `awaiting_principal`. | None |
| 6 | ikigai-gonk | (after #5246) Question rows, first in the "Needs a person" group, under the hand-back's grant rule (`close:{L}` or `write:{L}`) | Rust test: a reader with close on L sees the question and one with only read does not; the question ranks with a blocking count of 1; the row links to the item's comment where the answer is given. |

## Rejected

- **A stored queue of decisions.** It would duplicate the ledger and the Queue, and it would go
  stale the moment either changed. Every row here is read from where the decision is made.
- **One row per Queue finding.** It is costly (seconds when a root moves), and the Queue's own
  page is where findings are read.
- **Scanning every open item for hand-backs.** Measured at 1.5 times the `next` read at 5,000
  items and 7.6 times (29.2 s) at 50,000, with 28 to 33 times the bytes (section 5).
- **Approving from this page.** Not wanted by the item. Each row links to the existing page, so
  the decision keeps its existing guard (`if_digest=`, ledger #5187) and its existing evidence.
