# A read-only adapter that shows gonk ledgers in T3 Code's Issues panel

Design spike (ledger #5242). **Nothing here changes gonk, and no adapter code exists yet.** The
request comes from a collaborator (layer entry `01majsv7n5000000000000k`), who reports that a
temporary translator served a ledger, its items and their comments to an unmodified T3 Code
v0.1.17. That report is a claim: the hub has not run the translator, and neither did this spike.

## How this was read

- **T3 Code** (https://github.com/pingdotgg/t3code, MIT) was read at tag **`v0.1.17`**, commit
  `7d83e0cad934e53da313b1e4e410695d9706669d`. Every statement about T3 below names a file at that
  tag. Paths are shortened as follows:
  - `linear/` is `packages/issue-tracker-linear/src/`
  - `core/` is `packages/source-control-core/src/`
  - `contracts/` is `packages/contracts/src/`
- **gonk's side** was read at this repository's `main` (940b904), with the crates `Cargo.lock`
  pins: ikigai-ledger 0.28.1. ikigai-ts and ikigai-python were read at their `main` READMEs on
  2026-12-24.
- Nothing was executed against T3 or a gonk. Every claim below about runtime behavior comes from
  reading the code, except one: the headers Node's built-in `fetch` sends (section 3), which the
  hub measured on 2026-12-24. The build items in section 9 are where each claim gets a test.

## Direction (Brian, 2026-12-24), and what it rules out

- The adapter is a **separate small program on the user's machine**, beside T3. gonk gets no
  Linear API.
- It is **read-only first**.
- It signs in to gonk with **its own client certificate and grant**. gonk never sees or accepts
  the key T3 sends.

That last point rules out the owner Unix socket, even on one machine. The socket carries the
owner's full powers and stamps no principal (README, "Claims, lifecycle state and the doctor").
The adapter therefore reaches gonk through the QUIC door, which admits a connection only with an
enrolled client certificate and runs it under that certificate's grant (README, opening
paragraph). This holds for a gonk on the same machine and for a remote one. gonk's QUIC door
follows its HTTP port, so a gonk with the defaults answers on UDP 1062 (README "The three doors"
and the QUIC section's banner, `quic  udp 0.0.0.0:1062`). The adapter takes gonk's address from
its configuration, defaulting to `127.0.0.1:1062`, because `--port` moves both doors.

## What T3 sends (v0.1.17)

- The endpoint is `https://api.linear.app/graphql` unless `T3CODE_LINEAR_API_URL` replaces it
  (`linear/server/LinearApi.ts:57-60`, v0.1.17). Outside that file, the variable is read only by
  T3's own `scripts/scenarios/start-app.ts` and by the launch-video staging under `.agents/`
  (v0.1.17). It is a test hook and not a promised interface, so **T3 may rename or remove it
  without notice**. This is the adapter's largest risk (open decision D1).
- The key goes in as a bare `authorization` header with no `Bearer`
  (`linear/server/LinearApi.ts:249-253`, v0.1.17: "A personal API key goes in as-is").
- The operations are the 12 in `linear/server/LinearApi.graphql` (v0.1.17):
  - 7 queries: `T3Viewer`, `T3Issues`, `T3Issue`, `T3Comments`, `T3Team`, `T3IssueReactions` and
    `T3CommentReactions`.
  - 5 mutations: `T3IssueCreate`, `T3IssueUpdate`, `T3CommentCreate`, `T3ReactionCreate` and
    `T3ReactionDelete`.

  The client is generated from that file by `@effect/graphql-generator`
  (`packages/issue-tracker-linear/package.json`, v0.1.17), and its answers are decoded against
  `linear/server/LinearApi.graphql.ts`. An answer that does not fit those schemas fails as
  "Linear returned an unexpected body" (`LinearApi.ts:205`, v0.1.17), so **every field the
  adapter returns must have the type the generated schema expects**. For example, `User.email`
  is a non-null `String` and `avatarUrl` is nullable (`LinearApi.graphql.ts:11-22`, v0.1.17).
- Errors (`LinearApi.ts:198-230`, v0.1.17):
  - HTTP 401 or 403, or the code `AUTHENTICATION_ERROR`, shows as "Linear rejected the API key".
  - HTTP 429, or the code `RATELIMITED`, shows as rate-limited.
  - Any other GraphQL error shows its `errors[0].message` as the detail.
  - On `T3Issue`, a message matching `/not found/i` becomes "no such issue" rather than a failure
    (`LinearApi.ts:325-329`, v0.1.17).

  **The adapter therefore refuses with HTTP 200 and a GraphQL error whose message is a sentence
  for a person.** It answers 401 only for a wrong key. A refused write answered 403 would show as
  a rejected key, which is not what happened.
- Issue keys are checked with `^[A-Za-z][A-Za-z0-9]*-[1-9]\d*$` and uppercased
  (`linear/server/LinearIssueTracker.ts:125-127`, v0.1.17).

  Issue links are recognized only as `https://linear.app/<workspace>/issue/<KEY>`, where KEY must
  match `^([A-Z][A-Z0-9_]*)-[1-9][0-9]*$` (`linear/shared/issueUrl.ts:6-13`, used by
  `packages/client-runtime/src/issueLinks.ts:66`, v0.1.17). The link pattern accepts `_`, but the
  key check does not. A gonk item URL pasted into T3 is therefore never recognized as an issue
  link. The adapter does not pretend otherwise.
- T3 has a general tracker interface (`core/server/IssueTracker.ts`, v0.1.17). Its
  `CONTRIBUTING.md` (v0.1.17, lines 27-29) declines "New providers" and "Architecture overhauls
  (extensions, plugins, new connection methods)". A gonk tracker inside T3 is out, which is why
  this adapter impersonates Linear's endpoint.

## 1. Resource map

The ledger resources used are all reads on the QUIC door, as `as=application/json` (ikigai-ledger
`json.rs`, schema 1):

- `urn:iki:ledger:ledgers` (the inventory)
- `urn:iki:ledger:{L}:items` (the filtered listing, `total` and `offset` paging)
- `urn:iki:ledger:{L}:item:{n}` (one item, with its comments)

`{L}` is a ledger name and `{n}` its display number.

| T3 query (v0.1.17, `LinearApi.graphql`) | What T3 uses it for (`LinearIssueTracker.ts`, v0.1.17) | Answered by |
|---|---|---|
| `T3Viewer` (l. 94) | `probeCredential` when a key is saved, and `getViewer` for "assigned to me" (l. 420-431) | `viewer`: the adapter's configured display name (section 5). `organization.urlKey`: the fixed string `gonk`. `teams(first: 250)`: `ledgers`, kept to ledgers the grant reads, one team per ledger `{id: L, key: CODE, name: L}`. Over 250 ledgers, the first 250 by code are returned and the adapter logs the rest. |
| `T3Issues` (l. 110) | `listIssues` (l. 432-487) | `items` on the ledger the `team.key` filter names (section 5) |
| `T3Issue` (l. 121) | `getIssue` (l. 489-524) | `item:{n}`, the number taken from the key `CODE-n` |
| `T3Comments` (l. 192) | `getComments`, 50 at a time (l. 71, 526-540) | the same `item:{n}`. Its comments are sliced in the adapter. |
| `T3Team` (l. 205) | `requireTeam`, for writes and also for `listTemplates` and `listCandidates`, the label and assignee pickers (l. 365-375, 614-640) | answered as a read. `states`: the fixed set below. `labels`: section 5. `members`, `templates` and `issueLabels`: empty, with `hasNextPage: false`. |
| `T3IssueReactions`, `T3CommentReactions` (l. 292, 300) | reaction lists | `reactions: []`. gonk has no reactions. |
| The 5 mutations | writes | refused (section 8) |

### Fields of an issue (`fragment LinearIssue`, l. 57)

| Field | Source | Value |
|---|---|---|
| `id` | `item.iri` | the item IRI, opaque to T3 |
| `identifier` | the ledger's short code and `item.number` | `CODE-n` |
| `number`, `title` | `item.number`, `item.title` | as stored |
| `url` | the item page | `{gonk origin}/l/{L}/item/{n}`. T3 opens it but never parses it as an issue link (see above). |
| `createdAt`, `updatedAt` | `item.created`, `item.modified` | as stored |
| `completedAt`, `canceledAt` | **no source**: the JSON face has `status` and `closed_reason` but no close time | `null`. T3 then shows no closed date (`toSummary`, l. 176, v0.1.17). Open decision D5. |
| `state` | `item.status`, `item.closed_reason`, `item.claim` | one of the fixed workflow states below |
| `team.key` | the ledger | `CODE` |
| `creator` | `item.author` (a name) | `{id: "author:" + name, name, displayName: name, email: "", avatarUrl: null}`, or `null` with no author |
| `botActor` | **no source** | `null` |
| `assignee` | `item.claim.holder` | the holder as a user (same shape as `creator`), or `null` when unclaimed. A claim is the nearest thing gonk has to an assignee. It is shown and never written. |
| `labels.nodes` | `item.labels` | `{id: "label:" + name, name, color: "#6b7280"}`. A label has no color in gonk, so one fixed neutral is used. T3 draws a label's name as text, but whether its pills rely on color was not checked (see Accessibility in the PR). |

### Extra fields of `T3Issue`

| Field | Source | Value |
|---|---|---|
| `allLabels`, `description` | `labels`, `body` | as stored |
| `team.states` | **no source** (a lifecycle is per ledger, and T3 wants Linear's types) | the fixed set below |
| `comments(first, orderBy: createdAt)` | `item.comments`, the newest page first and the oldest first inside a page | `{id, body: text, createdAt: time, url: item url + "#" + id, user: author as above, botActor: null, reactions: []}`. T3 reads the next page as older comments, so each page is the ones just before the last. The cursor holds how many older comments remain, and is opaque. |
| `reactions` | **no source** | `[]` |
| `attachments(first: 50)` | **no source** in v1. `item.about` may name repository files, and T3 keeps only GitHub pull request URLs (`toLinkedPullRequests`, l. 255, v0.1.17). | `[]`. Open decision D6. |
| `history(first: 100)` | **no source** in the item JSON face | `[]`. T3 then shows no events. Open decision D6. |

### The fixed workflow states

T3 sorts states by Linear's `type` and treats `completed`, `canceled` and `duplicate` as closed
(`LinearIssueTracker.ts:72-82, 129-133`, v0.1.17).

| id | name | type | when |
|---|---|---|---|
| `gonk-open` | `Open` | `unstarted` | open and unclaimed |
| `gonk-claimed` | `Claimed` | `started` | open with a claim |
| `gonk-closed` | `Closed` | `completed` | closed, any reason but a duplicate |
| `gonk-duplicate` | `Duplicate` | `duplicate` | closed with `closed_reason` duplicate |

An item's lifecycle state (`item.state`, for example `filed`) is not a Linear type. v1 does not
show it. Open decision D5.

## 2. Where it lives, and in what language

The adapter needs four things:

- an HTTP server on loopback
- a GraphQL parser and validator that is a maintained library
- a QUIC client that presents an enrolled certificate to gonk
- an install a T3 user can follow

| | TypeScript (`ikigai-ts`) | Python (`ikigai-python`) | Rust (`ikigai-quic` and the ledger crate) |
|---|---|---|---|
| Talks to gonk | **Unix socket only** (README: "over Unix domain sockets", wire v8). There is no QUIC client, so it cannot present a certificate. The owner socket is ruled out above. | Unix socket, plus a QUIC client with pinned certificates in the `quic` extra (aioquic and cryptography; README "QUIC: a remote door", wire v9) | The QUIC client gonk's own clients use (wire 11, the version gonk speaks) |
| Typed ledger answers | hand-written | hand-written | `ikigai_ledger::json` types, the contract the face is versioned by (`json.rs` "The shape, and how it is versioned") |
| GraphQL | `graphql-js` (GraphQL Foundation). Closest to T3's own stack. | `graphql-core` (port of graphql-js) | `async-graphql` (schema, validation, execution) |
| T3 user installs | Deno, Node or Bun, plus a JSR package that "once published" (README) is not yet published | Python 3 and `pip install '.[quic]'` from a checkout, with native wheels for `cryptography` | one signed binary from a release, the way `ikigai-gonk` ships (notarized, CHANGELOG ledger #4983) |
| Local gonk | needs QUIC first | QUIC to `127.0.0.1:1062` (configured) | QUIC to `127.0.0.1:1062` (configured) |
| Remote gonk | needs QUIC first | QUIC | QUIC |
| Upkeep | a QUIC client has to be written first, then npm-style dependency churn | two native crypto stacks, plus a wire version behind gonk's | same toolchain, release and CI as gonk. Wire and ledger types move with the crates gonk pins. |

**Recommendation: Rust, as its own small repository in ikigai-rs (`ikigai-t3-adapter`), shipped
as one signed binary.** It is the only option that can sign in with its own certificate today,
and the ledger's JSON types arrive typed instead of hand-copied.

GraphQL is parsed, validated and executed by `async-graphql`, against a schema that declares only
the Linear subset in section 1. The adapter never matches query text and has no parser of its
own. The TypeScript face would be attractive once `ikigai-ts` has a QUIC client and is on JSR.
Open decision D2.

## 3. The local door

Any process on the machine can reach a loopback port, and so can a web page through the
browser. The adapter therefore checks the following, in this order, and answers nothing else.

1. **The bind.** It listens on `127.0.0.1:{port}` only. It refuses at startup to bind any other
   address, and the configuration has no setting for one.
2. **`Host`.** It must be `127.0.0.1:{port}` or `localhost:{port}`. Anything else is 421 with a
   sentence. This defeats DNS rebinding, where a page's own name resolves to 127.0.0.1.
3. **Browser requests.** A request is refused with 403 when it carries any of these:
   - an `Origin` header
   - a `Sec-Fetch-Site` header
   - a `Cookie`

   `Sec-Fetch-Mode` alone is accepted, and so are the other headers Node adds. T3's Linear
   client (`LinearApi.ts:236-260`, v0.1.17) runs in T3's server on Effect's `FetchHttpClient`
   (imported at `apps/server/src/server.ts:36` and provided at `:1490`, v0.1.17), and that
   server runs on Node (`engines.node` is `26.14.0` in the root `package.json` and
   `^22.16 || ^23.11 || >=24.10` in `apps/server/package.json`, v0.1.17). Node's built-in
   `fetch` is undici, which follows the Fetch standard and sends `Sec-Fetch-Mode`. The hub ran a
   `POST` with Node 26.12.0's built-in `fetch` to a local server on 2026-12-24. It arrived with
   `sec-fetch-mode: cors`, `accept-language: *` and `user-agent: node`, and with no `Origin`,
   `Sec-Fetch-Site` or `Cookie`. Refusing every `Sec-Fetch-*` header would therefore refuse T3
   itself. A browser sends `Sec-Fetch-Site` on every request it makes to another origin, and
   `Origin` on every cross-origin `POST`, so those two still close the browser path. T3 on
   another runtime (Bun, Deno, or an Electron build's own fetch) was not checked. Two more rules
   close the browser path:
   - Only `POST` with `Content-Type: application/json` is served, so a cross-site form cannot
     produce one.
   - `OPTIONS` is answered 405 and no `Access-Control-*` header is ever sent, so a preflight
     fails.

   GraphQL over `GET` is not served.
4. **The key.** The `authorization` header must equal the adapter's local key exactly (no
   `Bearer`, as T3 sends it). Comparison is in constant time. Only a missing or wrong key is
   401, which T3 shows as "rejected the API key". A correct key that has expired (open decision
   D3) is not 401, since T3 would show the same "rejected the API key" and the reason would
   never be seen. It answers HTTP 200 with no `data` and one GraphQL error carrying the
   sentence "This adapter's key expired on {date}; run `ikigai-t3-adapter key new` and paste
   the new key into T3", which T3 shows as the failure detail (`LinearApi.ts:224-226`,
   v0.1.17).
5. **Size and shape.** The body is at most 64 KiB, and the document is at most depth 15. Only
   operations named in the supported set (section 7) are executed.

**The key**

- It is generated by `ikigai-t3-adapter key new`: 32 bytes from the OS CSPRNG, printed once as
  `gonkt3_` plus base32, for the user to paste into T3's Linear key field.
- The adapter stores only its SHA-256, in its configuration file, created with mode 0600.
- `key new` replaces the stored hash, so it is also rotation and revocation.
- How T3 stores the pasted key was not read (it is behind `host.credentials`,
  `LinearApi.ts:263-271`, v0.1.17). Open decision D3 says how much that matters.

**What the key reaches:** exactly what the adapter serves, which is section 1's reads. Those are
bounded by the adapter's gonk grant, which `client add <name> --ledger <L>=read` sets per ledger
(README "Passkeys" and `client add`). The key never travels to gonk, and gonk never accepts it.
gonk sees only the adapter's certificate.

## Tokens

- **What the local key authorizes:** reading, through this adapter on this machine, the ledgers
  the adapter's gonk grant reads (section 1). Nothing else, and no writes.
- **Why it cannot be bound to its holder:** the holder is T3's server. T3 v0.1.17 sends a saved
  string as a bare `authorization` header (`LinearApi.ts:249-253`, v0.1.17). It offers no client
  certificate, no request signing and no hook to add either, and the request asks for no change
  to T3. A secret T3 replays is the only credential it can present.
- **What limits it:**
  - It is accepted only on the loopback HTTP listener, never on another interface, never in a
    URL or a cookie, and never from a browser (section 3).
  - It is hashed at rest (SHA-256 of 256 random bits).
  - It is not single use, because T3 sends it on every request.
  - Its lifetime runs until `key new` replaces it. The recommended default is to also expire it
    after 90 days (open decision D3). A correct but expired key answers HTTP 200 with no `data`
    and a GraphQL error whose message names `key new`. Only a missing or wrong key answers 401,
    because T3 shows every 401 as "Linear rejected the API key" and would hide the sentence.
  - Its reach is capped by a read-only gonk grant, so a stolen key reads no more than the
    adapter could.
- **Where it goes if T3 drops `T3CODE_LINEAR_API_URL`:** T3 then sends the saved key to
  Linear's endpoint, `https://api.linear.app/graphql` (`LinearApi.ts:57-60` and `:249-253`,
  v0.1.17), so our credential reaches a third party (section 7). What limits that:
  - The key is accepted only by this adapter's loopback listener on this machine. Linear, or
    anyone who reads Linear's logs, holds a string that opens nothing reachable from their side.
  - It is not a gonk credential. gonk never accepts it, and it reaches only what the adapter's
    read-only grant reads, and only from this machine.
  - `ikigai-t3-adapter key new` replaces it, and the adapter's README says to run it as soon as
    the symptom (section 7) appears.
- **The adapter's own credential to gonk** is a holder-bound client certificate (the QUIC door's
  mutual pinning). Its private key never leaves the machine.

## 4. Ledger short codes

- **The two shapes.** A ledger name is lowercase letters, digits, `-` and `_`, starts and ends
  with a letter or digit, and is at most 64 characters (ikigai-ledger 0.28.1, `ledger.rs:95-160`).
  A T3 team key must be `[A-Za-z][A-Za-z0-9]*` (`LinearIssueTracker.ts:126`, v0.1.17). So `my-app`,
  `notes_2` and `2026` have no key as they stand.
- **How codes are assigned.** The adapter keeps a `codes` table in its configuration
  (`default = "DEFAULT"`, `my-app = "MYAPP"`).
  - On first sight of a readable ledger, it proposes the name uppercased with `-` and `_`
    removed, if that starts with a letter and is free.
  - Otherwise it leaves the ledger out of `teams` and logs one line naming the ledger and the
    command that sets a code: `ikigai-t3-adapter code set <ledger> <CODE>`.
  - Two ledgers that would get the same code are refused at startup, naming both.
- **How they are kept stable.** A code, once written, is never changed by the adapter and never
  reused. A deleted ledger's code stays in the table, marked retired, so a key T3 cached (for
  example in a chat message) never points at a different ledger.
- **How they are shown.** The code is `team.key` and the prefix of every identifier
  (`MYAPP-12`). `team.name` is the ledger's own name, so the panel shows both.
- **Where codes live** is open decision D4. The recommendation is the adapter's configuration for
  v1, which needs no gonk change. A ledger-declared code would be ikigai-ledger's to add if a
  second consumer wants one.

## 5. Filters, search, sort and paging in `T3Issues`

T3 builds the filter in `listIssues` (`LinearIssueTracker.ts:432-487`, v0.1.17). The adapter's
schema declares an `IssueFilter` input with **only** the fields below. Any other field fails
GraphQL validation, in the library, with a message naming it. A filter is never silently
dropped.

| T3 sends (v0.1.17) | `items` argument (ikigai-ledger 0.28.1, `endpoints.rs` `filter_inputs` and l. 2440-2500) |
|---|---|
| `team: {key: {eq: CODE}}`, always | which ledger. An unknown or retired code is an error naming it. |
| `state: {type: {nin: [completed, canceled, duplicate]}}`, or `in` | `status=open` or `status=closed`. No state clause means `status=all`. Any other type list is refused. |
| `assignee: {displayName: {eq: X}}`, from "assigned to me" or the assignee filter | `holder=X`. "Me" is the adapter's configured `viewer` name: set it to the claim holder name you work under, otherwise "assigned to me" means "claimed by the adapter's own client". |
| `creator: {displayName: {eq: X}}`, from "authored" | **refused**: "the gonk adapter cannot filter by author; ikigai-ledger's listing has no author filter". The listing has none at 0.28.1, and filtering a page after the fact would break paging. |
| `subscribers: {some: …}`, from "mentioned" | **refused**: gonk has no subscribers |
| `and: [{labels: {some: {name: {eq: N}}}}, …]` | `labels=N1,N2`. Both require every label. |
| `or: [{title: {containsIgnoreCase: Q}}, {description: {containsIgnoreCase: Q}}, ({number: {eq: n}})]` | `text=Q match=title,body` (a case-insensitive substring, as T3 asks). When T3 adds the `number` clause (the query was `n`, `#n` or `CODE-n`), item `n` is read too and put first on the first page if it matches the state filter. |
| `orderBy: updatedAt` / `createdAt` | `sort=-modified` / `sort=-created` |
| `first` (T3's web page sends 50: `apps/web/src/components/issue/IssuesPage.tsx:160`, v0.1.17) | `limit`. 1 to 250 is accepted, and anything else is refused. |
| `after` | the adapter's opaque cursor: base64 of `{ledger, filter digest, offset}`. It becomes `offset`, and `hasNextPage` is `offset + count < total`. A cursor used with a different filter is refused. |

Rows are read with `omit=body` and `comments=none`, since the listing shows neither. The ledger
says plainly that offset paging can repeat or skip a row when items change between pages
(`limit`/`offset` summaries, `endpoints.rs`). The adapter inherits that and does not hide it.

Labels for `T3Team` come from the labels on the ledger's items. v1 has no dedicated label
listing, so the adapter collects them from one `items status=all omit=body comments=none limit=0`
read, at most 500 items, and says so in its log when the ledger has more.

## 6. Identity on the gonk side

- `ikigai-gonk client add t3-<machine> --ledger <L>=read` for each ledger to show. Then restart
  gonk (README `client add`).
- The adapter's configuration names gonk's QUIC address, the pinned server certificate, and the
  adapter's own certificate and key, exactly as the other QUIC clients do.
- A ledger the grant does not read never appears: the adapter lists only what `ledgers` answers
  under its grant.

## 7. When T3 changes its queries

- **Pinned version.** The adapter's repository holds a copy of `LinearApi.graphql` from T3
  `v0.1.17`, with its SHA-256 and the tag, under `tests/t3/v0.1.17/`. The supported version is
  one constant, `SUPPORTED_T3 = "v0.1.17"`, printed at startup.
- **Pinning test.** Every one of the 12 operations in the copied file is validated against the
  adapter's schema. The 7 queries are run against a fake gonk, and each answer is checked against
  the field types of T3's generated `LinearApi.graphql.ts`, also copied at v0.1.17. The 5
  mutations are run and must answer the read-only refusal. Changing the copy without changing
  `SUPPORTED_T3` fails a test.
- **Noticing at run time.** The adapter keeps the SHA-256 of each pinned operation's normalized
  document (printed from the library's AST, not compared as text).
  - A request whose operation name is not in the set is refused: "T3 sent operation `X`, which
    this adapter (supporting T3 v0.1.17) does not know; update the adapter."
  - A known name with a new document is executed if it validates. The adapter logs once per new
    hash: "T3's `T3Issues` differs from v0.1.17".
  - A document that does not validate is refused with the library's message, prefixed by the
    supported version.

  T3 shows `errors[0].message` as the failure detail (`LinearApi.ts:224-226`, v0.1.17), so the
  user sees that sentence in the panel.
- **The environment variable disappearing.** If T3 drops `T3CODE_LINEAR_API_URL`, T3 calls
  Linear with the local key and shows "rejected the API key". That sends the key to a third
  party; "## Tokens" says what limits it and that `key new` replaces it. The adapter cannot see that
  happen. Its README names this symptom first, and a scheduled CI job in the adapter's repository
  diffs `LinearApi.graphql` and greps `LinearApi.ts` for the variable at T3's newest tag. It
  fails the job with the diff. It files nothing outside ikigai-rs.

## 8. Writes, a later step only

v1 refuses every mutation with HTTP 200 and the GraphQL error "This gonk ledger is read-only
through T3; use gonk's own page for `{item url}`". As shown above, a 403 would read as "rejected
the API key".

If writes come, they need a second grant (`=write`) and these rules:

- **Moving to "done"** (`T3IssueUpdate` with `stateId: gonk-closed`, through `setState`,
  `LinearIssueTracker.ts:579-600`, v0.1.17) becomes the ledger's `close`:
  - The adapter reads the item and refuses when it is claimed by any holder but the adapter's
    configured viewer: "#n is claimed by X; closing it from T3 would take it from them".
  - It sends `if_digest=` with the digest it just read, so a change made in between is a Conflict
    and nothing is written (guarded writes, CHANGELOG ledger #5187). This guards only the
    adapter's own read-to-write window, not what the user saw in the panel, and the design says
    so.
  - Closing evidence stays gonk's: the close goes through the same resource and grant checks as
    any QUIC client. Where a ledger's process wants evidence (a hand-back comment, a dispatcher's
    check), the adapter refuses the move to done and points at the item page.
  - A dispatcher-run ledger keeps its close with the dispatcher.
- **A comment** (`T3CommentCreate`) is the first write worth adding. It maps to
  `urn:iki:ledger:comment`, the author stamped by gonk from the certificate.
- **Stay refused:**
  - creating issues (T3's create flow assumes Linear's templates and teams)
  - reactions (gonk has none)
  - label edits (T3 replaces the whole set, `LinearApi.ts:323`, v0.1.17, which
    races with other writers)
  - assignee changes (claims are leases the worker loop owns, so T3 must never claim or release)
  - title or body edits (they need `epoch=` and `if_digest=` that T3 cannot carry back)
  - reopening
  - deleting

## 9. Build items, in order

| # | Item | Acceptance test |
|---|---|---|
| 1 | Repository `ikigai-t3-adapter` with the v0.1.17 copies of `LinearApi.graphql` and `LinearApi.graphql.ts`, their hashes, and `SUPPORTED_T3` | A test fails if a copied file's hash or the constant changes alone. |
| 2 | The local door: bind, `Host`, browser refusal, key file (`key new`) | An HTTP test suite: wrong `Host` gives 421; any `Origin`, `Sec-Fetch-Site` or `Cookie` gives 403; a `POST` carrying exactly the headers Node's built-in `fetch` sends (`sec-fetch-mode: cors`, `accept-language: *`, `user-agent: node`, plus the key and `content-type: application/json`) is accepted; `OPTIONS` gives 405 with no `Access-Control-*`; `GET` is refused; a missing or wrong key gives 401; a correct but expired key gives HTTP 200 with no `data` and one GraphQL error naming `key new`; the key file is mode 0600 and holds no key, only its hash. |
| 3 | Schema subset and `T3Viewer` against a fake gonk | All 12 v0.1.17 operations validate. `T3Viewer`'s answer decodes under the copied generated schema. |
| 4 | QUIC client to gonk with a read grant | An integration test against a real `ikigai-gonk` on loopback with `client add t3-test --ledger default=read` lists `default` as a team. A ledger outside the grant is absent. |
| 5 | Short codes | `my-app` becomes `MYAPP`. `2026` is left out with the logged sentence. A collision stops startup naming both. A retired code is never reassigned. |
| 6 | `T3Issues` with filters, sort and paging | Each row of section 5 has a test. Each refused filter answers the named sentence. A cursor reused with another filter is refused. Paging over 120 items with `first: 50` returns 3 pages and `hasNextPage` false at the end. |
| 7 | `T3Issue` and `T3Comments` | An item with 120 comments returns 71 to 120, then 21 to 70, then 1 to 20. An unknown `CODE-n` answers an error whose message matches `/not found/i`. |
| 8 | `T3Team` and the reaction reads | The pickers' read answers with states, labels and empty members. The reaction queries answer `[]`. |
| 9 | Mutations refused | Each of the 5 v0.1.17 mutations answers HTTP 200 with the read-only sentence and writes nothing (the fake gonk records no call). |
| 10 | Drift detection | An unknown operation name is refused naming `SUPPORTED_T3`. A changed but valid document is served and logged once. The scheduled job fails when `LinearApi.graphql` at T3's newest tag differs. |
| 11 | Manual end-to-end with T3 v0.1.17 | A person runs T3 with `T3CODE_LINEAR_API_URL=http://127.0.0.1:{port}/graphql`, pastes the key, and sees the ledger, an item and its comments. This is the first run of the collaborator's claim by the hub. Recorded with versions, or the item says it was not run. |

## Open decisions for Brian

| # | Decision | Recommendation |
|---|---|---|
| D1 | Build on `T3CODE_LINEAR_API_URL`, a test hook T3 can remove without notice? | Yes for read-only, with the drift job (section 7) and the symptom first in the README. Do not invest in writes until T3 offers a stable endpoint setting. |
| D2 | Language and home | Rust, its own ikigai-rs repository, one signed binary. Revisit TypeScript when `ikigai-ts` has QUIC and is on JSR. |
| D3 | The local key's lifetime | Expire after 90 days. An expired key answers HTTP 200 with a GraphQL error naming `key new` (not 401, which T3 would show as a rejected key). No expiry is simpler but leaves a pasted secret valid indefinitely. |
| D4 | Where short codes live | The adapter's configuration for v1. Move them to a ledger-declared property only if a second consumer needs them. |
| D5 | Missing close time and lifecycle state | Return `null` for `completedAt` and fixed states in v1. Ask ikigai-ledger for a `closed` time on the JSON face, a schema-1 addition, before showing closed dates. |
| D6 | History and attachments | `[]` in v1. Map `about` entries that are GitHub pull request URLs to attachments only if users ask. |
| D7 | Who "me" is | A configured `viewer` name, defaulting to the adapter's client name, documented as "set it to the holder name you claim under". |
| D8 | Writes at all | Not until v1 has run with a real T3. Comments come first, and closing comes second under section 8's rules. |
