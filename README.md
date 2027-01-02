# ikigai-gonk

**Website:** [gonk.ikigai-rs.dev](https://gonk.ikigai-rs.dev/), with what gonk does and how to start. The
[gonk Book](https://ikigai-rs.github.io/ikigai-tutorial/gonk/introduction.html) teaches it chapter by chapter.

**A standalone work-ledger server for [ikigai](https://github.com/ikigai-rs).** One binary
holds the machine's durable RDF store and serves named ledgers — items, comments, labels,
links, claims, and a ranked `next` — through three doors: HTTP on loopback port 1062, with a
browser face for reading, filing, editing, closing, deleting and querying; an owner-only Unix
socket; and QUIC for other machines, where every connection is admitted by a client
certificate and runs under the grant that certificate is enrolled for.

```text
$ ikigai-gonk
ikigai-gonk 0.1.0 — holding the store at /Users/you/.ikigai/store
  http    http://localhost:1062/ — loopback (127.0.0.1:1062); anonymous read: default; 0 passkey(s)
  browse  not composed — no gonk.browse.root; urn:repo:* and the git/gh facades are not bound
  scripts urn:script:* in /Users/you/.ikigai/scripts — sparql and plan, read-only (the ledgers' reads); anonymous runs PUBLIC scripts and read-only plans, 30 a minute in all (draft checks too), each held to the anonymous budget; a QUIC client drafts, a person publishes; backed up with the store
  llm     not mounted — no gonk.mount for urn:llm:; urn:llm:* resolves nowhere, so explain, review and the PR-derived layers are not bound
  socket  /Users/you/.ikigai/gonk.sock — owner only
  quic    off — no client certificate is enrolled (there is no /Users/you/.config/ikigai/gonk/clients.json); to open it, run `ikigai-gonk client add <name> --ledger <ledger>=write` and restart
  mount   mount = "prefer urn:iki:ledger:=/Users/you/.ikigai/gonk.sock"  (and the same for urn:iki:store:)

$ curl -X POST --data-binary 'Wire gonk into the cli' http://127.0.0.1:1062/iki/ledger/append
#1 urn:iki:ledger:default:item:01m2h3t8337vvs9j

$ curl http://127.0.0.1:1062/iki/ledger/items
   #1  open    p-  Wire gonk into the cli

1 item(s)
```

## Install and run

**Starting from nothing?** [`docs/fresh-machine.md`](docs/fresh-machine.md) is the runbook for
a Mac or Linux box with no ikigai on it: install, the config home, the ledger, browsing a
repository, and (optional) explain and review through a model peer, with the certificate
exchange spelled out.

**From a release** (Apple silicon): a tag that has a [GitHub release](https://github.com/ikigai-rs/ikigai-gonk/releases)
carries the `ikigai-gonk` binary built `--locked` from that tag, with a SHA-256 sum and a
build-provenance attestation. Check both before you run it:

```sh
T=ledger-v0.27.0
gh release download "$T" -R ikigai-rs/ikigai-gonk -p "ikigai-gonk-$T-aarch64-apple-darwin.tar.gz*"
shasum -a 256 -c "ikigai-gonk-$T-aarch64-apple-darwin.tar.gz.sha256"
gh attestation verify "ikigai-gonk-$T-aarch64-apple-darwin.tar.gz" --repo ikigai-rs/ikigai-gonk \
  --signer-workflow ikigai-rs/.github/.github/workflows/release-binaries.yml
tar -xzf "ikigai-gonk-$T-aarch64-apple-darwin.tar.gz"
codesign -dv --verbose=2 ikigai-gonk       # a signed release: Authority=Developer ID Application: Brian Sletten (7SC84AEFBR), flags=0x10000(runtime)
spctl -a -vvv -t install ikigai-gonk       # a signed release: accepted, source=Notarized Developer ID (asks Apple online)
install -m 755 ikigai-gonk ~/.cargo/bin/   # or any directory on your PATH
```

Releases after `ledger-v0.27.7` carry a binary signed with a Developer ID and notarized by
Apple (ledger #4983), so a copy saved by a browser passes Gatekeeper. A bare binary cannot have its
notarization ticket stapled to it, so Gatekeeper checks the ticket online the first time a
quarantined copy runs; without a network connection that check cannot run, and Gatekeeper may
refuse the copy until you clear the flag with
`xattr -d com.apple.quarantine ikigai-gonk`. `gh release download` and `curl` set no quarantine
flag. Earlier releases are not signed: `codesign -dv` reports `Signature=adhoc`, and a browser
copy needs the same `xattr` command once you have checked it.

Moving from an unsigned or self-built binary to a signed one, macOS asks once more for any
Keychain item the old binary was allowed to use: a different signer is a different applicant.

A tag with no release builds from source:

From a clone:

```sh
cargo install --locked --path .
ikigai-gonk
```

That is the whole setup. The dataset lives in `~/.ikigai/store`, the socket at
`~/.ikigai/gonk.sock`, and HTTP on `127.0.0.1:1062`. No configuration file is needed, and no
certificate is needed until another machine has to reach it.

`ikigai-gonk --help` prints every flag and file.

**A second, scratch gonk** beside a live one is named by flags — no `HOME` or
`XDG_CONFIG_HOME` override (ledger #799):

```sh
ikigai-gonk client add laptop --ledger default=write --config-home ./cfg --data-home ./data
ikigai-gonk --port 1070 --config-home ./cfg --data-home ./data --socket ./g.sock --no-backup
```

`--config-home` moves `config.toml`, `store.toml` and `gonk/` (clients, grants, certificates);
`--data-home` moves the socket, the store, the backups and the review queue; `--store` names the
dataset's directory outright. `client`, `passkey invite`, `review request` and `grants
--browse` take the two home flags too, so the command that provisions a scratch server writes
where that server reads, and so does `checkout` (its managed directory defaults to
`<data home>/checkouts`). A relative home is made absolute from the working directory the
command started in, so every path the banner prints can be pasted from anywhere; `--socket` is
left as given, because a Unix socket path must stay under 104 bytes. `--port 1070` moves the
QUIC door to UDP 1070 as well. The browse family's `a11y.toml` layers are read and watched in
the config home the server was given, not the process's (ledger #918).

## What this server keeps, and for how long

This section covers four things only: passkey sign-ins, QUIC connections, the ledger and its
backups. It is not everything the server keeps. Logs, review results and other records have
their own settings and are not described here.

`src/practices.rs` states the sign-in and connection facts, each with the test that checks it
(ledger #4569). The ledger and backup facts are stated only here for now: the shared vocabulary
has no term yet for "kept with no time limit". Nothing here is served yet.

**Passkey sign-ins (the browser door).** A session is refused at once at the first of these:

- **Unused**: no request has carried it for `gonk.http.session_idle_minutes` (one hour by
  default).
- **Its end**: `gonk.http.session_max_hours` after the sign-in (12 hours by default, 30 days
  at most).

A session can write, claim and comment for 12 hours after its sign-in at most, or for
`gonk.http.session_max_hours` if that is shorter. After that it can only read until its end.
Using a session never moves either bound.

An ended session's record, in memory and in `gonk/sessions.json`, is deleted within 5 minutes
after the session ended. The server removes ended sessions every 5 minutes, even when nobody
uses it. A session that someone presents after it ended is deleted at that moment.

**QUIC clients.** There is no session. A client presents its certificate when it opens a
connection. The server closes every connection 10 minutes after it opened, or after 5 minutes
with no traffic. A certificate removed from `clients.json` is refused at its next call, even on
a connection that is already open. No test in this repository waits out the 5-minute idle
close, so that check is Blocked.

**The ledger.** Nothing in the ledger has a time limit:

- **Items and their comments** stay until a person deletes the item.
- **Claims and leases**: releasing a claim removes it from the item and adds a release event to
  the item's history. An expired lease releases nothing and deletes nothing; another worker
  takes the item over only by asking to. `gonk.ledger.lapse.every` only records that a lease
  lapsed.
- **History** (an item's events) stays with the item and is never pruned.
- **Deleted items** move to their ledger's graveyard and stay there until a person purges them.
  A purge destroys the item but keeps a tombstone: its number, when and why it was deleted and
  purged, by whom, its size and its hash.
- **Backups**: the server keeps the newest `gonk.backup.keep` archives (5 by default), one
  every `gonk.backup.every` (24 hours by default). Each archive is a full copy, so a deleted or
  purged item stays in every archive taken before, until rotation deletes that archive: about
  5 days at the defaults.

## In a browser

Open **<http://localhost:1062/>** — `localhost`, not `127.0.0.1`: a passkey is bound to a
name, and a browser refuses an IP address as one.

- **Browse.** The front page is the first ledger you may read, open items first, with filters
  for closed and all and a title search. Each item has its own page: body, filing metadata,
  labels, links, `about` targets and comments.
- **Labels and priorities beside a list.** Their counts cover every item the current
  status, title and label filters match, including other pages. A label count
  requires that label; Exclude leaves it out. Priority counts are plain text until
  the ledger supports priority filtering. Counts load independently after the list appears,
  with one grouped read of that ledger under your grant. Without JavaScript, the
  counts link opens a separate page; the list's filters still work.
- **Several ledgers on one page.** `/l/default?ledgers=default,crew` lists the union of
  those ledgers, through the ledger's own `ledgers=` listing (ikigai-ledger 0.20): the ledger
  reads each under your grant and leaves out one you cannot read, and the page says which
  ledgers its rows are from and which it left out. Each row shows `ledger#N` and links into
  its own ledger. Paging, the status tabs, search, the label filter's links and the counts
  beside the list keep `ledgers=`, so a bookmark per project (a union plus a label filter)
  is a saved view. The page is still its own ledger's: you must be able to read it, filing
  files there, and it draws no chart, since a chart is one ledger's.
- **A listing renders fifty rows and says so.** The line above the list is the count the
  filter matched, not the count the page drew — "showing the 50 most recently updated of 411
  open items", with a link for the rest. `?limit=<n>` or `?limit=all` asks for more, up to
  500 in one render; a larger number is drawn at 500 and the line names the cap, and the
  Queue page follows the same rule (one `src/rows.rs`, ledger #480). ⚠ The bound is latency, and the number is measured: the server-side
  XSLT costs about 6 ms per row at fifty rows and about 16 ms at four hundred in ONE
  document, so a page of 410 items cost **6.5 seconds** — slow enough to read as a hung
  server rather than a slow page. Reading the ledger is not the expensive part (0.09 s for
  the whole set), which is why the page still counts everything and bounds only what it draws.
  `cargo run --release --example render-cost -- <items.ttl> [rows|all]` takes the numbers again.
  Since ledger #519 the rows are rendered in **chunks of ten** apart from the page's shell
  and spliced in (`src/render.rs`), which is the linear cost — 500 items 8.5 s → 1.9 s — and
  each chunk is a cached resource (`urn:iki:gonk:render`, keyed on the chunk's own bytes), so
  the same page again is 0.1 s. `examples/snapshot-cost.rs` times every expensive page over a
  backup archive, read-only.
- **File, edit, work.** A form on the ledger page files an item (first line the title, a blank
  line, then the body). An item page comments, edits the title, body and priority, closes with
  a reason or reopens, claims or releases, defers or resumes, labels and links.
- **Delete and purge are two acts.** *Delete* moves the item into the ledger's graveyard graph
  and leaves a tombstone; it is recoverable by hand. *Purge* destroys the content in both
  graphs and leaves only the tombstone. They are separate sections with separate
  confirmations, and each appears only for a caller whose grant holds it.
- **Query.** <http://localhost:1062/sparql> runs SELECT, ASK, CONSTRUCT and DESCRIBE over one
  ledger's graph and renders the answer as a table (or Turtle, or a boolean). Nine sample
  queries sit above the editor — one named ledger (with an explicit `GRAPH` clause, because
  each ledger is its own graph), open by priority, p1 only, a `COUNT` by `repo:` label,
  security, recently updated, items with comments, closed with their reasons, and a body-text
  search to edit. A sample fills the box and runs nothing: you press Run. A `ledger:` IRI
  reads as a CURIE (`ledger:open`, not `…/ledger#open`), with the prefix bound once above the
  table. Deployment rules can add or replace namespace bindings; the same URL answers a
  machine in the store's own formats, raw IRIs and all: `curl -H
  'Accept: application/sparql-results+json' 'http://127.0.0.1:1062/sparql?query=…'`.
  ⚠ There is deliberately **no "oldest" sample**: `dcterms:created` is when an item was
  *filed*, and a bulk migration files hundreds in one minute, so it does not say how long the
  work has waited. The page says so next to the buttons.
- **A result set is somewhere to go next, not a wall of text.** An item IRI or an item number
  in a result becomes a link to that item; a `repo:` label becomes a link that asks the ledger
  a *new* question — the open items with that label — so an item the first query never
  returned still appears. What becomes a control is decided by
  [a rule table that is itself a resource](#the-render-rules-are-a-resource), not by a list of
  blessed column names.

The face is hypermedia: server-rendered HTML with [htmx](https://htmx.org) for the in-place
updates, no single-page app and no build step. Every page is a **transform of a graph face** —
a ledger page is `urn:iki:ledger:{ledger}:items as=text/turtle`, re-serialized as RDF/XML and
rendered by one XSLT stylesheet whose templates match on `rdf:type`, server-side through
`ikigai-xslt`. It works at phone width, and its colors, refusals, status region and focus after
a swap are [`ikigai-ui`](https://github.com/ikigai-rs/ikigai-ui)'s (ledger #2834). The **Theme**
chooser in every page's header offers Auto (the system's light or dark, or high contrast when
the system asks for more), Light, Dark and High contrast. A choice is kept in that browser only
(`localStorage`, never sent), and with no script its Apply button reloads the page with `theme=`,
which the page renders. Every palette is held to its contrast floor by a test.

### Passkeys: who you are, and what that grants

An anonymous caller on this machine can READ the ledgers in `gonk.http.ledger`, and write
nothing: filing, commenting, labeling, claiming and closing all need an identity, a signed-in
passkey here or a client certificate at the QUIC door (ledger #1687). Until then the HTTP door
gave that caller the ledgers' write tokens too, so any process on this machine, and on every
machine a reverse tunnel puts the door on, could write an item into instructions for an
unattended worker. The passkey sign-in itself needs no ledger token and still runs
anonymously. Anything more than reading, such as writing, delete, purge,
another ledger, or browsing and explaining the repositories
([the `--browse` roles](#provisioning-a-browsing-identity-the---browse-roles)), belongs to an
identity:

An invite comes first: a fresh gonk has no passkey, so the system's sign-in dialog can only fail,
and until one is enrolled every page says so above its content and names the command (ledger
#1847).

```sh
ikigai-gonk passkey invite brian --ledger default=delete
```

```text
passkey invite for `brian` — grant `brian` (6 scopes) in /Users/you/.config/ikigai/gonk/grants.json
  valid for 30 minutes, once
  open  http://localhost:1062/#invite=…
```

What you will see:

1. **Open the link** in a browser on this machine. A panel, *Create a passkey for this
   server*, asks for a label (say `laptop Touch ID`).
2. **Create passkey.** The browser's own passkey sheet appears: Touch ID, a security key, or a
   phone. Approve it. The server enrols the credential's public key under the grant `brian`,
   the panel closes, and the page says *Passkey created for … (grant brian). Now click Sign in
   with passkey to use it.*
3. **Sign in with passkey**, in the header, and approve the sheet a second time. The page
   reloads showing the passkey's label and its grant in the header, *laptop Touch ID · grant
   brian* (*grants a, b* when it holds several; a screen reader hears *Signed in as laptop
   Touch ID, grant brian*), and that browser holds the grant until it
   signs out, the session's lifetime ends (`gonk.http.session_max_hours`, 12 hours by
   default), or an hour passes with no request from it (`gonk.http.session_idle_minutes`, 1
   to 60 times the lifetime in hours). A restart does not sign anyone out: each live
   session is kept in `gonk/sessions.json` (the SHA-256 of its token, never the token; its
   principal, grant, and when it was issued, last used and ends), written whole and readable
   by gonk's user only, and a restarted gonk loads the ones that have not ended.
   `passkey logout --all`, `passkey revoke` and removing the passkey still end its sessions,
   in the file as well, even when run while gonk is stopped.
   One person holds at most 8 sessions over all their passkeys
   (`gonk.http.sessions.per_person`); a sign-in past that ends their least recently used
   session, and the page says "You are signed in on 8 devices. The oldest was signed out."
   The server holds at most 1024 (`gonk.http.sessions.max`). When it is full, a sign-in ends
   sessions nobody has used for 15 minutes, never one in use; if too few have gone unused that
   long, the sign-in is refused with the minutes to wait, and no session ends. A page left
   open in a background tab sends no requests, so on a full server its session can be one of
   those ended after 15 minutes. "Reopen writes" and "Add grant" replace your own session, so
   a full server never refuses them for room.

   **Write lapses at 12 hours; reads go on.** `gonk.http.session_max_hours` takes 1 to 720
   (30 days), and every session ends that long after its sign-in (or at the idle bound). Its
   write does not last that long: 12 hours after the sign-in (or at the setting, if shorter)
   the session keeps only its `urn:cap:…:read:…` scopes and any store time budget
   (`urn:cap:store:budget:<ms>`, which changes no state), so it can still read but no longer
   write, claim or comment, until a fresh sign-in restores the rest. A grant with no read
   scope ends there. Both bounds count from the sign-in and are never moved by use: an open
   page polls, so a sliding bound would keep write alive in any open tab, or for a stolen
   cookie that polls. `/auth/session` answers `writeSeconds`, the write left (0 once it has
   lapsed), and `restore`, the scopes a fresh sign-in would give back. It also answers
   `person: { "iri", "label" }` (ledger #4745), the signed-in person: the IRI a write is
   stamped with and the label an item that person authors reads as. Every passkey of one
   person answers the same `person`, on the local and the public listener alike, while
   `label` stays the passkey's own, so a page can tell "mine" from a second device. It grants
   nothing; authority is `scopes`. A passkey that names no person answers no `person`. A fresh assertion by
   the SAME passkey reopens write without signing out (`/auth/reassert-options`, then
   `/auth/reassert`, ledger #3816): it replaces only the session the body names (`session`,
   or the `sessionId` the sign-in answered; with neither, the passkey's only session) with
   one of fresh bounds, leaves the passkey's other sessions as they are, and logs
   `op=reassert`. The cap never goes
   away: a stolen cookie still reads everything its grant covers. A value outside 1 to 720 is
   refused when gonk starts, with a sentence naming the setting, the value and the range.

The second click is deliberate. When the creation sheet closes it still holds the window's
focus, and a browser refuses a sign-in prompt from a page without focus, so gonk waits for
the click rather than chaining the two. If a sheet is canceled or times out, the page says so
and names the button to click again. A creation that did not finish leaves the invite unused,
good until it expires.

**What the system's passkey picker shows** (ledger #3387). Every gonk is the one `localhost`
relying party, so the picker lists every gonk's passkeys together. Each is created with the
label and the host as its name (*laptop Touch ID @ localhost:1062*) and the label and the grant
as its display name (*laptop Touch ID · brian*), each kept within the 64 bytes an
authenticator stores, a long label shortened with `…`. **The grant's name becomes visible in
the device's passkey manager** (and in anything that syncs it), so name grants with that in
mind; no invite, token or credential id is ever in either name. A grant or label can change
after creation, so where the browser supports WebAuthn's
`PublicKeyCredential.signalCurrentUserDetails` (Chrome does; others may not yet), each sign-in
tells the passkey manager the current label and grant. Elsewhere the picker keeps the names
the passkey was created with until it is re-created.

- **A person is what passkeys name** (ledger #4305). `clients.json` holds a `people` section
  beside `passkeys`: each person (`urn:iki:gonk:person:id:<id>`) has a label and the grant list,
  and each passkey entry names its `person` and the relying party it was registered at
  (`rp_id`, `localhost` for every passkey so far). A passkey's grants are its person's, so
  every passkey of one person holds the same authority. A `clients.json` from before this is
  migrated when the server starts, and before any `ikigai-gonk passkey` command writes it
  (under the same lock, so the backup never holds an entry that command already changed, and
  in the same write as the command's change: a command that is refused writes nothing, not
  the migration and not a backup):
  each passkey gets a person of its own carrying its label and grants (nothing is merged),
  the file is rewritten whole and the old one is kept as `gonk/clients.json.before-people`;
  a second start changes nothing. An entry from before people for a credential whose person
  already exists (put back by hand from a backup, or rewritten by an older gonk) is pointed at
  that person and holds its grants: its own are dropped, with one stderr line naming them.
  An author naming a
  passkey (every write from before) and one naming its person both read as the person's
  label. A passkey registered at another relying party is refused at sign-in, with a
  sentence saying which site it belongs to. A person IRI is principal-shaped like a passkey
  IRI: no caller may type one as an author, and one stored as typed text (no committer) reads
  as that text, never as the person.

  **A downgrade still starts.** Every migrated passkey entry keeps a copy of its person's
  grants (`grants`, and `grant` when the person holds one), rewritten whenever the person's
  grants change; this server ignores it on an entry that names a person (a start rewrites
  one that differs, saying so), and a gonk from before people (ledger-v0.18.0 through
  v0.25.0) reads it, so it starts and signs each passkey in with its person's grants, and a
  `passkey` command run by this binary while an older server still runs leaves a file that
  server reads. What a downgrade does lose: a live claim this server moved to a person
  (below) names the person IRI, which an older gonk never stamps, so its holder cannot renew
  or release it under the older binary until it lapses on its own (a re-upgrade makes it
  theirs again); and an older gonk drops `person` from any entry it rewrites (a sign-in that
  raises the counter, a grant change), which the next start of this one points back at its
  first person. Rolling back the file itself means restoring `gonk/clients.json.before-people`
  over `gonk/clients.json`, which loses every enrollment, revocation and grant change made
  since the upgrade. That first backup is never overwritten; when a later migration (a
  re-upgrade after a rollback) finds it holding a different file, the file it migrates is kept
  as `gonk/clients.json.before-people-<UTC stamp>` beside it, and the start line names that
  one. A draft saved by
  `ikigai-script` or `urn:nl:sparql` under a passkey IRI is not migrated: it stays under that
  passkey IRI and invisible to the person (it fails closed) until it is published.

  A second device for one person: `ikigai-gonk passkey invite --person <person IRI | label>`
  prints a one-time link whose passkey names that person and holds its grants from its first
  request (no grant is written; it cannot be redeemed to widen a passkey already signed in).
  Two passkeys enrolled as two people become one with `ikigai-gonk passkey attach <label> |
  --credential <id> --person <person IRI | label>`: the passkey then holds that person's
  grants, and the person it named before is kept, so what was written as it still reads.
  Revoking a person's last passkey leaves the person: the record names it, and nothing can
  sign in as it. `passkey list` prints each passkey's person.

  A label names one person. A new passkey is refused a label another passkey has, or another
  person has even when no passkey does any more, before the browser makes the passkey, and the
  invite stays good. A person's own label is free again for its next passkey. So to bring back
  someone whose last passkey you revoked, invite that person (`--person`), not a new one under
  the same name. A label holds no control character (C0, DEL, C1) and no bidirectional control;
  one stored by an older gonk is kept and signs in, and the commands print it with each such
  character spelled out (`\u{1b}`).

  A signed-in request is stamped with its passkey's **person** IRI: the author of a write,
  the `principal=` of its log lines, the holder of a claim and of a dispatcher cursor. A write
  signed by any of one person's passkeys is that person's. Writes from before keep the passkey
  IRI they were stamped with (the ledger is append-only) and read as the person's label. What
  is *held* under a passkey IRI stays its person's: at every start gonk moves each live claim
  whose `ledger:claimPrincipal` is an enrolled passkey's IRI to that passkey's person, so the
  person renews, releases and closes it (one stderr line says how many moved; release and
  takeover events keep the principal they recorded), and a person with no dispatcher cursor
  of its own reads on from the one its passkey acknowledged. The Layers page's unread cursors
  and feed subscriptions (`layers-view/cursors.json`, `layers-view/subscription.json` in the
  data home, ledger #4436) follow the person in the same way: a person takes the larger cursor
  per layer and the union of the subscriptions of every passkey that names it (a feed it
  already has keeps its own filter), written under the person at the next save, and the
  passkeys' entries stay for a downgrade. **Signing out from a page ends
  every device's session of the person**, not just this browser's (the button says "Sign out
  on all devices"); a sign-out that cannot read the person's passkeys ends nothing and says
  so, rather than answering as signed out. The page's `session` answer, its idle clock, the
  passkey add-grant asks the authenticator for, and a re-assertion are the request's own
  session's, never another device's: the door hands the passkey resource the session its
  cookie names beside the person. A sign-in or sign-out line names the person while the passkey is enrolled, and the
  passkey IRI once it is revoked.
- **One grant table for both identity doors.** A passkey is an identity the way a client
  certificate is. Both map to a grant name in `gonk/clients.json` (certificates under
  `clients`, passkeys under `passkeys`), and the grant name maps to scopes in
  `gonk/grants.json`, the one file where scope lists live. Enrol a laptop certificate and a
  passkey under the same name and they hold the same authority, and editing the grant changes
  both on the next request or connection.
- **A passkey can hold several grants** (ledger #3388). Its entry in `clients.json` is
  `"grants": ["brian", "reviewer"]`, and its scopes are the union of theirs (a grant that does
  not resolve refuses the sign-in, as one always has). The single-name form `"grant": "brian"`
  every earlier gonk wrote is still read; the next write of that entry is the list form. A
  grant is shared by every passkey that holds it, so **one person is widened by adding a grant
  to their passkey, never by editing a grant**, which would widen everyone under it.
- **Redeeming an invite while signed in** (ledger #3388) offers two choices: *Add its grant to
  the passkey you are signed in with* (the default) or *Create a new passkey*. Adding asks that
  passkey for a FRESH assertion (the system sheet, user verification required) and is refused
  without one, so a stolen session cookie plus an invite link raises nothing. The grant is
  appended to that passkey's list only. Every session of the passkey is then ENDED and one new
  session is opened from the fresh assertion (end and re-establish, not refresh), and the page
  reloads signed in with the wider grant. A grant the passkey already holds is refused and the
  invite stays good. Each widening appends `<RFC 3339 ms> gonk:PasskeyGrantAdded
  urn:iki:gonk:passkey:<credential id> label=… grant=<every grant, comma-separated> added=…
  invite=sha256:<hash of the code>` to `gonk/passkeys.log` (never the code), and if that line
  cannot be written the change is undone. `passkey list` prints each widening under its passkey.
- **Add one grant to one passkey from the command line** (ledger #3400). `ikigai-gonk passkey
  grant add <label> <grant>` (or `--credential <id> <grant>`) appends a grant `grants.json`
  already defines to that passkey's list, with no invite and no hand edit of `clients.json`.
  A grant `grants.json` does not define (or gives no scopes) and a grant the passkey already
  holds are refused, and nothing is written. Every other passkey and `grants.json` are
  unchanged. It appends the line an invite's widening writes, with `by=owner` in place of
  `invite=…`: `gonk:PasskeyGrantAdded urn:iki:gonk:passkey:<credential id> label=…
  grant=<every grant> added=… by=owner`, and `passkey list` prints it under the passkey as
  *added grant `…` by the owner (command line)*. It takes effect at the passkey's next request,
  and its sessions stay signed in: the invite path ends them because whoever holds a session
  cookie and an invite link could be asking, so it demands a fresh assertion; the box's owner
  needs no such proof. `passkey logout --all` ends them if you want that.
- **Remove one grant from one passkey** (ledger #3388). `ikigai-gonk passkey grant remove
  <label> <grant>` (or `--credential <id> <grant>`) takes that grant off that passkey and nothing
  else: its other grants, every other passkey and `grants.json` are unchanged. Its last grant is
  refused (`passkey revoke` removes a passkey). It appends a `gonk:PasskeyGrantRemoved … removed=…`
  line, and takes effect at the passkey's next request. `passkey remove-grant <label> --grant
  <name>`, the name #3388 shipped, still works and is the same command.
- **What a downgrade does to saved workspaces** (ledger #4768). Only a person whose grant can
  write is given their own workspace partition (`<data home>/workspaces/`): its save and its
  read. When you downgrade a writer to read-only (`passkey grant add` a read-only grant, then
  `passkey grant remove` the write one), the versions they saved stay on disk, nothing deletes
  or exports them, and they KEEP THE READ of their own workspaces: they can still list and open
  every version they saved, from their next request on, and no session ends. They cannot save
  more: a save is refused, naming the grant it lacks (`urn:cap:ui:workspace:write:*`). They
  never read anyone else's workspaces. A read-only person who never saved anything holds no
  workspace grant at all, as before. Upgrade them back to write and they save again, the next
  version on top of the ones they kept.
- **List and revoke** (ledger #313). `ikigai-gonk passkey list` prints every enrolled passkey:
  its label, grants, credential id and IRI, then each grant's scopes as stored (ledger #3401).
  `ikigai-gonk passkey revoke <label>` (or `--credential <id>`, which a label two passkeys share
  requires) removes that one entry from
  `clients.json`, with no restart, and the passkey's live sessions are DELETED, not just
  refused (ledger #1824): enrolling the same credential again, or restoring `clients.json`
  from a backup, never brings one back, and only a new sign-in opens a session. It appends one line to
  `gonk/passkeys.log`, `<RFC 3339 ms> gonk:PasskeyRevoked urn:iki:gonk:passkey:<credential id>
  label=… grant=…`, after the change, so the record never claims a revocation that did not
  happen. A malformed `clients.json` is refused and left exactly as it is, and the file as it
  will be is checked against what both doors read before it replaces the old one (atomically),
  so the command cannot be the edit that leaves a door reading garbage. `grants.json` is left
  alone, as `client remove` leaves it: a grant name may be shared. The running server reads
  that line (the command runs in another process), which is how the sessions end.

  ★ **A person's invites end with that person's last passkey.** Revoking it also cancels every
  outstanding `passkey invite --person` link for that person, and the answer says how many and
  prints the command for a new one. While the person has another passkey nothing is canceled;
  the answer then names each outstanding invite and the command that cancels it. If
  `gonk/invites.json` cannot be read or written, the passkey is revoked all the same and the
  command exits non-zero saying so.
- **List and cancel invites.** `ikigai-gonk passkey invite --list` prints each outstanding
  invite: a short id, when it expires (UTC), and the person it enrolls a passkey of, or the
  grant it gives. The code is never printed, because it is not stored; the id is the start of
  its SHA-256 and opens nothing. `ikigai-gonk passkey invite --cancel <id>` cancels that one,
  and its link is refused from then on. Each canceled invite, by either command, is one line in
  `gonk/passkeys.log`: `<RFC 3339 ms> gonk:PasskeyInviteCanceled <passkey IRI, or - when
  canceled by its id> label=… grant=… invite=sha256:<hash of the code> by=owner person=…`
  (`person` only for a person's invite). An invite for a person who had a passkey when it was
  made enrolls nobody once that person has none, however the passkeys went (a hand edit of
  `clients.json`, `passkey attach` to someone else); the list says so beside it.
- **Sign out everywhere** (ledger #1824). `ikigai-gonk passkey logout --all <label>` (or
  `--credential <id>`) ends every session of one passkey and leaves it enrolled: it appends a
  `gonk:PasskeySessionsEnded` line to `gonk/passkeys.log`, and the server ends the sessions at
  its next signed-in request or sign-in, with no restart. A signed-in page can do the same for
  its own person with `POST /auth/logout-all` and no body (its cookie names the session); a
  caller that holds a session token may send it as the body instead.
- **Sign-ins and sign-outs are logged** (ledger #1824), in the log segment beside the door
  lines (ledger #383), whatever `gonk.log.access` says: `urn:iki:gonk:class:Login` or
  `…:Logout`, the passkey resource, then `door`, `outcome`, `principal` (the passkey's person
  IRI, ledger #4305; the passkey IRI once it is revoked; `anon` for a refused sign-in), `credential=https://ikigai-rs.dev/ns/log#passkey`, `passkey` (the credential id),
  `sessions` and, on a logout, `why` (`logout`, `logout-all`, `revoked`, `unenrolled`,
  `expired`, `idle`, `widened`). Adding an invite's grant while signed in is a Login entry for the
  resource `add-grant` (ledger #3388). A session token is never written. `gonk/passkeys.log` is not a second
  copy: it is the channel `passkey revoke` and `passkey logout --all` use to tell a running
  server, and `gonk/sessions.json` is the live session table, state rather than history.
- **A ledger page your grant does not reach is a `403`, in one of two sentences** (ledger
  #2021). Signed out: *Sign in to read the ledger "ventures".*, followed by where the sign-in is
  (the header of every gonk page). Signed in: *Your passkey's grant doesn't include the ledger
  "ventures".*, and no word about signing in, which would cure nothing. Either way the grant it
  needs comes last, on its own line, for the operator. The door decides which from the request's
  principal, which it carries on reads as well as writes.
- **A browser that navigates to an error gets it as a gonk page** (ledger #2021,
  `src/refusal.rs`): the usual header, navigation and styles around it, and the status
  unchanged. Signed out and refused something a sign-in could cure, the page says the signed-out
  sentence and carries **Sign in with passkey**, which takes focus; signing in reloads the page,
  so you land on the address you asked for. Signed in, it says what the grant lacks and the
  grant it needs, with no sign-in. Anything else (a `404`, a `429`, a `5xx`, a cross-site
  write) is the same page with the status as its heading and the message under it. curl, a
  script's `fetch` and htmx get what they got before: the sentence as text, or `ikigai-web`'s
  minimal page. ⚠ A browser sends the fetch metadata this keys on (`Sec-Fetch-Mode`) only to
  `localhost` or HTTPS, so over plain `http://` on a LAN address the page is the minimal one.
- **An identity is strictly stronger than anonymous.** A signed-in caller holds the anonymous
  grant plus its own, and `passkey invite` refuses a grant that adds nothing, such as
  `--ledger default=read` on a ledger anonymous already reads (`=write` adds to it, since
  anonymous only reads: ledger #1687). The anonymous
  grant includes running and reading PUBLIC scripts; publishing one takes
  `--script <name>=publish` ([scripts](#scripts-saved-queries-and-plans-ledger-939)).
- **A signed-in write carries its author.** The door mints the session's principal — the
  stable IRI of the passkey's person `urn:iki:gonk:person:id:<id>` (ledger #4305; before it,
  the passkey's own `urn:iki:gonk:passkey:<credential id>`), never the label — into the
  request's capability (`urn:cap:principal:<iri>`, ikigai-core 0.1.93, ledger #1077), on
  reads and writes alike, and the ledger stamps it as the write's committer and verified author
  (file, comment, close, reopen, delete, purge). The page renders that IRI as the
  person's *current* label from `clients.json`, or its id once the person is gone; the store holds only the IRI, so a relabel rewrites nothing. A form field named
  `author` is refused: the door names the author, a submitter may not. An anonymous caller
  is nobody and its writes stay unattributed, as before. The mechanical route
  (`POST /iki/ledger/append`) is unchanged — it carries the `principal` too, and the ledger,
  which declares `author` and not `principal`, ignores it.
- **The invite is the registration's trust anchor.** No attestation is parsed. The question
  that matters is whether this person was invited, and a single-use, expiring code answers it.
  The server stores only the code's SHA-256.
- **Verification** is `ikigai-passkey`'s: ES256, the exact origin `http://localhost:<port>`,
  RP ID `localhost`, a single-use challenge, user verification required, and a signature
  counter that must not go backwards.
- **The session token travels only in an `HttpOnly` cookie** (ledger #1591, #4542). The
  server sets it (`HttpOnly; SameSite=Strict`, and `Secure` on the public origin) when
  `/auth/login`, `/auth/add-grant` or `/auth/reassert` opens a session. Their JSON answers name
  the session by `sessionId`, the token's SHA-256, and never carry the token itself, so no
  script on the page, and nothing that logs response bodies, sees a bearer credential. The page
  names no token: the server reads the session from the cookie. A caller that holds a token
  some other way may still send it as the body of `session`, `logout` and `logout-all`, or as
  the `session` field of `add-grant-options`, `add-grant` and `reassert`.

### The headers every page carries

The HTTP door sends `ikigai-web`'s page preset, `SecurityHeaders::html_door` (ledger #2137):
`Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self'; object-src
'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'`, `X-Content-Type-Options:
nosniff`, `Referrer-Policy: no-referrer`, and `Cross-Origin-Opener-Policy: same-origin`. No page
uses inline script or style, and htmx's injected indicator `<style>` is turned off. Two kinds of
row replace the CSP with their own, on that row alone: a layer file (a sandbox) and the toolbox
(below). `tests/html_door_2137.rs` pins all three.

### A phone through a TLS proxy: the public origin

The HTTP door is plain `http://localhost`, and its passkeys are bound to `localhost`. To act
from a phone that reaches this machine through a TLS proxy — `tailscale serve` gives
`https://<host>.<tailnet>.ts.net` and forwards it to loopback — give gonk a SECOND loopback
listener that only the proxy points at, and the origin it answers as:

```toml
gonk.http.public_origin = "https://box.tail1.ts.net"
gonk.http.public_bind   = "127.0.0.1:1063"
```

```sh
tailscale serve --bg --https=443 http://127.0.0.1:1063
```

Proxied traffic is told apart by the PORT it arrives on, never by its `Host` header: behind a
loopback proxy every peer is loopback, so the public listener trusts no peer.

- **No anonymous grant at all** there: a caller holds only what its signed-in person holds,
  whatever `Host` it sends (`Host: localhost` at the public port is answered `421`).
- `Host` must be the origin's host, and a write's `Origin` must be the origin (a write with no
  `Origin` is refused there).
- The session cookie carries `Secure`.
- The relying party is the origin's full host (`box.tail1.ts.net`; never a parent domain,
  since `ts.net` is a public suffix). Each passkey's stored `rp_id` decides where it signs in:
  the local listener takes only `localhost` passkeys, the public one only passkeys registered
  at its host.
- **Every invite prints the public link too.** Under its `open  http://localhost:…` line,
  `passkey invite` prints `or    https://box.tail1.ts.net/#invite=…`. The local link makes a
  `localhost` passkey and the public link makes a passkey for the public origin. Each passkey
  signs in only where it was made, so send the public link to someone who is not at this
  machine.
- **A brand-new person** (ledger #5369): `ikigai-gonk passkey invite dana --ledger team=write`
  writes the grant `dana` and prints both links. Send dana the public one. Dana opens it on
  their own device, types a label, chooses **Create passkey**, then **Sign in with passkey**,
  and reads and writes `team` and nothing else. Other ledgers answer `403` and are not on the
  ledger list or in the menu. **Sign out on all devices** ends dana's sessions, and the same
  passkey signs in again. The link works once, for its `--minutes` (30 by default). A used,
  canceled, expired or made-up link is refused before any passkey is made, always in the same
  words: *this invite is not valid — it was never issued, it has been used or canceled, or it
  has expired; ask the person who sent it to you for a new one*. The message names no person
  and no grant.
- **A second device of an EXISTING person**: `ikigai-gonk passkey invite --person <person>`
  makes the invite, opened at `https://box.tail1.ts.net/…`, so the phone's writes, claims and
  cursors are the same person's as the laptop's.
- `tests/browser/public_invite_5369.mjs` runs a new person's whole path through a real TLS
  proxy with a virtual passkey. It makes its own certificate and key.

The local listener is unchanged (`localhost`, anonymous read for local processes, no
`Secure`), as are the QUIC door and the loopback-only bind rule; gonk does not terminate TLS
itself. Both keys or neither: a malformed or non-`https://` origin, a non-loopback bind, a bind
on the HTTP door's own port, or one key without the other refuses the start with a sentence
saying why. `tests/public_origin_4367.rs` pins all of it.

### What the HTTP door refuses a browser

A door that grants writes to whatever reaches loopback also grants them to any web page open
on the machine: a page on any site can `POST` a form to `http://127.0.0.1:1062/` without a
preflight. So the capability is computed per request, and two browser-only signals turn it
into a **refusal** before the request reaches anything it names — `403`, or `421 Misdirected
Request` for the second:

- a write whose `Origin` or `Sec-Fetch-Site` names another site (`same-site` included: a page
  on another port of `localhost` is another origin). A local process such as `curl` or a
  script sends neither header, so it is unaffected;
- a request whose `Host` is not `localhost`, `127.0.0.1`, `[::1]` or the bound address's own
  IP (with this port), reads included. That is the DNS-rebinding defense, and it answers
  `421`: the request names a server this one is not, which is a different fact from "not
  allowed" (ledger #2). The bound IP counts because a `gonk.bind` of another loopback address
  (`127.0.0.2:1070`) is admitted, and `localhost` does not reach it (ledger #1045). Only the
  bound one joins: a door on `127.0.0.1` still refuses `127.0.0.2`. The startup banner prints
  the URL that reaches the bind — `http://localhost:1062/` for `127.0.0.1`, the IP literal
  otherwise (`http://127.0.0.2:1070/`, `http://[::1]:1062/`) — and says when passkeys cannot
  work there, since WebAuthn refuses an IP address as a relying party.

★ **Refused, not "given nothing"** (ledger #864, R2; PENDING item 2). Until then both cases
computed an EMPTY capability, and an empty capability is still offered every action that
requires nothing: the pages, and the passkey ceremonies. Audit round 4 used that to fill the
passkey challenge table from another site with 256 form posts and lock every real sign-in
out for five minutes, renewable. Those requests are now REFUSED (`403`, or `421` for the
`Host`) at the edge
(`EdgeConfig::admit_fn`, `doors::http_admit`, ledger #879), before `ikigai-web` answers
anything — so a refused request no longer learns the declared verbs from `OPTIONS` or the
contract of the capability-free actions from `?description`, which the library answers
without dispatching. The capability carries the same refusal as a marker that the admission
overlay (`crate::admit`) answers with `Denied`, one decision in two places. A cross-site
`OPTIONS` counts as a write: a browser sends one only as the preflight of a cross-site write,
which would be refused.

★ **A GET from another page is not "just a read" either** (ledger #880). A site ignores the port,
so a page on `http://localhost:8090` is SAME-SITE with gonk: the browser sends gonk's
`SameSite=Strict` session cookie with every request it makes. Through `ed43af3` such a page
could GET `/k?c=source urn:repo:R:explain:P` (or `:review:`, or `/llm/coder/ask?prompt=…`)
from an `<img>` or a `fetch` and spend the signed-in identity's inference, archiving the
answer. The line is now ORIGIN, port included, read off `Sec-Fetch-Site` (`same-origin` and
`none` are gonk's own), `Origin`, and — only from a browser that sends no `Sec-Fetch-Site` —
`Referer`:

| who sent a GET | what it gets |
| --- | --- |
| gonk's own page (htmx: the Explain and Review buttons), an address a person typed, a client with no browser (`curl`, a script) | the caller's whole capability, as before |
| another page NAVIGATING here (a link from the CMS, GitHub or a chat; a `method=get` form; `location = …`) | the READ half of the caller's capability (`admit::FOREIGN_PAGE_KEEPS`): the ledger, store-read and browse-read tokens, and `urn:cap:annotate`; never `urn:cap:net:*`, `urn:cap:exec:*` or anything not on that list. A page renders, with its forms; a derivation answers `403` and says why |
| another page LOADING this (an image, a script, a `fetch`, a frame) | a `403` at the edge: nothing gonk serves is meant to be embedded in another page |

★ **Why authority, and not a list of routes or of resources.** A side effect is reached by more
than one path (the `/k` adapter, the mechanical `/repo/R/explain/P` mapping, a page's own
sub-request), and a resource added tomorrow is on no list. The capability travels with every
sub-request into the hub unchanged, so a GET that cannot carry net authority cannot derive by
ANY path, and the kernel's own `requires` checks enforce it. Every GET with a side effect found
on 2026-10-09 needs a dropped token: `urn:repo:{root}:explain[:{path}]`, `:review:{path}`,
`:judge:{path}`, `:judge-finding:{id}` (Source and Exists), `:pr:{n}:explain`, `:pr:{n}:review`,
`urn:iki:gonk:review:pass` and the `urn:llm:` mount itself (net: inference, and the archive and
findings writes that ride on it); `urn:repo:{status,log,branch}`, `urn:repo:pr:*` (and browse's
PR rows, which resolve them) (exec: programs, and `gh`'s calls to GitHub). One write is left to a navigation on purpose: a browse READ re-anchors annotations
whose file drifted, a deterministic repair any reader triggers. `urn:iki:gonk:render` needs no
token at all, and is bounded on its own (see the hub resources below).

★ **There is no challenge table to fill** (ledger #2804). With cross-site posts refused, every
caller that can still mint a challenge is on THIS machine and arrives from loopback, and the
only origin a ceremony is accepted from is this server's own — so neither a per-origin nor a
per-IP bound separates an attacker from the person signing in. Through 44c1d03 the server held
every challenge it issued and refused the 257th, so a local process could lock sign-in out for
five minutes, renewably. A challenge is now SEALED instead: its purpose and expiry under an
HMAC keyed by this server, held nowhere until it is answered. Only an answered challenge is
remembered (until it expires, so it is single-use), and only a passkey's signature or a spent
invite answers one, so minting any number of challenges costs no memory and refuses nobody.

**And a write may not name someone else as its author** (ledger #864, R4; since ledger #2836 the
committer model of `ikigai-ledger` 0.15, see [Who wrote it](#who-wrote-it-a-committer-and-a-verified-or-claimed-author)).
A write with a principal may send only that principal, or an author it is enrolled to claim, on
every route (the mechanical `POST /iki/ledger/append?author=…`, the QUIC door); the form adapter
refuses the field outright. Anything else, plain text included, is refused with the remedy. The rule binds the
`author` ARGUMENT, and a raw store write passes none: through 1d02e53 a ledger writer could
`INSERT DATA { GRAPH <urn:iki:ledger:graph:default> { … ledger:author "urn:iki:gonk:passkey:…" } }`
through `urn:iki:store:graph-update` and the item page rendered that passkey's label. Since
ledger #878 the door refuses a raw store write to a ledger graph — see
[Raw store writes](#raw-store-writes).

**A write that names no author is its committer's** (R4 option (b), 2026-10-08; ledger #2836).
The ledger stamps the capability's principal, a signed-in session's passkey or the QUIC client's
`urn:iki:host:gonk:client:<fingerprint>`, as `ledger:committer`, and as the verified author when
no `author` is sent.

### SPARQL: the editor page, and the SPARQL 1.1 Protocol

`/sparql` is two faces of one resource, chosen by what the caller asks for.

**Asked for a results or RDF type** (`Accept: application/sparql-results+json`, or `as=`), it
is the **SPARQL 1.1 Protocol** over [`urn:sparql:*`](#sparql-as-resources-urnsparql), under the
request's own capability — the anonymous grant, or the signed-in passkey's. Naming no ledger,
the dataset is the union of every graph that capability may read: an anonymous caller's
ledgers, plus whatever a passkey's grant names (the browse graph, for `--browse read` or
`--browse-graph read`). `ledger=` narrows it to one ledger's graph, `graph=` to the graphs
named.

```sh
curl -s -G http://127.0.0.1:1062/sparql -H 'Accept: text/csv' \
  --data-urlencode 'query=SELECT ?g (COUNT(*) AS ?n) WHERE { GRAPH ?g { ?s ?p ?o } } GROUP BY ?g'
curl -s http://127.0.0.1:1062/sparql -H 'Accept: application/sparql-results+json' \
  -H 'Content-Type: application/sparql-query' --data-binary 'ASK { ?s ?p ?o }'
```

- **GET** `?query=`, **POST** form-encoded (`query=`) and **POST** `application/sparql-query`
  all answer alike; any other POST body is a 400.
- ⚠ **A POST is a read, declared as a Sink.** `ikigai-web` maps every POST to `Sink` and has no
  seam for a host to route one to a Source, so the protocol's POST forms arrive at this
  resource's Sink action, which reads the query from the body and writes nothing. The manifold
  shows that action and says so. (The standalone `ikigai-web` answers its own `/sparql` POST
  outside that mapping.)
- `default-graph-uri` and `named-graph-uri` are **refused, not ignored**: the store's dataset is
  one set of graphs that is the default graph and the named graphs at once, so the two cannot
  be honored separately. Use `graph=`, or `GRAPH <iri>` in the query.

**Asked for HTML**, it is the editor page, and the rest of this section is about that.

`/sparql` never touches the store's whole-dataset doors. A query runs at
`urn:iki:store:graph-{select,ask,construct,describe}` with `graph=` set to the chosen
ledger's graph and **the caller's** capability. The store sets that graph as the query's entire
dataset before evaluation, so there is nothing else to see, and a grant naming one ledger
cannot read another. `FROM` and `FROM NAMED` are refused rather than silently overridden; the
page says so. It is read-only: an update is not a query form it runs.

⚠ The confinement to ONE graph is **this page's**, not the endpoint's. Since `ikigai-store`
0.2.5 a scoped read takes a whitespace-separated SET of graphs, so a caller holding a read
token for each can join across them — a ledger and the browse graph, say — by calling
`urn:iki:store:graph-select` directly; `FROM` stays refused over a set as much as over one
graph, and `GRAPH <g>` for a `g` outside the issued set matches nothing rather than erroring.
This page has no graph selector yet, so it shows that join as an example and does not offer to
run it (`web::CROSS_GRAPH`).

### How deep and how long a SPARQL text may be

Through `b16f79c`, one GET of `/sparql/results?query=SELECT * WHERE { FILTER(((…3000 parentheses…1…))) }`
**aborted gonk** (ledger #915): the SPARQL parser reads nesting by recursion, and a stack overflow
in Rust is not a panic, it ends the process. Every door reached it — the editor page and its
fragment, the protocol face, `/iki/store/graph-*`, `/sparql/select`, `/k`, the socket, QUIC, and
the review space's `match` — and so did a query with no nesting at all: `{} UNION {} UNION …`,
`1*1*…`, `1+1+…` or a path `a/a/…` is a left-deep tree the parser or the store walks by recursion,
and 6.5 KB of `+1`s was enough. gonk now holds two bounds and one size, all measured with
`cargo run --release --example sparql-depth` (which runs each probe in a child process):

- **Nesting: 64** (`sparql::MAX_NESTING`). `(`, `{`, `[`, `<<` and a negating `!`, mixed,
  outside strings and comments. `!` is the one prefix operator the parser reads by recursion, so
  `!!!…1` nests with no bracket (6,000 aborted a 2 MiB release parse); each one counts until the
  group holding it closes, and `!=` is not one. On a 2 MiB thread a release build aborted past 885 parentheses and a debug build
  past 99 nested blank-node lists; gonk's own queries, its sample queries and the gonk Book's nest
  under 10. The count is an UPPER bound by construction: the parser may read `<` as an IRI or as
  less-than, so the scan runs every reading at once and counts a closer only where every reading
  is in code — `FILTER(?a <(((…)))> 2)` cannot hide its parentheses inside an "IRI".
- **Length: 32 KiB for a CALLER's query** (`sparql::MAX_QUERY_BYTES`), because no bracket count
  sees a chain. Not applied to an update: the ledger and the browse family write long literals
  through `urn:iki:store:graph-update` themselves. ★ And not applied to gonk's OWN sub-requests
  (ledger #965): `ikigai-ledger` reads every open item's labels, links and comments in one
  `VALUES` at about 51 bytes an item, so past some 650 open items that query is over 32 KiB, and
  with the bound at every depth the home page, `/l/default` and `urn:iki:ledger:next` all
  answered `400`. A flat `VALUES` builds no deep tree, and the 64 MiB stacks are the margin.
- **Thread stacks: 64 MiB** (`stack::THREAD_STACK_BYTES`), for every thread that serves a request:
  the HTTP runtime's workers and blocking pool, the socket's thread per connection, and the QUIC
  runtime's workers. The last two are spawned inside `ikigai-ipc` and `ikigai-quic`, which take no
  size, so `main` sets the process's default for a thread spawned without one before any thread
  exists. The densest chain measured (a path, two bytes a step) costs a release build about 1.5 KB
  of stack a step, so a query at the length bound needs about 24 MiB.

A refusal is `400` at the HTTP door and `InvalidArgument` everywhere else, and comes before any
parse. Both bounds are enforced in the hub, around the store and the review space
(`sparql::bounded`), so they hold for every door: nesting at every depth, length at depth 0 — a
request a door issued, since every door reaches the hub at the hub's depth 0. An endpoint that
forwards a caller's text in a sub-request checks the length itself: the editor page refuses before
its own `spargebra` parse, and `urn:sparql:*` before it reads the caller's readable graphs.

**What it costs.** A stack is reserved address space, not memory: an idle 64 MiB thread costs what
an idle 2 MiB one does. A deep request leaves the pages it touched with its thread, so the worst
case is 64 MiB times the threads serving at once — one tokio worker per core, the blocking threads
in use, one thread per open socket connection — and a request inside both bounds touches well under
half of it.

⚠ **What this does not cover.** The 64 MiB arithmetic is a release build's; a debug build's frames
are several times larger and only the nesting bound protects it. A chain inside the length bound is
answered — but a PATH chain costs the store cubic time (2,000 steps took 168 s in a release
build), so a 4 KB query could hold a core for minutes, and operator chains are quadratic. Since
`ikigai-store` 0.2.8 that is bounded in TIME as well (next section). Any other recursion over
caller input that neither bound names is only made to need a longer input, not prevented. And since
0.2.7 the store parses and evaluates on a thread of its own (16 MiB plus 512 bytes per byte of
query), not on these 64 MiB stacks: a release build holds every chain up to the store's algebra
bound there, but a DEBUG build aborts past 405 terms of `1*1*…` (reported to the store).

★ **When `ikigai-store` releases its own pre-parse bound** (ledger #915), it supersedes this
scan for the store's doors. The scan stays: it is one linear pass at the edge, and it also covers
the two parses that are not the store's (the editor's, and the review space's `match`).

### How long a SPARQL query may run

`ikigai-store` 0.2.8 evaluates every query within a time budget, and answers a caller who runs past
it with a typed timeout (`503` here), never a partial result: **5 s** for a capability holding no
budget grant, up to **120 s** for one holding `urn:cap:store:budget:<ms>`, 120 s for root. A
request's own `budget=<ms>` can only lower that. The store also refuses a query of more than 32
joined patterns or 1,024 algebra nodes before planning it, which caps the planner's cubic cost.

**An anonymous caller gets 1 s** (ledger #964, #979): `gonk.http.anonymous_sparql_budget_ms`,
from 1 to 5000, default 1000. An anonymous loopback caller can read the configured ledgers, so it
can send a query that costs nothing to write and minutes to answer. A `VALUES` cross product
carries its own data and needs no graph, and over the reading room's twin of this door 1.3 KB of one
answered 272 MB after 11.2 s. So gonk stamps `budget=` onto the SPARQL an anonymous caller sends,
on every route it can send it by: `/sparql/select` and the other `urn:sparql:*` forms, the
store's `/iki/store/…` doors, the editor page's protocol face and its results fragment, and `/k`.
A caller's query that travels INSIDE another request (a script's run, a step of an ad hoc plan at
`urn:plan:eval`, the dry run of `urn:nl:sparql:check`) never passes that door, so those three are
held to the same budget on the task instead (`budget::within_run`, ledgers #1175 and #1210).

- **Where**: at the one place every door's request enters the hub (`doors::HubSpace`), by the
  endpoint it reaches (the store's ten SPARQL ids and the four `urn:sparql:*` forms), so the
  spelling of the IRI does not matter. The hub's own sub-requests never pass there, so **gonk's
  own queries are never capped by it**: when an anonymous caller opens a page, the ledger's queries
  run under the store's 5 s base. Measured on a RocksDB store restored from the live archive
  (361,607 quads, release build, `examples/door-budget-cost.rs`): the heaviest ledger read is the
  listing at 76–87 ms cold (`items`, and `items status=all limit=100000` at 82 ms), `next` 28 ms,
  and the SPARQL page's nine sample queries 2–8 ms each.
- **Who**: a request with no live passkey session. The door marks its capability
  (`urn:iki:gonk:door:anonymous-budget:<ms>`, a door marker no grant may name), and an HTTP caller
  cannot narrow the capability the door computes, so it can neither forge the mark nor drop it.
  A signed-in caller gets the store's base. The socket is the owner (root). QUIC callers are
  authenticated by certificate and get their grant's budget.
- **And inside an anonymous SCRIPT RUN** (ledger #1175): a run evaluates the script's query in a
  sub-request under the run's attenuated capability, which no longer carries the marker, so the
  run's wrapper (`crate::script`) carries the budget on the task and the store's overlay in the
  hub stamps every evaluation made within the run. See
  [Scripts](#scripts-saved-queries-and-plans-ledger-939).
- **The stamp OVERWRITES.** A caller's own `budget=` is kept only when it is an inline whole number
  no larger than the door's, so it can lower the budget and nothing else. A larger, zero, malformed
  or by-reference value is replaced. (`ikigai-sparql` reads a by-reference `budget=` as no budget
  and falls to its ceiling. `ikigai-store` refuses one. The stamp relies on neither.)

**How large an answer may be** (ledger #970, #993). Since `ikigai-store` 0.2.9 every answer is
bounded in size too: **100,000 rows and 16 MiB** of serialized answer for a capability holding no
`urn:cap:store:answer:<rows>` / `urn:cap:store:answer:bytes:<bytes>` grant, up to 10,000,000 rows
and 1 GiB for one that does, the ceiling for root. Past either bound the query is refused
(`InvalidArgument` on `query`, "refused, not truncated"), never cut short, and `max_rows=` /
`max_bytes=` can only lower it. **An anonymous caller gets the base**, and gonk stamps nothing
lower: the largest answer it can legitimately ask for is the whole ledger graph, measured
2026-10-10 on the 2026-10-09 archive at 13,375 rows and 4,986,073 bytes of SPARQL JSON, inside the
base 7.5 times over on rows and 3.4 on bytes. A signed-in caller gets the base too, unless its
grant in `gonk/grants.json` carries the answer grants, which `grants.json` accepts (they raise a
size toward the ceiling and grant nothing to read). `tests/door_budget_964.rs` pins the refusal on
every route.

⚠ **What it does not bound.** The budget answers the CALLER at 1 s. An evaluation that oxigraph
cannot cancel partway (an aggregate, `ORDER BY`, a join's build side) keeps a core until it
finishes, and the store refuses ALL SPARQL while a quarter of the cores are held that way. That
cap is per store, not per caller, so an anonymous caller that keeps it full also refuses gonk's own
ledger reads and the backup until its runaways end. That is the store's design, and is reported
there.

### Routes

| path | resource | |
| --- | --- | --- |
| `/` | `urn:iki:gonk:page:home` | the first readable ledger |
| `/l` | `urn:iki:gonk:page:ledgers` | every ledger this grant may read, with its open and total counts: the header menu's "All ledgers" |
| `/dashboard` · `/dashboard/ledgers` · `/dashboard/agents` | `urn:iki:gonk:page:dashboard` · `…:dashboard:ledgers` · `…:dashboard:agents` | the Ledgers and Agents tabs for every ledger this grant may read. Ledgers charts open and closed items and links each nonzero stuck count to Doctor. Agents lists the agents. `/dashboard` is the first tab |
| `/decision` | `urn:iki:gonk:page:decision` · `urn:iki:gonk:decision` | what waits for your decision across every ledger this grant may read: the open `needs-person` items, then the hand-backs (and the review Queue's row), each where you may decide. `as=application/json` (or the second IRI) is the same rows and parts as data (see "Waiting for your decision") |
| `/decision/rows` · `/rev/decision` | `urn:iki:gonk:fragment:decision` · `urn:iki:gonk:fragment:rev:decision` | the decision page's body without the frame, and its change token (from memory, no store read), which the page polls every 15 s |
| `/workspace/{+iri}` | `urn:iki:gonk:ui:door:page:workspace:{+iri}` | a workspace in ikigai-ui's shell, its panes lenses, read as the caller. A navigation with only the cookie gets the shell and a note; the page's script fetches the workspace signed |
| `/workspace-region/resource/{+iri}` | `urn:iki:gonk:ui:door:region:workspace:resource:{+iri}` | the workspace's screen alone, what that script fetches (`403` unsigned or for another person's workspace) |
| `/workspace-sink/resource/{+resource}` | `urn:iki:gonk:ui:door:sink:workspace:resource:{+resource}` | the screen's forms (`…:edit`, `…:revert`, `…:copy`) posted to the store, signed; `404` for any name that is not a workspace's. Saving from the page waits on ikigai-ui's host fetch hook (ledger #4771) |
| `/lens/name/{lens}/resource/{+iri}` · `/ui/view/resource/{+iri}` | `urn:iki:gonk:ui:door:lens:{lens}:resource:{+iri}` · `urn:iki:gonk:ui:door:view:resource:{+iri}` | one lensed view as a page in the shell, for the lenses served (ikigai-ui's `contact-graph`, `contact-table`, `contact-list` and `graph`; any other is `404`, in the path or in a `lens=` argument; a stored pane naming one says in words that it is not served here, and a save through the page naming one is refused); a resource's view, through `graph` |
| `/ui/{tokens.css,shell.js,htmx,scene-renderer.js,base.css}` | `urn:iki:ui:…` · `urn:iki:gonk:ui:door:artifact:…` | the shell's artifacts. Nothing else of ikigai-ui's space is reachable by name: the workspace page's own names resolve only inside its level |
| `/dashboard/panel/ledgers` · `/dashboard/panel/agents` | `urn:iki:gonk:fragment:dashboard-panel:ledgers` · `…:agents` | one tab's panel, what an open Dashboard fetches once on a switch to it |
| `/dashboard/chart/{ledger}` · `/dashboard/agents/{ledger}` · `/dashboard/agents-note` | `urn:iki:gonk:fragment:dashboard-chart:{ledger}` · `…:dashboard-agents:{ledger}` · `…:dashboard-agents-note` | what an open Dashboard polls every 30 s for the tab it shows: one chart with its stuck count, or one agent table and the minute the tables are as of; `If-None-Match` answers 304 while unchanged |
| `/dashboard/cache` · `/dashboard/system` · `/dashboard/panel/{cache,system}` · `/dashboard/part/{part}` | `urn:iki:gonk:page:dashboard:{cache,system}` · `urn:iki:gonk:fragment:dashboard-panel:{cache,system}` · `urn:iki:gonk:fragment:dashboard-part:{part}` | the operator's two tabs, their panels and each part as polled; each answers `403` without its capability |
| `/l/{ledger}` · `/l/{ledger}/items` | `urn:iki:gonk:page:ledger:{ledger}` · `…:fragment:items:{ledger}` | a ledger, page and fragment, with the chart of its counts under the status line |
| `/l/{ledger}/item/{id}` · `…/card` | `urn:iki:gonk:page:item:{ledger}:{id}` · `…:fragment:item:…` | one item, including its close condition and what is missing when declared |
| `/l/{ledger}/doctor` | `urn:iki:gonk:page:doctor:{ledger}` | the ledger's read-only diagnosis and remedies. `#stuck` lists open items whose close condition needs a person |
| `POST /act` | `urn:iki:gonk:act` | a form, as one ledger action |
| `/sparql` · `/sparql/results` | `urn:iki:gonk:sparql` · `…:fragment:sparql` | the editor page and its results; with a results `Accept`, the SPARQL 1.1 Protocol (GET, and POST as a read) over `urn:sparql:*` |
| `POST /auth/{op}` | `urn:iki:gonk:passkey:{op}` | passkey ceremonies and sessions |
| `/display-rules` | `urn:iki:gonk:display-rule` | the deployment display-rule table, as Turtle |
| `/l/{ledger}/group/label/{key}` | `urn:iki:gonk:page:group:ledger:{ledger}:label:{key}` | one label group, with state counts under the viewer’s grant |
| `/render-rules` | `urn:iki:gonk:render-rules` | result controls and IRI abbreviation rules, as Turtle |
| `/view/{name}` | `urn:iki:gonk:view:{name}` | a named view: whatever its target answers, under your own grant (see "Named views") |
| `/views` · `POST /views/save` | `urn:iki:gonk:page:views` · `urn:iki:gonk:views:save` | the Views page: the named views in force and the views space's status, and with the declaration's write token a form to add, change or remove each (see "The Views page") |
| `/static/tokens.css`, `/static/shell.js`, `/static/htmx.min.js` | `urn:iki:ui:tokens.css`, `urn:iki:ui:shell.js`, `urn:iki:ui:htmx` | `ikigai-ui`'s tokens, shell script and htmx, by their own names (ledger #2834) |
| `/static/{name}` | `urn:iki:gonk:asset:{name}` | `gonk.css`, `proof.js` (the session's proof-of-possession client, loaded before `gonk.js`), `gonk.js`, `workspace.js` (the workspace page's signed read) |
| `/browse` | `urn:iki:gonk:page:browse` | the repositories this grant may read |
| `/urn:repo:{root}:description` | `urn:repo:{root}:description` | a browse root's description, which harness packs' shapes are checked against (see "Harness packs") |
| `/harness` · `/harness/{control,guide,incident}/{id}` · `/harness/coverage/{name}` · `/harness/firing/{date}` | `urn:iki:gonk:page:harness` · `urn:iki:harness:{control,guide,incident}:id:{id}` · `urn:iki:harness:coverage:query:{name}` · `urn:iki:harness:firing:date:{date}` | a repository's harness and its firings, below |
| `/browse/{iri}` | `urn:iki:gonk:page:browse:{iri}` | the page a browse face renders inside |
| `/k?c={command}` | `urn:iki:gonk:k` | the adapter those faces call — one read, one annotation, or one finding decision (stamped `made=single`) |
| `/queue` · `/queue/rows` | `urn:iki:gonk:page:queue` · `…:fragment:queue` | the review queue, and the section it swaps |
| `POST /queue/decide` | `urn:iki:gonk:queue:decide` | one human decision on one finding |
| `POST /queue/batch` | `urn:iki:gonk:queue:batch` | one batch decline, one decision per ticked finding |
| `/queue/depth` | `urn:iki:gonk:fragment:queue-depth` | the header's live badge, polled every 10s |
| `/instance` | `urn:iki:gonk:instance` | this process's instance id, new at every start; every page carries it in `<meta name="gonk-instance">` and polls this every minute to say when the server has restarted since it loaded (ledger #375) |
| `/layers` · `/layers/{layer}` | `urn:iki:gonk:page:layers` · `…:page:layer:{layer}` | the Layers page: every layer the configured identity reads, and one layer (see "The Layers page") |
| `/layers/~/wait` | `urn:iki:gonk:fragment:layers-wait` | what an open Layers page asks every 3 s, answered at once from gonk's copy |
| `POST /layers/{layer}/say` | `urn:iki:gonk:layers:say:{layer}` | a message or a question, said at the layer door as the configured identity |
| `/layers/{layer}/file/{id}` | `urn:iki:gonk:layers:file:{layer}:{id}` | a file entry's bytes, after its size and digest are checked |
| `/toolbox` · `/toolbox/{…}` | `urn:iki:gonk:page:toolbox` · `urn:toolbox:{…}` | the RDF Toolbox, only when `gonk.toolbox.dist` is set (see "The RDF Toolbox") |
| `/face/name/{name}/` · `/face/name/{name}/{…}` | `urn:face:name:{name}:index.html` · `urn:face:name:{name}:{…}` | a deployment's own pages, only when a `gonk.face` line names one (see "A deployment's own pages") |

These exist **only on the HTTP door**. The socket and QUIC doors serve exactly the store and
the ledger, as before, plus gonk's own hub resources: the four `urn:sparql:*` forms, and
`urn:iki:gonk:render`, the page
renderer's chunk transform (one `<view:page view="chunk">` document in, its HTML out; a pure
function of its input, cached by the hub on the content-addressed request, which is what
makes a poll of the Queue a cache hit and a decision a one-chunk miss). It is bound in the
hub because the hub holds the process's one cache. `tests/conformance.rs` pins both catalogs.
⚠ It requires nothing, so every caller reaches it — the `/k` adapter forwards a `content=` from
a GET — and its renderer recurses once per level of nesting: through `77ac767` a ~1 KB document
nested a few hundred levels deep overflowed the worker's stack and **aborted gonk** (ledger
#880, S2). It now refuses, before any parser sees it, a document nested more than 16 levels
(`render::MAX_CHUNK_DEPTH`) or carrying any `<!` (a declaration can nest what a tag count
cannot see); gonk's own chunks nest a handful of levels and carry neither.

**The dispatcher can read changes since its last acknowledged look** (ledger #3712).
`urn:iki:gonk:dispatch:{ledger}` covers a ledger, and
`urn:iki:gonk:dispatch:{ledger}:item:{number}` covers one item. Both are served by the
socket and QUIC doors and at `/l/{ledger}/dispatch` and
`/l/{ledger}/item/{number}/dispatch` over HTTP. Source returns text by default;
`as=application/json` returns `{schema, ledger, item, cursor_reset, items, note, cursor}`.
Each changed item has its current status, claim, awaiting value and open blocker IRIs,
then `attention`, `events` and `routine`. Attention holds hand-backs, stored hand-back
rejections, expired current claims, blocking links and, since ledger #5265, each waiting question
(`"kind": "asked"`, with `holder`, `epoch` and the `question` text); routine claims are counts. A
question is keyed by its IRI and state, so it reaches each reader's acknowledged cursor once, also
across a restart (`tests/questions_5265.rs`). ⚠ gonk does not know who dispatched an item, so
this view and `/decision` are where a question is told: to whoever reads them with the grant.
An unchanged comment tail and body are omitted. A changed body's digest signals the
change; the full item remains the place to read that body.

Reading does not mark anything read. After processing a successful answer, send Sink to
the same resource with `cursor=` set to its opaque token (HTTP POST with form field
`cursor`, or send the token as `content` for a pipeline). That acknowledges exactly the returned snapshot: comments or events arriving
later remain unread. A token works only for its reader and scope, once; acknowledging
one preview supersedes other outstanding previews of that scope. Item and ledger
cursors are independent. Polling can consume the JSON face without advancing either.

The reader comes from the capability's authenticated principal, never an argument or a
cookie; an unnamed root uses the local owner's cursor, and unnamed scoped readers are
refused. Both faces require the ledger and its graph read grants. Acknowledgment needs
only that ledger's read grant because it changes private reader state. Foreign blockers
use only the identity and open status mirrored into the readable ledger, without reading
foreign titles or bodies.

Cursor snapshots contain hashes and live in the owner-only
`<data home>/dispatch/cursors.json`, in an owner-only directory outside the database,
RDF and database backups. They survive a server restart; unacknowledged tokens do not.
Embedded kernels use memory
unless their host supplies a durable dispatcher space. Bounds: 128 reader/scope pairs,
30 days idle retention, 262,144 hashes across snapshots and previews, and at most four
pending previews per scope for 15 minutes. Capacity evicts the least recently used scopes
or oldest previews. A missing, expired or evicted baseline explicitly returns
`cursor_reset=true` and a full look; an expired or superseded token returns a conflict.
Deleting the sidecar likewise causes a full reread.

A look refuses rather than silently truncating above 10,000 items, 262,144 event-fact
rows, 65,536 records or 8 MiB of output, or when the ledger reports unreadable items;
the store's own refusal propagates. Use individual item views when a whole ledger
exceeds a bound. This reduces what the dispatcher reads, while the server still scans
the selected scope. It is a snapshot difference, not an audit stream of deleted items.
The ledger does not record individual renewals: `routine.claim` counts recorded grants,
and `routine.claim_update` counts observed changes of a current claim, not renew calls.
“Refusal” here means a recorded hand-back rejection, not a failed HTTP or QUIC request.

**The header picks a ledger from a menu of links** (ledger #1888). A button names the current
ledger ("Ledger: default") and opens a panel with one link per ledger the caller may read,
`default` first and then by name, and "All ledgers" last, which goes to `/l`. Without a script it is a `<details>`, and it works the same. Past eight ledgers the
panel has a filter box that narrows the links as you type and says how many match. A caller who
may read one ledger sees its name and no menu. It is links, not a `<select>` that navigates on
change, which fails WCAG 3.2.2. The menu and `/l` are computed from the same set, so nobody is
offered a ledger the grant does not read. The open and total counts are on `/l` only: in the
menu they were one `count` read per ledger on every page, which took a 41 ms page to 57 ms at
12 ledgers; without them it is 47 ms, the stylesheet drawing the menu.

**The charts are a view over each ledger's own `urn:iki:ledger:{name}:counts`**, read under the
viewer's capability and drawn as inline SVG by the stylesheet, with no script and no library. A
ledger page's chart follows its status filter; the Dashboard shows both lines for every ledger the
viewer may read, and a ledger they may not read is absent. A chart reaches back 365 days. Between
writes a Dashboard load asks the store nothing. After a write the ledger refreshes its inventory and the
changed ledger's daily counts. Only a chart whose contents changed needs a new transform.
When a closed item has no `closedAt`, the chart explains how to run `backfill-closed-at`.

**When a close condition needs a person**, the Ledgers tab shows a link such as
“2 items cannot be closed as things stand” beside the ledger's counts. Follow it to
`/l/{ledger}/doctor#stuck` for the open items and the first reason for each. Follow an
item link to see whether its close condition is met, waiting or cannot be met as things
stand. “What is missing” leads to the unmet requirements on that page. A missing item links
to its page when the viewer can read its ledger; otherwise it is shown by its IRI and the
state this ledger recorded. If the ledger cannot check a condition, the item page shows
its reason.

The count comes from `urn:iki:ledger:ledgers`, the reasons from the ledger's `doctor` and
the item's state and gaps from `item:{id}:condition`, all under the viewer's grant. The
chart poll updates the link every 30 seconds. Each chart reads only its own ledger's inventory;
a failed count is retried after a write to that ledger or one minute. Zero leaves the link out. With scripts off,
follow the same links and reload to see later writes. No migration is needed. Ledgers
without close conditions show the same charts and items as before.

**Only the visible Dashboard tab asks for its data.** Each has
its own URL, so it can be linked and reloaded, and with no script the tabs are plain links between
whole pages. With a script they are ARIA tabs: a switch fetches the new panel once, the other panel
is emptied, and Back and Forward move between them. A load of one tab, or its polls, asks none of
the other's questions.

**Two more tabs are for the operator: Cache and System** (ledger #2972). A viewer whose grant does
not hold a tab's token never sees it, and its URLs answer `403`, the rule for a ledger they may not
read. Add the tokens to a grant in `grants.json`:

| Tab | Token | Reads |
|---|---|---|
| Cache | `urn:cap:kernel:inspect` | the hub's `urn:kernel:cache`, `:threads` and `:uncached`, under the viewer's capability: names, never argument values. Core counts no hits or misses, and the tab says so |
| System | `urn:cap:gonk:system:read` | `urn:iki:gonk:system:disk`, `:store`, `:gonk`, `:workers` and `:headroom`, each requiring the token at every door that binds it; all answer JSON and headroom also answers plain text |

⚠ `urn:cap:gonk:system:read` shows the store's total and where the store and the backups are on disk,
whichever ledgers its holder may read. A graph's name and its quads are not among them (ledger #3039):
a ledger's graph and its graveyard are listed only to a viewer who may read that ledger, any other
graph only to a holder of its own `urn:cap:store:read:graph:…` token, and the rest are one count ("And
4 more graphs this grant cannot read."), in the tab and in `urn:iki:gonk:system:store`'s
`graphs_hidden`. Worker lines and claimed items likewise come only from ledgers the viewer may read.
`urn:iki:store:info` carries one total, so the quads per graph are those the newest backup recorded,
labeled as of it; counting them live would scan the store on every poll. A volume needs attention under 30 GiB free, the workers'
own `[disk] floor_gb` default, and a backup 15 minutes past its schedule. The System tab polls
every 30 seconds, but its Store part reuses the full `urn:iki:store:info` count for ten minutes.
The commit, build time and linked crate versions are recorded by `build.rs`. A build with no
`.git` or packaged commit says `unknown`.

**Headroom** (ledger #4834) is the System tab's table of limits, most used first.
It is drawn with the page even without a script. When live updates are on, it
refreshes with the System tab. The same report is a Source at
`urn:iki:gonk:system:headroom`, behind `urn:cap:gonk:system:read` on HTTP, the Unix
socket and QUIC. The default is `application/json` (a `rows` array, with a unit,
limit, constant, current value, fraction, state, guidance and optional estimate
on each row). Pass `as=text/plain` for sentences. An unavailable measurement
has a reason and a null current value, never a made-up zero. The report shows
total backup quads, not individual graph counts, and no archive names or paths.

The named constants `WATCH_FRACTION` and `ACT_NOW_FRACTION` in
`src/headroom.rs` mark **watch** at 75% and **act now** at 90%, inclusive. Below
75% is **plenty**. For an upper bound the fraction is current ÷ limit. For a
free-space floor it is floor ÷ free space, so 100% means the floor has been
reached and zero free space is **act now** with no finite fraction. Successful
backup answers and both faces of `urn:iki:gonk:backup:status` include one sentence
for each **act now** row. The backup status JSON calls those sentences
`headroom_warnings`. Free-space warnings are included only for a caller holding
`urn:cap:gonk:system:read`.

| Limit | What one headroom read costs |
|---|---|
| Piped restore frame (`ikigai_wire::MAX_FRAME`) | File length of the newest single-file archive, against the one-frame cap for a **buffered** wire exchange. Payload room is slightly smaller than the frame because of its envelope. Streamed wire exchanges are not limited to one frame. |
| Single-file expanded bytes (`JOB_ANSWER_BYTES_MAX`) | `nquads_bytes` from the newest backup's sidecar, or not recorded if its manifest is for pieces. |
| Single-file quads (`JOB_ANSWER_ROWS_MAX`) | The newest backup's recorded total from its sidecar or the counts in its chunk manifest. These two single-file limits are the full-authority backup's switch to pieces; a narrower caller can hit their own budget sooner. |
| Restore expanded bytes (`RESTORE_MAX_BYTES`) | `nquads_bytes` from the newest single-file archive's sidecar. The restore ceiling is for expanded bytes, not the gzip file length. |
| Encoded archive size (`ARCHIVE_MAX_BYTES`) | The same compressed file length as the frame row, against the archive read and restore input cap. |
| Store and backup free space (`DISK_FLOOR_BYTES`) | One volume lookup per location, using the nearest existing ancestor for a directory not yet created. No historical disk measurements. |
| Scheduled backup runtime (`ikigai_time::DEFAULT_JOB_TIMEOUT`) | The elapsed time recorded in the timer's most recent successful answer, compared to the job's deadline. A timed-out run is at the deadline; other failures have no recorded duration. No duration is inferred from the age of a backup or a run from before the process started. The backup's own answer compares its just-completed run. No historical runtime measurements. |

The backup rows share a directory walk, one stat and one JSON read per retained
single-file archive, and a bounded read of the latest chunk manifest if it is newer. They do
not read, decompress or hash archive payloads and do not scan the store.
Forecasts use the timestamps and measured sizes or counts of retained backups
with both values recorded, including the latest chunk manifest for total quads
if newer. They use the median of slopes from up to nine evenly spaced
observations to all samples, then the median fitted level at the most recent
sample. This makes a single outlier less influential. The trend is labeled as
an estimate from N backups, with signed growth per day and an estimated UTC
limit date when the trend grows toward the limit. Fewer than three dated
measurements say **not enough history** and give no date. A shrinking or flat
trend gives no date either. A projected date at or before the current time, or a newest backup older than two configured backup intervals, gives a sentence instead of a date. A rate that rounds to zero reads **not growing**. Backup warnings do not compute forecasts.

No stored formats or settings change. Older sidecars are read as they stand,
and absent fields say **not recorded**. The runtime stays in the scheduler's
existing in-memory last answer and is unavailable after a restart until a new
run completes.

**The Dashboard's agents are questions, and each number is its question's answer.** A table per
ledger has a row per holder that ever took a claim there, and a number per stored question: in
flight, worked on, completed in 24 hours and in 7 days, handed back in 24 hours, released without a
hand-back, and the median time from claim to hand-back. Each number links, in a new tab, to `/sparql`
running that question's text with the holder and the window written in, and the number is the row
count of that query (the median is the middle row of its query, the lower of two). The questions ship as `.rq` files in
`src/questions/`:

| resource | what |
| --- | --- |
| `urn:iki:gonk:question:name:{name}` | a question's text, with `?holder` and `?since` |
| `urn:iki:gonk:agent` | who ever took a claim, by row after any `gonk.holder.alias`, in `ledger=` or in everything this grant reads |
| `urn:iki:gonk:agent:holder:{holder}` | that holder's answers in `ledger=`, each with its link, as JSON |
| `urn:iki:gonk:agent:holder:{holder}:question:name:{name}` | one question through `urn:sparql:select`, in `ledger=` |
| `urn:iki:gonk:view:agent` | the tables, as HTML; a name gonk serves, so an operator's view of that name is shadowed on the HTTP door |

`{holder}` is the label percent-encoded. These are bound on the HTTP door and read under the
viewer's capability, so a ledger the viewer may not read is absent. A question sees what the ledger
recorded: claims and releases from `ikigai-ledger` 0.15 on, and hand-backs that name their holder
(`ikigai_ledger::attribution::handed_back_by_backfill` recovers older ones). A window starts on the
minute, so a link asks exactly what the page counted, and the count and the link run one text. With
`A` agents across `L` ledgers one load asks `L + 7A` more store queries after a write to any ledger,
and between writes none except the `3A` windowed questions, once a minute.

**Every form issues an action the ledger already declares.** `/act` builds the target from
`ikigai-ledger`'s own naming (`urn:iki:ledger:{ledger}:{action}`, or `…:item:{id}`), refuses a
verb the target does not describe, and refuses any field that the verb's contract does not
name. It runs under the caller's capability, so the ledger's checks decide.

### Waiting for your decision: `/decision` (ledger #5268)

One page of what waits for a person's word, across every ledger your grant may read. It holds no
state: each load reads, for each of those ledgers in turn and under your own grant, the open items
labeled `gonk.decision.label` (default `needs-person`), every page of them (`items` answers at
most 500 at once, so it reads on with `offset=` until it has the answer's `total`);
`next excluded=all` (the hand-backs, and every open item); when each hand-back was handed back
(`ledger:awaitingAt`); and, only where you may decide, `items awaiting=person` (the items whose
holder asked a question, ledger #5265), every page of it the same way. The ledgers are read one
after another, so one slow ledger delays the page.

- **Questions first** (ledger #5265, ikigai-ledger 0.28.2). Each question a claim's holder asked
  (`comment asks=true`) whose state is `waiting` is its own row, the first ones under "Needs a
  person": "Answer the question on {item}: {title}", who asks, since when (`awaiting_at`), the
  question's text, escaped, and a link to the item's page. Two questions on one item are two rows.
  A question counts as blocking one item: the claimed one it holds up, which its `why` says. The
  page only links; the answer is a form on the item's page that sends `note answers=`, offered to a
  reader who holds (or, signed in, would hold with the passkey's proof) `close:{ledger}` or
  `write:{ledger}`. A reader who may only read sees the question on the item's page with no form,
  and no row here. A short `items awaiting=person` answer is a gap on that ledger's part. Both
  pages update live: the item's page polls `/l/{ledger}/rev` and redraws its card from
  `/l/{ledger}/item/{id}/card`. The token covers the whole ledger, so the card carries a
  `data-digest` of what it shows (its own state, comments and questions, and what it shows from
  elsewhere: a blocking item's state, a linked pull request); the card is fetched on a new token
  and redrawn, and anything said, only when that digest differs. While a field holds text typed
  and not sent, the redraw is held and the page says "This item changed. The new version shows
  when you send or clear what you typed."; while focus alone holds it, "… when you leave the
  form." An untouched page (the edit form's body box drawn full) is never held. Sending one form
  keeps every other form's text, and an open "Edit title, body and priority" stays open across a
  redraw and a swap.

- **Two groups.** "Needs a person" (the labeled items) comes first, then "Waiting for review"
  (the hand-backs). An item that is both is listed once, in the first. An empty group is left out.
- **Only what you may decide.** A row is shown where you hold `urn:cap:ledger:close:{ledger}` or
  `write:{ledger}`. A decision waits for that role, never for a named person.
- **Order inside a group:** blocks more open items first, then priority (unset after 4), then the
  earliest date, then ledger and number. Each row's line says why, comparing it only with the row
  next to it. The date is when a hand-back was handed back; for a labeled item, when it was filed
  (when the label was added is not recorded). A hand-back with no recorded hand-back date is ranked
  by its filing date, which no comment moves, and says "handed back, date not recorded".
- **What "blocks" counts.** A row's own `blocks` links to open items of its own ledger, whatever
  else `next` says of them (claimed, deferred, handed back). ⚠ A `blocks` link to an item in
  another ledger is not counted, so "blocks no open item in its ledger" says only that.
- **Each ledger is a part:** read, partly read or not read. A gap is named in words: a read the
  store refused, one past your time budget, an answer too large, a store that is unavailable, a
  ledger whose `blocks` links form a cycle (its hand-backs then cannot be read, and its labeled
  items are still listed), items the answer counted but the page could not list, and items
  nothing could read. The store's own error text never reaches the page. The page says "Nothing
  waits for your decision." only when every part was read in full; signed out, it says "Nothing
  waits for your decision among the ledgers you may read signed out. Sign in to see yours." A
  reader who may read no ledger is told "There is no ledger you may read". A ledger your grant
  cannot read is never named or counted.
- **How to reach it.** The header has a "Decisions" link beside Dashboard for a reader who may
  decide something: close or write on a ledger they may read, or the review Queue (ledger #5283).
  It has no count. `/decisions` redirects here (`308`, query kept).
- **It counts and ranks work, never people:** no per-person figure appears, and nothing is
  ranked by who. The one name on a row is a question's holder: who asks is part of a question.
- `/decision?as=application/json`, or `urn:iki:gonk:decision` in the HTTP door, is the same
  content as `{schema, as_of, label, summary, read, ledgers, parts[], rows[]}`. A part has
  `outcome` (`read`, `partly read`, `not read`) and, when not read in full, `gaps`. A row's
  `since_is` is `filed`, `awaiting`, `filed-handback-unrecorded` or `asked`; its `blocks` is `null`
  when its ledger's open items could not be read. A question's row has `"kind": "question"` and
  `question: {iri, holder, text}`.
- **The review Queue is one more part, and one row** (ledger #5269), for a reader the header
  offers the Queue to (one who may read a repository and holds `urn:cap:annotate`). For anyone
  else the page has no trace of it. The row, "Decide {n} findings in the review Queue", is the
  badge's counts, under "Waiting for review", ranked as priority 0 while a finding of the finding
  contract's most serious severity is pending, 1 for the next, 2 otherwise. Inside that, it
  ranks by its oldest pending finding (when the finding was found, `created`), as a hand-back
  ranks by when it was handed back; its facts say "oldest found Dec 20", and a finding with no
  readable date is said ("2 findings carry no readable date") and takes no part in the order.
  With no dated finding at all it comes after the dated rows of the same blocking and priority,
  and its line says so. A repository the Queue has never counted under your grant is waited for
  half a second; past that the row is drawn from the repositories that are ready, and the part
  says how many are still being counted ("still counting the findings of 2 of its 5
  repositories", `partly read`) or, when none is ready, "still counting" (`counting`). Those
  reads go on, at most 8 at once, one per repository however many pages ask, and land for the
  next update or "Check again". A repository whose read failed counts as not read ("the findings
  of 1 of its 5 repositories could not be read") and is not read again for a minute; a
  repository counted once whose later read fails keeps its last count in the row, and the part
  says so ("the findings of 1 of its 5 repositories could not be read again, so their last count
  is shown", `partly read`, never "Nothing waits"); it is read again after a minute or once it
  changes. A read that stops before it answers counts as failed. One the
  platform watch refused is read the same way and its answer kept for a minute. Repositories are
  counted, never named. In the JSON the Queue's part is `{part:
  "urn:iki:gonk:decision:part:source:queue", source: "queue", outcome}` and its row has `kind:
  "queue"`, `findings`, `severities` (`[{severity, count}]`, the contract's two most serious
  words), `since` (the oldest finding's date, or `null`), `since_is` (`oldest-finding`, or
  `undated` with no dated finding) and `undated_findings`.
- **Opened from another site, it says it cannot tell** (ledger #5269). A link on another site
  keeps only the read half of your session's authority, which drops what lets the page offer a
  row, so the page says "This page was opened from another site, so it cannot tell what waits
  for you. Check again to see it." with a "Check again" link, and never "Nothing waits". The JSON
  says the same in `summary`, with `opened_from_another_site: true`.
- **It updates itself without moving you** (ledger #5269). `/rev/decision`
  (`urn:iki:gonk:fragment:rev:decision`) is the page's change token: every readable ledger's
  `/l/{L}/rev` token, the ledgers where you may decide, and each repository's epoch and whether the
  Queue's count of it is current, all read from memory, so a poll asks the store nothing. When it
  moves, the page fetches `/decision/rows` (`urn:iki:gonk:fragment:decision`, the body without the
  frame) and compares what the list says, without its times (the section's `data-digest`): a
  write that changes no row and no part (a lease renewal, a comment on an unlisted item) swaps
  nothing and says nothing. A real change is swapped in only when you are at the top with focus
  outside the list. When you have scrolled past the first row, it is held and announced in the
  status region ("The list changed. Check again to see it, or go back to the top."), once per
  hold, however many more writes come before it is shown; focus does
  not move and the row you are reading does not move. Back at the top, the held change shows. The
  page carries the token taken before its reads (`data-rev-at`), so a change that lands before
  the first poll is shown too. A named view (`/view/{name}`) of the page holds the same way. With
  scripts off the page is as of its load, and "Check again" reloads it.

```text
gonk.decision.label = needs-person
```

### One loop, one row: `gonk.holder.alias` (ledger #3034)

A worker signs its claims and hand-backs with a holder name, and the ledger keeps what it signed. A
renamed loop would have two rows on the Dashboard's Agents tab, so an alias says which row a name
counts in:

```toml
gonk.holder.alias = "lawnboy -> lawnboy-claude before 2026-10-21"
gonk.holder.alias = "lawnboy -> lawnboy-codex"
```

The rule is `<holder> -> <row>`, with `before <YYYY-MM-DD>` when the name meant another loop once. A
date is the UTC midnight it starts, and `before` excludes it. Each event is read at its own time: its
`dcterms:created`, or for an item still held, `ledger:claimedAt`, which a renewal moves. Rules are
tried in file order and the first match decides; a name no rule matches is its own row. A rule takes
one step: `a -> b` and `b -> c` put `a`'s events in `b`'s row, so name the final row in each.

The rules are written into the SPARQL the tab asks, so a number and the question its link opens
answer alike, and a table says in a sentence which rules fill its rows. `urn:iki:gonk:agent` and
`urn:iki:gonk:agent:holder:{holder}` answer by rows too; an old name asked for directly answers for
whatever no rule takes from it. No ledger's records change, and a raw question about
`ledger:claimedBy` still sees the names as signed. A holder no rule mentions is asked exactly as it
was. A rule that cannot be read (no arrow, a date that is not a date, a row with a space in it) or
that could never match stops the server at start, naming the line.

### Projects: named sets of ledgers (ledger #3191)

```toml
gonk.project = "work default,crew"
gonk.project = "work review"
gonk.project = "release crew,shipping"
```

Each repeatable `gonk.project` line names a project followed by comma-separated ledger names.
Names use the ledger naming rule (lowercase letters, digits, hyphens and underscores).
Repeated project names add members; duplicate members count once. A ledger can belong to
several projects or none. A bare project name declares an empty set.

Open `/l/default?projects=work,release` to list the union, or add `&ledgers=another` to add
explicit ledgers. The base page's ledger is included only if selected. Status, text, labels,
exclusions, paging and counts apply to the whole set. Every member is read under the viewer's
own capability; a project grants no access. The base page still requires its own read grant,
and filing an item still targets that page's ledger.

Project names stay in paging links, search and action forms. Membership is read from the
config file on each request, so adding or removing a ledger updates every saved project URL
without a restart. Unknown projects and invalid declarations are refused. An empty project
shows no items. The ledger picker groups readable members under each project and links to
its list; a project with no readable members is omitted, and other ledgers remain available.
This implements the config declaration option; it adds no project management page or RDF
write endpoint.

### A deployment's own pages at `/face/name/{name}/` (ledger #3199)

A deployment can write its own HTML and scripts and have gonk serve them from gonk's origin, so
they read and write through gonk's existing routes with the viewer's own passkey session:

```toml
gonk.face = "ops ~/.local/share/ops-face"
gonk.face = "graph ~/.local/share/graph-face library"
```

One `<name> <directory>` line per face, repeatable. A third word, `library`, marks a face that
only holds code other faces import (`import … from "/face/name/graph/graph.js"`), so two faces
share one copy without depending on each other (ledger #3778). A library face is served exactly
like any other (the same jail, media types, read and route, and any HTML page of its own is
still framed), but no "Add-ons" row lists it: not under gonk's header and not in a face's bar.
Any other third word, or a fourth, stops the server at start. `/face/name/ops/` serves `index.html`, and
`/face/name/ops/js/app.js` serves `js/app.js`. The directory is jailed (no `..`, no symbolic
link, no hidden name, only the extensions in `face::MEDIA_TYPES`), read-only, and served under
the door's default CSP (`script-src 'self'`, no inline script). Every fetch a face makes is
judged under the viewer's capability, so a face reaches nothing its viewer could not reach by
hand. A line naming something that is not a directory stops the server at start. Each face but
a library gets a link in the add-on row, named by its name. Like the toolbox, the directory's read
(`urn:cap:fs:read:{directory}`) is one of the door's public reads: the anonymous loopback caller
and every live passkey session hold it, from this machine or another (ledger #3202), so a viewer
signed in from another machine loads the face with no token copied into their grant. A caller
from another machine with no session gets nothing.

gonk owns the frame and a face stays plain static pages (ledger #3279). Every native page shows
the configured faces but the libraries, in config order, in an "Add-ons" row directly below the
main header; with no such face there is no row, and a face's bar then has no Add-ons list either. When gonk serves a face's `text/html` file it writes three things into
the copy it sends: `data-theme='auto'` on `<html>` when the face set none, gonk's
`/static/gonk-frame.css` and ikigai-ui's `/static/shell.js` at the start of `<head>` (after any
leading `<meta>`), and a slim bar right after the opening `<body>` tag. The bar links gonk's
home, names the face and marks it "add-on" in text, and repeats the add-on row with this face
marked current. So the bar and the page's `<html data-theme>` follow the theme chosen in gonk's
header (`ikigai-ui:theme`); style a face for `[data-theme]` to follow it too, and a face that
names its own `data-theme` keeps it.

A page gonk cannot frame safely is served byte for byte: one with no `<body>` tag, or with
content before that tag. Every other file type is never touched. Nothing inline is added, so the
door's CSP is unchanged. The bar's rules are all under `#gonk-frame` and `!important`, so a face's
CSS does not restyle it unless it names that id. The bar is an ordinary first child of `<body>`:
a face that lays out `body` itself (`display: grid`, say) lays out the bar with it.

Link and bookmark the slash form, `/face/name/ops/`, so relative stylesheet and module paths
resolve inside the face's directory. The bare `/face/name/ops`, as a person types it, answers
`308 Permanent Redirect` to `/face/name/ops/` with its query kept (ledger #3231); a file below a
face (`/face/name/ops/app.css`, `/face/name/ops/js/app.js`) is never redirected.

### A deployment's own stylesheet and script on gonk's pages (ledger #3379)

A deployment can skin gonk's pages together with its own faces, and add page controls of its
own, with a stylesheet and a script served from this origin (usually from a face's directory):

```toml
gonk.page.style  = "/face/name/ops/site.css"
gonk.page.script = "/face/name/ops/site.js"
```

Both keys repeat, in config order. Each value is a path on this server: it starts with one `/`
and holds no space, quote, angle bracket, backslash or `--`; anything else (`https://…`,
`//cdn…`, a relative path) stops the server at start, naming the key. The door's content
security policy is unchanged, so nothing from another origin and nothing inline can be added
this way.

**Where they go.** Every page drawn through gonk's shared head: the home page, the ledgers index,
a ledger's list, an item, the Dashboard, SPARQL, Browse, the Queue, Layers, Feeds, Views,
Onboard, and every refusal and error page a browser navigates to (sign-in included). The
stylesheets are the LAST thing in `<head>`, so a rule of the deployment's wins a tie with
gonk's; the scripts are `defer`red and come after `gonk.js`, so they run once gonk's own
behavior is wired and the page has parsed. On a face's page they follow gonk's frame and
precede the face's own sheets, so the face keeps the last word on its own page. `/toolbox`
keeps its own page and policy and is not covered. An htmx swap carries no `<head>`, so a script
that decorates swapped content listens for `htmx:afterSwap` itself.

**Telling gonk from the deployment.** Each page says which part is whose:

- a comment in `<head>` names the `gonk.page.style` or `gonk.page.script` lines before their
  links, and each link carries `data-gonk-deployment="style"` or `"script"`;
- a footer (`#deployment-note`) on every covered page says "This deployment adds its own style
  and script to gonk's pages", and a face's bar has a "Safe mode" link.

**Safe mode.** Add `?safe=1` to any covered page and gonk draws it without the deployment's
stylesheets and scripts, as gonk alone draws it. The footer links to it, with no script needed,
and says "Safe mode" while it is on. With scripts on, the footer's "Use safe mode on every page
in this browser" keeps it on for this browser (in `localStorage`, `gonk:safe`): a small blocking
script, `/static/gonk-safe.js`, linked just before the deployment's assets, stops such a page and
loads it again with `?safe=1`, before any of the deployment's assets load. "Stop using safe mode
in this browser" ends it. Safe mode changes nothing on the server and nothing for anybody else.

**Failures stay the deployment's.** A deployment script that throws stops only itself: gonk's
script ran first, and nothing of gonk's waits on a deployment script.
`tests/page_assets_3379.rs` checks this in a real browser (with a headless Chromium in
`GONK_CHROMIUM`, run with `--ignored`): a deployment script that throws, followed by one that
presses gonk's own comment-order control, leaves gonk's footer, toggle and comment order
working.

**What a deployment may rely on.** `ikigai-ui`'s tokens (`--bg`, `--fg`, `--muted`, `--accent`,
`--surface`, `--rule`, `--line`, `--focus` and the rest of `tokens.css`), `[data-theme]` on
`<html>`, and these ids and classes, which gonk keeps stable across releases
(`page_assets::STABLE_HOOKS`, pinned by the tests): `#main`, `header.top`, `.nav-group[data-group]`, `#status`, `#item`,
`.item-title`, `.comment-list`, `.comment`, `.comment-meta`, `#comment-order` and
`#deployment-note`. Everything else in gonk's markup, its classes and `gonk.js` may change at
any pin move. A stylesheet that hides or restyles gonk's text is held to the same accessibility
floor gonk is, and that is the deployment's to keep (see [ACCESSIBILITY.md](ACCESSIBILITY.md)).

**Reporting a problem.** Load the page with `?safe=1` first. If the problem stays in safe mode it
is gonk's: report it here (a security problem through
[private vulnerability reporting](https://github.com/ikigai-rs/ikigai-gonk/security/advisories/new),
never a public issue), say that you checked in safe mode, and give the page's address and gonk's
version. If it goes away in safe mode it is the deployment's stylesheet or script, and its
owner's to fix.

**An item's comment order** is gonk's own and needs no deployment script: an item with more
than one comment offers "oldest first" and "newest first" (`#comment-order`). They are plain
links (`?comments=newest`) with no script; with one they reorder the list in place and the
choice is remembered in this browser (`gonk:comments`) for every item.

### The RDF Toolbox at `/toolbox` (ledger #1933)

The [RDF Toolbox](https://github.com/ikigai-rs/ikigai-toolbox) is turtle-lsp's Validate, Format,
SHACL and SPARQL page, by Abhishek Kundu (MIT), running in the browser tab. gonk serves it at
`/toolbox` when a build is installed and named; with no `gonk.toolbox.dist` line there is no
`/toolbox`, and nothing else changes.

```text
/toolbox                 urn:iki:gonk:page:toolbox   the toolbox on the default ledger's items, or empty
/toolbox/page            urn:toolbox:page            the empty toolbox (turtle-lsp's samples)
/toolbox/{name}          urn:toolbox:{name}          a built file (toolbox.html, app.js, engine.wasm, …)
/toolbox/check/{iri}     urn:toolbox:check:{iri}     the toolbox checking one resource (shapes=, theme=)
/toolbox/input/{iri}     urn:toolbox:input:{iri}     a resource's Turtle face, for the page to read
```

**`/toolbox` opens on our data** (ledger #2033): when you may read the default ledger, it is the
check page over `urn:iki:ledger:items`, the default ledger's items, so the page's input is
`/toolbox/input/urn%3Aiki%3Aledger%3Aitems` and the ledger's Turtle is in the editor when the page
loads. When you may not (a host whose anonymous caller reads no ledger, say), it is the empty
toolbox with turtle-lsp's samples, never an error page. The decision is your capability's, made on
the server: the same read gate as the ledger's own pages. `theme=` passes through. The samples are
always at `/toolbox/page`.

Any other resource opens the same way by name: `/toolbox/check/urn%3Aiki%3Agonk%3Arender-rules`
opens the toolbox on the render rules' Turtle, read under YOUR capability. The toolbox shows a viewer
only what that viewer could read anyway, and a resource you cannot read is a `403`. Nothing is
uploaded; the checking runs in the page.

**Installing the build.** The build is not in the crate (the engine is 8 MB of WebAssembly). Build
it from [ikigai-toolbox](https://github.com/ikigai-rs/ikigai-toolbox) (it needs rustup, git and
node) and copy `dist/` to the configured directory:

```sh
git clone --recurse-submodules https://github.com/ikigai-rs/ikigai-toolbox.git
cd ikigai-toolbox
./build.sh
mkdir -p ~/.local/share/ikigai-toolbox
rm -rf ~/.local/share/ikigai-toolbox/dist
cp -R dist ~/.local/share/ikigai-toolbox/dist
```

```toml
gonk.toolbox.dist = "~/.local/share/ikigai-toolbox/dist"
```

Then restart gonk; the banner's `toolbox` line names the directory. A line naming something that is
not a directory stops gonk at start, naming the key. Files are read live on every request, so a
new build copied over the old one is served at once, with no restart.

**What it adds to the HTTP door, and only there:**

- the `urn:toolbox:*` family and the build directory, bound with ikigai-fs at
  `urn:iki:toolbox:dist:{path}` (a jail at the directory), and `urn:iki:gonk:page:toolbox`, what
  `/toolbox` answers (`toolbox::Opening`). The socket and QUIC doors serve exactly
  what they served before.
- a read on exactly the toolbox's files for the anonymous loopback caller, one
  `urn:cap:fs:read:<dist>/<name>` for each name in `ikigai_toolbox::FILES`
  (`grants::toolbox_read_grants`), because the toolbox reads its build under its caller's
  capability. Every live passkey session holds it too, from this machine or another, with no token
  copied into its grant (ledger #3202); a caller from another machine with no session does not.
  Nothing grants an `fs` write or delete. Any other file left in the directory is refused,
  by `/toolbox/…` and by the directory's own name (`/iki/toolbox/dist/…`) alike.
- the toolbox's own Content-Security-Policy (`ikigai_toolbox::TOOLBOX_CSP`) on the `/toolbox`
  rows and no others: it adds `'wasm-unsafe-eval'`, which lets the page's worker compile the
  engine. Every other page keeps the door's page preset.
- a **Toolbox** entry in every page's header, after SPARQL (ledger #2021): an ordinary link to
  `/toolbox`. With no `gonk.toolbox.dist` line there is no entry, so no page offers a door that
  answers `404`.

⚠ A link to `/toolbox` from another site arrives as a foreign navigation, which keeps only the
READ half of a caller's authority, and the `fs` read is not in that half
(`admit::FOREIGN_PAGE_KEEPS`), so the page is refused. Open it from gonk's own pages, or type
the address.

### Links in prose (ledger #989)

An item's body, a comment's body and a finding's body are plain text. Their `http://` and
`https://` URLs become links (the `href` is exactly the URL, and a trailing `.`, `,`, `;`, `:`,
`!`, `?` or unbalanced `)` stays with the sentence), and so does `ledger #N`, linked to
`/l/<ledger>/item/N`. Nothing else changes: no markdown, no HTML, and a `javascript:` URL stays
text. This is done after the transform (`render::linkify`), on elements the stylesheet marks
`data-linkify`. xrust supports neither `xsl:analyze-string` nor the `xsl:variable` and
`string-length()` that a recursive template would need to trim a URL. xrust's text escaping is
what makes the pass safe: a `<` in a body arrives as `&lt;`, so a URL can neither open a tag nor
leave its attribute.

### A page writes only over what it showed (ledger #5488)

The item page's Save (title, body and priority), Close and Reopen, and a listing row's Close,
send the item's digest as the page drew it (`if_digest`; a close also sends `if_claim_digest`),
so the ledger refuses the write when somebody claimed, released, handed back, edited, closed or
reopened the item since. Comments, labels, links, claims and defers replace nothing and send no
digest; Release claim, Delete and Purge send none either, so each acts on the item as it is when
the button is pressed. A refused form comes back with the item as it is now, one sentence saying what changed
and who did it ("lawnboy-claude claimed this 4 minutes ago. Nothing was closed."), everything
that was typed, and a button that goes ahead with the new digests and says what it will do
("Close anyway and end lawnboy-claude's claim", "Save over the newer text"). There is no setting
that turns the check off. The dashboard and the keyboard offer none of these writes apart from
the page's own forms. A page drawn by an older gonk sends no digest, and its write is accepted
unguarded in this release only.

### Claims, lifecycle state and the doctor (ledger #775)

`ikigai-ledger` 0.5.0 gives every item a **lifecycle state** (one value, moved by a
compare-and-set; no state is `filed`), **leased claims** (`lease=30m`; an expired lease is not
freed, it is taken over), and a read-only **doctor** of five stored checks. The item page shows the
state and the claim: its holder, its kind, and its lease and expiry. The claim form takes an
optional lease. `/l/{ledger}/doctor` lists what the doctor found (orphaned, abandoned,
lease-expired, unknown-state, two-states), with each remedy as text. It repairs nothing.

Configure a lifecycle per named ledger with a repeatable config line:

```toml
gonk.ledger.lifecycle = "tasks ~/.config/ikigai/workflow.ttl"
```

For example, `workflow.ttl` can give `tasks` a `closed` state:

```turtle
@prefix ledger: <https://ikigai-rs.dev/ns/ledger#> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .

<urn:iki:ledger:lifecycle:workflow> a ledger:Lifecycle ;
    owl:versionInfo "1" ;
    ledger:hasState <urn:iki:ledger:lifecycle:workflow:filed>,
                    <urn:iki:ledger:lifecycle:workflow:closed> .
<urn:iki:ledger:lifecycle:workflow:filed> rdfs:label "filed" ;
    ledger:order 0 ; ledger:inFlight false ; ledger:drain "dispatcher" .
<urn:iki:ledger:lifecycle:workflow:closed> rdfs:label "closed" ;
    ledger:order 1 ; ledger:inFlight false ; ledger:drain "archive" .
```

`urn:iki:ledger:tasks:item:{id}:state` then accepts `from=filed to=closed` and refuses
states outside this vocabulary. This lifecycle state is separate from closing an item with
its `close` action. Every lifecycle must declare `filed` first, with order 0 and not in
flight; each other state must either be in flight or name a drain responsible for it.
Unassigned ledgers retain the built-in kata-flight lifecycle. Several ledgers may load the
same file; different file contents declaring the same lifecycle name are refused, as are
duplicate assignments, invalid ledger names, missing files and invalid lifecycle documents.
A lifecycle must say its version (`ikigai-ledger` 0.18.0), because every transition records the
version it was checked against: a document without one is refused at startup with a sentence that
says so, and upgrading means adding the `owl:versionInfo` line above to it.
All files are read and validated at startup, before the store or doors open. Restart to
load changes. `~/` expands to the home directory; relative paths use the process's working
directory. Changing a lifecycle does not migrate stored states: the doctor reports states
outside the new vocabulary as `unknown-state`.

**A claim's kind is this server's to stamp, never the caller's** (`admit::claim_kind`). A claim
whose request carries a passkey principal is a `person`'s. A QUIC client's, an agent's, an
anonymous caller's and the owner socket's are a `machine`'s (Brian, 2026-10-09). The ledger
reports a machine claim on an item that is not in flight as orphaned, and leaves a person's hold
alone. The stamp reads the request's `principal`, which is sound only because every door
OVERWRITES that argument:

- `ikigai-web` stamps HTTP writes from the session cookie and drops a caller's `?principal=`. The
  `/act` form adapter forwards the door's principal to the action it issues.
- `ikigai-quic` stamps the connection's client IRI after removing a client's own.
- The socket stamps nothing, so its door now REMOVES any `principal` a caller sends
  (`doors::HubSpace::naming_nobody`). Before this, an owner process could have posed a claim as a
  person's.

`tests/claim_kind_775.rs` sends a forged passkey principal and `kind=person` through each door of
a real server and reads back what was stored.

### Browsing a repository at this port

```sh
open http://127.0.0.1:1062/browse                             # the roots this grant may read
open http://127.0.0.1:1062/browse/urn:repo:ikigai-core:tree   # straight into one
```

**An item's page links its repositories.** Each `repo:<name>` label naming a root the caller may
read gets a `Browse <name>` link under the item's labels, to `/browse/urn:repo:<name>:tree`. Any
other label, or a caller without that root's read, sees the plain label. A ledger's rows carry no
such link: the label is enough there, and a link per row is another tab stop on every row.

**The header carries a `Browse` link** whenever the caller may read at least one configured
root, next to the ledgers and `SPARQL`, and it lands on `/browse` — the list. One link rather
than one per root: seven repository names in a header stop being a header, and there is no
natural first root for a single link to point at. Both the link and the list are built from
the roots the caller may READ (`ikigai-browse`'s own two checks: a grant naming the root, or
the all-roots wildcard), so a caller is never offered a door that answers it a 403, and a
caller who may read nothing sees no link at all.

The page is a gonk page — same header, same sign-in control — with one region that loads
`ikigai-browse`'s own HTML face into it. **Everything after that first paint is the face's
markup and the face's affordances**: crumbs, directory entries, file views, the annotate
form, Explain and Explain With, and whatever a later `ikigai-browse` adds. gonk renders none
of it and knows about none of it; it supplies the door and the identity.

Those affordances are written `hx-get="/k/source {iri} [k=v …]"` and
`hx-post="/k/sink urn:iki:annotation"` — a command, in the path. ⚠ **This door cannot parse
that back into a resource**: it is the `ikigai-web` library, which percent-decodes the path
and then rebuilds a target IRI from it, and a command has spaces in it, which no IRI may. So
the command travels as one query value here —

```sh
curl 'http://127.0.0.1:1062/k?c=source%20urn:repo:ikigai-core:file:README.md%20as=text/html'
```

— and `web/gonk.js` folds the path spelling into that query form in the browser, on
`htmx:configRequest`, in one line that knows about commands and nothing about buttons. (The
standalone `ikigai-web` server parses the raw request-target itself, which is why the same
affordances work there untouched.)

★ **A line selected by its number fills the annotate quote** (ledger
[#658](http://localhost:1060/l/default/item/658)). A file view gives every line `id="L{n}"` and a
gutter self-link `href="#L{n}"`; clicking the number selects the line (`#L42` in the URL), and
`web/gonk.js` puts that line's text into the view's `form.browse-annotate input[name=exact]`, on the
gutter click, on `hashchange` and when a deep-linked view arrives. A quote the person has TYPED is
never overwritten. It is a hook on browse's own selection, not a new one: with scripting off the
`#L{n}` deep link and the gutter links work exactly as before, and the quote is typed by hand.

A gutter link is out of the tab order and the `<pre>` is the file's one tab stop (ikigai-browse
0.20.6), so the script also adds a *line to quote* field and a *quote line* button to the annotate
form (ledger #2905): type a number and press Enter, or Tab to the button, and the line is selected
and quoted the same way, with focus left where it was. The field shows the selected line, so the
button alone quotes a deep link's line. The status region says the new quote, or why there is none.

**What a browser may do here is entirely its grant.** `/k` runs every request under the
per-request capability above — so a cross-site `POST` mints nothing, a rebound `Host` reads
nothing, another page's link reads and never derives (ledger #880), and the anonymous loopback caller, which holds ledger tokens only, cannot read a
repository at all, let alone spend inference on explaining one. A signed-in identity can do
exactly what its grant names, and browsing needs a role beyond a ledger's grant.

### "On GitHub" (ledger #1907)

A browse page that shows a root, a directory or a file carries an **On GitHub** link above the
region, to the same path on GitHub: `tree/{ref}/{path}` for a directory, `blob/{ref}/{path}` for a
file. On a file view a selected line (`#L42`, a typed `#L10-L20`, or the line an annotation card's
`#annotation-{id}` names) carries onto the link. Like every link to GitHub on these pages (a
`owner/repo PR N` or `owner/repo#N` reference, a GitHub URL in a body, a layer entry's repository),
it opens in a new tab, with "opens in a new tab" in its name for a screen reader and an arrow after
its text, and it follows the region: when a click moves the region to another directory or
file, `web/gonk.js` asks for that view's link and swaps it in, and a view that is neither (an
explanation, the pull-request listing) shows none.

A pull request's page (`urn:repo:{root}:pr:{n}`, its explanation and its review) carries the same
link, to the pull request on GitHub: `pull/{n}` in the root's repository (ledger #2117). It names
no ref, so it has no note. The number is the one browse shows, which `gh` resolved; a clone whose
`gh` base repository is not its origin (a fork with an `upstream` remote) names the base with a
`gonk.browse.github` line.

**The ref.** The HEAD commit, when a `refs/remotes/origin/…` ref contains it: a permalink, so
GitHub shows exactly what the checkout holds. Otherwise the local tree is ahead, and the link
names origin's default branch (`origin/HEAD`, else GitHub's own `HEAD`) with a note saying so.
"Origin has it" is as of the last fetch or push: gonk runs no network `git`.

**The repository** is the root's `remote.origin.url` in any form GitHub hands out
(`git@github.com:owner/repo.git`, `ssh://git@github.com/owner/repo`,
`https://github.com/owner/repo(.git)`, with or without userinfo), normalized to
`https://github.com/owner/repo`; userinfo never reaches a page. A root whose origin is elsewhere,
or that has none, names its repository in the config home:

```toml
# repeatable; <root>=<owner/repo, or any URL form above>
gonk.browse.github = "core=ikigai-rs/ikigai-core"
```

A line naming a root this server does not serve, a repository that is not on GitHub, or a root
twice stops the server at start. With no GitHub origin and no line, there is no link.

The same facts are resources, under the root's browse grant like every browse row:

| name | what it is |
|---|---|
| `urn:iki:gonk:github:{root}` | the repository, the ref, whether it is a permalink, and the root's place in its repository, one `key value` per line (or `none {reason}`); read after `urn:repo:{root}:state`, so it is cached until the root's HEAD, refs or config change |
| `urn:iki:gonk:github:{root}:tree[:{path}]`, `…:file:{path}` | one view's page on GitHub (`href`, `ref`, `permalink`, `kind`, `note`), the path in browse's own spelling; `as=text/html` is the link the page shows |
| `urn:iki:gonk:github:{root}:pull:{n}`, `…:pull:{n}:file:{path}` | a pull request on GitHub (`pull/{n}`), or one file in its Files tab (`pull/{n}/files#diff-{sha256 of the path}`, the anchor GitHub gives each file there); `href`, `kind`, `number`; `as=text/html` is the link |

```sh
# a mount prefix is replaced by `urn:`, so an alias carries the whole name across
ikigai --mount "urn:gk:=$HOME/.ikigai/gonk.sock" \
  -c 'source urn:gk:iki:gonk:github:ikigai-gonk:file:src/github.rs'
```

### A repository's harness at `/harness` (ledger #3721)

A gonk-starter repository describes the rules its agents follow as a harness graph,
`.gonk/harness/harness.ttl` (vocabulary `https://ikigai-rs.dev/ns/harness#`): each control is a
guide (a rule in AGENTS.md) or a sensor (a hook, gate or review that refuses, warns or
reports), at a stage, regulating a category. Every refusal or warning a sensor makes is one line
of the working tree's ikigai-log segment, `.gonk/state/harness/firings.log`, with a command
digest and never the command. gonk reads both from a browse root, through the browse family
under the caller's capability: with no `urn:cap:browse:read:{root}`, nothing is shown. An edit to
`harness.ttl` shows on the next read, with no restart.

| resource | faces | |
| --- | --- | --- |
| `urn:iki:harness:control:id:{id}` | Turtle, JSON, text, HTML | one control, and how often it fired (`harness:entryCount`) |
| `urn:iki:harness:guide:id:{id}` · `urn:iki:harness:incident:id:{id}` | Turtle, JSON, text, HTML | one guide or incident, and the controls that cite it |
| `urn:iki:harness:coverage:query:{name}` | SPARQL JSON, an `rs:ResultSet` in Turtle, text, HTML, or the question (`application/sparql-query`) | `sensors-never-fired`, `guides-without-sensor`, `sensors-without-guide`, `incidents-without-sensor`, `repeated-warnings`, `top-recurring`, `firings-by-day`, `firings-by-control` |
| `urn:iki:harness:firing:date:{date}` | Turtle, JSON, text, HTML | a CONSTRUCT over the firings: each control that fired that UTC day, its outcome and its count |

Each takes `root=`. Without it, they read the first root this grant reads that has a harness.
The page draws the coverage questions' answers as counts in words ("2 sensors"), each guide as a
heading with the controls that state it listed under it (then the controls no guide states), and
the firings per day. Every count and name links to the page of the resource that answers it, at
its route with no `as`: the HTTP door hands a browser the HTML face, in gonk's page chrome, and
any other client the resource's own default. Each detail page offers its other faces under
"Other formats". A guide's page links to browse's view of the file that states it, at the
section's line, when the caller may read it there. A refusal is joined to a ledger item through the session
summaries of the ledgers the caller may read: "In the last 7 days the harness refused 14 actions,
11 of them on 9 ledger items you may read." Counts only: no command digest, session or tool is
served.

### Harness packs, root descriptions and firings from outside the tree (ledger #3786)

A **pack** is a harness graph that applies to many repositories at once: an operator's rules,
enforced by hooks in every repository its agents work in. It lives in one file in one browse root,
and its firings live outside any tree. A root's page loads its own `harness.ttl` (if it has one)
plus every pack that applies to it, and asks the coverage questions of that union. A root with no
pack reads exactly as it did before.

```toml
gonk.browse.description = "~/.config/ikigai/gonk/roots.ttl"
gonk.harness.pack       = "iki ops:claude/harness/harness.ttl"
gonk.harness.firings    = "iki ~/.local/state/iki/harness"
```

- `gonk.browse.description = "<path>"`: the operator's file of declared facts and taxonomies,
  read once at start. Once at most.
- `gonk.harness.pack = "<pack> <root>:<path>"`: binds a pack name to a file, read through
  `urn:repo:{root}:file:{path}` under the caller's capability, so an edit shows on the next read.
  A root gonk does not browse, a path outside the root or a missing file is refused at start.
- `gonk.harness.firings = "<pack> <directory>"`: a directory of ikigai-log v1 segments
  (`{session}.log`, rotated as `{session}.N.log`) belonging to a pack. Read-only, and only the
  directory's own regular `*.log` files: no subdirectory, hidden name or symbolic link, the rules
  a face's jail keeps. A line for a pack no `gonk.harness.pack` binds, or a directory that is not
  there, is refused at start.

**A root's description**, `urn:repo:{root}:description` (Turtle, JSON; HTTP door), is what a
shape is checked against, under `urn:cap:browse:read:{root}`. A caller without it learns nothing,
not even whether the root exists. It never holds a path. It has two parts:

- *derived facts* gonk computes: `browse:rootName`, `browse:githubOwner` and
  `browse:githubRepository` (from a `gonk.browse.github` line), and a `browse:topLevelFile` for
  each of `Cargo.toml`, `package.json`, `pyproject.toml`, `ACCESSIBILITY.md` and `.gonk/` the
  root holds at its top;
- *declared facts* a person writes on `<urn:repo:{root}:description>`: `browse:team` (a
  `foaf:Group`), `browse:rootClass`, `browse:osTarget` (several allowed), `browse:targetType` and
  `browse:targetCustomer`. A property the operator's file types `browse:DescriptionProperty` is
  allowed too, with no code change, and is single-valued when also an `owl:FunctionalProperty`.

Declared facts come from the operator's file and from the repository's own `.gonk/root.ttl`
(where `<>` is the description), and are unioned. On a single-valued property where the two
disagree, the operator's value is kept and the description says so (`browse:override`). A
property the operator gives `browse:valuesFrom <scheme>` takes concepts of that SKOS scheme
(`skos:inScheme` or `skos:topConceptOf`). **The subset validator has no property paths, so each
declared concept's `skos:broader` ancestors are materialized into the description as values of
the same property**, with the `skos:broader` pairs that justify them: a shape's
`sh:hasValue os:unix` matches a root declared `os:linux`. The operator's file is checked at
start with a closed SHACL shape and refused in words, naming its line: a value that names no
concept of its scheme, a property no description takes, two values of a single-valued property,
a team that is not a `foaf:Group`, or a description of a root gonk does not browse. A target
customer may be confidential, which is why the whole description sits under browse read.

A sample operator's file: two teams, a small class scheme, and one root described fully.

```turtle
@prefix browse: <https://ikigai-rs.dev/ns/browse#> .
@prefix skos:   <http://www.w3.org/2004/02/skos/core#> .
@prefix foaf:   <http://xmlns.com/foaf/0.1/> .
@prefix rdfs:   <http://www.w3.org/2000/01/rdf-schema#> .
@prefix class:  <urn:iki:class:> .
@prefix os:     <urn:iki:os:> .
@prefix type:   <urn:iki:type:> .
@prefix cust:   <urn:iki:customer:> .

<urn:iki:team:core> a foaf:Group ; rdfs:label "Core" .
<urn:iki:team:web>  a foaf:Group ; rdfs:label "Web" .

<urn:iki:scheme:class> a skos:ConceptScheme ; skos:prefLabel "root class" .
class:module      a skos:Concept ; skos:inScheme <urn:iki:scheme:class> ; skos:prefLabel "module" .
class:client-face a skos:Concept ; skos:inScheme <urn:iki:scheme:class> ; skos:prefLabel "client face" .
class:tooling     a skos:Concept ; skos:inScheme <urn:iki:scheme:class> ; skos:prefLabel "tooling" .

<urn:iki:scheme:os> a skos:ConceptScheme .
os:unix  a skos:Concept ; skos:inScheme <urn:iki:scheme:os> ; skos:prefLabel "Unix" .
os:linux a skos:Concept ; skos:inScheme <urn:iki:scheme:os> ; skos:prefLabel "Linux" ; skos:broader os:unix .
os:macos a skos:Concept ; skos:inScheme <urn:iki:scheme:os> ; skos:prefLabel "macOS" ; skos:broader os:unix .

<urn:iki:scheme:type> a skos:ConceptScheme .
type:library a skos:Concept ; skos:inScheme <urn:iki:scheme:type> ; skos:prefLabel "library" .

<urn:iki:scheme:customer> a skos:ConceptScheme .
cust:paying a skos:Concept ; skos:inScheme <urn:iki:scheme:customer> ; skos:prefLabel "paying" .
cust:public a skos:Concept ; skos:inScheme <urn:iki:scheme:customer> ; skos:prefLabel "public" .

browse:rootClass      browse:valuesFrom <urn:iki:scheme:class> .
browse:osTarget       browse:valuesFrom <urn:iki:scheme:os> .
browse:targetType     browse:valuesFrom <urn:iki:scheme:type> .
browse:targetCustomer browse:valuesFrom <urn:iki:scheme:customer> .

<urn:repo:core:description>
    browse:team <urn:iki:team:core> ; browse:rootClass class:module ;
    browse:osTarget os:linux, os:macos ; browse:targetType type:library ;
    browse:targetCustomer cust:public .
```

**A pack names itself** with `<urn:iki:harness:pack:name:{pack}> a harness:Pack`, an
`rdfs:label` and an `owl:versionInfo`; its guides, controls and incidents keep their own IRIs. It
**applies by shape**: `<pack> harness:rootShape <shape>`, a SHACL node shape in the pack's own
file, over root descriptions. It applies to every root whose description conforms, checked with
ikigai-shacl's subset validator (`ikigai_shacl::core_shacl`, which gonk never serves). The shape's
own targets are ignored; it is aimed at one description at a time. A shape the subset validator
refuses (`sh:or`, a property path) is stated on the page in words, and the pack is not loaded
there. **A rule can narrow further** with its own `harness:rootShape <shape>`: it stays only on
the roots that match that shape too. An IRI-valued `harness:appliesTo` is still accepted for this
release with a deprecation line on stderr, and the next release drops it; a string `appliesTo`
remains the hook rule's tool word. The motivating pack, and two narrower rules:

```turtle
@prefix harness: <https://ikigai-rs.dev/ns/harness#> .
@prefix browse:  <https://ikigai-rs.dev/ns/browse#> .
@prefix sh:      <http://www.w3.org/ns/shacl#> .
@prefix owl:     <http://www.w3.org/2002/07/owl#> .
@prefix rdfs:    <http://www.w3.org/2000/01/rdf-schema#> .

<urn:iki:harness:pack:name:iki> a harness:Pack ; rdfs:label "iki rules" ; owl:versionInfo "1.4" ;
    harness:rootShape <urn:iki:harness:shape:ikigai-rs> .

<urn:iki:harness:shape:ikigai-rs> a sh:NodeShape ; rdfs:label "are owned by ikigai-rs on GitHub" ;
    sh:property [ sh:path browse:githubOwner ; sh:hasValue "ikigai-rs" ] .

<urn:iki:harness:shape:public-library> a sh:NodeShape ;
    rdfs:label "are libraries whose target customer is public" ;
    sh:property [ sh:path browse:targetType ; sh:hasValue <urn:iki:type:library> ] ;
    sh:property [ sh:path browse:targetCustomer ; sh:hasValue <urn:iki:customer:public> ] .

<urn:iki:harness:shape:rust> a sh:NodeShape ; rdfs:label "hold a Cargo.toml" ;
    sh:property [ sh:path browse:topLevelFile ; sh:hasValue "Cargo.toml" ] .

<urn:iki:harness:control:rust-ci> a harness:Control ; rdfs:label "gate: Rust CI is green" ;
    harness:rootShape <urn:iki:harness:shape:rust> .
<urn:iki:harness:control:axe-in-ci> a harness:Control ; rdfs:label "gate: axe runs in CI" ;
    harness:rootShape <urn:iki:harness:shape:public-library> .
```

**Explicit adoption still works**: a root's own `.gonk/harness/harness.ttl` may write
`<> harness:adopts <urn:iki:harness:pack:name:{pack}>` for a pack whose shape does not reach it. A
root gets a pack if its shape matches or it adopts it. Adopting a pack no line binds is stated on
the page. Each guide, control and incident from a pack says so ("From the pack “iki rules” 1.4,
which applies to roots that are owned by ikigai-rs on GitHub", from the shape's `rdfs:label`, else
its `sh:message`), on the page, on its own page, and as `pack` in its JSON. Resources keep their
names (`urn:iki:harness:{kind}:id:{id}` with `root=`, `id` the IRI's last segment). If two
loaded graphs give one kind and id to different IRIs, the page is refused with a message naming
both IRIs. gonk does not guess which one you meant.

**Firings from outside the tree** count on a root's page when their `repo=` names that root,
unioned with the tree's own `firings.log`. The rest (`repo=-`, a root the caller cannot read, a
root gonk does not browse) count only on the pack's line under "Packs": "3 firings outside any
repository you may read". What is served is unchanged: counts per control and day; a session is
read only to join a firing to ledger items through session summaries; never a command or a
session. The directory grows, so nothing that reads it is cached. A page read over 3,510 lines in
15 segments took about 0.18 s in a release build and 0.67 s in a debug one
(`tests/harness_packs_3786.rs` measures it), so v1 keeps no index.

**Not in v1**, and where each would attach. *Pinning a pack version* would be a third word on the
`gonk.harness.pack` line, checked against the pack's `owl:versionInfo` when it is read.
*Fetching packs from a URL or a registry* would replace the `<root>:<path>` source with a fetched
copy held in gonk's store, read through the same per-request assembly (`packs::assemble`).
*Private or paid packs* would put the pack's read behind a capability of its own beside the
source root's browse read. *Editing packs or shapes from the page* would be a write through
browse's file family, which gonk does not offer today. Filters and a harness picker on the page
are a separate item.

### Query sensors: `harness-*` scripts on gonk's tick (ledger #3726)

A query sensor is a published SPARQL script named `harness-{id}`: an ASK fires when it answers
`true`, a SELECT when it has a row. gonk runs every published one not assigned to a named schedule on a shared tick, as
`urn:script:harness-{id}:result`, under what the script declares, what its publisher held at
publish and the scripts' ceiling (the ledgers' reads), whichever is least. So a sensor a customer
publishes never reads more than its publisher could. A sensor that compares against the clock
declares `# @param now xsd:dateTime`, and the tick binds it to its own time.

```toml
# how often the sensors run (this IS the default; "off" for none)
gonk.sensor.every = "15m"
# file an item in this ledger when a sensor fires (unset: record the firing only)
gonk.sensor.ledger = "default"
```

A sensor fires when its answer turns from quiet to firing. Each firing is one `gonk:SensorFired`
line in gonk's sealed log segment, its subject the control (`urn:script:harness-{id}`), with the
version digest and the row count, never a row. With `gonk.sensor.ledger` set, a firing also files
one item labeled `sensor` and `harness-{id}`. Nothing more is filed while that item is open.

The first tick after a start is phased to the last one (ledger #4364): each tick stamps its time
in the data home's `sensors/last-tick` (`~/.ikigai/sensors/last-tick`), and a start waits only what
is left of the cadence since that stamp, so a restart never pushes a tick more than one cadence past
the last. With no stamp, or one a cadence old, the first tick runs at once: a tick is read-only
queries and a filing the open-item rule guards, so an extra one after a restart files nothing twice.

Two refusals at publish: the library refuses a script that reads a graph its publisher cannot,
and gonk refuses a `harness-*` script that is not a SPARQL ASK or SELECT, or that reads beyond the
ceiling (a browse graph, `GRAPH ?g`), since no tick could run it.

Three examples ship in `src/sensors/`, each over the default ledger:
`closed-without-evidence.rq` (a done close naming no evidence), `merged-without-verdict.rq` (a
close that names a pull request, with no `verdict:` line in the note written with it) and
`lapsed-claim.rq` (an open item whose claim's lease lapsed over a day ago, nobody taking it
over). Publish one as a person who reads that ledger and may publish it, signed in:

```text
$ ikigai-gonk passkey invite brian --ledger default=read --script harness-lapsed-claim=publish
$ curl -X POST -b 'gonk_session=…' --data-binary @src/sensors/lapsed-claim.rq \
    'http://localhost:1062/script/harness-lapsed-claim?language=sparql'
```

### Named work-item schedules (ledger #4365)

A schedule decides when to file a work item. It never runs the work itself. A worker can
take the item with the ledger's usual `next` and claim.

```toml
gonk.schedule.upkeep = "every=1h ledger=maintenance labels=upkeep,operations"
gonk.schedule.evidence = "every=30m ledger=review labels=check when=harness-closed-without-evidence"
```

Declare each name once and restart gonk to apply changes. The interval must be at least one
minute, and each declaration needs a ledger and comma-separated labels. The optional
`when=` names a published `harness-*` ASK or SELECT. It files only when the ASK is true or
the SELECT has at least one row. If the script is absent, not published or errors, no item is
filed and the attempt is reported as a failure. A harness script named by a schedule is
taken off the shared sensor tick. Unnamed scripts keep their existing sensor cadence, ledger,
edge-triggered logging and labels. Turning off the legacy tick does not turn off named schedules.
One timer checks the schedules in sequence, so a slow condition can delay the schedules
behind it.

Each schedule adds the reserved label `schedule:<name>` to its configured labels. An open item
with this label in the target ledger suppresses new filings. For a schedule with `when=`, an
open legacy item labeled both `sensor` and the script name also blocks filing in that ledger.
If you move a sensor to a different ledger, close its open item in the old ledger before
enabling the schedule.

The newest live item filed by the schedule, including a closed one, supplies the phase through
its filing time. Keep its identity label to preserve that phase. A new schedule is due
immediately, and after downtime it tries at most the current slot without filing a backlog.
If the clock moves backward, the timer waits at most one interval to try again. After an
error, the timer retries in five minutes or one interval, whichever is shorter. A retry in
the same slot uses the same durable `append key=`, which keeps the slot from filing twice.
If the slot has passed, the timer only tries the current one. A skipped or failed check does
not move the durable phase. The next check and consecutive failure count are kept only in
memory.

An unconditional hourly schedule can file roughly **8,700 items a year** even with at most
one open item at a time. Use a dedicated ledger for recurring work to keep that volume out
of other queues.

Read the inventory and status over the socket, or with the operator read grant
(`urn:cap:gonk:system:read`). The resources answer plain text or `as=application/json`.

```sh
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:schedule'
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:schedule:status'
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:schedule:name:upkeep'
```

Status lists the declaration, last firing, next due time (marked `OVERDUE` when past),
consecutive failures and the open item's IRI, if any. Until the ledger has an append-only
grant, named schedules use the existing root filing path. A script condition still runs with
the same publishing grants and read ceiling as a query sensor.

### The kernel's constraint, sampled into the log (ledger #4094)

Off by default. With `gonk.constraint.sample = true` in the config home, gonk reads
`urn:kernel:constraint` (its Turtle face, under `urn:cap:kernel:inspect` and nothing else, as
`urn:iki:gonk:recorder:constraint`) every 15 minutes and once at shutdown (SIGTERM or SIGINT),
and writes one `ik:ConstraintSample` entry per reading into gonk's log segment (`gonk/log/`).
This is build step 1 of ikigai-core's `docs/design/constraint-history.md`: a sampler over the
kernel's window, with no core change.

```toml
gonk.constraint.sample = true
# gonk.constraint.every = "15m"          # this IS the default; a minute or more
# gonk.constraint.host = "gonk"          # the host's configured name (this IS the default)
# gonk.constraint.deny = "user-inbox"    # an endpoint id whose rows are dropped; repeatable
```

A malformed value stops the server at start. Each entry names its host, the sampler's first
reading as `kernelStarted` (the window carries no start), the interval (`sampleSince`,
`sampleUntil`), `sampleSource=window`, and per listed target its rank, endpoint id, target
shape, uncached and cached counts and uncached milliseconds. `src/constraint.rs` maps every
column to its vocabulary term.

**What a window sample can say.** The window is the last 512 resolutions, top five only. A
reading says "this was the constraint when we looked", not how much it cost over the 15 minutes.

**Privacy: shapes, never values.** The window holds each target's full IRI, and a template
target's IRI carries its argument (`urn:file:/home/alice/notes.md`). That IRI is never written.
A row records the endpoint id and the target's shape, found in the hub's binding table: an
exactly bound name as it is bound, or the ONE template pattern bound to that endpoint
(`urn:file:{path}`). **A template target with no such shape (two templates on one endpoint, a
prefix binding, a name the hub no longer resolves) is recorded as nothing**: the row is dropped
and counted in `droppedUnshaped`. Nothing is hashed. A row whose endpoint id is on
`gonk.constraint.deny` is dropped and counted in `droppedDenied`.

### A root's git history as weekly series (ledger #1631)

The delivery dashboard's git source (ledger [#1630](http://localhost:1062/l/default/item/1630)):
commits per week, and test functions added and removed per week, per language, for every
browse root.

```sh
ikigai --mount "urn:iki:gonk:=$HOME/.ikigai/gonk.sock" \
  -c 'source urn:iki:gonk:history:ikigai-cli:weekly as=text/csv'
```

| name | what it is |
|---|---|
| `urn:iki:gonk:history:{root}:weekly` | the series at the root's HEAD now: reads `urn:repo:{root}:state` for the HEAD and answers the name below with the same arguments |
| `urn:iki:gonk:history:{root}:weekly:at:{sha}` | the series as at one commit (a full id): a constant, so cached as long as the kernel keeps it |

Arguments: `weeks` (1 to 520, default 52; the window ends with the week holding the commit's
own committer date) and `as` (`text/plain`, the default, with the method stated under the
table; `text/csv`, one row per week, every week present; `text/turtle`, an RDF Data Cube
dataset with one observation per week and one measure property per column, named
`urn:iki:gonk:measure:{column}`).

**The method** is in each resource's description and on its text face: commits are non-merge
commits by committer week (weeks begin Monday 00:00 UTC); a test added or removed is an added
or removed diff line that begins `#[test]` or `#[tokio::test` in a `.rs` file, `def test_` or
`async def test_` in a `.py` file, or `Deno.test(` (`.only(`, `.ignore(`) in a TypeScript or
JavaScript file.

**Cacheable per HEAD, without a thread of its own.** A commit id names an immutable history,
so the series as at a commit never changes, and a new commit is a NEW NAME rather than a cut.
The HEAD-relative name hangs from `state`, which the root watch cuts on every change to the
root's refs (and on every working-tree edit, since that thread is coarse): after an edit that
moves no HEAD only the `git status` probe reruns. Measured over ikigai-cli's history on plasma
(520 commits in 52 weeks): about 0.3 s cold, about 10 µs warm, about 25 ms after a cut
(`cargo run --release --example history-cost -- ikigai-cli=<path>`).

**Bounded, and the bound refuses.** Both `git log` passes share a 30 s budget; past it the
child is killed and the read is refused as a timeout, never answered with a partial count.

**Authority is browse's.** Reading a root's history is reading the root: both names declare
`urn:cap:browse:read:*` and enforce `urn:cap:browse:read:{root}`, so the anonymous loopback
caller reads none of it, as it reads no browse row.

### Provisioning a browsing identity: the `--browse` roles

`passkey invite` and `client add` take `--browse <read|derive>`: the repositories as a ROLE,
the way `--ledger` and `--browse-graph` are roles, so an operator names what an identity may
DO and the tool writes the tokens. Each role holds the one before it:

```text
--browse read     urn:cap:browse:read:*     read the repositories: files, trees, git state,
                                            annotations, the archive listing. --root <root>
                                            (repeatable) names roots instead of every root
                  urn:cap:store:read:graph:urn:iki:browse:graph:default
                                            the browse graph's quads, through
                                            urn:iki:store:graph-* (no file contents)
--browse derive   urn:cap:annotate          mint annotations, publish a finding. DELETING an
                                            annotation also needs the read on ITS root
                                            (browse 0.17.0), which the role carries
                  urn:cap:net:<mount host>  EXPLAIN and REVIEW: reach the mounted model,
                                            which spends its inference
```

```sh
ikigai-gonk grants --browse derive            # print what it would write, on THIS server
ikigai-gonk passkey invite brian --ledger default=delete --browse derive
ikigai-gonk client add box --browse read --root ikigai-core
```

- **`derive` is the dangerous one, and it is one word on purpose.** Spending inference used to
  be three tokens an operator assembled by hand; now it is a flag `--help` names and a grant
  visibly carries.
- **The net scope is read from this server's own `gonk.mount`**, never typed: the host of a
  `quic://` target (`urn:cap:net:127.0.0.1` for `quic://127.0.0.1:4433`, the peer's name for a
  remote one), `localhost` for a socket. With no mount, `derive` is refused: explain and review
  derive through the mounted peer, so there is nothing to grant. A `--root` that is not a
  configured `gonk.browse.root` is refused too, since a token naming it would match nothing.
  So these commands read `config.toml` (or `--config`) whenever `--browse` is given.
- **`derive` always carries `urn:cap:annotate`, and that keeps the review trigger safe.** A
  headless reviewer needs the net grant WITHOUT the publish token, and arming refuses any
  grant that can publish (below). Since no role mints one without the other, nothing these
  commands write can arm the trigger.
- **Not in either role:** the browse graph's WRITE door (raw quads, `--browse-graph write`;
  `ikigai-browse` writes its own archive and annotations without it), and `urn:cap:exec:read:gh`,
  which the pull-request layers need. A grant that should reach those still names them in
  `grants.json` by hand, and the file is re-read on every request and checked fail-closed
  either way: the whole-dataset store tokens and the `urn:cap:net:*` / `urn:cap:exec:*`
  offering wildcards are refused however they got there.

**Rewriting a grant says what it moves.** A grant name is shared by every certificate and
passkey enrolled under it, so writing different scopes under an existing name is refused
unless `--force` — and the refusal names every scope the rewrite would remove and add. With
`--force` the same list is printed after the write. Re-enrolling a hand-widened grant used to
narrow it silently, which turned a feature off with no signal (ledger
[#435](http://localhost:1060/l/default/item/435)); now it reads:

```text
ikigai-gonk: grant `brian` already exists in …/gonk/grants.json with different scopes — nothing was written. Replacing it would NARROW it and widen it:
    removes  urn:cap:net:localhost
    removes  urn:cap:exec:read:gh
    adds     urn:cap:net:127.0.0.1
Use --force to replace it, which changes every identity enrolled under it
```

A reordering of the same scopes is no change, and is written without `--force`.

**`--force` writes the grant whole, narrowing included, by design**: a ledger or root that
leaves the flags leaves the grant, so a script can keep a grant in step with what it serves. A
scope no flag names (`urn:cap:exec:read:git` for ikigai-repo's code links, say) is kept by naming it
with `passkey invite --scope <urn>`, repeatable, which goes into the same grant in the same
write as every other flag, so no session under the grant ever sees it missing (ledger
[#3401](http://localhost:1060/l/default/item/3401)):

```sh
ikigai-gonk passkey invite chris --ledger default=write --scope urn:cap:exec:read:git --force
```

Each value must be a `urn:cap:` scope with no empty segment and no whitespace, and it is held to
the rule `grants.json` is held to (no whole-dataset token, offering wildcard, door marker,
identity name or owner token); a refused value is named and nothing is written. A repeated
`--scope`, or one another flag already grants, is stored once, silently. `passkey list` prints
each passkey's grant scopes as `grants.json` stores them. `client add --scope <urn>` takes the
same flag under the same contract, for a certificate's grant (ledger
[#3652](http://localhost:1060/l/default/item/3652)).

To learn what a set of flags means before writing it, `client add … --print` prints the scopes
they resolve to and, for an existing grant, the `removes` and `adds` lines a write would make,
and says whether it would be refused without `--force`. It mints no bundle and writes nothing,
`--force` or not:

```sh
ikigai-gonk client add chris --ledger default=purge --scope urn:cap:exec:read:git --print
```

**To change a grant and mint nothing else**, use `grant set` (ledger
[#3852](http://localhost:1060/l/default/item/3852)). It takes the same grant flags as `client
add` and `passkey invite`, which resolve to scopes through the same code, and writes only that
grant in `grants.json`. It makes no certificate, bundle, enrollment or invite link, and leaves
`clients.json` alone. Say a viewer grant a passkey already holds has to gain a ledger:

```sh
ikigai-gonk grant set viewer --ledger default=read --ledger notes=read --print   # what it would remove and add
ikigai-gonk grant set viewer --ledger default=read --ledger notes=read --force
```

A new grant is written without `--force`. An existing one with different scopes is refused,
and the refusal names every scope the write would remove and add. With `--force` the grant is
written whole. `--print` writes nothing. The write is the one `client refresh --write` makes:
`grants.json` is backed up beside itself as `grants.json.bak-<UTC stamp>-grant-set`, then
replaced atomically. Every certificate and passkey enrolled under the grant holds the new
list from its next request (HTTP) or connection (QUIC), with no restart.

⚠ **A click on Explain spends inference.** The per-face token ceilings
(`gonk.explain.*.max_tokens`) bound ONE call; what bounds them over time is one window on the
mount, `gonk.mount.calls_per_hour` (2,000 by default; [explaining](#explaining-what-it-browses)
says how it counts). A directory-grain explanation fans out
per child inside `ikigai-browse` — each child's own explanation, recursively, with unchanged
children as archive hits — so one click on a large directory is many model calls, and the
door cannot see that from outside. `/k` issues exactly one kernel request per HTTP request
and prefetches nothing; the rest is the resource's economics, not the door's.

### The review Queue: a human publishes, or nothing does

```sh
open http://127.0.0.1:1062/queue                      # what is pending, in triage order
open 'http://127.0.0.1:1062/queue?state=published'    # what was published, and who rated it what
open 'http://127.0.0.1:1062/queue?group=file'         # decide in batches — a kind the contract declares
open 'http://127.0.0.1:1062/queue?summary=unconfirmed' # the walk: declines nobody evidently meant
```

Since `ikigai-browse` 0.5.0 a review pass no longer mints annotations. It produces **pending
findings** at `urn:iki:finding:{id}`, and `Sink urn:iki:finding:{id} decision=publish` — gated
by `urn:cap:annotate` — is the only path into the `urn:iki:annotation:` family. Brian's rule,
2026-09-19: *"Nothing gets published to Gonk except by the human."* This page is the face for
that act, and the interlock it creates is the reason the git-event trigger above can land
complete and deliberately unable to publish anything.

⚠ **A queue is not a gate.** Nothing in it blocks a commit, a push or a merge. The word reads
like a gate to anyone who has used one, so the page says so in as many words.

★ **The page asks a human only about the SERIOUS findings** (ledger
[#496](http://localhost:1060/l/default/item/496)). Brian, 2026-09-21: *"the preference is to
highlight issues that need addressing, so narrowing the squishy stuff is the priority"* — and,
the same day, on praise: *"positive signal is still signal and tells us something about the
code."* Both hold, about different places: **minting** keeps every severity, **triage** asks
about `gonk.queue.serious` (default `critical,major`) plus any unrated finding. Everything else
is still minted, anchored and counted — the page says how many it left out and which words they
carry, `?severity=all` lists them, and the header badge shows both numbers (`134 +185`: waiting
for a decision, and minted-not-queued). A decided row is listed whatever its word: it asks
nothing. The words are validated at start against the finding contract's own `severity` set,
so a `gonk.queue.serious` the contract does not declare stops the server naming both lists.
On 2026-09-21 the default hid 185 of 319 pending rows.

★ **The page ORDERS by the judge's verdict, and hides nothing** (ledger
[#696](http://localhost:1060/l/default/item/696), Brian 2026-10-02). `ikigai-browse` 0.16.0 runs a
JUDGE on each serious finding a pass mints — a second call with the context the reviewer lacked,
four narrow answers, a verdict by rule — and attaches the verdict to the finding row. The Queue
draws confirmed findings first, then the ones no judge has looked at, then the unsure, then the
ones a judge could not judge, then the refuted, **folded last** with the judge's four answers and
reasons inside and the decision form intact. The sort is stable, so within one standing the
findings resource's own triage order is kept; the same order holds inside every batch group,
where a folded member keeps its box outside the fold. Every row says where it stands in words with
the judge's tag (`judge: … · judge-v2@<model>`), the list says how many stand where, and the
header badge's numbers do not change: a refuted finding is still waiting for a decision. The
judge is `gonk.review.judge` (default `urn:llm:coder:ask`, browse's own; `"off"` for none), and
its per-call ceiling `gonk.review.judge_max_tokens` (default 400, browse's own; a reasoning judge
such as gpt-oss answers empty at 400 and wants thousands). Its
verdict words are the findings contract's own `verdict` set (browse 0.16.1): gonk reads them from
it and spells none, ordering by POSITION in that set (the first leads, the second is folded and
hidden, any other is uncertain), a mapping a test pins by running browse's own judge rule. A
browse that declares no set stops the server at start, naming the floor. A row is routed by its
LATEST verdict and labeled with that judge's tag, so after a judge or prompt-version change
(judge-v2, ledger #483) a row judged only by the earlier version keeps its verdict, says whose it
is, and is re-judged by the next backfill run; while more than one tag is in play the order line
counts them.

★ **The queue that predates the judge is BACKFILLED on an operator's word**, never on start:

```text
urn:iki:gonk:judge:backfill   Source  where the run stands (as=application/json for the numbers)
                              Sink    content=start | content=stop
```

`ikigai -c 'sink urn:iki:gonk:judge:backfill content=start'` over the owner-only socket walks
every serious pending finding that exists when it starts, one at a time, through browse's
`urn:repo:{repo}:judge-finding:{id}` with the configured judge. Exists comes first, so a
finding already judged under that judge's tag costs no model call. A stop takes effect after the
call in flight, and the next start resumes past everything judged. The run waits while a review
pass is in flight, however it was started (the queue's passes, the page's Review button, a person
on the socket: the browse family counts every review Source while it runs), or while the armed
review queue has requests waiting. A finding whose reviewed
version cannot be recovered is counted with browse's reason, shown on its Queue row as "could not
judge", and asked again only on the next run. The run uses exactly the browse read and
`urn:cap:net:<the mounted peer's host>`; starting it needs a browse read and a net grant, like
any derivation. With `gonk.review.judge = "off"` it refuses to start. The Queue page shows where
the run stands once it has run.

★ **"Real, reproduced" is recorded on a publish** (ledger #696). The decide form carries a
"reproduced" box beside Publish (its value is the finding contract's own `reproduced` word; the
note says how), and a published finding not yet marked offers a folded "record a reproduction"
form: `decision=publish reproduced=… revises=<the publish>`, a revision that keeps the outcome and
the rating, stamped `made=single` at the door like every decision. A reproduced publication says
so on its row, in words. The mark travels only with a publish: a box ticked before pressing
Decline is dropped, as a reason word picked before pressing Publish is. A refused submit keeps the
tick and the note, and a refused reproduction comes back open with its note.

★ **The Queue reads each root once per change, not once per view or poll** (ledger #667, and
ledger [#947](http://localhost:1060/l/default/item/947) for the page). The header badge, the Queue
page and its batch and walk views read every root's findings through ONE memo
(`queue::Reads`, held beside the watch's epochs): per root, per caller's grant and per view, what
the last read answered. A root is read again only when it has moved since: the watch cut its
narrow thread (a file changed), a write through the browse family named it (a review pass, a
judge's verdict, an annotation), a decision named one of its findings, or a write through the
store's door could have reached the browse graph (that one moves every root). A poll or a page
after no change reads no findings at all, and a page opened after a poll reads only what moved.
When several roots must be read they are read eight at a time (`queue::PARALLEL_READS`), and a
request that needs a read another request is already making waits for it and takes its answer
rather than starting a second.

Why it matters, measured 2026-10-09 on a copy of the live dataset (a backup restored into a
scratch store, 48 roots, 3,600 pending findings, a signed-in grant with `urn:cap:browse:read:*`):

| | before | after |
|---|---|---|
| `/queue`, the first after a badge poll | 50.8–51.9 s | 1.6–2.0 s (the rows' first render) |
| `/queue`, again | 50.8 s | 68 ms |
| the badge, cold (after a restart) | 49.4 s | 13.3–13.6 s |
| the badge, after no change | 5 ms | 5 ms |

⚠ **What still costs.** One root's findings read costs ~0.85 s on that dataset whatever the root
holds, 0 findings or 855, because `ikigai-browse` 0.18.0's listing loads every finding in the
archive and keeps one repository's. So a cold badge is still ~13 s, the first view of a tab
(published, declined, a batch kind) is seconds, and each root that moves costs its 0.85 s on the
next poll. A listing that reads one repository's findings is browse's to offer, and would make
every one of those numbers small.

⚠ **What an operator sees.** The page is as fresh as the epochs: a finding written to the store
by something that is none of this server's doors is not listed until its root moves (in
production nothing else holds the store), and a PR finding's supersession, which browse decides
from `gh pr diff` on every read, is as fresh as its root's last move. Both were already true of
the badge. The page still bounds what it DRAWS: the first 50 rows, saying "showing the first 50
of N" with a link to all of them (up to 500); the cost was never the drawing.

★ **The badge never polls over itself.** Its span carries `hx-sync="this:drop"`: a tick while
the last poll is still in flight is dropped. htmx's default queues the last tick instead, so a
poll slower than its ten-second interval ran back to back for as long as the page was open.

⚠ **Severity is self-reported by the model**, and a gate on the word makes the word
load-bearing: [#449](http://localhost:1060/l/default/item/449) measured a prompt asking for
"major or worse" moving the serious share 27% → 62% by re-labelling. Two defences. Nothing gonk
renders or sends reaches a pass — the prompt is browse's, and no hint, banner or form copy here
can tell a model that only serious words get read. And `urn:iki:gonk:review:depth` reports the
**serious share of what this run has minted** (`serious_share_percent`, with the histogram
`findings_by_severity`), counting derived passes only: it was 27–33% on the incumbent model and
42% on q8 ([#491](http://localhost:1060/l/default/item/491)), and a jump with no model or prompt
change is the label inflating — re-examine the gate, do not celebrate the number.

**The header carries a `Queue` link** only when the caller may read at least one root **and**
holds `urn:cap:annotate` — a link to a page of things you cannot decide is worse than no link.
For the same reason the decision form is drawn only for a caller who could submit it: an offer
you refuse teaches people to ignore refusals. An **anonymous loopback caller can do nothing to
a finding in either direction** — it cannot read the queue (that needs `urn:cap:browse:read:*`)
and cannot publish one (that needs `urn:cap:annotate` as well), and
`tests/queue.rs::an_anonymous_loopback_caller_can_neither_read_nor_decide_a_finding` measures
both rather than asserting the reasoning.

★ **The severity menu, the decision buttons and the state nav are rendered from the
CONTRACT** — `Meta urn:iki:finding:{id}` and `Meta urn:repo:{repo}:findings`, read through the
kernel — never from a list in this crate. `ikigai-browse` deliberately serves one constant to
the Sink's `one_of`, to the review prompt and to its own menu so the three cannot drift; a
fourth copy here would be the one that went stale in silence, and the refusal would arrive at
the click. `tests/queue.rs::no_severity_word_is_written_down_in_this_crate` holds the page code
and the stylesheet to it, with the contract as the oracle. ⚠ When a contract cannot be read,
**no form is rendered at all** rather than a fallback menu.

**Both ratings are kept.** The model's proposal rides on the finding; the human's final rating
rides on the decision node. That is what makes *"is this reviewer calibrated?"* a query rather
than an impression, and it is why `published` and `declined` are states on this page rather
than clutter swept off it.

★ **Decide in batches** (ledger [#506](http://localhost:1060/l/default/item/506), `ikigai-browse`
0.12.0). The machine PROPOSES groups of pending findings — the kinds are the findings face's own
`group` set, read from the contract like every other menu here — and the page shows one kind at
a time, each group's members listed and ticked, each box one click to untick. Nothing is decided
until the button: a batch is one ordinary `Sink urn:iki:finding:{id} decision=decline
reason=<word>` per ticked member, under the caller's own capability, reported as "Declined N of
M" with each failure named. **A batch decline needs a reason word**; the group's suggestion is
pre-selected, never applied unpressed, and a batch with no word is refused whole before anything
is written. The kind whose groups carry a declined TWIN is the exception (Brian, 2026-09-25):
every one of its groups sits in one form and each member is pre-set to its own twin's word — a
twin with no word leaves that member's picker empty and the batch refused until it is picked.
Members are filtered to the serious set under the default scope and the counts are gonk's; a
doc file's comment-shaped and whole-file groups are the same proposal and are shown once.
**Publish is not batchable** — a bulk publish is the one act that would write to what other
readers see.

⚠ **A decision is kept, and the page says what changing one would be.** An identical repeat is
a no-op; anything that would change the record without naming it is refused, naming what is on
file. There is **no Delete on a finding** — declining is how a human removes one, and the
decline is the record. Undoing a *publication* is `delete urn:iki:annotation:{id}`, a separate
visible act under the same capability.

★ **A decision can be revised, and a decline nobody evidently meant stops steering** (ledger
[#653](http://localhost:1060/l/default/item/653), `ikigai-browse` 0.14.0). Measured 2026-10-01:
the 43 declines that pending recurrences pointed at carried no reason word, and 39 were made in
same-second bursts — yet each marked its repeats and pre-ticked them in a recurrence batch. Now:

- **The door stamps how a decision was made.** `POST /queue/decide` and `/k`'s finding Sink
  forward `made=single`; `POST /queue/batch` forwards `made=batch batch=<the member's group key>`.
  A form naming `made` or `batch` is refused — the browser never chooses its own provenance, as
  it never chooses the author.
- **Pre-tick on CONFIRMED evidence only** (Brian, 2026-10-01, amending the 2026-09-25 rule).
  browse computes `confirmed` on every decision: a wordless decline made in a batch, or inside a
  burst of declines with no provenance on record, reads `false`. A repeat whose twin is
  unconfirmed starts unticked, and its row says why in words.
- **The mark says so.** A recurrence mark, a twin line and a decision line carry "unconfirmed: no
  word, made in …" in text, with a link to the walk.
- **The walk** (`?summary=unconfirmed`, offered when the findings contract declares it) lists the
  unconfirmed declines that still steer a pending finding, grouped by the burst or batch they
  were made in, oldest first — browse's answer, per readable root. Each carries two small forms
  posting to `/queue/decide` with `revises=<its decision>`: confirm or reverse (with a rating, a
  word and a note), and withdraw (a note only — the Sink refuses a rating beside it). Every
  revision is a new decision, made singly, and the old one is kept; a revised decline leaves the
  list.
- **The pending form offers only the words that can START an answer.** The contract's
  `decision` set gained a withdrawal word that is refused on an undecided finding; which words
  those are is read from the input's own summary, never from a list here.

**The intray depth is on this page and nowhere else.** `ikigai-browse` does not expose it and
deliberately did not add it: that number belongs to the trigger above, which lives in this
repo. Without it *"nothing has happened yet"* and *"39 still queued"* render identically, which
is exactly the silent absence this page exists to prevent — so the line has four shapes, and
three of them are not a number: no queue configured, the queue is empty, N waiting, and *the
queue could not be read*.

⚠ **That count is read from the directory, not through the kernel**, and the reason is a gap
worth naming: the depth lives behind `Source urn:space:{name}`, which requires
`urn:cap:space:read`, and this server mints that token for **nobody** — so there is no
capability any page could run under that would be allowed to ask. Either the depth becomes a
resource of gonk's own with its own floor, or the space's read token becomes mintable; until
one of those, the page counts files the way the startup banner already does.

## Display rules for native pages

A deployment can replace `<config home>/gonk/display-rules.ttl` to style label, ledger,
item-level and lifecycle-state chips. The validated table is served at `/display-rules`
(`urn:iki:gonk:display-rule`). The shipped table is empty and documents the vocabulary;
[web/display-rules.ttl](web/display-rules.ttl) lists every supported field. Unknown fields,
unsupported looks, duplicate scalar values and invalid combinations stop startup.

```turtle
@prefix display: <urn:iki:gonk:display#> .
<urn:iki:gonk:display-rule:label:repo>
    a display:Rule;
    display:prefix "repo:";
    display:badge "outline";
    display:order 10;
    display:counts false;
    display:group true .
```

Each rule selects an exact `display:label`, a `display:prefix`, a `display:ledger` name,
a `display:level` (the full item class IRI as a string), or a `display:state` name.
A ledger can also scope another selector. Lowest integer `display:priority` wins, with ties
broken by rule IRI; integer `display:order` orders the chips. Both default to 100.
Looks are `plain`, `strong` and `outline`: existing theme colors with words, weight or a
border. Rules cannot supply CSS, markup or colors that bypass the contrast floor.

`display:counts false` removes matched labels from label facets while retaining item and
priority totals, chips and filters. Prefix grouping gives each complete label a page and a
rollup by lifecycle state, including closed items. Groups whose members are all closed move
to **Closed groups** and move back when reopened. Counts refresh on each page request and
form redraw; the page says when they were read. They cover the whole readable ledger,
independently of list filters and pagination. Union/project listings keep each ledger's
groups separate and omit unreadable ledgers.

A group page uses `/l/{ledger}/group/label/{key}` and
`urn:iki:gonk:page:group:ledger:{ledger}:label:{key}`. The key is the complete label encoded
as URL-safe base64 without padding, so punctuation and spaces cannot become resource syntax.
Page text shows the original label; queries use escaped literals. Every read uses the
viewer's own capability. These rules enrich gonk's native pages alongside the deployment's
optional add-on pages; they do not publish a vocabulary or a site.

## The render rules are a resource

A SPARQL result set is terminal by default: numbers you read out of the table and type
somewhere else. gonk turns some of its cells into controls — an item links to that item, a
`repo:` label asks the ledger for that repo's open items — and **what becomes a control is
decided by a rule table you can read, diff and replace**, served at `/render-rules` as Turtle:

```sh
curl http://127.0.0.1:1062/render-rules
```

Why a resource rather than a config key, or a list of column names in the binary: **a SPARQL
result set carries whatever variable names its author chose.** A renderer that special-cases a
column called `number` works for the queries shipped with it and fails for the query you write
tomorrow. So the rules match on what a cell IS — its term kind, the shape of its value, a value
prefix — and the table is data about how to read *this deployment's* data, which belongs in the
graph rather than in the code. Drop your own file at `<config home>/gonk/render-rules.ttl` and
gonk serves and obeys that one instead; a table it cannot obey stops the server at startup,
because a rule that silently did nothing would look exactly like one in effect.

| the rule shipped | matches | what the cell becomes |
| --- | --- | --- |
| `rule:item-iri` | a `urn:iki:ledger:{ledger}:item:{id}` value, under any column | a link to that item |
| `rule:item-number` | a bare integer, under a column named `number`, `item`, `n`, … | a link to that item |
| `rule:repo-label` | a literal starting `repo:` | a link that runs that repo's **open** items |
| `rule:ledger-curie` | an IRI in the ledger vocabulary namespace | `ledger:local`, with a visible prefix binding above the table |

A deployment can also abbreviate its own vocabulary without changing gonk:

```turtle
@prefix render: <urn:iki:gonk:render#> .
<urn:example:curie> a render:Rule ;
    render:matchKind "uri" ;
    render:matchPrefix "https://example.org/vocab#" ;
    render:curie "example" .
```

This displays `https://example.org/vocab#open` as `example:open`. Each used prefix is bound
once in visible text above the result table, including prefixes in linked cells. A CURIE rule
and a control rule can both apply: controls still match and substitute the original full IRI,
and their accessible names include the visible CURIE. Ordering is independent for display and
controls, using `render:order` then the rule IRI. Each CURIE rule requires one namespace and
`matchKind "uri"`; conflicting bindings for the same prefix are refused. Replacing the table
replaces abbreviation too: an empty table leaves full IRIs and no controls. Machine faces
always keep their original values. See the served Turtle for the complete vocabulary.

⚠ **A bare integer is genuinely ambiguous, and that is why one rule reads a column name.**
`SELECT ?number ?title (COUNT(?comment) AS ?comments)` renders `244 … 3`: a result set carries
no provenance, so the renderer cannot see that one integer came from `ledger:number` and the
other from a `COUNT`, and linking every integer would send "3 comments" to item #3. Checking
that item 3 exists does not help — it does. So that rule alone consults the name, its default
covers the obvious spellings, and the list lives in the table where you can extend it.

⚠ **Substitution is escaped for the grammar it lands in, by the renderer, never by the rule.**
Values come out of the store and the store holds text other people wrote. A `render:link`
template percent-encodes every substitution; a `render:query` template escapes it for the
SPARQL string-literal grammar, so a label containing a quote and a closing brace is *content*
and cannot change the shape of the query it runs. A rule author writes `"{value}"` and has no
way to opt out.

The vocabulary is `urn:iki:gonk:render#` and it is deliberately **not** in `ikigai-vocab`: it
says nothing about work, only about how one HTML face renders a result cell. The shipped table
is its own documentation — `web/render-rules.ttl` is a commented file, and it is the file
`/render-rules` serves.

## Filing and reading work over HTTP

Every resource of [`ikigai-ledger`](https://github.com/ikigai-rs/ikigai-ledger) is reachable
by the mechanical mapping `ikigai-web` uses: the path's segments become the IRI, the method
the verb, query parameters the arguments, the body the content, and `Accept` the
representation. `as` and `content` are the transport's own names, so a query parameter
spelled either is ignored.

```sh
curl -X POST --data-binary $'Publish the store\n\nIt needs a README.' http://127.0.0.1:1062/iki/ledger/append
curl http://127.0.0.1:1062/iki/ledger/items
curl http://127.0.0.1:1062/iki/ledger/next
curl -H 'Accept: text/turtle' http://127.0.0.1:1062/iki/ledger/items
curl -X POST 'http://127.0.0.1:1062/iki/ledger/close?item=1'
```

| method | path | resource |
| --- | --- | --- |
| `POST` | `/iki/ledger/append` | `Sink urn:iki:ledger:append` |
| `GET` | `/iki/ledger/items` | `Source urn:iki:ledger:items` |
| `GET` | `/iki/ledger/acme/next` | `Source urn:iki:ledger:acme:next` |
| `DELETE` | `/iki/ledger/item/01m2h…` | needs the delete grant — anonymous callers are refused |

⚠ These resource paths are for programs, not browsers. `ikigai-web` negotiates `Accept`
against the faces a resource declares, and the ledger's own resources serve no `text/html`, so
opening `/iki/ledger/items` in a browser shows the plain-text listing (a browser's `Accept` ends
in `*/*`); an `Accept` that names only faces the resource does not serve is answered `406`. The
pages above are the browser's way in.

A path nothing serves answers `404` (`no endpoint resolved for urn:…`, the IRI the path became).

A `DELETE` answers `200` with the ledger's own sentence (`deleted #1 …`, `#1 resumed`), the way
a `POST` does; an empty answer would be a `204`, and repeating a `DELETE` that succeeded is a
`204` for a while rather than a `404`. Deleting something that was never there is a `404`
carrying the ledger's message. Since gonk links `ikigai-web` 0.1.57 (ledger #1378); before it
every successful `DELETE` was a bodiless `204`. ⚠ A `DELETE`'s body reaches nothing, so a
Delete that takes its target as `content` (removing a label) is not reachable this way: send
it with the cli, or through the page's own form.

A write whose client asks `Expect: 100-continue` (curl does for a large body, and a JVM HTTP
client can for any) is sent the interim `100 Continue` at once and then answered as usual.
Since gonk links `ikigai-web` 0.1.60 (ledger #1408); before it the door never sent the `100`,
so such a client waited out its own expect timeout (curl 1 s, a JVM client 3 s) on every POST.

⚠ **There is no `urn:iki:ledger:comments`**, so `/iki/ledger/comments` is one of those paths.
Comments are read inside the item they belong to — `GET /iki/ledger/item/244` (`Source
urn:iki:ledger:item:244`) carries them, in Turtle too — and written through the one comment
resource the ledger binds, `Sink urn:iki:ledger:comment`. A listing face across items would be
[`ikigai-ledger`](https://github.com/ikigai-rs/ikigai-ledger)'s to add; this server binds the
ledger's resources and hand-writes none of its own over them, so it does not paper over the gap.

## Filing roborev findings

[roborev](https://github.com/kenn-io/roborev) reviews each commit with a coding agent. Keep
running it, give it a client certificate that may write one ledger, and add one `[[hooks]]`
entry to its config (`~/.roborev/config.toml`, or a repository's `.roborev.toml`): every
finding of every completed review becomes a ledger item here, which can be triaged, labeled,
linked, claimed and closed like any other, and which shows up on browse's page for the file it
is about.

```sh
ikigai-gonk client add roborev --ledger default=write    # then restart gonk
```

```toml
[[hooks]]
event = "review.completed"
command = "ikigai-gonk roborev file --quic 127.0.0.1:1062 --cert-dir ~/.config/ikigai/gonk/quic/clients/roborev --ledger default --root {repo_name} --repo-path {repo} --job {job_id} --sha {sha} --agent {agent} --findings {findings}"
```

`client add` writes the certificate directory (`client.crt`, `client.key`, and the
`server.crt` to pin) under `gonk/quic/clients/roborev/`; when roborev runs as another user, in
a sandbox or on another machine, move that directory to where it can read it, and point
`--cert-dir` and `--quic HOST:PORT` (gonk's QUIC door; it follows the HTTP port, 1062 by
default) there.

roborev replaces each `{…}` with a single-quoted value before `sh -c` runs the line, so
nothing in a finding can escape into the shell. `--root` is the **browse root name** gonk
serves the repository under (`gonk.browse.root = "<name>=<path>"`); `{repo_name}` is right
when the two match, and otherwise write the name in. `--dry-run` prints what would be filed
(each append's arguments, the key among them) and touches nothing.

**The door, and whose identity files.** With `--quic HOST:PORT --cert-dir DIR` the command
files at gonk's QUIC door as the client whose certificate is in `DIR`: mutual TLS, then the
grant `client add` enrolled it under. That grant is narrow (`--ledger default=write` writes one
ledger, and a write to any other is `Denied`), revocable (`ikigai-gonk client remove roborev`),
and the client's own: **every item is authored by the client**
(`urn:iki:host:gonk:client:<fingerprint>`, shown as `roborev`), not by gonk's owner. A
certificate gonk does not trust, or one enrolled under no grant, is refused at the door.
QUIC reports an unadmitted certificate as `Denied` (`the client certificate is not admitted`);
a door that closes the connection instead appears as a transport error. In either case, the
command includes the enrollment instruction:
`ikigai-gonk client add <name> --ledger <ledger>=write`, then restart gonk. Without `--quic`,
the command files over the running gonk's owner-only socket
(`gonk.socket`, default `~/.ikigai/gonk.sock`; `--socket PATH` or `--config PATH` names
another), whose caller is the user who runs gonk, `author roborev`: a convenience for a hook
running as that user, on that machine, outside any sandbox, which carries the owner's whole
authority over every ledger. **When both are configured, `--quic` wins** and the socket is not
dialed. ⚠ Through ledger #1687 the command filed over the HTTP door as an anonymous loopback
caller; that caller only READS now, which is right, so the command answered `403` and filed
nothing (ledger #2075). `--gonk` is now refused with exit 1, naming `--quic` and `--socket`:
drop it from a hook line written before. `--dry-run` touches no gonk at all.
A gonk that is not running, or a refusal, stops the command with exit 1 and says which; roborev
logs a hook's failure and output in its daemon log, and never retries.

**What a finding becomes.**

| roborev | ledger item |
| --- | --- |
| `problem` | the title (its first line, cut near 100 characters), and the body's first paragraph in full |
| `fix` | `Fix: …` in the body |
| severity | the labels `roborev` and the severity, and the priority: critical `0`, high `1`, medium `2`, low `3` |
| `location` (`file:line`) | `about urn:repo:{root}:file:{path}` — the join browse's file page makes. The line stays in the body. An absolute path under `--repo-path` is made relative; a location that names no file inside the repository gives no file `about` rather than a guessed one |
| the commit | `revision`, and `commit:` in the body |
| the job | `roborev job: N (roborev show N)` in the body |
| a panel's reviewers | `reported by:` in the body |
| — | `key urn:roborev:finding:{hash}`, the idempotence key — also filed as an `about`, so items from before keys existed join the same way — and the author: the enrolled client over `--quic`, `roborev` over the socket |

**Low findings are skipped by default** (`--min-severity medium`): roborev renders them on a
passing review too, and one ledger item per nit buries the findings worth a person's time.
`--min-severity low` files them; `high` files less.

**Filed once, race-free.** The key hashes the root, the file's path and the problem's text with
its whitespace collapsed, and each finding is ONE keyed append (`append key=…`,
`ikigai-ledger` 0.4.0): the ledger checks the key and files in the same store update, and a key
already taken — by an open, closed or deleted item — answers that item (`already` here) and
files nothing. So the same hook payload run twice files once, roborev carrying a finding
forward verbatim (a rerun, or a later commit's review) files nothing new, and **two hooks filing
the same finding at the same instant file it once** (eight concurrent hooks, one item:
`tests/roborev.rs`). The answer is read through the ledger's JSON face, never its plain text.
⚠ Two limits, both stated: the same defect described in **different words** is a new key and
a second item, and the key is deliberately not roborev's job id, because a rerun keeps its job
id and produces new findings, so (job, index) would skip a real one. Items filed before the
keyed append carry the key only as an `about`; [backfill their keys](#upgrading-the-bridges-backfill-the-keys)
once, or the first keyed run files them again.

**What it files nothing for.** `review.completed` also fires for roborev's `fix` and `task`
jobs, whose output is prose rather than a review: the command says so and exits 0. A review
with no findings files nothing. A review that opens like roborev's rendering but does not
parse back to it exactly (format drift in a new roborev) is refused with exit 1 and nothing
filed, rather than filed as a guess.

**Concurrent hooks are safe.** roborev runs every hook in its own goroutine, so two reviews
can file at once, and the keyed append files each finding once however many race (above).
⚠ **A panel still files more than once:** each member's completion fires
`review.completed` (only the bookkeeping events are hook-suppressed), and the synthesis fires
once more with the findings merged and reworded. A hook cannot tell a member from a synthesis
(there is no job-type variable), so a panel files every member's findings and the
synthesis's, deduplicated only where the words match. Point this hook at single-agent reviews
if one item per defect matters more than seeing every reviewer's wording.

## Pending findings summaries

For a "Findings on touched files" check, gonk counts the pending findings by severity:

```sh
ikigai --connect ~/.ikigai/gonk.sock --plain \
  -c 'source urn:repo:ikigai-gonk:findings-summary:src/lib.rs'
# Omit the path to summarize every file with pending findings in this root:
ikigai --connect ~/.ikigai/gonk.sock --plain \
  -c 'source urn:repo:ikigai-gonk:findings-summary'
```

With the socket mounted at `urn:gk:`, use
`urn:gk:repo:ikigai-gonk:findings-summary:src/lib.rs`. Paths use browse's percent encoding
(for example, `src/a%20b.rs`). The JSON face (`application/json`, the default) answers:

```json
{"repo":"ikigai-gonk","state":"pending","total":3,"files":[{"path":"src/lib.rs","total":3,"severities":{"major":2},"unrated":1}]}
```

Files and severity words are sorted; only observed severity words appear. A named file with
no pending findings returns one file with `total: 0`, empty `severities` and `unrated: 0`.
A root with none returns `files: []`. Pull-request findings address a diff and are excluded.

The summary requires the root's browse read grant, just like the findings listing, and needs
no mounted model. It composes the listing's pending read, so it agrees with computed
supersession and current decisions, including retractions. This is not a separate RDF state
filter: browse may read file contents and run its drift pass. It reduces the response callers
must read and count; it does not bypass the listing's work or its unpaged response-size bound.
An oversized listing refuses the summary too; narrow it to a file rather than accepting a
partial count.

## Filing gonk's own findings

gonk's review pass mints **pending findings**, and a person publishes or declines each one at
the [Queue](#the-review-queue-a-human-publishes-or-nothing-does). A published finding is a fact
about the code, and fixing it is work, so it belongs on the ledger. This command files them, the
way `roborev file` files roborev's:

```sh
ikigai-gonk findings file ikigai-gonk --dry-run          # read and plan; files nothing
ikigai-gonk findings file ikigai-gonk                    # file them into `default`
ikigai-gonk findings file ikigai-gonk --ledger reviews --reproduced
```

The argument is the browse root's NAME. It speaks to a RUNNING gonk over its owner-only socket
(`--socket PATH`; unset, the one `config.toml` or `--config` names, else
`~/.ikigai/gonk.sock`), because reading findings needs `urn:cap:browse:read:*`, which no
anonymous HTTP caller holds. Each finding is one line:

```text
filed    #1462  Slicing the first byte panics on an empty word.
already  #1388 (closed)  urn:iki:finding:645d521aab16830f076e0857
skipped  1fa92632a54c273633bc10fe  minor is not in gonk.queue.serious (critical,major); --severity all files it

3 published finding(s) on ikigai-gonk: 1 filed, 1 already filed, 1 skipped
```

**What is filed: published findings, never pending ones.** A pending finding is a model's claim
nobody has looked at, and the review-value experiment (ledger
[#723](http://localhost:1062/l/default/item/723)) measured how much of that is worth a person's
time: a per-commit reviewer found less than half the serious bugs per token of an unled audit,
and about half of its serious claims were coin flips. Filing every pending guess would make the
ledger a second review queue with no decline button. The Queue decides; the ledger holds what was
decided. By default only the **serious set** is filed (`gonk.queue.serious`, the words the Queue
asks a person about, judged on the row's `effective_severity`, which is the person's word when
they re-rated it): a published remark below it is often praise or a note worth keeping on the
file's page, not work. `--severity all` files every published finding; `--reproduced` files only
those published with the "reproduced" mark (a person showed the defect happen).

**What a finding becomes.**

| finding | ledger item |
| --- | --- |
| its text | the title (its first line, cut near 100 characters), and the body in full |
| the file and line, the quote, the severity (and the model's proposal when a person re-rated it), the reviewer, the decision's time and note, the judge's verdict | lines in the body |
| `urn:iki:finding:{id}` | `key`, the idempotence key, and an `about` |
| the file (or pull request) it annotates, and the annotation its publication minted | `about`, so browse's page for the file lists the item |
| — | the labels `finding`, `repo:<root>`, the severity word, and `reproduced` when it was marked |

**Filed once.** Each finding is ONE keyed append (`key=urn:iki:finding:{id}`): the ledger checks
the key and files in the same store update, and a key already taken (by an open, closed or
deleted item) answers that item (`already`) and files nothing. A finding's id hashes its pass and
its quote, so it is stable, and running this after every triage session, or from a timer, files
only what was published since. ⚠ An item filed by hand before this command existed, with some
other key (the gonk Book's "Review every commit" chapter used `key=finding:{id}`), is not that
key, and the finding is filed again beside it. No priority is set: the severity is a label, and
ranking is the ledger's `next` policy's call.

**Why a command, and not a step inside the publish.** The Queue's publish runs under the deciding
person's grant, which holds `urn:cap:annotate` and need not hold any ledger's write token; which
ledger a root's work belongs in is a setting nobody has written; and one click with effects in two
graphs leaves no way to publish without filing. So the decision and the filing stay two acts, and
the key makes the second one free to repeat.

## Importing from kata

[kata](https://github.com/kenn-io/kata) keeps issues in its own database. `kata export` writes
it out as JSONL, and `ikigai-gonk kata import` files that file's issues into a ledger here, as
a client enrolled to write that ledger:

```sh
ikigai-gonk client add kata --ledger default=write       # once; then restart gonk
kata export --output kata.jsonl          # with kata's daemon stopped, or --allow-running-daemon
ikigai-gonk kata import kata.jsonl --ledger default \
    --quic 127.0.0.1:1062 --cert-dir ~/.config/ikigai/gonk/quic/clients/kata
```

```text
kata export version 27: 4 issue(s), 4 link(s)
filed     #1       kata 0001  Stop the loop on an empty queue
commented #1       kata comment 01K6Z0000000000000000000C1
…
closed    #2       kata 0002
deleted   kata 0004  not imported
linked    #3 parent #1

3 filed, 0 already there; 2 comment(s), 1 close(s), 3 link(s) added; 1 deleted issue(s) and 1 link(s) skipped; not read: event 1, sqlite_sequence 1
```

`--ledger` defaults to `default`; `--project NAME` imports one kata project's issues. Without
`--quic`, the import runs over the owner-only socket instead; `--socket PATH` (or `--config
PATH`) names it when it is not `gonk.socket` of this user's config.

**`--dry-run` reads for real and writes nothing.** It asks the ledger for each issue's key, as
the real run does, so it says `already` for an issue that is there, reports exactly the
comments, closes and links a real run would add (`would commented`, `would closed`, `would
linked`, and a tally that says `would be`). ⚠ The one thing a read cannot tell: an issue whose item was DELETED
answers like one never filed, so the dry run says `would file` where the real run leaves it
alone.

**The door** is `roborev file`'s. With `--quic HOST:PORT --cert-dir DIR`, the QUIC door as the
enrolled client in `DIR`, whose grant must write the ledger (an import also reads it, to
converge on what is already there; `write` includes read). Every item, comment, close and link
is then authored by that client, and kata's own author stays in the text (the provenance
line, and each comment's ending). Without `--quic`, the owner-only socket, as the user who runs
gonk, with kata's authors as the ledger's `author`. **When both are configured, `--quic` wins.**
⚠ Through ledger #1687 it imported over the HTTP door as an anonymous loopback caller, which
only reads now, so an import answered `403` (ledger #2075); `--gonk` is now refused with exit
1, naming `--quic` and `--socket`.

**The mapping.** `ikigai-ledger` took its model from kata, so most of this is one to one:

| kata | ledger item |
| --- | --- |
| `title` | the title (whitespace collapsed to one line) |
| `body` | the body, followed by a provenance line: `Imported from kata <project>#<short_id> (<uid>), filed <created_at> by <author>; owner <owner>.` |
| `author` | `author` over the socket (over `--quic`, the client is the author, and kata's author is in the provenance line) |
| `priority` 0–4 (absent = unset) | `priority` 0–4, the same scale (absent = unset) |
| `lifecycle:*` labels | the corresponding kata-flight state; unknown or conflicting states refuse the export before any write |
| other labels | `labels` |
| `owner` | a free-text claim over the owner-only socket; over QUIC, a claim only when the owner names the importing certificate principal; otherwise a `kata:owner:<owner>` marker label (percent-encoded) and deferred until reconciled |
| `metadata` keys `work.*` (or the `work` object) | preserved as JSON in the imported body |
| comments | `comment key=urn:kata:comment:<uid>`, with the comment's author over the socket, ending `(kata comment <uid>, <created_at> by <author>, for <teammate>)` |
| `status` closed, `closed_reason` | `close` with the same reason (`done`, `wontfix`, `duplicate`, `superseded`, `audit-no-change`), and `Closed in kata at <closed_at>.` as its note |
| links `parent`, `blocks`, `related` | `link` with the same type, same direction (`parent` from the child, `blocks` from the prerequisite), made after every issue has an item |
| `uid` | `key urn:kata:issue:<uid>`, the idempotence key, and the same IRI as an `about` |
| `deleted_at` set (soft-deleted) | not imported, nor its comments, labels or links |

kata has no item kind, so none is filed.

**What is lost.** The ledger stamps its own filed time and mints its own number, so kata's
`created_at`, `short_id` and `uid` survive only as the text above; a faithful import that keeps
them as data is ledger [#774](http://localhost:1060/l/default/item/774). Not carried at all:
`updated_at`, non-work `metadata`, assignment expiry, recurrences, who added a label or a link
and when, kata's event history, and every other export kind (sync bindings, federation state, claims, purge logs), which are counted
on the last line instead.

**Running it again, or twice at once.** Each issue is ONE keyed append: the ledger checks the
key and files in the same store update, so an issue already there is not filed again, and two
imports of one export at the same instant file each issue once (eight concurrent imports, one
item: `tests/kata.rs`). The run then reads the item by its key (`item:key:urn:kata:issue:<uid>`,
in the ledger's JSON face) and CONVERGES on it, addressing every write `item=key:…`: a comment
whose `kata comment <uid>` marker is in none of its comments is added with
`key=urn:kata:comment:<uid>`, an issue closed in kata whose item is open is closed, and a link the item does not carry is made. So the same export
imported twice changes nothing, and a later export adds the comments, closes and links that
are new. An issue whose item was deleted in the ledger is left alone (`deleted … left alone`):
its tombstone keeps the key, and an import does not undo a deletion. ⚠ An issue's title, body,
labels and priority are written once, when it is filed; a later edit in kata does not reach the
item. Work metadata is also written once, as JSON in the body; the importer does not guess
ledger fields for those source keys. State restoration moves only from `filed`, leaving a
state advanced locally or an item closed locally alone. Imported claims have no lease, since the importer cannot renew
the source worker's assignment. Unmatched owners remain deferred for an operator to reconcile.
Both filing and each keyed comment are atomic: concurrent imports leave one item and one copy
of each comment. Legacy unkeyed comments are recognized by their provenance markers. Claims,
state, closes and links are separate writes, so the whole import is not a transaction; a
rerun completes an interrupted import.
Items imported before the keyed append carry the key only as an `about`;
[backfill their keys](#upgrading-the-bridges-backfill-the-keys) once, or the next import files
them again.

## Upgrading the bridges: backfill the keys

`roborev file` and `kata import` have filed through the keyed append since `ikigai-ledger`
0.4.0 (ledger [#810](http://localhost:1060/l/default/item/810)). An item either filed BEFORE
that carries its key only as an `about` IRI (`urn:roborev:finding:…`, `urn:kata:issue:…`) and
no `ledger:key`, so the keyed append cannot see it and the first keyed run would file it again.
The ledger sets a key only at filing (it has no resource that sets one later), so this command
writes them, over a RUNNING gonk's owner-only socket (root; the store has one writer, the
server, so nothing can open it beside a live gonk):

```sh
ikigai-gonk ledger backfill-keys --ledger default --dry-run   # read and plan; writes nothing
ikigai-gonk ledger backfill-keys --ledger default             # write the keys
```

`--socket PATH` names the socket; unset, it is the one `config.toml` (or `--config`) names,
else `~/.ikigai/gonk.sock`. Per bridge IRI, the **lowest-numbered** item about it without a key
gets it (the first filing); every other unkeyed item about the same IRI is a **duplicate** —
what the old check-then-append race made — and is listed with the line that closes it, never
closed for you:

```text
would key  #12  urn:roborev:finding:0f3c…
duplicate #19 of #12  urn:roborev:finding:0f3c…
    close it: sink urn:iki:ledger:close item=19 reason=duplicate

dry run, nothing written: 41 key(s) would be written, 0 item(s) already keyed, 1 duplicate(s) listed, 0 skipped
```

Each key is ONE conditional update (`FILTER NOT EXISTS` on the item already having a key and
on the key being taken), so it never puts two keys on an item or one key on two, even against
a bridge filing at the same moment; the run reads the keys back and reports any it lost that
way instead of claiming them. If some other subject already holds an IRI's key (a keyed run
filed it again after the upgrade, or a deleted item's tombstone), nothing is keyed and the
unkeyed items are listed as its duplicates. An item about two bridge IRIs is skipped and named.
It does not touch `modified`, and it does not key a deleted item's tombstone. A second run
writes nothing (`0 key(s) written`).

`findings file` is the third bridge (ledger [#1502](http://localhost:1062/l/default/item/1502)):
a published finding someone filed by hand, `about` `urn:iki:finding:{id}` with no key, is keyed
the same way, so the next `findings file` answers `existing` instead of filing it again.
⚠ Only an UNKEYED item: the gonk Book's old hand step filed `key=finding:{id}`, and since a key
is set once, such an item is reported as `skipped` (already keyed, not its bridge IRI) and
`findings file` files that finding beside it. Close one of the two by hand.

**The order, at an upgrade:** dry run, read the duplicates, run it, then let the bridges run
again. Running it after a keyed run is safe too — that run's re-filings are listed as the
duplicates' holders rather than keyed twice — but it is the order that files nothing extra.

## From another ikigai process on this machine

Gonk holds the dataset, so nothing else opens it. Every other ikigai process — the REPL, a
script, an agent — reaches the ledger and the store through gonk's socket. Two lines in
`~/.config/ikigai/config.toml`, because a mount claims one prefix:

```toml
mount = "prefer urn:iki:store:=/Users/you/.ikigai/gonk.sock"
mount = "prefer urn:iki:ledger:=/Users/you/.ikigai/gonk.sock"
```

```sh
ikigai -c 'sink urn:iki:ledger:append Filed from the cli' -c 'source urn:iki:ledger:items'
```

A host that used to open the store itself (`store = true` in that file) drops that line and
takes these two. If both run at once, the second to start is refused by RocksDB with the
path it tried and these two lines.

With browse roots configured, two more prefixes are served here — and they are separate mount
lines for the same reason, plus one spelling that is easy to get wrong:

```toml
mount = "prefer urn:repo:=/Users/you/.ikigai/gonk.sock"
# ⚠ no trailing colon
mount = "prefer urn:iki:annotation=/Users/you/.ikigai/gonk.sock"
```

The annotation line has no trailing colon deliberately: mounts match by plain string prefix,
and `urn:iki:annotation` covers both `urn:iki:annotation:{id}` and the bare
`urn:iki:annotation` that a Sink mints under — the only write path the family has. Written
`urn:iki:annotation:=`, every new annotation fails to route, silently.

⚠ **`urn:repo:` is one prefix over two families.** That mount sends `urn:repo:{root}:file:…`
(browse) *and* `urn:repo:status`, `urn:repo:log`, `urn:repo:pr:list` (the facades) to gonk,
where they run in gonk's process, under gonk's working directory, with whatever capability the
caller carried across. A host that wants the facades local and only the roots remote cannot
say so with a prefix mount.

★ **A mounting client caches nothing it gets from here, and that is deliberate.** Golden
threads are kernel-local and do not cross a wire (ledger
[#92](http://localhost:1060/l/default/item/92)), while an answer's expiry does. So an answer
that left the socket or QUIC door cacheable would arrive with nothing that could ever cut it,
and a long-lived client — `ikigai mcp`, the daemon, `ikigai serve`, `ikigai-web` — would serve
it until it restarted. Measured on plasma before the fix: a watched `urn:repo:{root}:tree` read
through a `prefer` mount of this socket came back `[cached]` and went on listing the tree as it
was after a file was added under the root, while gonk itself answered fresh. Every answer that
rests on a thread now crosses those two doors uncacheable (`doors::for_the_wire`); the hub
keeps its own entry, its expiry and its threads, so a mounted read costs one round trip to a
hub cache hit and never a recompute. The HTTP door is unchanged — it turns an expiry into
`Cache-Control` and an `ETag` a browser revalidates. `tests/doors.rs` and
`the_retirement_mount_lines_reach_gonk_fresh_and_mint` in `tests/browse.rs` drive a real
mounting client and fail without it.

### SPARQL as resources: `urn:sparql:*`

gonk binds the query face the ecosystem's clients already speak — `urn:sparql:select`, `:ask`,
`:construct` and `:describe` — over the store it holds (ledger
[#836](http://localhost:1060/l/default/item/836)). One more mount line puts it in front of any
ikigai process; `ikigai-web` reads the same line as `web.mount`:

```toml
mount = "prefer urn:sparql:=/Users/you/.ikigai/gonk.sock"
```

```sh
ikigai --connect ~/.ikigai/gonk.sock --plain -c 'source urn:sparql:select as=text/csv query="SELECT ?g (COUNT(*) AS ?n) WHERE { GRAPH ?g { ?s ?p ?o } } GROUP BY ?g"'
```

**The default dataset is the UNION of every named graph the caller may read** — the graphs
`urn:iki:store:graphs` lists for that caller's grant — so a bare `{ ?s ?p ?o }` matches a
triple in any of them and `GRAPH ?g` binds each one. That is what the dev server's face
answered, so the queries written against it (`claude/class/review-queries.md`) keep their
meaning. It is **not** what `urn:iki:store:select` answers: the store's broad door reads the
store's own default graph, which is empty here (ledger
[#378](http://localhost:1060/l/default/item/378) — the same text, two datasets). Every form's
description says which, in one sentence.

- **`graph=`** narrows the dataset to the graphs named — commas or whitespace between them, as
  `urn:sparql:*` has always spelled it — and each one needs
  `urn:cap:store:read:graph:<iri>`. A graph the caller cannot read is **Denied whether or not
  it exists**, so the face is not an existence oracle.
- **It is a mapping, not a second query engine.** Each form is one hop onto
  `urn:iki:store:graph-{form}` under the caller's own capability, which confines the dataset by
  construction. `FROM` / `FROM NAMED` are refused (the store's rule: `graph=` is the dataset), and
  an `as` the form cannot answer in is refused rather than substituted.
- **Sealed.** No `urn:sparql:update` is bound, and nothing here reaches the store's write doors;
  an update passed as `query` is not a query.
- **The corridor is the door.** The socket's root reads every named graph — today the browse
  graph and the ledger's; a QUIC client reads the graphs its grant names; the HTTP door's
  anonymous caller reads its ledgers' graphs.
- **Faces:** SPARQL results JSON (default), XML, CSV and TSV for SELECT and ASK; Turtle
  (default) and N-Triples for CONSTRUCT and DESCRIBE. `ikigai-sparql` also offered N-Quads,
  TriG, RDF/XML and JSON-LD; the store serves neither, so they are not declared.

## Retiring `ikigai-dev-server`: the cutover

gonk serves the browse family for every ikigai repository and, since ledger
[#836](http://localhost:1060/l/default/item/836), the `urn:sparql:*` query face, so nothing a
dev-server client relied on is missing here except what is listed below. The retirement is a
change to four config-home lines, a restart of the processes that read them, and stopping one
LaunchAgent — **not a data migration** (ledger [#244](http://localhost:1060/l/default/item/244),
[#411](http://localhost:1060/l/default/item/411), [#312](http://localhost:1060/l/default/item/312)).

### What was measured, and what differs

The same commands over both sockets, read-only, on 2026-10-07 — dev server `ikigai-dev`
(browse 0.3.2) at `~/.ikigai/dev.sock`, gonk (browse 0.18.0) at `~/.ikigai/gonk.sock`. Per
root: `tree`, `tree:{dir}`, `file:{path}`, `hash`, `hash:{path}`, `state`,
`explain-versions[:{path}]`, `annotations[:{path}]`, `explain:{path} version={tag}` and a
contract (`describe`); then `urn:repo:style`, `prs`, `pr:{n}`, the facades with and without
`dir=`, the annotation family, and SPARQL. The bytes are compared after dropping the REPL's
cache trailer.

| shape | gonk vs the dev server | why |
| --- | --- | --- |
| `tree`, `file`, `hash`, `state`, `prs`, `pr:{n}`, `style` on the six shared roots | identical bytes | the same working trees, read the same way |
| `explain:{path} version={tag}`, `pr:{n}:explain version={tag}` | identical bytes | the archive entries are identical (below) |
| `explain-versions`, `annotations` | gonk lists MORE | every dev entry is present, plus what gonk derived and reviewed since |
| `describe` on browse rows | gonk's contract is larger | browse 0.18.0 against 0.3.2: new arguments, none removed |
| `urn:repo:style:layout` | gonk only | added after browse 0.3.2 |
| facades (`urn:repo:status`, `log`, `branch`, `list`, `pr:list`) | identical | both run in a working directory that is not a repository, so both need `dir=` and both refuse without it the same way |
| a capability narrowed to the `claude` grant's scopes, or to none | identical answers and identical denials | the caller's capability crosses either socket |
| `urn:iki:annotation:{id}` read, Meta | identical | the same endpoint |
| **cacheability** | **dev: every read uncacheable. gonk: watched reads cacheable** | gonk watches its roots; that is why the wire fix above had to land first |
| **`urn:repo:folio:*`** | **dev only** | a third party's codebase, deliberately not a gonk root — a disclosure decision. Its 82 archived explanations are not carried |
| **`explain provider=`** | **dev allows `big`, `ollama`, `qwen`, `rapid` besides its tiers; gonk allows its two tiers only** | `browse.allow_model` in `dev.toml`; gonk deliberately passes no allowlist (`src/browse.rs`, `explain_config`) |
| **review ceiling** | **dev 1600 tokens; gonk 800** | `browse.review_max_tokens = 1600` in `dev.toml`; `gonk.explain.review.max_tokens` is unset |
| `urn:sparql:{select,ask,construct,describe}` | **both; the same answers on the same data** | measured below: every class query identical row for row. The default dataset is the union of the caller's readable graphs on both |
| `urn:sparql:update` | **dev only** | the dev server bound a write over its shared store; gonk binds no write under `urn:sparql:` |
| `urn:sparql:*` with `FROM <g>` | **dev IGNORES it and answers the union; gonk refuses** (400 at 8642) | name the graphs in `graph=` instead |
| `urn:sparql:*` with an `as` of the other family (`application/sparql-results+json` on a CONSTRUCT) | **dev substitutes its default; gonk refuses** (400 at 8642) | `ikigai-web` maps `Accept` to `as=` without looking at the query form, so a client listing a results type FIRST for a CONSTRUCT is refused after the cutover |
| `urn:sparql:construct`/`describe` faces | **dev: six RDF syntaxes; gonk: Turtle and N-Triples** | the store serves two; Turtle stays the default |
| the `urn:ikigai:vocab` graph (489 quads) | **dev only** | no class query reads it (measured below); a census over the union counts it on the dev server and not here |
| `urn:annotation`, `urn:annotation:{id}` | bound by NEITHER | browse 0.3.0 renamed the namespace to `urn:iki:annotation`; the config line that mounts it routes nothing today |
| `urn:rdf:*`, `urn:llm:*`, `urn:system:exec` | dev binds them | no config-home line routes any of them to the dev server, so the cutover does not move them: a cli host keeps its own |

The archive needs no migration. Every dev-server quad outside `folio` and the vocabulary —
1,147 of them: 96 explanations, 3 reviews and 14 annotations with their selectors, over
`ikigai-browse`, `ikigai-cli`, `ikigai-core`, `ikigai-devtools`, `ikigai-emacs` and
`ikigai-web` — is already in `urn:iki:browse:graph:default`. Their N-Triples matched one for one
(1,147 against 1,147, none on either side alone). The dev store's 2,374 default-graph quads are
those 1,147, `folio`'s 738 and the vocabulary's 489. Its 6 MB on disk is RocksDB's, not the
archive's. The root names agree because of the 2026-09-17 rename, so every carried IRI is
already the IRI a gonk read builds.

**SPARQL parity, measured read-only on 2026-10-07.** The eight queries in
`claude/class/review-queries.md` and a census, against the live dev server's `urn:sparql:select`
and against a scratch gonk (this tree) loaded from the newest backup. Three comparisons:

| comparison | the eight class queries | census |
| --- | --- | --- |
| dev vs gonk, **the same data** (the dev server's 2,374 triples copied into one scratch graph, queried with `graph=`) | identical, row for row | identical |
| the same data **without the vocabulary's 489** | identical — no class query reads `urn:iki:vocab` | 1,885 against 2,374 |
| dev vs gonk's union (the live browse graph, 348,072 quads, and the ledger's, 12,306) | gonk answers more on 1–5 (its archive is larger) and the same on 6–8 | 2,374 against 360,378 |
| gonk's union vs the browse graph alone | identical — the ledger graph changes no class query | differs by the ledger's 12,306 |

So the vocabulary is not a dependency of any real query. **Proposed, not decided:** if schema
joins (`?e a/rdfs:subClassOf* ik:Endpoint`) are wanted here, load `ikigai-vocab`'s Turtle into a
graph of gonk's own (`urn:ikigai:vocab`, read-granted with the browse graph) at startup, rather
than folding it into the union for every caller; nothing needs it today.

### The procedure

Each step is the hub's, typed by an operator, in this order. **Repoint before stopping**:
a `prefer` mount to a server that is gone falls back quietly, so the other order shows up as a
REPL and an `ikigai-web` that have lost `urn:repo:` with nothing saying why.

```sh
# 0. gonk WITH the wire fix above and `urn:sparql:*` — before any line moves. From a checkout
#    at origin/main:
cargo install --locked --force --path ~/git-personal/ikigai-gonk
just -f ~/git-personal/ikigai-devtools/justfile reregister --only gonk
#    a mounted read must now be uncacheable at the client — the old binary says `cached`:
ikigai --prefer "urn:repo:=$HOME/.ikigai/gonk.sock" --plain \
  -c 'source urn:repo:ikigai-gonk:state' -c 'cache urn:repo:ikigai-gonk:state'
#    expect the last line: not cached

# 1. a backup, through the running server
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:backup'
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:backup:status'

# 2. nothing left behind: every subject the dev archive holds, outside folio and the
#    vocabulary, that gonk's browse graph does not. Read-only on both live servers.
#    ⚠ CSV lines end in CRLF: without the `tr` every IRI differs and the answer is "all of them".
ikigai --connect ~/.ikigai/dev.sock --plain -c 'source urn:sparql:select as=text/csv query="SELECT DISTINCT ?s WHERE { ?s ?p ?o FILTER(isIRI(?s) && !CONTAINS(STR(?s), \":folio:\") && !STRSTARTS(STR(?s), \"https://ikigai-rs.dev/ns\")) }"' \
  | tr -d '\r' | grep '^urn:' | sort -u > /tmp/retire-dev.s
ikigai --connect ~/.ikigai/gonk.sock --plain -c 'source urn:iki:store:select as=text/csv query="SELECT DISTINCT ?s WHERE { GRAPH <urn:iki:browse:graph:default> { ?s ?p ?o } }"' \
  | tr -d '\r' | grep '^urn:' | sort -u > /tmp/retire-gonk.s
wc -l < /tmp/retire-dev.s                          # 141 on 2026-10-07
comm -23 /tmp/retire-dev.s /tmp/retire-gonk.s      # expect NOTHING

# 3. the config home: a copy first, then the edit below
cp ~/.config/ikigai/config.toml ~/.config/ikigai/config.toml.bak-$(date +%Y%m%d-%H%M%S)-retire-dev
```

If step 2 prints anything, the dev server derived or annotated something after 2026-10-07.
Everything it holds is machine-generated and regenerable — Brian, 2026-09-19, ledger
[#433](http://localhost:1060/l/default/item/433) — so the choice is to let gonk re-derive it on
demand, or to carry it with *Importing an archive from another host's store* above, which
stops gonk for the copy. Decide before step 6; after it the source is offline.

**The edit.** These lines, today:

```toml
# The dev server (ikigai-dev, dev.toml) serves the browse family; the
# annotation family spans a second URN prefix, hence two lines.
mount = "prefer urn:repo:=/Users/brian/.ikigai/dev.sock"
# no trailing colon on urn:annotation: covers the bare mint IRI AND the slug family
mount = "prefer urn:annotation=/Users/brian/.ikigai/dev.sock"
mount = "prefer urn:iki:annotation=/Users/brian/.ikigai/dev.sock"
# The web process's own sparql route to the shared browse store (web.mount
# is read only by ikigai-web - cli hosts keep their local sparql space).
web.mount = "prefer urn:sparql:=/Users/brian/.ikigai/dev.sock"
```

become:

```toml
# gonk (dev.ikigai-rs.gonk) serves the browse family; the dev server retired
# 2026-10 (ledger #244, #411). The annotation family spans a second URN prefix,
# hence two lines. No trailing colon on urn:iki:annotation: it covers the bare
# mint IRI AND the slug family.
mount = "prefer urn:repo:=/Users/brian/.ikigai/gonk.sock"
mount = "prefer urn:iki:annotation=/Users/brian/.ikigai/gonk.sock"
# The web process's own sparql route (web.mount is read only by ikigai-web - cli
# hosts keep their local sparql space). gonk serves urn:sparql:* over the union of
# the graphs the caller may read (ledger #836).
web.mount = "prefer urn:sparql:=/Users/brian/.ikigai/gonk.sock"
```

- `urn:repo:` and `urn:iki:annotation` move to `gonk.sock`, unchanged otherwise. The second
  keeps **no trailing colon**: `urn:iki:annotation:=` would not claim the bare IRI a Sink mints
  under, and every new annotation would fail to route, silently.
- `urn:annotation` is **deleted, not repointed**: neither server binds anything under it, so it
  routes nothing today and would route nothing tomorrow.
- `web.mount` is **rewritten to `gonk.sock`, not deleted**: gonk binds `urn:sparql:*`
  ([SPARQL as resources](#sparql-as-resources-urnsparql)), so 8642's `/sparql` keeps answering
  — now from gonk, with the same default dataset (the union) and the differences in the table
  above.
- ⚠ **What 8642 reads changes, and it is the hub's decision, not this line's.** `ikigai-web`
  issues every request under ROOT and the socket door admits root, so `/sparql` will read every
  named graph gonk holds — the browse graph AND the work ledger — where the dev server held only
  the browse archive. Measured 2026-10-07, though: that exposure **is already live**. The
  `mount = "prefer urn:iki:store:=…/gonk.sock"` and `urn:iki:ledger:` lines are composed by
  `ikigai-web` too, and `web.bind = "0.0.0.0:8642"`, so `GET /urn:iki:ledger:items` and
  `GET /urn:iki:store:select?query=…` already answer the whole ledger on the LAN interface. The
  rewrite adds a friendlier door onto data that is already exposed. Narrowing it — a capability
  ceiling on `ikigai-web`, or a narrower gonk door for it — is a decision for before or with the
  cutover, and is not made here.
- `web.bind` stays: it is the 8642 door's own, and whether that door outlives the dev server is
  its own decision ([#411](http://localhost:1060/l/default/item/411)).
- Two comment paragraphs above the `gonk.browse.root` lines stop being true at the same moment —
  the one beginning "⚠ The `mount = "prefer urn:repo:=…/dev.sock"` line above still points the
  REPL at the DEV SERVER" and the one beginning "⚠ gonk starts with an EMPTY explanation
  archive". Delete both.

```sh
# 4. restart what reads the `mount` lines. Not gonk (it reads only gonk.* keys, and step 0
#    restarted it), not dev.ikigai-rs.inference (it runs with --no-config-mounts), not the cms
#    (it reads no `mount` key).
#    ⚠ personal is the EventKit host: be at the screen.
just -f ~/git-personal/ikigai-devtools/justfile reregister --only web personal
#    and every running `ikigai mcp` (each Claude Code session's: /mcp, then reconnect ikigai),
#    and an `ikigai --daemon` if one is running. A REPL or a one-shot reads the file at start.

# 5. verify through the config home's own mounts — no --connect, no --prefer
ikigai --plain -c 'source urn:repo:ikigai-gonk:state'
#    a root only gonk serves: the dev server answers "no endpoint resolved", so success here
#    means the line moved
ikigai --plain -c 'source urn:repo:ikigai-core:state' -c 'cache urn:repo:ikigai-core:state'
#    expect: a commit hash, `clean`, and then `not cached`
ikigai --plain -c 'source urn:repo:ikigai-core:explain-versions:crates/ikigai-core/src/verb.rs'
#    expect a code-v1@qwen3-coder:30b row: an entry the dev server derived, served from gonk
ikigai --plain -c 'source urn:iki:annotation:00000000-0000-0000-0000-000000000000'
#    expect "no annotation …" (browse answered); "no endpoint resolved" means the line is wrong
curl -s 'http://127.0.0.1:8642/urn:repo:ikigai-gonk:tree'
#    ikigai-web, restarted in step 4: a tree listing (today it says "no endpoint resolved")
curl -s -G 'http://127.0.0.1:8642/sparql' -H 'Accept: text/csv' --data-urlencode 'query=
  PREFIX oa: <http://www.w3.org/ns/oa#> PREFIX dct: <http://purl.org/dc/terms/>
  SELECT ?creator (COUNT(?a) AS ?notes) WHERE { ?a a oa:Annotation .
  OPTIONAL { ?a dct:creator ?creator } } GROUP BY ?creator'
#    review-queries.md §3, through web.mount: gonk answers SEVERAL creator rows (the dev server
#    answered one, `qwen3-coder:30b,14`). "no endpoint resolved" means web.mount is wrong

# 6. stop the dev server, and keep it from coming back at the next login. Typed as two
#    commands on purpose — never `bootout … && …` (CLAUDE.md 9h).
launchctl bootout gui/$(id -u)/dev.ikigai-rs.dev
mkdir -p ~/Library/LaunchAgents-retired
mv ~/Library/LaunchAgents/dev.ikigai-rs.dev.plist ~/Library/LaunchAgents-retired/
launchctl print gui/$(id -u)/dev.ikigai-rs.dev     # expect an error: no such service
#    then step 5 again, the /sparql probe included: every answer is the same, because
#    nothing was routed there.
```

The dev server's store, `~/.ikigai/browse-store`, stays on disk: it is the rollback, and it holds
`folio`'s archive, which nothing else does.

⚠ After the config edit, `reregister --check` — and so the health watcher — reports
`stale-config` for every unit started before it that was not restarted (the cms, inference). They
read nothing that changed. Either restart them too with `--only cms inference`, or expect that
mail once.

### Rollback

```sh
cp ~/.config/ikigai/config.toml.bak-<the stamp from step 3>-retire-dev ~/.config/ikigai/config.toml
mv ~/Library/LaunchAgents-retired/dev.ikigai-rs.dev.plist ~/Library/LaunchAgents/
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/dev.ikigai-rs.dev.plist
just -f ~/git-personal/ikigai-devtools/justfile reregister --only web personal
#    and reconnect every `ikigai mcp`, as in step 4
```

Nothing is lost going back — gonk keeps everything it derived — but anything explained or
annotated through the new lines is in gonk's archive and not the dev server's, so the REPL stops
seeing it until the next cutover. Step 0's gonk does not need rolling back: an uncacheable
answer is never wrong, only one round trip slower.

## From another machine, over QUIC

The QUIC door opens once a client **certificate** is enrolled. Passkeys never open it: they
live in the same `clients.json`, but they sign in on the HTTP door only. Setting
`gonk.quic.bind` (or `--quic-bind`) turns "once a certificate is enrolled" into "must open":
with a bind named and no certificate to admit, gonk refuses to start rather than quietly
leaving the door shut. On the gonk machine:

```sh
ikigai-gonk client add laptop --ledger default=write
```

That generates this server's identity on first use, mints a client identity into
`~/.config/ikigai/gonk/quic/clients/laptop/`, and enrols its certificate fingerprint under a
grant called `laptop` holding exactly the tokens for reading and writing the `default`
ledger. Restart `ikigai-gonk` — the set of trusted certificates is read at startup — and the
banner reports `quic  udp 0.0.0.0:1062`. The QUIC door's port **follows the HTTP door's**:
`--port 1070` (or `gonk.port = 1070`) puts it on UDP 1070 too, and `client add` prints the
`--connect` line with that port (pass it `--port` or `--quic-bind` when the server is started
with flags rather than config). Until ledger #816 the QUIC default was UDP 1060 whatever
`--port` said, so a scratch gonk with an enrolled client collided with a live one.

Copy that directory to the other machine; it holds `client.crt`, `client.key` and the
`server.crt` to pin, laid out as the cli's `--cert-dir` expects. There, with a cli built with
QUIC:

```sh
cargo install --locked ikigai-cli --features quic
ikigai --connect quic://gonk-host:1062 --cert-dir ~/gonk-laptop -c 'source urn:iki:ledger:items'
```

or, to put the ledger into that machine's own ikigai processes:

```toml
mount = "prefer urn:iki:store:=quic://gonk-host:1062 /home/you/gonk-laptop"
mount = "prefer urn:iki:ledger:=quic://gonk-host:1062 /home/you/gonk-laptop"
```

**To keep a client's private key on the client**, let it generate its own identity and
enrol only the certificate: `ikigai cert generate --dir ~/gonk-laptop` there, copy its
`client.crt` here, and `ikigai-gonk client add laptop --cert client.crt --ledger
default=write`; then copy the bundle's `server.crt` back over the one in `~/gonk-laptop`.

**A client's lifecycle** (ledger #816, and #864 R7):

```sh
ikigai-gonk client list                      # every bundle and enrolled fingerprint, its grant, and whether it is admitted
ikigai-gonk client add laptop --ledger default=delete --force   # a NEW GRANT; the identity is kept
ikigai-gonk client add laptop --rotate       # a NEW IDENTITY under the SAME grant; the old fingerprint's enrolment moves to it
ikigai-gonk client remove laptop             # the bundle and its enrolment (grants.json is left alone)
ikigai-gonk client remove --fingerprint <fp> # an enrolment with no bundle
ikigai-gonk client refresh [--write]         # every grant gains what its ledger roles mint now; nothing removed (ledger #3776)
ikigai-gonk grant set laptop --ledger default=delete --force  # the grant alone: no bundle, enrollment or invite (ledger #3852)
```

⚠ `--force` replaces a client's GRANT and never its key pair. Until ledger #864 (R7) it did
both: the operator ran the `--force` the grant refusal told them to, the client's deployed
certificate silently stopped being trusted at the next restart, and its old fingerprint
stayed enrolled beside the new one. `--rotate` is the explicit replacement, with `--cert` to
import a certificate the client generated itself. With no `--ledger`/`--browse` flags it keeps
the client's authority: the old certificate's enrolment moves to the new one, same grant, and
`grants.json` is not touched. Through `642a265` it left the new certificate enrolled under
nothing, so the rotated client was refused at its next connection (ledger #918). With scope
flags, the grant is rewritten as for any `client add` (refused without `--force` if it
changes). An enrolment left behind by the old behavior shows in `client list` as
`enrolled, NO bundle`; remove it by fingerprint.

**Every QUIC request is attributed.** The server names each connection's client
`urn:iki:host:gonk:client:<fingerprint>` (`client add` prints it; the fingerprint is the
lowercase hex SHA-256 of the certificate's DER) and mints that name into the
session's capability (`urn:cap:principal:<iri>`, ikigai-core 0.1.93, ledger #1077). The access
log writes it as the `principal` of every QUIC request, reads included; and the ledger stamps
it as every write's committer. A client that carries a narrower capability of its own — `ikigai mcp --grant
…`, or an `ikigai serve` forwarding an agent's attenuated grant — is named all the same,
because core's `clamp` keeps the session's principal and never takes one the client carries.
(Through ikigai-quic 0.1.40 the name rode in the capability as an ordinary scope and the
intersection dropped it: every such request logged `principal=-` and its writes recorded no
author, ledger #879. From 0.1.41 to core 0.1.93 it rode beside the capability, as an argument
`ikigai-quic` still stamps.) One cost: a principal is part of the cache key at every depth, so
two clients reading one resource under one grant do not share a cached answer.

**The name follows every host's convention, `urn:iki:host:{name}:client:<fingerprint>`**
(ledger #1183, 2026-10-10), with this host's name, `gonk`. Before that, gonk minted
`urn:iki:gonk:client:<fingerprint>`, and that spelling is a **permanent alias**: never minted
again, never rewritten where it is stored (ledger authors, the access log, `ikigai-log`
segments, whose hash chain a rewrite would break), and always recognized. An `author` in
either spelling is principal-shaped, so a client may name ITSELF either way and can name no
other machine in either; the item page shows both spellings of one fingerprint as one actor,
in the current form. Enrollment is unchanged: `clients.json` is keyed by fingerprint.

What admission means today: a client holding a trusted certificate and an enrolment is
admitted until it is removed (`client remove`, or its entry deleted from `clients.json`),
which takes effect on its next CALL, on the connection it already holds; its certificate stays
trusted at the TLS handshake until a restart. Both files are re-read on every call that arrives
(ledger #1710): a removed grant or enrollment refuses the call, and a narrowed grant answers it
under the narrower authority. A connection only narrows, so a WIDENED grant reaches a client
when its connection is next opened, and the door closes every connection at ten minutes old
(the client reconnects on its next call, unnoticed) so that is never longer than ten minutes.
Through `9d4e722` a standing connection (Hermes's MCP mount, a worker) kept the authority it
connected with until gonk restarted. There is no certificate authority, no expiry and no automated trust
distribution — the server certificate is pinned by copying it.

**`default` applies only to an enrolled client that names no grant** (ledger #1825). A
`"default": "<grant>"` in `clients.json` is the grant for an entry of `clients` that names none
(`{"<fingerprint>": {"label": "spare laptop"}}`); an entry like that in a file with no
`default` is refused with the file. It is never the grant for a certificate with no entry:
removing a client's entry refuses it at its next call and its next connection whatever
`default` says, though its certificate is still trusted at the handshake. Through 0.1.x a
removal under a `default` moved the client to the default grant instead, and a `default` alone
opened the QUIC door; now a `default` alone admits nobody. ⚠ Adding a client still takes a
restart: trusted certificates are read at startup, and the `ikigai-quic` release gonk builds on
has no trust list it can re-read per handshake.

**A remote WORKER** (ledger #1143, ikigai-ledger 0.8.0) is a client that takes work from a
ledger and hands it back, and never decides that the work is done:

```sh
ikigai-gonk client add builder --worker default     # the same as --ledger default=worker
```

The grant is the ledger's published worker grant and nothing more:

```text
urn:cap:ledger:read:default
urn:cap:store:read:graph:urn:iki:ledger:graph:default
urn:cap:store:read:graph:urn:iki:ledger:graph:default:session
urn:cap:ledger:claim:default
urn:cap:ledger:comment:default
urn:cap:ledger:session:default
urn:cap:store:write:graph:urn:iki:ledger:graph:default
urn:cap:store:write:graph:urn:iki:ledger:graph:default:session
urn:cap:store:read:graph:urn:collab:participants
```

It may read items, claim one (`sink urn:iki:ledger:claim item=N`), renew its lease
(`renew=true`), comment (`comment handback=true` hands the item back to its dispatcher, and
`next` stops offering it), record its session's content-free summary on that hand-back
(`sink urn:iki:ledger:item:N:sessions`, ikigai-ledger 0.22.0, ledger #3561), into the ledger's
session graph (`urn:iki:ledger:graph:default:session`, ikigai-ledger 0.23.0, ledger #3661), and
release its
claim (`delete urn:iki:ledger:claim item=N`). It may not add an `about` edge, close or reopen
an item (the dispatcher's verdict, `urn:cap:ledger:close:{L}` or `write`),
file, label, link, defer or edit one: each is a `Denied` naming the grant that would do. A claim
is recorded with the client's principal (`urn:iki:host:gonk:client:<fingerprint>`), so another
worker holding the same nine lines cannot release it, whatever holder name it spells.
⚠ The store write token is raw quad authority on a bare kernel; behind this server's doors a raw
`urn:iki:store:graph-update` against a ledger graph is refused without the `--ledger-graph`
grant, which `--worker` never mints (see "Raw store writes"). `tests/worker_1143.rs` drives all of
this through the QUIC door of a real gonk.

⚠ **Since ikigai-ledger 0.23.0 every ledger grant names the session graph** (ledger #3661): `read`
and `audit` its store read token, `worker`, `write`, `delete` and `purge` its read and write
tokens. A grant minted before then lacks them. A worker holding one still claims, comments and
hands back, but its session summary is refused `Denied`, naming both tokens; a reader holding one
reads every item and none of the sessions; a delete or purge is refused before anything moves.
Refresh every stored grant with `ikigai-gonk client refresh` (ledger #3776): a dry run that reads
each grant's roles back from its own ledger tokens (purge, delete, write, worker, audit, read) and
lists, per grant and ledger, the tokens `grants_for` mints now that it lacks. Then
`client refresh --write` adds them, after backing `grants.json` up beside itself
(`grants.json.bak-<UTC stamp>-refresh`). It never removes a token, so hand-added scopes stay, and a
ledger whose tokens match no role (a raw `--ledger-graph` grant, a lone `--link-in` or
`--mirror-to`) is listed and left alone; a second run adds nothing. Do not use
`client add … --force` for this: it rebuilds a grant whole from its flags and drops every scope
added by hand. A running gonk needs no restart: passkeys see the change at their next request,
QUIC clients at their next connection (an open one is closed within 10 minutes). Then, once per
ledger, the owner moves the summaries 0.22.0 wrote into the ledger graph:
`sink urn:iki:ledger:<ledger>:sessions` with the content `plan` first (it lists them and writes
nothing), then `move`; `client refresh` prints both lines for every ledger it saw. Until then the
harness page joins no firing to those older summaries.

⚠ **The exec split (ikigai-repo 0.6.0, ledger #3820).** The git facades and gonk's Git object
read require `urn:cap:exec:read:git`, the pull-request facades `urn:cap:exec:read:gh`; the old
`urn:cap:exec:git` and `urn:cap:exec:gh` grant nothing. At its first start on this version gonk
rewrites every stored grant naming an old spelling in place, at the same position, after backing
`grants.json` up beside itself (`grants.json.bak-<UTC stamp>-exec-split`), and says so on
stderr; a later start finds nothing to do. `client refresh` lists the same rewrite and `--write`
makes it. From then on the old spelling is refused, with a sentence naming the new one, by
`passkey grant add`, `--scope`, the startup check and every QUIC connection. A grant of reads
plus `urn:cap:exec:read:git` only reads, so its passkey session gets the
`gonk.http.session_max_hours` lifetime. ⚠ ikigai-browse 0.22.0 still shows a root's
pull-request panels only to a caller allowed `urn:cap:exec:gh`, so after the switch they are
hidden until a browse release moves to `urn:cap:exec:read:gh`; the PR facades themselves answer
whoever holds the read spelling.

#### Stopping gonk: the QUIC door drains (ledger #3326)

SIGTERM or SIGINT drains the QUIC door and exits 0. Calls in progress finish and their clients
get their replies. A call opened after the signal is turned away unread, so its client sends it
again on a new connection, and a handshake is left for the next process on the port. The wait is
capped at two seconds so a restart stays well under the client's five-second connect timeout: a
call still running at the cap has its connection closed, the log says how many, and the process
still exits 0. A second signal during the drain exits at once, with status 128 + the
signal.

The drain waits for calls, not work, and re-queues nothing: a claim keeps its holder and its lease
across the restart. Only the QUIC door drains; the HTTP door and the socket stop with the process.
⚠ `kill -9` and a crash are not covered: they end every call in flight, and a client cannot tell
whether a write it had in progress applied.

#### Who wrote it: a committer and a verified or claimed author

Since `ikigai-ledger` 0.15 (ledger #2836) every entry records `ledger:committer`, the principal the
door minted, and `ledger:committedAt`. With no `author=` the committer is the verified author. Any
other `author=` needs an enrollment in this server's participants graph, `urn:collab:participants`,
and is recorded as a claim; the item page says so and names the committer. Over the socket, where
no door names a principal, `author=` stays the free text it was.

```sh
# A worker machine: its hand-backs may claim this author (one principal may run several workers)
ikigai-gonk ledger enroll lawnboy --acts-for urn:collab:participant:lawnboy-claude
ikigai-gonk ledger enroll lawnboy --acts-for urn:collab:participant:lawnboy-codex
# A sync or an importer: may name any foreign actor (an IRI) and claim authored dates
ikigai-gonk ledger enroll gh-sync --importer
# Undone the same way
ikigai-gonk ledger unenroll lawnboy --acts-for urn:collab:participant:lawnboy-codex
```

`enroll` takes a client's name or a principal's IRI, and writes over the owner's socket: the door
refuses a raw write to that graph and no grant carries its write token, so nobody enrolls
themselves. The ledger reads the graph under the caller's capability, so a claimant needs its read
token. Every writing authority (`worker`, `write`, `delete`, `purge`) carries it, and ⚠ **a grant
minted before this release does not**: re-mint it with `client add <name> … --force`.

#### Aliases and links across ledgers

Two more grants reach past one ledger, each a flag on `client add` and `passkey invite`, and
`grants.json` lists what they mint:

| flag | tokens | for |
| --- | --- | --- |
| `--alias <ledger>=<scheme>` | read on the ledger, `urn:cap:ledger:alias:{ledger}`, `urn:cap:alias:scheme:{scheme}`, and the store's read and write on `urn:iki:alias:graph` | a sync that names items by an external id. It also needs a principal, so the owner's root socket cannot register a scheme. ⚠ Reading that graph reveals that items exist, in every ledger, so no `--ledger` grant carries it |
| `--link-in <ledger>` | `urn:cap:ledger:link-in:{ledger}`, and the store's read and write on that ledger's graph | linking or unlinking an item of another ledger to one of `<ledger>`, beside `write` on the subject's. `write` on the target does not stand in |
| `--mirror-to <ledger>` | the store's read and write on that ledger's graph | closing or reopening an item that blocks one in `<ledger>`, which writes the mirror there. Without it the close is refused before anything changes, naming the tokens |

The store's write tokens here write through the ledger only: the door refuses a raw write to a
ledger graph and to the aliases and participants graphs ("Raw store writes"), so these grants add
mirrors and aliases, never triples. Their read tokens are held the same way: the door keeps them
from raw reads ("Raw store reads"), so a mirror token does not read the other ledger.
`tests/ledger_017_2836.rs` drives all of it through a real gonk.

**An AUDITOR** (ledger #1611) sees what a ledger deleted and can change nothing:

```sh
ikigai-gonk client add box --ledger default=audit      # passkey invite takes the same flag
```

```text
urn:cap:ledger:read:default
urn:cap:store:read:graph:urn:iki:ledger:graph:default
urn:cap:store:read:graph:urn:iki:ledger:graph:default:session
urn:cap:store:read:graph:urn:iki:ledger:graph:default:deleted
```

It reads the ledger, and the graveyard through the SPARQL faces (`urn:sparql:select
graph=urn:iki:ledger:graph:default:deleted`, or `/sparql` with the same `graph`): each deleted
item's archived content, beside its tombstone in the ledger's own graph. It cannot purge, delete,
file, comment or close, and it cannot restore an item or clear the graveyard by hand: it holds
no write token for either graph. Before it, the graveyard's read token came only with `purge`, so
an auditor had to be able to destroy what it audited. `tests/audit_role_1611.rs` drives it through
the QUIC door of a real gonk.

The ledger roles, and what each adds:

| `--ledger <ledger>=` | holds | adds |
| --- | --- | --- |
| `read` | — | items, an item, `next`, the ledger list, and the sessions (`urn:iki:ledger:graph:<ledger>:session`) |
| `audit` | `read` | READ the graveyard (`urn:iki:ledger:graph:<ledger>:deleted`); writes nothing |
| `worker` | `read` | claim (take, renew, release), comment (a hand-back included) and its session's summary; not close |
| `write` | `worker` | every ledger write: file, close, reopen, label, link, defer, edit |
| `delete` | `write` | Delete an item: its quads and its session summaries move into the graveyard (written, not read) |
| `purge` | `delete` and `audit` | purge an item's content from the ledger, graveyard and session graphs, leaving its tombstone |

Two lines combine: `--ledger default=delete --ledger default=audit` deletes and sees the
graveyard, and cannot purge.

`ikigai-gonk grants <ledger> <read|audit|worker|write|delete|purge>` prints the token list for
one ledger, for writing `grants.json` by hand.

## Explaining what it browses

With a browse root configured and a **mounted model**, gonk serves `ikigai-browse`'s
explanation families over the same dataset: an LLM-derived orientation for a file or a
directory, a review pass whose findings are minted as real annotations, and the same two for
a pull request.

```toml
gonk.browse.root = "core=~/git-personal/ikigai-core"
gonk.mount = "prefer urn:llm:=quic://127.0.0.1:4433 ~/.config/ikigai/gonk/quic/peers/plasma"
```

```text
urn:repo:{root}:explain[:{path}]           an orientation, archived
urn:repo:{root}:explain-versions[:{path}]  what the archive holds — derives nothing
urn:repo:{root}:review:{path}              findings as annotations in this dataset
urn:repo:{root}:pr:{n}:explain, :review    the same two over a pull request
```

**The model is mounted, not linked**, and that is the decision this feature turned on. gonk
could have depended on `ikigai-llm` and talked to Ollama itself; then this binary would carry
an outbound HTTP client, on a server whose argument for what it is safe to run is largely an
argument about what is compiled into it. Instead `urn:llm:` resolves on a peer — an
`ikigai serve quic://…` that lends its inference, or an ikigai host on this machine over its
socket — and what gonk gains is one connection to one configured address.

**`prefer`, and what it means for a ledger server.** The cli's `prefer` is an override
wrapped in a failover over the local spaces: the peer when it answers, this machine when it
does not. gonk binds nothing under `urn:llm:`, so there is no local half — and the half that
matters here is the other one: **an absent peer costs explain and nothing else.** gonk does
not dial at startup, a failed dial is held off for thirty seconds rather than retried per
request, and a ledger read never touches the mount. A peer that is down makes a derivation
`Unavailable` — the transient it is — not `Denied` and not `Unresolved`.

**Binding is a property of the config, not of reachability.** With no `gonk.mount` line the
explanation rows are not bound at all, because an action the manifold offers and the kernel
can never satisfy is an over-offer. With one, they are bound whether or not the peer answers
today.

**Which peer to mount.** Either works, and the choice is about topology rather than
protocol. A socket (`prefer urn:llm:=~/.ikigai/host.sock`) needs no certificates and never
touches a network interface, but it couples gonk's model traffic to whatever else that host
serves — on this machine, the personal agent that holds the calendar and contacts grants,
which is the wrong neighbour for a server whose blast radius is the point. A QUIC peer needs
a client certificate the peer has enrolled, and is **the same configuration whether the model
is on this machine or another one**: mounting a bigger machine's inference later changes the
host in one line and nothing else. That is why the line above is the one this README shows.

**Getting the certificate**, which is the same relationship as
[the QUIC door](#from-another-machine-over-quic) with gonk on the other side of it. On the
gonk machine, generate an identity for this mount and hand the peer its public half:

```sh
ikigai cert generate --dir ~/.config/ikigai/gonk/quic/peers/plasma
# on the peer: trust it, then restart the peer (trusted certs are read at startup)
cp ~/.config/ikigai/gonk/quic/peers/plasma/client.crt <peer cert-dir>/clients/gonk.crt
# and back on the gonk machine, pin the peer:
cp <peer cert-dir>/server.crt ~/.config/ikigai/gonk/quic/peers/plasma/server.crt
```

The directory holds `client.crt`, `client.key` and the `server.crt` to pin — the same layout
`ikigai --cert-dir` uses, and the same one `ikigai-gonk client add` writes for gonk's own
clients. `gonk.mount` is the ONLY key that names it, and `urn:llm:` is the only prefix a
mount line may claim (a task layer is mounted by binding it, below, and by nothing else): a mount is composed in front of the local spaces and its catalog is
served through every door, so what these doors can serve stays a property of the manifest
plus one namespace. Every resource under the prefix declares the mount's exact net token,
`urn:cap:net:{host}`, beside whatever the peer declares, because that is what the mount checks
on every call: the manifold offers a mounted resource to exactly the callers the mount serves
(ledger #1204; `urn:llm:config`, which declares nothing on the peer, used to be offered to an
anonymous caller and then denied).

**The peer's door must be ikigai 0.1.56 or later** (ledger #1378). From cli 0.1.56 gonk's
mounts are QUIC clients that ping: a PING every 5 s of quiet, and a connection given up after
15 s of silence, so a peer that has gone is found in seconds rather than at the call deadline. A
door older than 0.1.56 reads no packets and sends no ACKs while it resolves a call, so a pinging
client loses any call to it that stays silent longer than 15 s, and a model call often does (the
61 s rollup below). So upgrade the peer first, then this gonk. gonk's own QUIC door answers
pings from the same release (`tests/quic_keepalive_1378.rs`).

**What a derivation costs, and what bounds it.** Each grain has a provider and a `max_tokens`
ceiling (`gonk.explain.*`), and the ceiling is the only bound on one call — a thinking model
with no ceiling burns the budget on reasoning and returns nothing. Over time the bound is the
**archive**: an explanation is keyed by `(path, content-hash, version-tag)` in this dataset
and derived once per content version, so the second read of an unchanged file is a store
read. Measured on a scratch repository against `quic://127.0.0.1:4433`: the file grain
derived in **10.2s** on `qwen3-coder:30b` and came back from the archive in **13ms**; the
directory rollup derived in 61s on a 70B model, because a rollup asks the default tier.

**And over time, one window on the mount** (ledger #308): at most `gonk.mount.calls_per_hour`
calls an hour reach the model, **2,000** unless the config says otherwise, every caller and
every family together. The archive helps once per content version and not at all against a
caller walking new versions, or asking `urn:llm:ask` directly, which is neither archived nor
bounded by the ceilings above; the window bounds both. It counts at the mount because that is
where spend leaves: an explanation, a review pass, a pull request's layers, the judge and a
natural-language draft all reach the model there, and an archive hit never does. A call is
counted when it is invoked, after the kernel has checked the caller's grant, so a caller
without the net grant spends none of it; a `describe` is never counted, and neither is a read
that calls no model (ledger #1576): `urn:llm:config`, `urn:llm:models`, `urn:llm:select` and a
provider's `:model`, `:up` and `:installed` still go through the mount and still need its net
grant, but spend nothing. Every other name under `urn:llm:` counts, a name the peer gains later
included, because a spend ceiling fails closed. That matters from the cli release carrying
ikigai-cli PR 513, which stops caching a mounted answer on this side: browse reads a
provider's `:model` on every explain, so each would otherwise spend a call. Past the window a call
is refused with ``retry after N ms: rate-limited: `urn:iki:gonk:mount:calls` is capped at 2000 per
3600s`` — a typed `Error::RetryAfter` since ikigai-throttle 0.2.0 (ledger #1546; it was a plain
`Error::Endpoint` while core had no typed rate-limit error), which the HTTP door answers `429 Too
Many Requests` with `Retry-After`, and the access log writes `outcome=retry-after`. Why 2,000: the
busiest hour on record is 728 derivations (2026-10-02, the review-value experiments), and a
long file's review is several calls, so the ceiling does not bind the heaviest work this
server has done and does bind a runaway. ⚠ It is a ceiling, not a meter: on a metered peer, set
your own (`0` refuses every call). The banner's `llm` line names it.

A model swap on the peer re-keys the archive by itself: the version tag folds the model
identity `ikigai-browse` resolves through `urn:llm:{provider}:model` at explain time, which
is why gonk sets no model label. A `provider=` argument may name only the tiers this server
already asks with — widening that set would let anyone who may explain point this server at
any backend the peer holds, and that is not a caller's decision.

**Who may spend** is [the doors table](#the-three-doors), and the short form is that an
anonymous HTTP caller holds no browse grant at all, so it can neither derive an explanation
nor read an archived one, while the socket door's root can do both. A signed-in or
certificate identity may derive when its grant was minted with `--browse derive`
([the roles](#provisioning-a-browsing-identity-the---browse-roles)), whose net scope names
this mount's host.

### Mounting a peer under any prefix (ledger #3553)

`urn:llm:` is the mount explain derives through, but a `gonk.mount` line may name any prefix: a
dashboard, a classifier, a project's own module, served by a peer on a Unix socket or over QUIC.
Its names then answer through every gonk door — the socket, QUIC and HTTP — as if gonk served
them.

```toml
gonk.mount = "prefer urn:llm:=quic://127.0.0.1:4433 ~/.config/ikigai/gonk/quic/peers/plasma"
gonk.mount = "prefer urn:dashboard:=~/.ikigai/dashboard.sock"
gonk.mount = "prefer urn:x-proj:classify:=quic://build.local:4433 ~/.config/ikigai/gonk/quic/peers/build"
```

Every mount has what the `urn:llm:` one has, and the cli's mount line has: the spelling
`prefer <prefix>=<target> [cert-dir]`; `prefer` meaning **an absent peer costs that prefix and
nothing else** (no dial at startup, a failed dial held off by a backoff from 1 s to 30 s); a
socket or a `quic://` target with the client certificate directory the cli's `--cert-dir`
reads; and a deadline of 20 s for the peer to describe itself, two thirds of what gonk's own
callers give gonk. A caller reaching any mounted peer needs `urn:cap:net:<the peer's host>`
(`localhost` for a socket). Only the `urn:llm:` mount spends the model-call window
(`gonk.mount.calls_per_hour`), and only it binds explain, review and `urn:nl:sparql`.

The rules a line must keep, each refused at startup with the line named:

- **One peer per prefix**, and the prefix is a scheme and at least one segment ending in `:`
  (`urn:dashboard:`, not `urn:dashboard` or `urn:`), so it claims whole names. Lines nested
  under each other (`urn:dash:` and `urn:dash:panel:`) are composed longest first, as the cli
  orders its mounts.
- **Never a prefix gonk serves itself.** A mount is composed in front of gonk's own spaces, so
  one over the ledger would hand the ledger to the peer. A line whose prefix is under, or
  contains, one of these is refused, naming what gonk serves there: `urn:iki:ledger:` (the
  ledger), `urn:iki:store:` (the store), `urn:iki:gonk:` (the pages and gonk's own families),
  `urn:repo:`, `urn:iki:browse:` and `urn:git:` (browse), `urn:iki:finding:`,
  `urn:iki:annotation:` and `urn:space:` (the review queue), `urn:iki:space:` (the views),
  `urn:sparql:`, `urn:script:`, `urn:plan:`, `urn:nl:`, `urn:kernel:`, `urn:toolbox:`,
  `urn:compress:`, and the task layers' `urn:layer:`, `urn:layers:` and `urn:collab:`, which
  a `gonk.layer` line mounts.

```text
ikigai-gonk: gonk.mount `prefer urn:iki:=/tmp/peer.sock`: `urn:iki:` overlaps `urn:iki:ledger:`,
which gonk serves itself — the ledger. A mount is composed in front of gonk's own spaces, so it
would hand those names to the peer; mount the peer under a prefix of its own
```

### A peer's sector (ledger #4555)

Every mounted peer has a **sector**: a stable IRI that names the peer,
`urn:iki:gonk:sector:name:<name>`. Nothing derives from it yet. It is the input a later per-peer
identifier needs (ikigai-core's `docs/design/pairwise-identifiers.md`), and it names the peer on
the audit line of every call gonk sends it.

- **The default is the peer's configured name**: the last part of a `quic://` peer's certificate
  directory (`peers/plasma` above gives `urn:iki:gonk:sector:name:plasma`), or the stem of a
  socket's file name (`dashboard.sock` gives `urn:iki:gonk:sector:name:dashboard`). It comes from
  the configuration alone, so it stays the same at every start and when the peer's certificate
  rotates in that directory.
- **An optional last word names it instead**: `sector=<name>` (letters, digits, `.`, `_`, `-`)
  for `urn:iki:gonk:sector:name:<name>`, or `sector=<IRI>` for any whole IRI. Give one when two
  peers' directories share a last part, since otherwise they share a sector.

```toml
gonk.mount = "prefer urn:llm:=quic://127.0.0.1:4433 ~/.config/ikigai/gonk/quic/peers/plasma sector=model-host"
```

A line with no `sector=` word, which is every line written before this, loads unchanged and gets
the default. The startup banner names each mount's sector. Every call a mount sends its peer
writes one `urn:iki:gonk:class:PeerCall` entry into gonk's log segment (`gonk/log/`), beside the
door lines: the forwarded IRI, `peer`, `sector`, `verb`, `outcome` and `dur`. That includes the
`Meta` a mount asks first and a call to a peer that is down. A failed dial's stderr line names
the sector too.

Only an act names its caller (ledger #4560): a `Sink` or `Delete` entry ends in the caller's
`principal` when the call carries one. An observation (`Source`, `Exists` and `Meta`) writes no
principal and no other identifier of the caller. This is how gonk behaves, and no setting turns
it back on.

```text
2026-11-28T21:02:07.316Z <urn:iki:gonk:class:PeerCall> urn:llm:ask seq=3 peer=/tmp/model.sock sector=urn:iki:gonk:sector:name:model verb=source outcome=ok dur=0
2026-11-28T21:02:07.402Z <urn:iki:gonk:class:PeerCall> urn:llm:put seq=4 peer=/tmp/model.sock sector=urn:iki:gonk:sector:name:model verb=sink outcome=ok dur=1 principal=urn:iki:host:gonk:client:ab12
```

## A ledger bound to a task layer (ledger #1190)

A **layer** is a shared space on a layer host ([`ikigai-layers`](https://github.com/ikigai-rs/ikigai-layers),
served by an `ikigai serve` door): a task layer is a tuplespace where work is offered, taken
atomically, and reported on. One `gonk.layer` line binds one of this server's ledgers to one
task layer, in one role:

```toml
# ours: offer ledger `bobby`'s items into `tasks-bobby`, and claim what is taken
gonk.layer = "tasks-bobby offer quic://ikigai-rs.dev:4434 ~/.config/ikigai/gonk/layers ledger=bobby collab=bobby"
# theirs: take offers from it into their own ledger
gonk.layer = "tasks-bobby take quic://ikigai-rs.dev:4434 ~/.config/ikigai/gonk/layers ledger=ikigai"
```

The certificate directory is this gonk's own identity at the layer door (`client.crt`,
`client.key`, and the `server.crt` it pins); the door's enrollment names the participant it is
(`plasma-gonk` in the edge's `collabs/bobby.toml`). `collab=` names the collaboration whose
participants graph (`urn:collab:{name}:participants`) says whether a taker is a person
(`foaf:Person`), an agent acting for one (`prov:SoftwareAgent`, a collaborator's Claude) or a
machine (`ik:Machine`), which is the KIND of the claim the mirror takes for them: `person`,
`agent` or `machine` (anything else is `machine`, the ledger's default).

The layer host must serve `urn:layers:me` (ikigai-layers 0.2.2 or newer; an `ikigai serve`
door from cli 0.1.55 on): that is how this gonk knows which offers and takes in the layer are
its own. A host that does not is named in every pass that needs it, never guessed around.

**What it mounts.** `urn:layer:{layer}` and everything under `urn:layer:{layer}:`, then
`urn:layers:` and `urn:collab:`, as override mounts on that one door, and nothing else: a
`gonk.mount` line still refuses every prefix but `urn:llm:`. Every answer through them is
uncacheable, because a layer's state changes on the layer host's schedule and golden threads
do not cross a mount. Nothing is dialled at start; a door that is down costs the mirror and
nothing else. Every call through the door runs under a 15-second deadline (a feed read gets its
own wait on top), so a host that accepts a call and never answers fails the pass in seconds,
naming the host, rather than holding it for the transport's five-minute idle timeout.

**What it refuses.** A layer whose model (`ik:layerModel` in its definition) is not
`tuplespace`: messages never touch a ledger. It is read when the binding first runs, and a
wrong model refuses the binding for the life of the process, said once on stderr. Also two
lines for one layer, two offer lines for one ledger, and bindings on two different doors.

**Which ledger an offer line may name (ledger #1745).** An offer publishes the title and body
of every open, unclaimed item of its ledger to another party within one pass, so one wrong word
in the config must not offer the wrong ledger. At start, the server refuses:

- **`ledger=default` in the offer role, always.** The default ledger is this server's own work,
  and its items are not written to be shared.
- **A ledger not named for its collaboration** (`ledger=bobby collab=bobby` is the convention)
  unless the line confirms it by repeating its name: `confirm-ledger=<ledger>`, e.g.
  `… ledger=work collab=bobby confirm-ledger=work`. An offer line with no `collab=` needs it
  too. `confirm-ledger=` on a take line is refused.

**Which ledger a take line must name (ledger #2796).** A take binding requires a dedicated
ledger for work taken from that layer. Create it and name it in `ledger=`; do not bind the
taker to `default` or a ledger containing unrelated local work. This is an operating
requirement, not a startup validation. Each take looks up only its offer's key; each reporting
pass selects the binding's `layer:{layer}:` item keys and reads only those items, including
their comments for evidence (ledger #2806).

When a binding starts, `serve` says how many open, unclaimed items it would offer, before its
first pass offers any.

**What an offer may carry (the content gate, ledger #1745).** Before an offer is dropped, its
title and brief (the item's body) are checked, and an item is NOT offered when either carries a
credential shape (a GitHub token, `ghp_` `gho_` `ghu_` `ghs_` `ghr_` `github_pat_`; an `sk-` API
key; an AWS access key id, `AKIA` `ASIA`; a PEM private key; a `Bearer` token) or matches a line
of the operator's deny file:

```toml
gonk.layer.deny = "~/.config/ikigai/gonk/layer-deny.txt"
```

One pattern per line, matched as a case-insensitive substring; blank lines and `#` lines are
skipped. It is read at start, applies to every offer binding, and a file that is named and
cannot be read stops the server. Keep the words there, not in any public text: they are often
words that must not appear in public at all. A withheld item gets one comment saying why (the
KIND of credential, or the deny file's line number, never the matched text), and is offered once
an edit removes it. This guards against an accident on our side; it matches shapes, so the
dispatcher still decides what a shared ledger holds.

**Links to our own items do not cross (ledger #2810).** Every gonk binds `127.0.0.1:1062` by
default, so `http://localhost:1062/l/default/item/403` in a brief would open the TAKER's item 403
on the taker's machine. Before an offer is dropped, every link in its title and brief whose host
is a loopback name (`localhost`, `127.*`, `[::1]`, `0.0.0.0`) and whose path is
`/l/{ledger}/item/{n}` is rewritten as words, `the offerer's {ledger} ledger #{n}`; a Markdown
link keeps its label beside them. A bare `#403` is left as it is, because it may be a pull
request. So when writing an item that may be offered, name every item of ours by ledger and
number ("ikigai ledger #403"), never by a bare number, and link nothing on this machine that the
taker needs to read: put it in the brief.

### The offer role: the mirror

A pass is level-triggered and idempotent (twice is once), and runs on every event in the
layer's feed, on every write to the ledger (a cut listener on `urn:iki:ledger:{ledger}:`), and
every five minutes as a backstop:

- **An open, unclaimed item that is not awaiting its dispatcher is offered.** The offer is a
  fixed CONSTRUCT over the ledger's graph naming only the title, the BODY as the brief, and
  one `https://github.com/{owner}/{repo}` the item is `about`; then `urn:jsonld:prune` against
  the layer's own context, and the mirror refuses to publish if prune removed anything; then
  the layer host's closed shapes. Labels, links, comments, numbers and ledger IRIs cannot
  cross. An item with no body is not offered (the pass says why). The offer is recorded on
  the item as an `about` edge to the offer's IRI before it is dropped, so `items about=<offer>`
  finds it. (Offers recorded before ikigai-ledger 0.10, as a comment keyed
  `layer:{layer}:offered:<offer IRI>`, are still read and are not offered twice.)
- **A taken offer's item is claimed for its taker**, `lease=7d`, as the mirror's principal
  (`urn:iki:gonk:layer:{layer}`), with the kind the participants graph gives.
- **Reports addressed to us are taken in feed order** and applied: `Progress` renews the
  lease (and comments, keyed, when it has a note); `Release` comments, releases the taker's
  claim and offers the item again under a new name; `Handback` comments with its evidence and
  `handback=true`, so the item waits for its dispatcher. Every report comment is keyed by the
  report's IRI, so a hand-back seen twice comments once and cannot re-set a hand-back the
  dispatcher has answered.
- **What one taker can write here is bounded (ledger #1744).** Per offer: the first `Release`
  is applied; the first three hand-backs (the first, and two more after the dispatcher rejects),
  then one comment saying so and no more; and one `Progress` comment a day, naming the report
  of the newest note that pass holds (a ledger comment cannot be edited, so a note later the
  same day renews the lease and comments nothing). Per item: after three releases the mirror stops offering it and
  sets it awaiting its dispatcher, with a comment saying why; each answer of theirs (any
  comment) lets it be offered once more, and closing or claiming it keeps it out of the layer.
- **The peer's text is not copied here (ledger #1746, #2788).** A comment is kept in this
  server's store and in its daily backups, so a report comment names the report by its IRI and
  says who and what in our words. A report's note is never copied: the comment says the report
  carries one, and the note stays in the layer. A hand-back's evidence lists pull request URLs
  (`https://github.com/{owner}/{repo}/pull/{n}`). It also accepts commit URLs
  (`https://github.com/{owner}/{repo}/commit/{sha}`, a full or abbreviated hexadecimal SHA)
  in the original offer's repository. Both sides check commit URLs against that repository
  (ignoring ASCII case); an offer without a repository accepts no commit evidence. This lets
  work landed by fast-forward to trunk hand back a commit instead of a pull request. Any
  other IRI is counted under "Refused evidence" and not copied. Comments written before
  ledger #2788 still hold the notes and refused evidence they quoted; nothing is migrated.
- **A pending offer whose item closed, was deleted, was claimed outside the layer or was
  handed back is withdrawn** by taking it back. If the taker's take wins that race, the take
  stands: the mirror comments once that it happened after a withdrawal was attempted, claims
  the item for the taker when it is open and free, and leaves the rest to the dispatcher.

**The mirror holds the worker grant plus `about`, and never `close`**
(`urn:cap:ledger:{read,claim,comment,session,about}:{ledger}` and the ledger graph's store tokens): the
taker's hand-back makes the item wait, and the dispatcher checks the evidence and closes it.
Nothing closes across.

### The take role

The other side of the same layer, on the collaborator's gonk:

```sh
ikigai-gonk layer take urn:layer:tasks-bobby:offer:01m4…
```

takes one offer, through the running gonk (its socket; its layer mount is this gonk's
identity at the door), and files it into the bound ledger with `key=layer:{layer}:<the
offer's local name>` and `about` the offer (and its repository): run twice, it files once. A
take whose reply was lost is recovered from its receipt when the receipt names this server,
as the layer door says who it is (`urn:layers:me`); a receipt naming anyone else is refused,
naming the taker. A fresh take exits 0. An offer already taken by this server (including
receipt recovery after a lost reply) exits 1, names the local item on stderr, and tells the
caller to claim it.

**The local ledger claim grants exclusive work.** A layer take is exclusive per server
identity, so agents sharing a gonk must claim the filed item in the bound ledger before
starting work, even after a fresh take. A successful take only means this server took and
filed the offer; it does not claim the item for the caller. Taking stays a person's decision;
an auto-take policy is v2.

The running server then reports on each filed item, on the same triggers as the mirror, under
report names derived from what they report (so a pass run twice drops once):

- **open**: a `Progress` a day, which renews the offerer's lease on the claim it holds for us;
- **closed `done`**: a `Handback` whose evidence is every pull request URL
  (`https://github.com/{owner}/{repo}/pull/{n}`) and every commit URL
  (`https://github.com/{owner}/{repo}/commit/{sha}`) in the original offer's repository,
  found in the item's body and comments; new evidence is a new hand-back. Closed `done` with
  no accepted URL hands nothing back, and the pass says so;
- **closed any other way**: a `Release`, and the offerer offers the work again.

Its pass also says, once, which offers are open in the layer and how to take them. This side
never reads or writes the offerer's ledger: it sees offers and nothing else.

## The Layers page (ledger #1675)

`/layers` is where a person reads layer traffic and posts to it, beside the ledgers: every layer
the configured identity reads at its layer door, with what is new since that viewer last looked,
and one layer per page. A channel's newest 50 entries come newest first (who, when, the kind, a
brief's or an issue's title, repository and severity, a file's name, media type and size) with a
form to post a message or a question, optionally in reply to one; a task layer shows its
pending tuples and its recent takes, read-only. An open page updates itself. After a post or
a question from this page, the entry shows at once when the channel feed can be read within
15 seconds. If that read fails or times out, the confirmation says it will appear when the
door's feed carries it.

If you can also read the owner's Inquiries page (`urn:cap:inquiry:read:{owner}`), the five
layers `gonk.inquiry.owner` or `gonk.inquiry.layers` names are ONE row, **Inquiries** (ledger
#5401), in place of five. It links to the three pages a person uses: **Waiting inquiries**
(`/inquiry/view/name/pending`), **Spam** and **Confirmed spam**. It says in words how many
messages wait in the inquiry, holding and spam layers ("Waiting: 2 inquiries, 1 held message
and no spam message.", a confirmed copy not counted as waiting) and how many are new. The
examples and intents layers are not listed; they work as before, and their own pages still
answer: the examples page links to Confirmed spam, and the intents page says these are notes
to the server that runs the contact form, none a new message, nothing to do. A viewer
without the read token sees none of the five, and they add nothing to that viewer's count. A
layer the configuration does not name, and every layer on a server without the inquiry
client, is listed as before. The inquiry, holding and spam layers' own pages link to the
pending and spam views above their entries. The row carries numbers and fixed words only: the
message, sender's name and reply address stay on Inquiries.

**What "new" means on the Inquiries row.** A message is new when it is pending in the inquiry,
holding or spam layer, arrived there after you last opened the page that shows it, and was
not put there by the page's own identity (`urn:layers:me`). Opening the waiting page marks the
inquiry and holding layers seen; opening the spam page (any day) marks spam seen. A removal is
never new, and nor are examples and intents, so Confirm as spam, Not spam, Remove and Mark
handled never raise the count. A message something else moves to another layer after you saw
it counts once more, in its new place. It is counted from the pending messages the page's
copy holds, read to their end up to 10,000 of each layer; past that, the waiting words say
"or more", and every feed position after the newest message read counts as new.

```toml
gonk.layers.view = "quic://ikigai-rs.dev:4434 ~/.ikigai/layers-client/brian"
```

One line, read at start: the layer host's door, and the certificate directory of the identity
the page reads and posts AS (`client.crt`, `client.key` and the `server.crt` it pins, as
`ikigai --cert-dir` lays them out). Without it the page says it is not configured and shows
this line.

- **It speaks as that identity and nothing else in gonk can.** Its door is mounted into no
  kernel: no socket, QUIC, script or model request reaches it, and it sends only names under
  `urn:layer:`, `urn:layers:` and `urn:collab:`. A `gonk.layer` binding's certificate
  directory is refused (that is this server's own identity), and the page posts only when the
  door's `urn:layers:me` says the identity is a person. It never offers `out` or `take`, and
  offers `say` only on a channel the identity's grant (read from `urn:layers:me` and each
  collaboration's manifest) holds it on.
- **Who may use it: a signed-in passkey holding the page's own tokens.** Reading (the page, its
  poll, a file) needs `urn:cap:gonk:layers:read`; posting needs `urn:cap:gonk:layers:say`.
  gonk mints neither for an anonymous caller, so put them in the grant of YOUR passkey in
  `grants.json` (the grant `ikigai-gonk passkey invite` named):

  ```json
  { "brian": ["…the scopes it holds…", "urn:cap:gonk:layers:read", "urn:cap:gonk:layers:say"] }
  ```

  The header shows **Layers** to a caller who holds the read token. A post is a `POST` and is
  held to the door's same-origin rule like every write here; a page on another site or
  another localhost port is refused, and its navigations keep neither token.
- **One long poll at the door.** The first page opened starts a follower that holds one
  `urn:layers:feed after=<cursor> wait=50` for every layer the identity follows, on a QUIC
  connection of its own (a door answers one call per connection at a time, so a post must
  not queue behind a 50-second wait), and reads only what an event says is new
  (`entries after=<last read>`; never from 0 on every load). A layer it has no feed position
  for, and a filtered feed, it reads by asking for the newest it keeps (`entries last=50`), and
  a feed's newest entry for `/feed` by `entries last=1` (ledger #4758). A layer host older
  than ikigai-layers 0.14.1 does not know `last=` (it ignores it, or refuses it): the view
  then pages that host from the start and keeps the newest, and remembers to for the process.
  On a host whose `[entries] max_bytes` budget ends an answer
  early, the view continues from the answer's `layers:continueAfter` until it has every entry.
  An open page asks gonk's copy
  every 3 seconds (`/layers/~/wait`, answered at once, so an open tab holds none of the
  browser's six connections to gonk between asks) and gets the new entries, a sentence for
  its live region, and the banner when the door's state changed. If an ask fails (a network
  error, gonk restarting) the page says "Reconnecting" once and asks again less often, up to
  a minute apart; after a restart it says to sign in again, since gonk keeps sign-ins in
  memory. An unreachable door is one banner over what was read before.
- **Unread** is per viewer (the signed-in passkey) and per layer: the last feed position that
  viewer was shown, kept in `<data home>/layers-view/cursors.json`. Opening a layer, or a live
  update reaching its open page, marks it read; the overview counts the events after it.
  ★ An event stamped with the page's own identity is not new to its viewer (ledger #5401): a
  post, offer or removal by another person, or by an agent (one acting for the same owner
  included), counts as before, and a filtered feed keeps its filter. To tell them apart the
  follower keeps the newest 1000 feed events of each layer it reads the feed of (their
  position and principal, no content), read again at start, every page of the feed to its
  end. A layer's count is its feed positions after your cursor less the kept events your own
  identity made: an event older than the kept 1000, a position a feed read did not answer, and
  every event of a layer without the `feed` grant count as new as before, so a count is never
  "nothing new" for what it does not know. A layer's own page follows the same rule: its New
  marks, its "more new entries are older" sentence and its live announcement leave your own
  posts out. The Inquiries row reads each layer's pending messages to their end, up to 10,000
  per layer; past that its waiting words say "or more", and every feed position after the
  newest message read counts as new. The header, the tabs' marks, each row and the total
  count the same way.
- **A file is downloaded through gonk only after its size and its `sha256:` digest match the
  bytes** (the door does not check them); a mismatch is a `409` and nothing is sent. It is
  served as `application/octet-stream`, never its stated type, under a sandboxing CSP, and the
  link's `download` attribute names the bare file name. ⚠ `Content-Disposition: attachment`
  is not sent yet: the HTTP transport (`ikigai-web` 0.1.63) cannot set a response header from a
  resource; ikigai-rs/ikigai-cli PR 516 adds it, unpublished.
- **An entry's body is rendered as Markdown** (ledger #3281), by `ikigai_fn::markdown`: raw HTML
  and a `javascript:` link are text, references link outside code, and a body nested or sized
  past what a page can render is shown as written. Each rendered body is cached with no expiry
  (`urn:iki:gonk:render:markdown`).
- **A ledger reference in an entry links by context** (ledger #1856). A qualified one
  (`bobby#2`, `bobby #2`, `bobby:#2`) links to `/l/bobby/item/2` when this gonk holds `bobby` and
  the viewer may read it, whoever wrote it; a ledger it does not hold stays text. A bare
  `ledger #N` links to `default` only in an entry from this host's own side: the page's own
  identity, and whoever `gonk.layers.local` names. In anyone else's entry it names THEIR
  ledger, so it stays text, with a title saying so.

  ```toml
  # participants' names (urn:collab:participant:{name}) or principals' IRIs; default: nobody
  # but the page's own identity
  gonk.layers.local = "hub, plasma-gonk"
  ```
- To look at it without a layer door or a passkey, `cargo run --example layers-preview` serves
  the page over a scratch layer host in process (its anonymous caller is handed the two tokens,
  which the real server never does) and prints the URL; `bobby` posts every 30 seconds.


### Feeds (ledger #3285)

A **feed** is a layer whose definition is typed `ik:Feed` (`feed = true` in
[ikigai-layers](https://github.com/ikigai-rs/ikigai-layers), which publishers only may write and
whose membership is invisible). A caller holding `urn:cap:gonk:layers:read` sees **Feeds** in the
header:

- **`/feed`** lists every feed the `gonk.layers.view` identity reads, with its newest entry and
  a Subscribe button. A feed starts unsubscribed. Subscribing needs only the read grant, since
  subscribing is reading.
- **A concept filter.** A subscribed feed shows its SKOS scheme as a tree of checkboxes. Checking a
  concept includes everything under it, and none checked means the whole feed. A filtered page
  reads `entries concept=` at the door.
- **Subscriptions are per viewer** (the signed-in passkey), kept as `{feed, concepts}` in
  `<data home>/layers-view/subscription.json` beside the read cursors, and never sent to the layer
  host. The door hears only what the one configured identity reads.
- **The Layers view.** A subscribed feed has a row in the overview and a page like any channel's,
  filtered by the viewer's concepts and read-only for every identity, publishers included. An
  unsubscribed feed is not shown, and the follower does not wait on it. Unread counts respect the
  filter.
- **Asking about an entry.** Each entry of a feed has "Ask a question about this": an `ik:Question`
  posted to the viewer's own channel (a channel the identity may `say` on that is not a feed; a
  choice when there are several, hidden when there are none, and needing
  `urn:cap:gonk:layers:say`) with `dcterms:subject` naming the feed entry. In that channel the
  question links back to the entry. **The channel's shape must allow `dcterms:subject` on
  `ik:Question`**; a closed shape that does not refuses the question, and the door's refusal is
  the answer.

A filtered feed's unread count and live updates are worked out from gonk's copy of the newest 50
entries, so a viewer more than 50 entries behind on a filtered feed is under-counted, while the
page itself reads the door and shows the newest 50 that match. A first subscriber's feed joins the
long poll when the one in flight returns (up to 50 seconds); what is already published shows at once.

### Joining the public feeds (ledger #3291)

A gonk with no layer identity can read a host's public feeds. No person approves it, and no config
line is needed:

```toml
gonk.feeds.door = "https://ikigai-rs.dev"   # the default; any https://host[:port]
```

**Join** is a button on `/feed`, for a passkey whose grant holds `urn:cap:gonk:feeds:join` (the
owner puts it there), or `ikigai-gonk feeds join` from the owner's shell. A running server notices
either way. gonk then:

1. reads `https://<host>/.well-known/ikigai/layers.json` over HTTPS with the Mozilla roots and no
   redirects: the door's address, its `server.crt` and that certificate's sha256, the join lobby
   and the public layers (`ikigai-layers descriptor` writes it);
2. reads `server.crt` beside it, and **refuses** if its sha256 is not the one stated, before
   anything is made or dialed;
3. makes a certificate in `<data home>/feeds/identity/` if there is none (`client.crt`,
   `client.key`, the pinned `server.crt`, owner-only);
4. posts one `onb:JoinRequest` naming every public feed the descriptor lists. The host's answer is
   the grant; a refusal is shown with the host's reason, and only a granted join is recorded
   (`joined.json`).

**What it reads with.** With no `gonk.layers.view`, the joined identity reads for `/feed` and the
Layers view. With one, the view identity's own grants are used and the joined identity only adds
the public feeds it lacks. The joined identity **never says anything**: its door refuses every verb
but reading, so a post or a question cannot go out under it, and "Ask a question about this" is
offered only through the view identity's own channel.

**Leave** is the "Leave the public feeds" button, or `ikigai-gonk feeds leave`. It deletes the
identity directory. The host is not told: it lets the identity expire when it stops being read, and
an expired identity may join again. Your subscriptions are this server's own and stay. If the host
has expired the identity, `/feed` says so and offers Join again beside Leave.

### The inquiry client (ledger #3695)

[ikigai-inquiry](https://crates.io/crates/ikigai-inquiry)'s layers client, mounted here for
convenience: the views and actions a person uses on the inquiries a contact form's edge drops
into one owner's layers (`inquiry-{owner}`, `inquiry-spam-{owner}`, `inquiry-hold-{owner}`,
`inquiry-example-{owner}`, `inquiry-intent-{owner}`). gonk holds no inquiry logic: the views,
the moves and the intents are the crate's.

```toml
gonk.inquiry.owner = "brian"
```

One line, read at start: the owner. The client reaches that owner's layers **through the Layers
page's door, as the identity its `gonk.layers.view` line names**, so that line is required too; an
owner the crate refuses (1 to 12 of `a-z`, `0-9` and `-`) or a missing `gonk.layers.view` stops
gonk at start. Without the line the pages say the client is not configured and show it.

```toml
gonk.inquiry.layers = "inquiry=inquiry spam=inquiry-spam holding=inquiry-hold examples=inquiry-example intents=inquiry-intent"
```

A second, optional line names the five layers explicitly (ledger #3980). It is needed on a host
whose layers were named explicitly rather than after the owner, as the edge's are (`inquiry`,
`inquiry-spam`, … for `brian`, above). All five keys are required; an unknown key, a missing one,
one given twice, a name that is not a layer name (`a-z`, `0-9` and `-`, at most 24) or the line
without `gonk.inquiry.owner` stops gonk at start with a sentence naming the key. Without it the
layers are named after the owner as above.

Layers uses these five configured names: for a reader with `urn:cap:inquiry:read:{owner}` they
are one Inquiries row (ledger #5401, see the Layers page above), and for anyone else they are
not listed. Only such readers see the links to the views or the explanations on the layer
pages. The examples layer keeps spam a person confirmed for comparison with later inquiries.
The intents layer holds decisions until the server running the contact form applies them.
Without `gonk.inquiry.owner`, Layers shows none of this guidance.

To embed new confirmed spam examples, point gonk at your local Ollama service:

```toml
gonk.inquiry.embed.endpoint = "http://127.0.0.1:11434"
gonk.inquiry.embed.model = "embeddinggemma"
```

The endpoint is optional and needs `gonk.inquiry.owner`. The model defaults to
`embeddinggemma` when you set the endpoint. Use the same installed model and weights as the
holding stage, which compares only vectors from the same model and digest. Confirm as spam
sends the raw inquiry text to this Ollama service, but does not separately send sender metadata.
Only point the endpoint at an Ollama service you trust with that text.

With no endpoint, gonk says once at startup that it saves confirmed examples without vectors.
If Ollama fails, gonk logs the failure and still saves the example without a vector. Examples
without vectors remain valid, but the holding stage skips them. They are not re-embedded on read.

| path | what |
|---|---|
| `/inquiry/view/name/pending` | the pending inquiries, by site, newest first, each with a reply link and its buttons; above them, the held inquiries the holding stage has not judged ("Not yet judged"), each with Not spam and Spam |
| `/inquiry/view/name/spam` | one day's spam (`?day=YYYY-MM-DD`, today in UTC by default), each row's full message in a disclosure, with links to the previous and next day at this path, a list of every day with spam waiting, and a link to confirmed spam |
| `/inquiry/view/name/confirmed` | what a person confirmed as spam (ledger #5306), newest first, 50 to a page (`?before=N` / `?after=N`), each with its site, when it was confirmed and its full message; while the message is kept, Not spam (`confirmed-not-spam`, needs triage and curate), Remove (`confirmed-remove`, needs triage) and Block sender. Links back to the spam view. Needs the read token, and the identity's host grant needs `read` on the examples layer |
| `/inquiry/view/name/{view}/action/name/{action}` | a view's button (`POST`, `inquiry=<id>`): remove, not-spam, confirm-spam, flag-spam, block, unblock, respond, held-not-spam, held-spam, confirmed-not-spam or confirmed-remove, then the same view with the action's sentence (or its Conflict, naming who took the inquiry first) in the status region (a spam view's buttons carry its `day`, so the answer is that day's page) |

- **Its layer and model access stays private.** The client's `urn:layer:` sub-requests use the
  Layers page's confined door (names under `urn:layer:`, `urn:layers:` and `urn:collab:` only)
  on a QUIC connection of its own. Its optional Ollama source is available only to Confirm as
  spam. Neither is mounted into the hub: no socket, QUIC, script or model request reaches them
  or the client's `urn:iki:inquiry:` names. It writes only when
  the door's `urn:layers:me` says the identity is a person, so an action is stamped as that
  person.
- **Who may use it: a signed-in passkey holding the owner's inquiry tokens**, which gonk mints
  for no anonymous caller and no role (`client add` and the invite roles never write them). Put
  the ones you need in YOUR passkey's grant in `grants.json`:

  | use | token |
  |---|---|
  | both views | `urn:cap:inquiry:read:{owner}` |
  | remove | `urn:cap:inquiry:triage:{owner}` |
  | not-spam and flag-spam | `urn:cap:inquiry:triage:{owner}` and `urn:cap:inquiry:curate:{owner}` |
  | confirm-spam | `urn:cap:inquiry:curate:{owner}` |
  | held-not-spam (Not spam on a held inquiry) | `urn:cap:inquiry:triage:{owner}` and `urn:cap:inquiry:curate:{owner}` |
  | held-spam (Spam on a held inquiry) | `urn:cap:inquiry:curate:{owner}` |
  | block and unblock | `urn:cap:inquiry:block:{owner}` |
  | respond | `urn:cap:inquiry:respond:{owner}` |

  A caller without the token is answered the door's Denied page, and nothing reaches the layer
  host. An action this gonk does not know (a later ikigai-inquiry may add one) is refused for
  every caller. The header shows **Inquiries** to a caller holding the read token. An action is a `POST`
  held to the door's same-origin rule, and another page's navigations keep none of the tokens.
  What the identity may then do at the host is its own grant there: `read`, `out` and `take` on
  the inquiry and spam layers, `read` and `take` on the holding layer, `say` on the examples
  channel, `out` on the intents layer. Without `read` on the holding layer the pending view
  fails as a whole; without `take` there, Not spam and Spam on a held inquiry are refused by the
  host, naming `urn:cap:layer:take:{holding layer}`.
- **Nothing is stored.** Inquiry text is a stranger's text: the crate escapes it onto the page,
  and gonk keeps no copy (no cache, no file, no log line with text, no ledger write).

## Where gonk keeps its secrets (ledger #4506)

gonk keeps two kinds of secret: the onboarding controller's key and each open invite's pairing
code. Both go through one ikigai-secret store, chosen once at start (and by `onboard init`):

- **A `[secret]` section in `config.toml`** names the stores and routes, in ikigai-secret's
  format; `[[secret.route]]` with `match = "ikigai-gonk.*"` moves gonk's secrets to the store it
  names. A section ikigai-secret refuses stops start with its own sentence.
- **No section, an install from before** (Keychain items under `ikigai-secret` on a Mac, a file
  store in `~/.ikigai/secrets` with secrets in it, or `IKIGAI_SECRETS` set): that store, as
  before, and one start-up line from ikigai-secret saying how to move to an age-file store.
- **No section, a new install**: an age-file store in `~/.ikigai/secrets`, each secret encrypted
  at rest to the X25519 age key file `secret.key` (`$CREDENTIALS_DIRECTORY/secret.key` when
  systemd passes it as a credential, else `<config home>/secret.key`). gonk makes the file
  `0600` on the first write and never remakes it: a missing key file stops start, naming it.
  **Keep a copy of `secret.key`**: the store has no recovery recipient yet (ledger #4495), so
  without the file no secret in it can be opened. Start says so on one line.

A release before this one reads an age-file store as plain files, so a new install cannot go
back past this release once it has written a secret.

## Onboarding a node (ledger #2009)

A node enrolls itself: it makes its own certificate, posts one request on the layer host's
lobby with a pairing code's proof, and waits. gonk on plasma is the CONTROLLER: it mints the
invite, checks each request, signs the entitlement under the controller key (in gonk's keystore,
never anywhere else: see [Where gonk keeps its secrets](#where-gonk-keeps-its-secrets-ledger-4506)) and applies gonk's own half of it. The layer host applies its half.

**`ikigai-gonk onboard init` sets all of it up** (ledger #2123): run it once, answer its
questions (each has a default), and nothing is copied or edited by hand. It

1. mints the controller key into the keystore (Touch ID) and writes its public half,
   `<config home>/gonk/onboard/controller.pub.pem`, unless that file is there already;
2. writes the default kinds file, `<config home>/gonk/onboard/kinds.ttl` (a copy of
   `docs/onboard/kinds.ttl` compiled into the binary), only when there is none;
3. appends the two settings below to `config.toml` when they are missing, with a backup beside it,
   the way `checkout --write-config` does, and never rewrites a line that is there;
4. prints the layer host's `[onboard]` table for its `layers.toml`, with the PEM to put beside it.
   What gonk cannot know is printed commented out and marked `SET THIS`: `trust_dir` always (it
   must be the door's OWN client directory), and `controller` unless the certificate set is a
   layers client's `…/layers-client/<participant>`.

It asks how nodes reach this gonk, as a menu: **1, locally** (nodes on this machine use gonk's
owner-only socket, so no door is advertised; on the node, `python3 tools/gonk.py init --socket
<gonk.sock>`. ⚠ That socket carries the owner's authority, so a gonk grant does not bound such a
node), or **2, from elsewhere** (over QUIC, at an address that defaults to `<short host
name>.local:<the QUIC door's port>`; init then says whether that door will actually open: a
loopback `gonk.quic.bind` is warned about, and with no `gonk.quic.bind` the door opens once a
client certificate is enrolled, which the first approval does). Then the layer host's door
(default: the one in `gonk.layers.view`, else `ikigai-rs.dev:4434`) and the controller's
certificate set there (default: the one in `gonk.layers.view`). Flags answer every question:
`--door HOST:PORT|socket`, `--layer-door HOST:PORT`, `--cert-dir DIR`, and `--yes` takes the
defaults. With no terminal on stdin it asks nothing. A rerun mints nothing, fills in only what is
missing, says what it kept, and prints the table again. It exits 1 when a line could not be
written (no certificate set, say), naming it.

```toml
gonk.onboard = "quic://ikigai-rs.dev:4434 ~/.ikigai/layers-client/brian"
# where nodes reach this gonk, or "socket" for nodes on this machine
gonk.onboard.door = "plasma.local:1062"
```

**`gonk.onboard.door`** is where an entitlement tells a node this gonk is (`onb:gonkDoor`), a fact
about this gonk rather than a kind, so no kind repeats it. With no line it defaults to `<short host
name>.local:<the QUIC door's port>`. A kind's `onb:gonkDoor` is still read, for kinds files written
before the setting existed, but **the setting wins when both are present**; a kind's door counts
only where no line is written. A door is advertised only to an entitlement that carries a gonk
grant (or whose kind names one). The line without a `gonk.onboard` line is refused at start.

The certificate directory is the identity this gonk presents at the layer door, and it must be
the layer host's `onboard.controller`. Optional words: `lobby=` (default `enroll`), `grants=`
(default `grants`), `key=` (the keystore name, default `ikigai-gonk.onboard.controller`),
`controller-key=` (default `<config home>/gonk/onboard/controller.pub.pem`) and `kinds=`
(default `<config home>/gonk/onboard/kinds.ttl`; the shape is `docs/onboard/kinds.ttl`).

```text
urn:iki:onboard:kind:{kind}    Source  one kind, from the kinds file
urn:iki:onboard:invite         Sink    mint an invite: name=, kind=k[,k]; the code is answered ONCE
urn:iki:onboard:invite:{id}    Source  an invite as the store holds it (never its code)
urn:iki:onboard:check:{entry}  Source  one lobby request, checked
urn:iki:onboard:pending        Source  the requests no entitlement names yet, each checked
urn:iki:onboard:approve        Sink    entry=: sign, say, spend the invite, apply
urn:iki:onboard:revoke         Sink    who= (a fingerprint or a name): a signed revocation
urn:iki:onboard:apply          Sink    apply the grants layer to gonk's enrollment now
urn:iki:onboard:status         Source  every entitlement and its verdict; restart pending
```

**Who may do what.** Every write needs `urn:cap:gonk:onboard:admin`, which no grant may hold, so
only the owner's socket approves: never the passkey door, never a QUIC client. The reads need
`urn:cap:gonk:onboard:read`, which a passkey's grant may carry for the `/onboard` page. That page
shows what is pending, with the command that approves each, and every entitlement's verdict; it
has no Approve button, on purpose.

**What a check refuses**, each named in `pending`: an invite never minted here, used, or past its
24 hours; a proof that is not HMAC-SHA256 of the fingerprint under the invite's code; a
certificate that does not hash to its fingerprint. The code is kept in the keystore beside the
controller key until its invite is used (the proof is keyed by the code itself, so a hash of it
could not check one); the store holds only its SHA-256.

**A name already in use is refused at `invite`, and checked again at `approve`** (ledger #3293),
before anything is minted or signed, so the owner does not first hear of it from the layer host's
refusal at apply time. The refusal says where the name is used and suggests a free one (`mini-2`):

- on the layer host's roster. `participants.ttl` is read as far as the controller's grant reaches:
  the collaborations `urn:layers:me` lists for it, each through `urn:collab:{name}:participants`.
  The whole roster, `urn:layers:participants`, is the host operator's and no generated grant reads
  it, so **a name listed only in a collaboration the controller is not in is not seen here**; the
  layer host still refuses a name another certificate holds, when it applies the entitlement, and
  `onboard status` then says so (below);
- on the grants layer, an entitlement of another certificate, in force or expired (an expired one
  holds its name until it is revoked, as on the host);
- in this gonk's invites, one pending and unexpired (at `invite` only) or one already approved.

A **revoked** name is free again, wherever it is still listed: the host never removes a node from
`participants.ttl`, and giving a node a new certificate is a revocation, then a new invite under
its name. At `approve`, the request's own invite and an entitlement its own certificate already
holds do not count against it. `invite` needs the layer host: if it cannot be asked, nothing is
minted and the error says so. `pending` does not run this check, so a request can list as pending
and still be refused by `approve`.

**A verdict is the layer host's as well as gonk's** (ledger #3315). The host stores an entitlement
whatever it decides about it, so gonk reads the host's own decision, `urn:layer:onboard:status`,
each time it folds the grants layer. An entitlement the host refused (a participant another
certificate holds, a participant a manifest grants) shows as `refused` in `onboard status` and on
the Onboard page, with the host's reason after `the layer host:`. It is not in force: gonk's half
is not enrolled, or is taken out if the host refused it later (a manifest line added for an entitled
participant takes it out of force), and it is not current, so a new approval for that certificate
supersedes nothing. If the host's status does not read, gonk keeps its own verdicts, leaves the
enrollments as they are, and says so (`host_unread` in the JSON, a line in the text, a sentence on
the page). The host decides when it applies: at each entitlement said and when it opens.

**Several kinds, one entitlement.** An invite for `worker,task-member` becomes ONE entitlement with
the union of the kinds' grants (the grants layer keeps one per certificate). Every entitlement
also grants `read` on the grants layer, so the node reads its own there.

**gonk's half** is `client add onb-{name} --cert <the node's certificate> --ledger …` for each
`onb:gonkGrant`, done by `apply` (every 60 seconds, and after each approve and revoke),
idempotent by fingerprint, verified against the controller's public key first. ⚠ gonk reads its
TRUSTED certificates at start, so a newly enrolled node needs `ikigai-gonk` restarted;
`status` says so. A revocation takes effect at the node's next call without one.

### The operator's commands, for the Mac Mini

```sh
ikigai-gonk onboard init                                  # the key (Touch ID, once), the kinds file, the two
                                                          # config lines; prints the edge's [onboard] table
# paste that table into the layer host's layers.toml, with controller.pub.pem beside it; restart gonk
ikigai-gonk onboard invite mini --kind worker,task-member # prints the code ONCE and the node's command;
                                                          # writes mini-door.crt (the door's server.crt)
ikigai-gonk onboard pending                               # after the Mini posts: checked, with the approve command
ikigai-gonk onboard approve <entry>                       # sign, say, apply gonk's half
ikigai-gonk onboard status                                # restart ikigai-gonk when it says so
ikigai-gonk onboard revoke mini                           # later, if ever
```

## Reviewing on a git event

A commit can put its changed files in front of the review pass. **The queue is the bound**:
a commit touching forty files drops forty requests, and they come back out one at a time.
Nothing decides a file was not worth reviewing.

```toml
# bind the queue at urn:space:reviews
gonk.review.space = "reviews"
# gonk.review.grant = "reviewer"     # the grant a pass runs under; naming it arms NOTHING
# gonk.review.arm = true             # ⚠ ARM it: review on every drop. See below
# gonk.review.root = "~/.ikigai/spaces"
# gonk.queue.serious = "critical,major"   # what the Queue asks a human about (the default);
                                          # the rest are minted and counted, not queued
# gonk.review.judge = "urn:llm:coder-next:ask"   # the judge on each serious finding a pass
                                          # mints (default urn:llm:coder:ask); "off" for none
# gonk.review.judge_max_tokens = 4000   # the judge's per-call ceiling (default 400)
```

```text
urn:space:{name}              the queue — rd (list/read), out (drop), take (claim, atomic)
urn:iki:gonk:review:pass      one tuple -> one review pass
urn:iki:gonk:review:depth     how deep the queue is, and whether anything is draining it
```

### ⚠⚠ Arming it: two facts, and the interlock is arithmetic

**Nothing is published to gonk except by a human**, and since `ikigai-browse` 0.5.0 that is
a capability fact rather than a policy. A review pass writes **pending findings** at
`urn:iki:finding:{id}` and `review` no longer declares `urn:cap:annotate` at all;
`Sink urn:iki:finding:{id} decision=publish` is the only path into the `urn:iki:annotation:`
family and it still demands the token. So a reviewer holding browse-read and a narrow net
grant **cannot publish** — not "is not supposed to", *cannot*. That is what made an
unattended drainer safe, and it is why arming this is a decision about a grant.

Arming takes **both** of:

```toml
# an authority written into grants.json
gonk.review.grant = "reviewer"
# and the word that says to use it
gonk.review.arm = true
```

`arm` without a usable grant **stops this server**. Naming a grant without `arm` does what
it has always done: it is read, checked and printed on the banner, so an operator can see
the authority before anything uses it.

The grant is exactly:

```json
"reviewer": [
  "urn:cap:browse:read:*",
  "urn:cap:net:127.0.0.1",
  "urn:cap:store:read:graph:urn:iki:browse:graph:default",
  "urn:cap:store:write:graph:urn:iki:browse:graph:default",
  "urn:cap:exec:read:gh"
]
```

⚠ **Without `urn:cap:annotate`.** A reviewer that may publish is the interlock gone, and
this server refuses to start rather than arm one. The signed-in person's grant is where that
token belongs.

⚠ `urn:cap:net:` takes the **host of the mounted peer**, narrow. `urn:cap:net:*` is the
OFFERING wildcard `ikigai-browse` declares and is refused as a grant — and
`urn:cap:net:localhost` does **not** reach a peer at `127.0.0.1`. The kernel satisfies
browse's wildcard with ANY net grant, so the exact host is checked where the call leaves: the
mount refuses a scoped caller whose grant does not name the host it dials (`mount::net_grant`,
ledger #805), and arming checks the same token, so a reviewer granted for the wrong host stops
the server instead of dead-lettering every pass. Take the host from `gonk.mount`.

★ The list above is not maintained by hand: it is read off the review's own contract on the
running kernel (`trigger::reviewer_grant_shape`), and the startup refusal prints it as JSON
to paste. The previous version of that helper was a list of constants, and it went stale and
silent the day browse 0.5.0 dropped the publish token from `review` — it would have told an
operator to write exactly the grant this design excludes.

### What an armed trigger costs, and what a stuck one looks like

**Passes are serial: one per gonk process.** The reactor reads its filesystem notifications
on one thread and runs each pass inline, so forty dropped files are forty passes back to
back — and because that is a property of a dependency's thread shape rather than a promise,
this server **refuses** a second concurrent pass instead of quietly paying for it.

⚠ **Nothing bounds wall clock.** Forty files at a minute each is forty minutes, and the only
thing that makes that visible is the depth:

```sh
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:review:depth'
```

and the **live badge on the Queue link** in the header, which polls the same resource every
ten seconds. It reads four ways, and three of them are not a number: not configured, empty,
counted, unreadable.

★ **A queue that is armed and not empty with nothing in flight is STUCK.** `watch()` catches
up at startup and then lives on a thread nothing else observes, so a watcher that dies while
gonk lives drains nothing and says nothing until a restart — and gonk runs no log. A depth
that stops falling is the whole symptom; the readout says `NONE IN FLIGHT` and the badge
turns red. The fix is to restart this server.

★ **A restart in the middle of a pass REQUEUES that request — on an armed server.** The reactor
moves a tuple into `<space>/.processing/` when a pass starts and out when it ends, so a restart
in between leaves it there. Since `ikigai-intray` 0.1.36 a reactor recovers `.processing/` when
it starts, and gonk asks it to move what it finds back into `inbox/` (`Interrupted::Requeue`),
because a review pass is idempotent: a finished one is an archive hit the second time, and an
unfinished one mints only pending findings. The catch-up then reviews it. The banner's `review`
line says what recovery found at this start, or why it was skipped (another live reactor on the
same spaces root holds the lease).

⚠ **An UNARMED server recovers nothing.** It runs no reactor, so a request a stopped armed run
left in `.processing/` stays there until an armed start. The readout counts `.processing/`
(`in_processing` and `lost` in the JSON face) and names a claimed request no pass is running as
lost — saying that its next start requeues it on an armed server, and that NOTHING RECOVERS IT
on an unarmed one — and on an armed server the badge turns red.

### Filling the queue from a hook

```sh
ikigai-gonk review request <repo> <path>
```

opens no store, binds no door and dials nothing: it writes one file into the queue and
exits. It works while gonk is down, which is the property a `post-commit` hook needs — a
commit must never wait on this server, let alone on a model. Dropping a request spends
nothing and needs no grant: **a tuple is a request, not an authority.**

Identical requests collapse. The drop is content-addressed and a request is exactly
`(repo, path)`, so the same file committed three times while the queue waits is one entry —
and the pass reads the file's content hash from the live tree when it runs, so what gets
reviewed is the current content, exactly as it would be for someone clicking **review**.

⚠ That is also why a request carries **no commit SHA**: a SHA would make every drop unique
and the queue would grow rather than collapse. The trade is deliberate.

A `post-commit` hook that asks for a review of every file a commit touched
(`.git/hooks/post-commit`, executable; put the repository's `gonk.browse.root` NAME in `root`):

```sh
#!/bin/sh
# Ask gonk to review every file this commit touched. Never fails the commit.
root=my-repo
git diff-tree --root --no-commit-id --name-only -r HEAD |
  while IFS= read -r f; do
    [ -f "$f" ] || continue        # a deleted path has nothing to review
    ikigai-gonk review request "$root" "$f" >/dev/null || true
  done
exit 0
```

⚠ **`--root` is not optional.** `git diff-tree` compares a commit with its parent, and the
FIRST commit of a repository has none: without `--root` it prints nothing for that commit, and
the hook exits 0 having asked for nothing. That is the commit that adds every file, so the gap
is the whole repository, and nothing says so. `--root` compares a parentless commit with the
empty tree, which lists every file it added. `--no-commit-id` drops the commit's own id from
the output, so only paths reach the loop. A merge commit lists nothing either (diff-tree shows
a merge only when asked how: `-m` lists its files against each parent, so pipe through
`sort -u`). git runs the hook in the repository's top directory, which is where the listed
paths are relative to, and ignores its exit status: the `|| true` and `exit 0` are for a person
reading it. With `gonk.review.arm` unset the requests are kept and nothing drains them, so the
hook is safe to install before a reviewer is armed.

### Draining it, by hand, over the socket

```text
source urn:space:reviews                                # what is waiting
source urn:space:reviews tuple=<id> | urn:iki:gonk:review:pass
delete urn:space:reviews tuple=<id>                     # once its findings are yours
```

⚠ The later stages of a pipeline are **bare IRIs** — `| urn:iki:gonk:review:pass`, not
`| source urn:…`, which fails with `invalid IRI: No scheme found`.

The read is non-destructive, so a pass is spent only when a person asks for it, and the
request stays queued until they say it is done. The queue's three tokens
(`urn:cap:space:{out,read,take}`) are minted by nobody either, so neither network door can
reach it — this is the owner-only socket's work. ⚠ `urn:iki:gonk:review:depth` is the one
reading of this tree a network caller can get, and it is deliberately a different authority:
it declares `urn:cap:browse:read:*`, because a queued request names a file in a browse root
and even a count is a statement about those roots.

**"Is this file already queued?" is a query, not a scan.** A request is Turtle, so the
intray's associative match selects over it:

```text
source urn:space:reviews match="PREFIX ik: <https://ikigai-rs.dev/ns#>
                                ASK { ?s ik:repo \"ikigai-gonk\" ; ik:path \"src/k.rs\" }"
```

returns the ids of the requests that match, and `delete … match=<the same ASK>` claims the
first of them. That is the reason a request is RDF rather than a line of text — a non-RDF
tuple can never be selected by a template.

**The trigger and the button are one call with two causes.** A pass issues
`Source urn:repo:{repo}:review:{path}` with `as=application/json` and nothing else — the
same IRI the **review** button sends, so both land on one archive entry and one set of
minted annotations. `ikigai-browse` holds that from its side
(`the_button_and_a_trigger_are_one_call_with_two_causes`) and `tests/trigger.rs` holds
gonk's. Nothing here assembles a prompt, post-processes a finding, or writes an annotation.

### What this server will not read

`ikigai-intray`'s reactor used to take its authority from a `cap` file beside the space, and
that file **minted** a capability rather than narrowing one — from a directory anything that
can drop a request can also write. Since 0.1.24 gonk supplies the reactor's authority itself
(`with_host_authority`), so the crate never reads that file at all: authority here is a grant
in `grants.json`, checked the same way a certificate's and a passkey's are.

gonk still refuses to start beside a `cap` file, and refuses to **arm** beside one it would
now ignore — under the host seam such a file does nothing, and an operator who wrote one
believes they have bounded a reviewer they have not.

**Nor will it fire what the `handler` file names.** That file sits in the same directory, and
by default the reactor fires whatever IRI it names, under the reviewer's authority. Since
`ikigai-intray` 0.1.41 gonk decides that itself too (`with_host_handler`, ledger #887): the
review space fires `urn:iki:gonk:review:pass` and nothing else, a `handler` file naming any
other IRI gets the tuple REFUSED — dead-lettered into `error/` with a note naming the target,
and a line on the server's stderr — and no other space fires at all. The file is still
written when this server is armed and removed when it is not, as the marker other readers of
the tree use to tell a reactive space from a plain one.

## Scripts: saved queries and plans (ledger #939)

A SPARQL query or a plan, published at a name, is a resource like the ledger is: fetched
without running, run as a READ, run for its EFFECTS with a record of who ran it, and versioned
by its content. gonk mounts [`ikigai-script`](https://github.com/ikigai-rs/ikigai-script) in
the hub, so every door reaches the same scripts, and each run names the principal the door
minted: the passkey at HTTP, the client certificate at QUIC, nobody at the owner's socket.

```text
urn:script:{name}                    Source Exists Sink Delete  fetch WITHOUT running, publish, retire
urn:script:{name}:version:{digest}   Source Exists              one immutable, content-addressed version
urn:script:{name}:compiled           Source                     the head prepared for its evaluator
urn:script:{name}:result             Source                     run it as a READ: its answer, cached
urn:script:{name}:runs               Sink                       run it for EFFECTS: answers the run's IRI
urn:script:{name}:run:{id}           Source Exists              one run: who, which version, under what, when, outcome
urn:script:catalog                   Source                     every script the caller may read
urn:plan:{eval,validate,requires}                               the plan doors a plan script reaches
```

A person who may publish `open-by-label` publishes it over HTTP, signed in; anyone on this
machine then runs it, because it is public:

```sh
ikigai-gonk passkey invite brian --ledger default=write --script open-by-label=publish
```

```text
$ curl -X POST -b 'gonk_session=…' --data-binary @open-by-label.rq \
    'http://localhost:1062/script/open-by-label?language=sparql&public=true'
urn:script:open-by-label:version:sha256:4f0c…

$ curl 'http://localhost:1062/script/open-by-label/result?label=triage&as=text/csv'
number,title
1,first triage item
3,second triage item
```

where `open-by-label.rq` declares its one parameter in its leading comment and names the graph
it reads with `FROM`:

```sparql
# Open items carrying a label, lowest number first.
# @param label xsd:string -- the label an item must carry
PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
PREFIX dcterms: <http://purl.org/dc/terms/>
SELECT ?number ?title
FROM <urn:iki:ledger:graph:default>
WHERE {
  ?item a ledger:Item ; ledger:status ledger:open ; ledger:label ?label ;
        ledger:number ?number ; dcterms:title ?title .
}
ORDER BY ?number
```

A plan (`language=plan`, an `ik:Process` graph in Turtle) composes resources instead of
querying the store: `tests/scripts_939.rs` holds one (`TRIAGE`) that joins
`urn:iki:ledger:items labels=<label>` and `urn:iki:ledger:next`. It is validated against the
vocabulary's shapes before it is stored, and what it needs is derived from its steps'
contracts. A query's parameter values are bound into the parsed algebra, never spliced into the
text; see the library's README for the parameter grammar, the faces (`as=`), and the rules a
query's dataset must follow.

### Who may do what

| | anonymous HTTP | signed-in HTTP | QUIC (a machine) | socket (the owner) |
| --- | --- | --- | --- | --- |
| run and read a PUBLIC script | **yes** (`urn:cap:script:{run,read}:public`) | yes | only if granted (`--script public=run`) | yes |
| run and read a named script | no | per grant (`--script <name>=run`) | per grant | yes |
| publish, replace, retire | no | per grant (`--script <name>=publish`) | **no**: drafts only (`state=draft`) | yes |
| see a draft | no | its own | its own | every draft |
| what a run may touch | the least of: the runner's grant, what the publisher held at publish, and the ceiling below | | | |

- **A script grant names one script, or a namespace of them.** Since ikigai-script 0.3.0
  `urn:cap:script:{act}:{name}` covers one script and `urn:cap:script:{act}:{namespace}-*` every
  name beginning `{namespace}-` (`team-*` covers `team-report` and `team-a-report`, never
  `teammate` or `team`); an exclusion (`urn:cap:script:{act}:-{name}`) takes one back out. There
  is still no "publish anything" grant below root: `urn:cap:script:{act}:*` grants nothing. Grant
  the name or the namespace first (`--script <name>=<read|run|publish>` or
  `--script team-*=publish`, on `passkey invite` and `client add`). `public` is the one name that
  is not a script: `--script public=run` is the pair the anonymous caller holds, every script
  marked `public=true`.
- **A publish declares nothing; the text derives it.** A query needs the store's read token
  for each graph it names, and a plan whatever its steps' contracts require. **A publisher must
  hold all of it**, or the publish is refused naming the tokens: a script can never run with
  more than its publisher held. Reading a graph you cannot read by publishing a script that
  does is the case this exists for.
- **A machine drafts, a person publishes.** The QUIC door is the one whose callers are
  machines (a certificate, not a passkey), and it refuses a publish or a retire whatever the
  grant says: an agent may save a draft, and a person publishes it. One grant table serves
  both identity doors, so the rule lives at the door.
- **Drafts are their author's.** Every door here names its caller, so an author sees their own
  draft, and to anyone else holding the grant it is absent (`404`, exactly as a name nobody
  wrote). The socket names nobody: the owner there is root and sees every draft, and a narrowed
  socket client (`ikigai mcp --grant …`) is recorded as `urn:script:principal:unstamped`, whose
  drafts only root sees.
- **The record names the door's principal.** `urn:script:{name}:run:{id}` (`as=application/json`
  or `text/turtle`, PROV-O) carries the passkey's IRI, the certificate's
  `urn:iki:host:gonk:client:<fingerprint>`, or `unstamped` from the socket.
- **A run's result is shown only to a caller who holds what the run held** (ikigai-script 0.7.3,
  ledger #1552). A grant on a script is not a grant on the ledgers it reads. So whoever may read
  or run a script sees that a run happened: who ran it, which version, when, and whether it
  succeeded. Its result, its error and its grants are withheld, in words, from a caller missing
  any grant the run held. To let a teammate read a run's result, grant them the ledgers it read
  (`--ledger <name>=read`). A plan the owner runs may hold every ledger's read, so its result can
  stay the owner's.

### The ceiling: the ledgers' reads, and nothing else

Every run is held to `urn:cap:ledger:read:*` and `urn:cap:store:read:graph:urn:iki:ledger:graph:*`
(`script::CEILING`). **Scripts here are read-only**, and a script that writes is refused when it
is published: a SPARQL UPDATE, or a plan with a `Sink` or `Delete` step.

The ceiling also names the EXACT read members of every ledger this server holds
(`urn:cap:ledger:read:{L}` and `urn:cap:store:read:graph:urn:iki:ledger:graph:{L}`,
`script::ceiling_over`; ledger #1220). A runner holding exact grants does not need them. The
owner does: root holds no exact grant, and a plan step declares only a family (`next` declares
`urn:cap:store:read:graph:*`, and the ledger's name is not in its IRI), so a plan the owner
published and ran over the socket was refused, `capability does not grant
urn:cap:store:read:graph:*`. The list is read from the store's graph list before each root run, so
a ledger filed since the last run is in it. `tests/plan_ceiling_1220.rs` runs a root-published,
root-run one-step plan over `urn:iki:ledger:library:next`, and over a ledger filed after startup.

⚠ **Why not "writes through the ledger's own doors".** `ikigai-ledger` writes every append and
comment as a store update under the CALLER's capability, so the ledger's write door needs the
ledger graph's store write token, the same token a raw update of that graph needs. A ceiling that
admits one admits the other. gonk tells them apart where a request ARRIVES (the raw-write and
author rules below), and a script's steps never arrive anywhere. For the same reason **a plan
that writes runs only as root** at `urn:plan:eval`, at every depth: below root a plan step could
write a ledger graph raw, or name another person as a comment's `author`, past both rules. A
read-only plan runs for anyone, under their own capability, which is exactly the requests they
could make one at a time. That holds at every door: the `principal` the QUIC door stamps on a call
never reaches `urn:plan:eval`, which would refuse it as a parameter the plan does not declare,
and a plan still may not declare that name itself (ledger #2896).

### What else is decided here

- **Languages: SPARQL and plans.** No Lisp evaluator is bound, so `language=lisp` (the
  library's default when none is given) is refused at publish. `urn:script:eval` is the
  library's ad hoc door for Lisp and is the owner's here; a plan typed ad hoc runs at
  `urn:plan:eval`.
- **The validator is served to no caller.** Plans are validated by `urn:shacl:validate`, which
  is linked for the plan doors alone, and every door answers it as unbound. Since ledger #1176
  it is ikigai-shacl's subset validator (the `rudof` feature off): it covers every construct in
  the vocabulary's shapes, refuses any other by name, and recurses over neither graph. The rule
  predates that and stays: a caller's shapes are not the vocabulary's, and a build that does
  compile rudof (the test suite, through a dev-dependency) has a validator that can overflow
  its thread on deep enough DATA, which would abort the process holding the store.
- **The transports' own arguments are not a script's.** `ikigai-web` stamps a write with
  `received`, `client`, `principal` and `content-type`, and `ikigai-quic` stamps `principal` on
  everything. Since ikigai-script 0.3.0 a run ignores those four names and a script may not
  declare a parameter by one of them (refused at publish), so they pass through gonk's doors
  untouched; through 0.2.x a script refused them as undeclared and gonk stripped them at the
  door (ledger #1196). Who a run is for is the capability's principal, never an argument.
- **A result is cached in the hub**, under the store's write threads (and the script's own,
  which a republish cuts), so the same public read from a thousand callers is computed once.
  Measured in process: a cold `open-by-label:result` in about 1.2 ms, the next in about 30 µs.
- **An anonymous run is bounded in time and in rate** (ledger #1175). Every SPARQL evaluation
  it makes takes the anonymous door's budget (`gonk.http.anonymous_sparql_budget_ms`, 1 s by
  default), as the anonymous caller's own SPARQL does; a signed-in run gets the store's 5 s base.
  The marker the door puts on an anonymous capability does not survive into the run (its
  capability is attenuated to what the script derives), so gonk's wrapper around the run carries
  the budget on the task, and the store's overlay stamps every evaluation made within it, a plan
  script's ledger reads included. And anonymous runs, all of them together, are limited to **30
  a minute** (`gonk.script.anonymous_runs_per_minute`, `0` for none; one `ikigai-throttle`
  `RateLimit` window, `budget::AnonymousRuns`), refused past it with the time to retry; an
  answer from the hub's cache is not counted, and reading a script's source is not a run.
  Before this, an anonymous run's query took the store's base and could be sent without limit.
  ★ **What the refusal looks like** (ledger #1273, #1216 part 1, fixed with ikigai-throttle 0.2.0
  and ikigai-web 0.1.66): over HTTP it is `429 Too Many Requests` with `Retry-After: N` (whole
  seconds, rounded up, never 0), body ``retry after N ms: rate-limited:
  `urn:iki:gonk:anonymous:runs` is capped at 30 per 60s``, and the access log line says
  `outcome=retry-after`. The window refuses with core 0.1.108's typed `Error::RetryAfter` (class
  `retry-after`), which the door's error table maps to 429 and the header. Until then it was a
  `500 Internal Server Error` with no header: `ikigai-throttle` refused with a plain
  `Error::Endpoint` because core had no typed rate-limit error, and gonk could not say otherwise
  alone. ⚠ A `RetryAfter` is not transient: nothing in gonk re-issues a refused run; the client
  owns the wait the header names. The QUIC door and the socket never meet this window: their
  callers are never anonymous (a certificate, the owner), so nothing there is counted or refused
  by it.
- **An ad hoc plan and a draft's dry run are runs too** (ledger #1210). An anonymous
  `urn:plan:eval` keeps the caller's capability, marker and all, but its steps are sub-requests
  the hub's front door never stamps, so a read-only plan whose step sent its own query to
  `urn:iki:store:graph-select` ran it at the store's 5 s base, and plans were not counted:
  measured through a scratch gonk's HTTP door, an expensive query took 5.02 s through a plan
  against 1.01 s sent straight to the store, and 45 plans in 0.9 s all passed. The dry run of
  `urn:nl:sparql:check` (reachable anonymously as `/k?c=source urn:nl:sparql:check content=…`)
  was the same hole: 5.05 s, 35 of 35 passed. Both now enter the same window as a script's run
  and run within the door's budget.
- **The atoms are plain files** in `~/.ikigai/scripts` (`gonk.script.dir`), the library's
  `DirBackend`: one directory per script, a compare-and-set head, digest-checked versions, a
  file per run. Not in the RDF store, because the records ARE authority (a version stores what
  its publisher held) and a store graph is reachable by the per-graph grants this server mints.
  So the backup takes them separately, beside the store's archive, and restores and verifies
  them on their own ([Backup and restore](#backup-and-restore), ledger #1175).
- **Not built:** triggers (ledger #937), a script as an endpoint, a stepper, signed elevation,
  and ledger writes from a script (above).

## Natural language: a query drafted from a sentence (ledger #1138)

gonk mounts [`ikigai-nl`](https://github.com/ikigai-rs/ikigai-nl) beside the scripts, so a
person can ask for a query in a sentence and get a DRAFT script back. The model is a
**drafter, never an actor**: every step runs under the caller's own grant, the draft is
checked mechanically before it is kept, and it is saved as `state=draft`, which only its author
sees until a person publishes it like any other script.

```text
urn:nl:grounding        Source   what a drafter may know, under the CALLER's grant: the actions it
                                 may take, the ik: vocabulary, the shape of each graph it may read,
                                 its published scripts as worked examples
urn:nl:sparql:check     Source   a SPARQL text, checked as a draft is: parsed, its derived grant
                                 against the caller's, its predicates and classes against the
                                 graphs, a dry run under a small LIMIT
urn:nl:prompt:{name}    Source   the drafting prompts (sparql, sparql-repair), as templates
urn:nl:sparql           Sink     ground, draft through the mounted model, check, repair (at most 3
                                 attempts), save a DRAFT script with its provenance
urn:ikigai:vocab        Source   the ik: vocabulary the grounding states
```

```sh
ikigai-gonk passkey invite brian --ledger default=write --nl draft --script titles=publish
```

```text
$ curl -X POST -b 'gonk_session=…' --data-binary 'the titles of the open items, by number' \
    'http://localhost:1062/nl/sparql?save=titles'
urn:script:titles:version:sha256:… (a DRAFT of urn:script:titles: review it, then publish it with state=published)

PREFIX ledger: <https://ikigai-rs.dev/ns/ledger#>
…
preview (LIMIT 5):
?number	?title
…

$ curl -b 'gonk_session=…' 'http://localhost:1062/script/titles'            # review it
$ curl -X POST -b 'gonk_session=…' --data-binary @titles.rq \
    'http://localhost:1062/script/titles?language=sparql'                    # publish it
$ curl -b 'gonk_session=…' 'http://localhost:1062/script/titles/result'     # run it
```

The body of the POST is the ask (`ask=` works too). `focus=<iri>` focuses the draft on one graph
(`graph=` is a deprecated alias in `ikigai-nl` 0.3.0, kept for one release),
`as=application/json` answers every attempt with what the check said of it, and
`as=text/turtle` the drafting's PROV-O. The saved text opens with that provenance as comment
lines (the ask, each attempt and its model, the grounding's and the prompts' digests), so the
draft carries where it came from into the version a person publishes.

### Who may do what

| | anonymous HTTP | signed-in HTTP | QUIC (a machine) | socket (the owner) |
| --- | --- | --- | --- | --- |
| `urn:nl:grounding`, `urn:nl:sparql:check`, the prompts | **yes**, under its own grant | yes | yes | yes |
| draft (`urn:nl:sparql`) | **no**: refused before any model call | with `--nl draft` | with `--nl draft` | yes |
| where a draft is saved | | a `--script <name>=publish` name or namespace | the same, and a machine's draft is its own (only the owner sees it) | anywhere |

- **Drafting spends the mounted model, so it takes the grant that reaches it:**
  `urn:cap:net:{host}` for the host the `gonk.mount` line dials. `--nl draft` mints exactly
  that token, on `passkey invite` and `client add`, and is refused on a server with no mount.
  gonk DECLARES it on `urn:nl:sparql` (`nl::DraftGuard`), so the kernel refuses a caller
  without it before the grounding is computed or the model is asked, and the manifold offers
  the drafter to exactly the callers who may draft. ⚠ It is the same token `--browse derive`
  carries, and it reaches `urn:llm:*` directly through every door, as derive's does: the
  authority is "may spend the mounted model". No anonymous grant carries it.
- **What a draft can READ is the caller's own grant.** The grounding lists only graphs the
  caller may read (a graph it may not read contributes nothing, not even its name), and the
  check's dry run reads through the store's graph-scoped door under the same grant. Drafting
  widens nothing: the anonymous grounding is what anonymous could already read.
- **Where a draft is SAVED is a script grant, by name or namespace.** Name the draft with
  `save=` and hold that name's publish grant, or hold a namespace: `ikigai-nl`'s default name is
  `nl-sparql-<digest>`, which no per-name grant can know ahead of time and
  `--script nl-sparql-*=publish` covers (ikigai-script 0.3.0). Without a grant covering the name
  the valid draft is answered **unsaved**, the query in the answer, for
  the person to publish by hand under a name they hold. A published script is never replaced
  by a draft: that is refused before any model is asked.
- **A machine drafts, a person publishes**, as for every script here: the drafter only ever
  saves `state=draft`. A machine's draft is the machine's alone, so only the owner's socket
  sees it to publish it.
- **No mount, no drafter.** Without a `gonk.mount` line the grounding, the check and the prompts
  are bound and `urn:nl:sparql` is not, the way no explain is bound without a peer.

### The bounds

- **The spend: at most 3 model calls per ask** (`ikigai-nl`'s default `max_attempts`): the
  first draft, then a repair for each refusal, each repair prompt carrying exactly what the
  check refused. Drafting also stops the first time the model repeats a draft, and says so:
  `drafting stopped: the model repeated attempt N`, the repeat marked as one (`repeatOf`,
  `prov:alternateOf`) rather than counted as a failure (`ikigai-nl` 0.4.0). A draft that
  never validates is answered as **failed**, every attempt listed, no query, nothing saved.
- **The spend per call: 2048 tokens a draft** (`ikigai-nl`'s `DEFAULT_MAX_TOKENS`, sent as
  `max_tokens=` since `ikigai-nl` 0.2.0, ledger [#1203](http://localhost:1060/l/default/item/1203);
  gonk takes the library's default). A drafted query is well under a thousand tokens, so the
  bound is about time: a model that runs past it is cut off, its answer fails the check, and the
  attempt is repaired or answered as failed. A reasoning model can still spend the whole bound
  thinking and return nothing, so a non-reasoning model is the better `gonk.nl.ask`.
- **The grounding's size: it fits, measured on a ledger the size of the live one.** `ikigai-nl`
  refuses a grounding over 1 MiB (never truncates it). `tests/nl_1138.rs` seeds 750 items and
  composes browse as the live gonk does; the ledger graph's SHAPE is bounded by its partitions
  and samples, not its item count, so what grows a grounding is the caller's manifold. Release
  build, in process, `ikigai-nl` 0.3.0, the WHOLE grounding (`urn:nl:grounding`, every part)
  over one browse root:

  | caller | no focus, JSON | no focus, Turtle | `focus=urn:iki:ledger:graph:default` |
  | --- | --- | --- | --- |
  | anonymous | 276 KB | 292 KB | 5.5 KB |
  | a person (`--ledger default=write --nl draft`) | 286 KB | 304 KB | 5.5 KB |
  | the same with `--browse read` | 383 KB | 392 KB | 5.5 KB |
  | root (the socket) | 456 KB | 482 KB | 5.5 KB |

  ⚠ The manifold part grows by about 100 KB per browse root, so the whole unfocused grounding
  does NOT fit on a gonk with the live root count: over 51 roots it was 4,886,597 bytes as JSON
  on `ikigai-nl` 0.2.1, whose drafter read it whole and so refused every unfocused draft. **A
  draft no longer reads it**: since 0.3.0 the drafter and the check read only the vocabulary,
  the graphs and the examples (ledger [#1243](http://localhost:1060/l/default/item/1243)): 109 KB
  as root over 51 roots, and
  `tests/nl_1138.rs::an_unfocused_draft_over_the_live_root_count_fits_the_bound` drafts unfocused
  over 51 roots. A direct unfocused read of `urn:nl:grounding` there still needs `focus=` or
  `parts=`. The whole grounding is
  computed in about 20 ms cold; the parts are cached, but the grounding itself is recomputed on
  every read (about 2 to 3 ms for JSON, 9 to 15 ms for Turtle) because its examples come from
  `urn:script:catalog`, which is live (the library's README says why).

### What else is decided here

- **Which model drafts:** `gonk.nl.ask` (default `urn:llm:ask`, the peer's default backend), a
  door under `urn:llm:` like every provider here.
- **One deadline for a whole draft** (ledger #1203): a draft makes up to three model calls (a
  draft, a repair, an escalation), and all of them together get **300 s**
  (`nl::DRAFT_DEADLINE`), the bound the QUIC door's transport puts on ONE call
  (`mount::CALL_TIMEOUT`). Each call runs under what is left, and a call that would start after
  it is refused as a timeout. It matters most at the HTTP door, which has no request deadline of
  its own: before this a draft there could hold its request for three times 300 s. The bound
  rides the request's task into the mount (`mount::within`), because a mounted call blocks its
  thread and a deadline on the future could not interrupt it.
- **Worked examples are the published SPARQL scripts the caller may read.** Publish a few
  good queries and drafting improves for everyone who can read them.
- **Nothing new is linked for the network.** `ikigai-nl` has no model client: the model is the
  mount, so the outbound surface is unchanged.
- **Proven with a stub model.** `tests/nl_1138.rs` runs the whole story through a real child
  gonk with a deterministic `urn:llm:` peer on a socket: a sentence to a saved draft, a bad
  first draft repaired, a hopeless one refused at the bound, the draft hidden from another
  person, published and run, anonymous refused with the model never called, and a QUIC
  machine drafting. A real model drafts differently; the check and the repair are the part
  that does not.
- **A draft's calls count against the mount's hourly window** (`gonk.mount.calls_per_hour`,
  ledger #308) with every other call that reaches the model.
- **Not built:** `urn:nl:script` (a plan, then Lisp; ledger #959) and a page for drafting (it
  is the mechanical route today).

## Named views (ledger #2006)

A **view** is a name under `urn:iki:gonk:view:` that forwards to a name gonk already serves: a
ledger listing, a saved script's `urn:script:{name}:result`, a SPARQL view. Views are DATA: an
operator declares, changes and removes them while gonk runs, and nothing restarts.

| resource | verbs | |
| --- | --- | --- |
| `urn:iki:gonk:views:declaration` | Source · Sink | the declaration, a graph in the store of the same name: Turtle in the `ik:` arrangement vocabulary |
| `urn:iki:gonk:views:check` | Source | the rule a declaration must pass (a SPARQL ASK; true refuses it) |
| `urn:iki:space:dynamic:views:status` | Source | which declaration is in force, how many have bound, and the last refusal and why |
| `urn:iki:gonk:view:{name}` | any | a view: answers what its target answers |

A declaration is one `ik:Alias` over an empty `ik:EndpointSpace`, one `ik:RewriteRule` per view,
each marked `ik:resolveAt "root"` (core 0.1.110): the target is resolved from the hub's root
under the CALLER's capability. A `"prefix"` rule maps a whole namespace of views at once.

```turtle
@prefix ik: <https://ikigai-rs.dev/ns#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .

<urn:ikigai:space:_:1> a ik:Alias ;
    ik:maxHops 8 ;
    ik:rewrites <urn:ikigai:space:_:1:rule:1>, <urn:ikigai:space:_:1:rule:2>,
        <urn:ikigai:space:_:1:rule:3> ;
    ik:space <urn:ikigai:space:_:2> .

<urn:ikigai:space:_:1:rule:1> a ik:RewriteRule ;
    ik:ruleKind "exact" ;
    ik:logical "urn:iki:gonk:view:next" ;
    ik:canonical "urn:iki:ledger:default:next" ;
    ik:resolveAt "root" .

<urn:ikigai:space:_:1:rule:2> a ik:RewriteRule ;
    ik:ruleKind "exact" ;
    ik:logical "urn:iki:gonk:view:open" ;
    ik:canonical "urn:iki:ledger:default:items" ;
    ik:resolveAt "root" .

<urn:ikigai:space:_:1:rule:3> a ik:RewriteRule ;
    ik:ruleKind "exact" ;
    ik:logical "urn:iki:gonk:view:closed-items" ;
    ik:canonical "urn:iki:ledger:default:items" ;
    ik:resolveAt "root" ;
    ik:fixes <urn:ikigai:space:_:1:rule:3:status> .

<urn:ikigai:space:_:1:rule:3:status> a ik:Argument ;
    ik:inputName "status" ; ik:value "closed" .

<urn:ikigai:space:_:2> a ik:EndpointSpace ;
    ik:doors rdf:nil .
```

**Add, change or remove a view** by writing the WHOLE declaration again, through its own Sink
(over the owner's socket, or as a QUIC client holding the write token):

```sh
cat views.ttl | ikigai --mount "urn:gk:=$HOME/.ikigai/gonk.sock" -c 'sink urn:gk:iki:gonk:views:declaration'
ikigai --mount "urn:gk:=$HOME/.ikigai/gonk.sock" -c 'source urn:gk:iki:space:dynamic:views:status'
ikigai --mount "urn:gk:=$HOME/.ikigai/gonk.sock" -c 'source urn:gk:iki:gonk:view:open status=open'
```

To remove one view, leave its rule out; to remove them all, declare the alias with no
`ik:rewrites`. `source urn:gk:iki:gonk:views:declaration` reads back what is declared (as
N-Triples). Over HTTP a view is `/view/{name}` (`/view/open?status=open`): the arguments are
the caller's, forwarded unchanged unless the binding fixes them. The `closed-items` view above
fixes `status=closed`: ask `/view/closed-items` without `status`. Giving a fixed input, even with
the same value, is refused with a message naming the binding. Unfixed inputs pass through;
`as` is never fixed. A view's contract is its target's, with fixed inputs listed as fixed.
HTTP negotiates `Accept` against that target's faces, including quality values; an explicit `?as=` wins.
A browser visiting a ledger listing view gets readable plain text, as with other non-HTML
resources. If none of the target's faces is acceptable, the response is `406 Not Acceptable`.
A view onto a saved script (`urn:script:{name}:result`) is runnable anonymously only if the
script is published `public=true`: a view grants nothing, so an anonymous `/view/{name}` onto
a named script is refused with `urn:cap:script:run:{name}`, as running the script directly
would be. Republish with `sink urn:gk:script:{name} language=… public=true` and the script's
source piped in. A view cannot target an HTML page such as `/l/{ledger}`: those pages live in
the HTTP door's own kernel, and a view resolves from the hub's root.

What holds, and what each costs:

- **The authority to change the views is the write token for their graph**,
  `urn:cap:store:write:graph:urn:iki:gonk:views:declaration`, and nothing else: no new
  capability. A ledger writer is refused, by the declaration's own contract and by the store's
  `urn:iki:store:graph-update` beneath it. Grant that token to a QUIC client and it may change
  the views; reading the declaration takes `urn:cap:store:read:graph:urn:iki:gonk:views:declaration`.
- **A view grants nothing.** Its target is read under the caller's own capability, so a
  caller who may not read the target is refused exactly as if it had asked for the target.
- **A view never shadows a name gonk serves.** The views space is the LAST member of the hub,
  so a name anything else answers never reaches it; and the check refuses a declaration that
  names anything outside `urn:iki:gonk:view:` at all.
- **A refused declaration changes nothing**: the views in force keep answering, and the
  status names the reason (the check, a malformed declaration, an unknown endpoint).
- **Validate before bind, fail closed.** gonk starts with an empty views space; with no
  declaration the status says so ("no views are declared"), and gonk serves everything else
  as before.
- **Every change cuts every cached view** (version one's coarse cut, core ledger #2034), and a
  write to a view's target invalidates that view.
- ⚠ **Write through `urn:iki:gonk:views:declaration`, never `urn:iki:store:graph-update`
  directly.** Both reach the same graph under the same token, but only the declaration's own
  Sink cuts the thread the rebuild listens on: a raw graph write is heard at the next
  declaration write or the next start.
- **Composed views fix arguments on existing targets** with `ik:fixes` (core 0.2.5); the
  views' endpoint registry stays empty. Fixed values may be inline (`ik:value`) or resource
  references (`ik:ref`), read under the caller's capability.
- View names are not listed by `urn:kernel:catalog` or `/act` (ledger #2065).
- The rebuild runs under the host's root capability (ledger #2048: a narrowed listener does
  not hear a declaration it could not cache). `tests/views_2006.rs` holds all of it.

### The Views page (ledger #2099)

The header's **Views**, beside Layers, is `/views`: every view IN FORCE (its name, exact, prefix or
template, its target and where it resolves), each exact name a link to `/view/{name}`, and the
status door's state: the declaration in force, when it bound, the last refusal and why, and
whether the declaration in the store is the one in force. The header offers it to a caller whose
grant reads the declaration (`urn:cap:store:read:graph:urn:iki:gonk:views:declaration`); anyone
else is not shown the link, and `/views` answers them a `403` naming that token.

With the write token as well (`urn:cap:store:write:graph:urn:iki:gonk:views:declaration`) the
page has a form per editable view (its name after `urn:iki:gonk:view:`, its target, exact or prefix; Save
and Remove) and one to add a view. Without it the page has no forms at all, and a post made
anyway is refused by the declaration's own contract and the store beneath it. Neither token is
in any grant the commands write: add them to a passkey's grant in `gonk/grants.json` by hand.

- **A save rewrites the WHOLE declaration**, built by core (`Topology::to_turtle`) from the
  views in force with one added, changed or removed, and writes it through the declaration's own
  Sink under your capability. Then it waits (up to five seconds) for the views space to report
  that declaration as in force or refused, and the page it answers with says which and why.
- **A refused declaration changes nothing.** The page lists what is in force, so after a refusal
  it still lists the old views and says the stored declaration was refused, and why; the next
  save starts from the views in force and replaces the refused text.
- **A form carries the digest of the declaration it was drawn from.** If the declaration has
  changed since (another tab, another person, the socket), nothing is written and the page says
  so.
- **The page never edits what it cannot show.** An arrangement other than one alias over an empty
  endpoint space is listed without forms. Saved ledger-page filters can be edited with their
  literal arguments intact. Other named requests (templates, reference arguments, bound verbs
  or declared inputs) are preserved verbatim when another view changes; their rows say to
  change them over the socket and have no edit form.
- Through the page every name is under `urn:iki:gonk:view:`, so gonk's check cannot refuse a
  save; a refusal the page reports comes from core (a declaration it cannot build).
  `tests/views_page_2099.rs` holds all of it.

### Saved page filters

On a ledger or project listing, **Save this filter** names the current `projects`, `ledgers`,
`labels`, `without`, `priority`, `status`, `text` and `sort` arguments. It appears when the
viewer holds both the views declaration's read and write tokens and the declaration has a
shape the Views page can safely edit. The form posts without JavaScript and reports the views
space's verdict on the Views page. A duplicate name or a stale declaration refuses the save.

A saved filter is an ordinary exact named request under `urn:iki:gonk:view:{name}`, with
literal fixed arguments and `Source`, targeting `urn:iki:gonk:page:ledger:{ledger}`. Its
`/view/{name}` URL serves the ledger page through the HTTP door. Paging and theme stay the
viewer's choices; changing a fixed argument at that URL is refused. To explore another
filter, use the page's ordinary search and status links. The Views page shows the saved
arguments and lets a declaration writer change or remove the view while retaining other
views and their filters.

Each selected project's listing links the saved views that name it, for viewers who can
read the declaration. Project names are saved, so membership is resolved from the current
`gonk.project` declarations each time. Opening a saved URL requires the viewer's own ledger
and graph grants, even if its author held broader grants; knowing a URL grants no data access.
A viewer need not read the declaration to open a known saved URL. Ledger-page targets live
in the HTTP door; machine views targeting ledger resources continue to work through every
door as described above.

## The three doors

| door | reaches it | runs under |
| --- | --- | --- |
| **HTTP**, `127.0.0.1:1062` | any process on this machine | anonymously, the READ tokens of the ledgers in `gonk.http.ledger` (default: `default`; never write, ledger #1687) and the run and read of PUBLIC scripts; signed in, that plus the passkey's grant; nothing for a non-loopback peer, a foreign `Host`, or a cross-site write |
| **socket**, `~/.ikigai/gonk.sock` | this user only (`0600`, peer UID checked) | root — the socket's owner can already read the dataset's files — or whatever an owner process narrowed itself to (`cap seal`, `ikigai mcp --grant`), which the transport passes through. One admission rule here, the raw-write rule below; no `Host`/cross-site checks and no author rules |
| **QUIC**, `udp 0.0.0.0:1062` | a certificate under `gonk/quic/clients/` | the grant its fingerprint maps to in `gonk/clients.json`; refused when it maps to none. Every request is named `urn:iki:host:gonk:client:<fingerprint>` |

**Anonymously, the HTTP door is loopback only and grants little.** It can list, file,
comment, close, claim, label and link in its ledgers, and run and read a script its publisher
marked public. It cannot delete or purge, cannot reach another ledger, cannot publish a script,
and cannot touch the store's whole-dataset doors (`urn:iki:store:select`,
`urn:iki:store:update`), because none of those tokens are in its grant. A passkey adds exactly
its grant and nothing else.

**And with browse roots configured, that argument has to be re-made, because more is now
compiled in.** `urn:repo:*` reads files off the disk and runs `git` and `gh`;
`urn:iki:annotation` writes to the dataset. What each door reaches:

| family | anonymous HTTP | signed-in HTTP | socket | QUIC |
| --- | --- | --- | --- | --- |
| the configured ledgers | read + write | + the passkey's grant | all | per grant |
| `urn:repo:{root}:*` (`urn:cap:browse:read:{root}`) | **no** | only if the grant names it | yes (root) | only if the grant names it |
| `urn:iki:annotation` (`urn:cap:annotate`) | **no** | only if the grant names it | yes (root) | only if the grant names it |
| `urn:repo:{status,log,…}` (`urn:cap:exec:read:{tool}`) | **no** | only if the grant names it | yes (root) | only if the grant names it |
| `urn:iki:store:graph-*` over the BROWSE graph (`urn:cap:store:read:graph:urn:iki:browse:graph:default`) | **no** | only if the grant names it — `--browse read`, or `--browse-graph read` alone | yes (root) | only if the grant names it |
| `urn:iki:store:select` and the other broad doors (`urn:cap:store:read`) | **no** | **no** — this server hands the broad tokens to nobody | yes (root) | **no** — refused in `grants.json` |
| RAW writes to a LEDGER graph — `urn:iki:store:graph-update` naming `urn:iki:ledger:graph:*` (`urn:cap:gonk:raw-write:graph:<graph>`, ledger #878) | **no** — `403`, though its ledgers' own writes work | only if the grant names it — `--ledger-graph <ledger>` | yes (root) | only if the grant names it — `--ledger-graph <ledger>` |
| RAW reads of a LEDGER graph, and of the aliases and participants graphs (ledger #2836: [Raw store reads](#raw-store-reads)) | its ledgers' graphs | a ledger's graph only with `urn:cap:ledger:read:{ledger}` or `--ledger-graph <ledger>`; aliases and participants **no** | yes (root) | as signed-in HTTP |
| `urn:sparql:{select,ask,construct,describe}` (`urn:cap:store:read:graph:*`, then each graph's token) — by default the UNION of the graphs the caller may read | its ledgers' graphs | + the graphs the passkey's grant names, under the raw-read rule | every named graph (root) | the graphs the grant names, under the raw-read rule |
| `urn:script:{name}:result` and `:runs` — run a script ([scripts](#scripts-saved-queries-and-plans-ledger-939)); a run touches at most the runner's grant ∩ what the publisher held ∩ the ledgers' reads | **PUBLIC scripts only** (`urn:cap:script:run:public`) | + each name the grant names (`--script <name>=run`) | yes (root) | only the names the grant names, or `public=run` |
| `urn:script:{name}` Sink and Delete — publish, replace, retire (`urn:cap:script:{write,delete}:{name}`) | **no** | each name the grant names (`--script <name>=publish`) | yes (root) | **drafts only** (`state=draft`): a machine drafts, a person publishes |
| `urn:plan:eval` — a plan typed ad hoc, run under the caller's own capability | read-only plans | read-only plans | any plan (root) | read-only plans |
| `urn:shacl:validate` — linked for the plan doors | **no** — not served | **no** | **no** | **no** |
| `urn:repo:{root}:{explain,review}`, `pr:{n}:{explain,review}` — **spends model tokens** (`urn:cap:net:{host}`; ⚠ the two reviews no longer require `urn:cap:annotate` — browse 0.5.0 — so a pass writes pending findings and cannot publish) | **no** | only if the grant names it — `--browse derive` | yes (root) | only if the grant names it |
| `urn:llm:*` on the mounted peer (`urn:cap:net:{host}`) | **no** | only if the grant names it | yes (root) | only if the grant names it |

**Deriving is the privileged act, and it is one capability away from every door.** Explaining
a file, reviewing one, or explaining a pull request calls a model on the mounted peer, which
costs the operator tokens and — where the peer is metered — money. `ikigai-browse` declares
that as `urn:cap:net:*` (the offering wildcard) on every derivation, and `declared =
enforced`, so a caller with no net grant is refused before dispatch and never appears in
front of a model. **This server mints exactly one net grant**: `--browse derive` on
`client add` and `passkey invite`, which names the host of this server's own `gonk.mount`
(`urn:cap:net:127.0.0.1` for a peer at `quic://127.0.0.1:4433`) and always comes with
`urn:cap:annotate` — see [the roles](#provisioning-a-browsing-identity-the---browse-roles).
The wildcard itself is refused in `grants.json`, like `urn:cap:exec:*`. ★ And the host is
**enforced**, not only named: the mount refuses any scoped caller whose grant does not hold
`urn:cap:net:<the host it dials>` exactly, so a hand-written grant for another host (or one
written before `gonk.mount` moved) is refused with the token it lacks rather than reaching
the peer through the kernel's prefix match on the wildcard (ledger #805).

⚠ **A net grant is the authority to spend that peer's inference, not only to explain.** The
mount serves the peer's whole `urn:llm:` namespace through every door, so the same grant that
derives an explanation can `source urn:llm:ask` directly — and a direct ask is neither
archived nor bounded by the `gonk.explain.*` ceilings, because those are arguments this
server passes to an explain, not a policy the mount enforces. What bounds it is the peer's
own ceiling (`ikigai serve quic://… --cap urn:cap:net:localhost` grants inference and nothing
else) and the fact that reaching the mount at all takes a grant nothing here mints.

★ **The browse-graph row is new, and it is the one thing the graph decision bought.** Until
2026-09-16 browse's quads lived in the store's DEFAULT graph, which has no IRI — so no
`urn:cap:store:read:graph:` token could name them and every query over an annotation or an
archived explanation needed root. They now live in `urn:iki:browse:graph:default`, and that
token is mintable:

```
ikigai-gonk grants --browse-graph read      # print the token
ikigai-gonk passkey invite reader --browse-graph read
ikigai-gonk client add box --ledger default=read --browse-graph read
```

What it carries is **quads in one graph** — every annotation, every archived explanation,
every review finding, through `urn:iki:store:graph-{select,ask,construct,describe}`. That is
the archive **without the spend**: reading an explanation through `urn:repo:{root}:explain`
requires the `urn:cap:net:*` that deriving one does, and this route requires none. What it
does not carry is the browse family: no file contents, no tree, no `gh`, no deriving, and no
other graph. ⚠ And it is not given to the anonymous HTTP caller, whose grant stays exactly
`gonk.http.ledger`'s ledgers — signing in is how the HTTP door spells "a caller who may".

★ **And since `ikigai-store` 0.2.5 the two read tokens together RUN THE LEDGER↔BROWSE JOIN** —
the query the graph decision was for, below root at last. A scoped read takes a SET of graphs:

```
ikigai-gonk client add box --ledger default=read --browse-graph read
```

```sparql
# urn:iki:store:graph-select, graph="urn:iki:ledger:graph:default urn:iki:browse:graph:default"
SELECT DISTINCT ?item ?file ?note WHERE {
  GRAPH <urn:iki:ledger:graph:default> { ?item ledger:about ?file }
  GRAPH <urn:iki:browse:graph:default> { ?a ik:annotates ?file ; oa:bodyValue ?note }
}
```

Three things about it are worth knowing before you write one, and each is a test here
(`a_scoped_token_reads_browse_and_both_tokens_run_the_join`):

- ⚠ **The set is ONE `graph` value, separated by whitespace.** `graph=A&graph=B` is a repeated
  named argument, and the HTTP door REFUSES it: `400 invalid argument `graph`: given twice; an
  argument takes one value, so name it once` (ikigai-web 0.1.63+, ledger #387). Through the
  0.1.62 door the last value won silently, so the repeated spelling asked for one graph and the
  join came back empty with nothing said; that was upstream of this server, and the test that
  pinned it went red when the fix arrived, as it was meant to
  (`the_join_runs_through_the_http_door_under_a_signed_in_grant`).
- **A graph you hold no token for refuses the WHOLE read**, naming every missing
  `urn:cap:store:read:graph:` token — never an answer computed over the half you do hold.
- **The join is UNCACHED, and the ledger's own scoped read is not.** A multi-graph read is
  covered only if every member is, and browse's graph is written by the sharer. So the join is
  a fresh query every time by construction; the ~1000× on the ledger's hot read is untouched.

⚠ **`SELECT DISTINCT`** wherever a triple could be in both graphs: oxigraph's merged default
graph is a bag, so a triple present in two members matches once per member.

Three things make that table true rather than aspirational. `ikigai-gonk grants` mints
per-ledger and per-graph tokens only, so nothing this server writes into a grant names browse
(the family), exec or the whole dataset. `grants.json` is refused at startup if any grant names a whole-dataset store
token **or the exec wildcard `urn:cap:exec:*`** — which `ikigai-repo` declares as an
*offering* ("holds some grant under this prefix") and which as a *grant* means every program
on the machine; the per-tool read spelling `urn:cap:exec:read:git` is what that crate enforces at
dispatch (since ikigai-repo 0.6.0) and what an operator means; `urn:cap:exec:read:*` and
`urn:cap:exec:write:*` are refused the same way. And `urn:kernel:actions` is capability-scoped by
construction, so an anonymous caller asking "what can I do?" is offered no browse row, no
facade, no broad store door and no derivation — `tests/browse.rs` asserts both halves, the
offer and the typed `Denied`, for a caller with per-ledger tokens, for one with a browse
grant and no net grant, and for one with both.

**The socket door is root, and root now reaches further.** An owner-only socket client can
read any file under a configured root and run `git`/`gh` through the facades. That is
authority the same user already has — the socket is `0600` with the peer UID checked, and
whoever holds it can read the dataset's files and run `git` themselves — but it IS a wider
surface than before, and it is reached by mounting this socket, so a host that mounts gonk
mounts all of it.

**Every door shares one kernel.** A kernel owns its cache and its golden threads, and each
transport takes one by value; separate kernels over one store would let a write through one
door leave another serving the read it cached before. So there is one kernel, the hub, and
every door forwards to it under a cache that stores nothing. The HTTP door's kernel adds the
pages in front, and its pages never cache; every ledger read
a page makes is a hub read.

**And that arrangement is itself a resource.** `Source urn:kernel:topology` (core 0.1.78) under
`urn:cap:kernel:inspect` renders the chain a door resolves in, as Turtle, with every space
named: the hub is `urn:iki:gonk:space:hub`, an `ik:Fallback` whose ordered `ik:layers` are the
store, the ledger, the render transform and — when configured — the browse family
(`urn:iki:gonk:space:browse`, browse's own patterns with gonk's cache overlay invisible in front
of it), the facades and the backups. The socket and QUIC doors render **exactly the hub's
graph**: the forwarding space claims the hub's identity rather than one of its own, because it
holds exactly the hub's doors. The HTTP door renders `urn:iki:gonk:space:door:http`, two
layers — `urn:iki:gonk:space:pages`, then the hub — and a name neither binds is the end of the
chain, which the paper's §12.5 reachability check reads as unreachable when it runs over this
graph as a path query. (It used to end in a third, a not-found catch-all rendered as an
`ik:Limit` over the empty family; that existed only because `ikigai-web` once answered an
unbound name with a 500, and it is gone now that the library answers 404.) The one `ik:OpaqueSpace` this server can render is a
`gonk.mount`: a remote whose arrangement lives in another process, which `ikigai-resolve` does
not yet forward. `tests/topology.rs` sources the resource through every door and walks it.

### Tune the hub cache

An operator's report described large read answers crowding small, frequently read answers
out of the hub's in-memory cache. To change its policy or bounds, put dotted keys in the
config home's `config.toml` (or the file passed with `--config`) and restart gonk:

```toml
gonk.cache.policy = "scan-resistant"
gonk.cache.max_entries = 16384
gonk.cache.max_bytes = 536870912
gonk.cache.protected_percent = 80
gonk.cache.partition = { prefix = "urn:feed:", max_bytes = 268435456, max_entries = 8192 }
```

- `policy` takes a name from core's `CACHE_POLICIES`. If a name is unknown, the startup
  error lists the names supported by the installed version.
- `max_entries` and `max_bytes` are positive integers for the whole cache, including
  its partitions. The byte limit counts resident cached payload, not process memory.
- `protected_percent` is optional and applies only to the scan-resistant policy.
  It takes an integer from 1 to 99.
- Repeat `gonk.cache.partition` once per IRI prefix, using one inline table per line.
  Each table needs a distinct, nonempty `prefix` and a positive `max_bytes`. It can also
  set `max_entries`, `policy`, and `protected_percent`. Core uses the longest matching
  prefix. By default a partition gets the same share of entries as bytes (rounded down,
  at least one entry) and inherits the main cache's policy. The partition budgets are
  taken out of the whole cache and must leave both entries and bytes for unmatched IRIs.
  A partition separates answers by IRI prefix, not by their measured size.

Omitted settings use core's defaults. With no cache keys, the hub uses core's default
policy and bounds (LRU, 4,096 entries and 64 MiB as of the pinned ikigai-core version,
`Cargo.toml`). Those numbers are core's and can change with a core release: read the live
values on the Dashboard's **Cache** tab. Invalid settings stop startup and identify the line or lines
to edit. The Dashboard's **Cache** tab, for a signed-in viewer with
`urn:cap:kernel:inspect`, shows the policy in use and both bounds. These settings
change only the hub's in-memory cache, not the store or any persisted data.

### Measure the hub's consulted-prefix shadow

Core can record, for every answer a kernel keeps, the prefix of its resolution chain the answer
was a function of, and count how often a cache key on that prefix would have shared one entry
between two chains (the consulted-prefix shadow, ledger #4984; the design is ikigai-core
`docs/design/consulted-prefix-key.md`). To turn it on in the hub, put this line in the config
home's `config.toml` and restart gonk:

```toml
gonk.kernel.prefix_shadow = true
```

- **What it does.** The hub, the one kernel every door issues into, is built with core's
  `Kernel::with_prefix_shadow(true)`, and gonk prints one line saying so at startup. The door
  kernels store nothing, so they have nothing to count. Off, the default, the hub is built
  exactly as before. Any value but `true` or `false`, or the line given twice, stops startup.
- **It changes no answer.** It is a measurement beside the real cache key: no lookup, store or
  answer changes. `tests/prefix_shadow_4986.rs` pins that the same reads answer the same bytes
  with it on and off.
- **What it costs.** A table of at most 65,536 whole-chain keys, held for the life of the
  process, plus a lock taken each time the hub keeps an answer. When the table is full, a newly
  kept answer is counted in `untracked` and nothing more.
- **How to read it.** `Source urn:iki:gonk:kernel:shadow:prefix` (live, never cached) needs
  `urn:cap:gonk:system:read`, the token of the Dashboard's System tab. Its default face is
  labeled text; `as=application/json` gives the same fields. With the switch off it says so,
  and that is not an error. The fields are core's `PrefixShadowCounts`:
  - `kept`: answers the hub kept and recorded since it was built;
  - `exact`: of those, the ones that needed their whole chain (a miss on the way, a `Meta`, a
    selection);
  - `shared`: kept answers whose prefix key was already recorded under a different whole-chain
    key, the answers a consulted-prefix key would have shared;
  - `consulted_members` and `chain_members`: the members each answer was a function of (`R`)
    and each chain's length, summed;
  - `whole_keys` and `prefix_keys`: the distinct keys of each kind;
  - `untracked`: what did not fit the table.

  It adds shared per kept answer, the mean `R` (`consulted_members / kept`), the mean chain
  length (`chain_members / kept`) and the time since the hub was built. The same counts appear
  as a `prefix shadow` line on `urn:kernel:cache`.

⚠ **Expect `shared` to stay 0 in gonk today.** A share needs one request issued in two
different chains whose consulted prefix agrees. Every door forwards a request to the hub with
the hub's own default chain (`doors::Forward` calls `issue`, `issue_traced`, `issue_body` or
`issue_body_with`), nothing inside the hub injects a corridor, enters a level or confines, and
the leaf key is off. So every kept answer has a chain of one member, the hub's root, and `R`
equals the chain length. A nonzero count would mean a host has begun to issue in scopes.

### Raw store reads

A store read token has the same two meanings a write token has (next section). `ikigai-ledger`
reads under the CALLER's capability: a link's target to keep its mirror true, the aliases graph to
resolve an alias, the participants graph to admit a claimed author. So `--mirror-to`, `--link-in`,
`--alias` and every writing grant carry read tokens for those graphs. Without a rule, a
`--mirror-to acme` closer could read all of acme through `urn:sparql:select`, though a ledger is a
boundary for content (#2829).

**The rule: a raw read of a ledger's graph needs that ledger's read.** At every door, and at every
depth of the door's own kernel:

| graph | a raw read needs |
| --- | --- |
| `urn:iki:ledger:graph:{name}`, and its graveyard | `urn:cap:ledger:read:{name}`, or the graph's own raw grant (`--ledger-graph {name}`, an operator's explicit "raw"). Root reads it |
| `urn:iki:alias:graph` | root. It is deployment-wide: it names every ledger's aliases and item IRIs. No reader needs more, so no token opens it |
| `urn:collab:participants` | root. It is enrollment, written from the owner's socket, and read raw from there too |
| any other graph | the store's token, as before |

A raw read is `urn:iki:store:graph-{select,ask,construct,describe,info}`, `urn:iki:store:graphs`,
`urn:sparql:*`, `urn:plan:eval`, the `urn:script:*` family and the `urn:nl:*` family. What the rule does:

- **It takes the tokens away for the length of the request** (`admit::raw_read_scopes`). So the
  default UNION of `urn:sparql:*` and `urn:iki:store:graphs` leave those graphs out rather than
  fail, and a plan step or a script, which read in sub-requests no door sees, meet the store's own
  refusal. A script a client publishes is checked against what it may read raw, too.
- **Naming such a graph is refused** with a `403` (`Denied` on QUIC and the socket) that says which
  token opens it (`admit::raw_read_refusal`).
- **The ledger is untouched.** Its sub-requests run inside the hub, out of the door's sight, under
  the capability as it arrived, so mirrors, alias resolution and claimed authors keep working.

⚠ Not covered: `urn:iki:store:select` and the other broad doors, which need `urn:cap:store:read`.
No grant may carry that token at a network door, and an owner process that seals itself to it could
read the dataset's files anyway.

### Raw store writes

A ledger grant carries its ledger graph's store WRITE token
(`urn:cap:store:write:graph:urn:iki:ledger:graph:{name}`), and it has to: `ikigai-ledger`
writes every append, comment and close as a `urn:iki:store:graph-update` sub-request under
the CALLER's capability, so without the token the ledger itself fails. That one token was
therefore two authorities — "may use the ledger" and "may write the graph's triples" — and
every door treated it as both. Any ledger writer, the anonymous loopback grant included,
could write any triple into its ledger's graph: an `author` naming someone else's passkey,
which the item page renders as that person (ledger #878, the residual of #864 R4).

**The rule** (Brian's option (b), 2026-10-09): **every door refuses a raw store write to a
ledger graph** unless the caller's capability is root or carries the explicit raw grant for
that graph, `urn:cap:gonk:raw-write:graph:<graph>`. The refusal is a `403` on the HTTP door and
`Denied` on the QUIC door and the socket, and its access line names the stamped principal like
any other (`owner` on the socket). The socket joined on 2026-10-09 (ledger #899): its owner is
root and passes, but an owner process that NARROWED itself to a ledger grant (`cap seal`,
`ikigai mcp --grant` mounted on the socket) carries that grant's store token and nothing
more, and through `ed43af3` it could write its ledger graph raw there. What counts:

- `urn:iki:store:graph-update` whose `graph` is `urn:iki:ledger:graph:{name}` or its
  graveyard `urn:iki:ledger:graph:{name}:deleted` (the prefix compared ignoring case);
- `urn:iki:store:update` and `urn:iki:store:load`, which write the whole dataset: refused
  outright unless the capability is root. At a network door they need the store's broad
  token, which no grant here may carry, so there this changes nothing observable — it keeps
  the rule from being stated wrong. On the socket an owner process COULD seal itself to that
  token, and is refused like any narrowed capability.

**The aliases and participants graphs are held to the same rule** (ledger #2836). An alias grant
carries `urn:iki:alias:graph`'s store write token for the ledger's own alias writes, and as raw
authority it would forge a scheme's owner; the participants graph says who may claim whom. A raw
write to either is refused at a network door, and neither has a grant that writes it raw.

**What is unchanged.** The ledger's own writes — `append`, `comment`, `close`, `link`,
`label`, editing an item — work for the same caller with the same grant, because the ledger
issues its `graph-update`s inside the hub kernel, which this check never sees. Reads
(`urn:iki:store:graph-select`, `graph-ask`, `urn:sparql:*`) are not writes. The BROWSE
graph's write token (`--browse-graph write`, the reviewer grant's shape) is minted only as raw
quad authority, so it is not ambiguous and still writes raw.

**Who can still write a ledger graph raw**

| who | how |
| --- | --- |
| the owner | over the socket (`~/.ikigai/gonk.sock`) at ROOT, the capability a plain `ikigai --connect` carries. Migrations and repairs run here: `ikigai-gonk ledger backfill-keys`, a restore, the gonk Book's socket examples. A process of the owner's that narrowed itself on the socket is held to the rule like a network client (ledger #899) |
| an identity an operator names | `--ledger-graph <ledger>` on `client add` or `passkey invite`, which adds the raw grant for that ledger's graph (not its graveyard — that stays root's, over the socket). On the socket, an owner process sealed to the same tokens (`ikigai-gonk grants --ledger-graph <ledger>`) |

```
ikigai-gonk grants --ledger-graph default     # print the three tokens
ikigai-gonk client add ops --ledger default=write --ledger-graph default
```

**If something now answers `403` or `Denied`** on a raw write it used to make: write through
the ledger's endpoints (`urn:iki:ledger:*`) if the change is one they express; otherwise run
it over the socket at root (not from a sealed session); and only if it must come over a
network door, re-mint that identity's grant with `--ledger-graph <ledger>` (`--force`
rewrites an existing grant, naming what it adds). Nothing in this repository, the bridges (`roborev file`, `kata import`, which append
through the ledger) or the devtools scripts wrote a ledger graph raw over a network door when
this landed.

⚠ **What the socket still allows a narrowed process, stated so nobody believes otherwise.**
The socket runs the raw-write rule and none of the author rules: it names no principal (every
request is `principal=owner`), so "a principal-shaped `author` must be the caller's own" would
refuse the owner's every principal-shaped author. So an owner process sealed to a ledger grant
can still FILE an item whose `author` argument names a passkey — the ledger's own argument on
a new item, the same claim as `author=agent-7`, never a triple on someone else's item. The socket
passes a carried capability through name included, so such a process chooses its `ledger:committer`
too.
`tests/raw_store_write_878.rs` pins it (`the_socket_keeps_no_author_rule`). An agent that
should not be able to claim a person needs its own identity on the QUIC door, where the author
rule runs.

## Remote access, later — what it will take

The HTTP door refuses a non-loopback bind, and that refusal stays until all of these exist:

1. **TLS.** WebAuthn needs a secure context. `http://localhost` is one and `http://` on a LAN
   never is, so a passkey cannot work off loopback without HTTPS.
2. **A real relying-party name.** The RP ID is `localhost` today, and an IP address cannot be
   one. A remote face needs a domain name, and a passkey registered for `localhost` does not
   carry over to it; people re-enrol.
3. **No anonymous grant off loopback.** A non-loopback peer already gets an empty anonymous
   capability, so everything it can do would come from its passkey. That is the property
   that makes a remote bind meaningful. The bind refusal should lift only for a TLS listener,
   so the anonymous-loopback grant can never face a network.
4. **The cookie question revisited.** A remote session should be an `HttpOnly`, `Secure`
   cookie set by the server, which needs a transport that can set response headers.

Until then, other machines use the QUIC door.

## What it refuses

- **A non-loopback HTTP bind.** `--bind 0.0.0.0:1062` stops the server before it opens
  anything, and says to use QUIC.
- **A second holder of the store.** Another gonk, or an `ikigai` with `store = true`, holding
  the dataset stops this one with the path and the mount lines that fix it.
- **The store's broad tokens in any grant.** `urn:cap:store:read` is every graph and
  `urn:cap:store:write` is `DROP ALL`. A `grants.json` naming either stops the server at
  startup, and a connection or session whose grant names one is refused. The store's narrow
  write door refuses the broad key anyway, so such a grant could not write either.
- **The backup family's tokens in any grant** (`urn:cap:gonk:backup`, `urn:cap:gonk:restore`).
  ★ This list and the two below are ONE decision, `quic::grant_refusal`, and every path that
  turns a grant into scopes asks it: startup, every QUIC connection, every passkey request,
  the reviewer grant, and both writers (`client add`, `passkey invite`). Until ledger #864 the
  backup family was checked at startup only, so a `grants.json` edited while gonk ran put
  `urn:cap:gonk:restore` on a QUIC client, which then built a store at a path it chose.
- **A certificate it trusts but has no grant for**, or whose grant is unknown or empty. The
  refusal is logged with the full fingerprint.
- **A QUIC door it was told to open and cannot.** A named QUIC bind with no client
  certificate enrolled, or a certificate enrolled with no `client.crt` trusted, stops the
  server. Neither case generates the server identity first.
- **An unreadable authority file.** A `clients.json` (certificates or passkeys) or
  `grants.json` that exists and does not parse stops the server rather than serving under a
  guess.
- **A passkey ceremony that is not exactly right**: the wrong origin (an IP address instead of
  `localhost`), a reused or expired challenge, a used or expired invite, a key that is not
  P-256, an assertion without user verification, or a signature counter that went backwards.
- **A full session table.** Past `gonk.http.sessions.max` (1024 by default) a sign-in first
  ends sessions nobody has used for 15 minutes; if that does not make room, it is refused and
  no session ends. A person's sign-in past `gonk.http.sessions.per_person` (8 by default) ends
  that person's own least recently used session. Challenges are not held, so they have no
  bound.
- **A `gonk.*` config key it does not read**, and a socket path too long to bind.
- **A browse root that is not there, is named twice, or is named something that reads as
  another family** (`pr`, `style`, or a name containing `:`, `/`, `{`, `}`). A missing
  directory looks exactly like an unconfigured root once the server is up — a resolution
  miss — so it is refused while there is still somewhere to print the reason.
- **A grant naming `urn:cap:exec:*`, `urn:cap:exec:read:*` or `urn:cap:exec:write:*`**, exec
  wildcards, which as a grant are every program (or every reading or writing program) on this
  machine. Name the tools: `urn:cap:exec:read:git`, `urn:cap:exec:read:gh`.
- **A grant naming `urn:cap:exec:git` or `urn:cap:exec:gh`**, the spellings ikigai-repo 0.6.0
  retired (the exec split, ledger #3820); they grant nothing there. The refusal names the read
  spelling that replaced each. gonk rewrites them at startup (below), so one met here was
  written after the switch.
- **A grant naming `urn:cap:net:*`**, the offering wildcard `ikigai-browse` declares on every
  derivation, which as a grant is every host this kernel could dial. Name the host:
  `urn:cap:net:localhost`. Both wildcards are checked at startup and again per connection,
  because the file is re-read per connection — and by `client add` as well as `passkey
  invite` (until ledger #805 a certificate enrolment checked only the broad store tokens).
- **A net grant for a host the mount does not dial.** The mount refuses it by name before it
  dials (see [Explaining what it browses](#explaining-what-it-browses)).
- **A `client add` it would have to undo.** Every refusal — the name, an import over an
  existing bundle, a refused token, a rewrite of an existing grant without `--force`, a
  certificate already enrolled under another grant — runs before a key pair is minted or a
  bundle written, so a refused command leaves nothing behind.
- **A `gonk.mount` line that is not `prefer urn:llm:=<target>`**: another mode, another
  prefix, a `quic://` target with no certificate directory (or one that is not there), a
  socket target WITH one, or two lines claiming the same prefix.
- **A `gonk.explain.*.provider` outside `urn:llm:`**, which nothing in this process could
  resolve, or a `max_tokens` that is not a positive number — a ceiling is the only bound on
  what one derivation costs, so a typo in it must stop the server rather than fall back.

## Backup and restore

**gonk holds the only writer lock, so gonk is the only thing that can export the dataset.**
RocksDB permits one writer per directory; a second process cannot open `~/.ikigai/store` to
dump it, and `cp -r` of a live directory is a torn snapshot — SST files and the write-ahead
log mutate under the copy, and the result may not open, or may open and be quietly short.
Backup is therefore a face this server offers, not an ops script someone runs beside it.

```
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:backup'           # take one now
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:backup:status'    # when the last good one was
```

⚠ **`--connect` is part of the command, not decoration.** The backup family is bound behind
the owner-only socket and is not one of the prefixes a `mount` line in the config home claims
(`urn:iki:store:` and `urn:iki:ledger:` are), so a bare `ikigai -c 'source
urn:iki:gonk:backup'` does not reach this server. By default a backup is taken **every 24
hours**, compressed, and the **last five** are kept in `~/.ikigai/backups`.

**The scheduled backup holds a time-budget grant** (ledger #979). Since `ikigai-store` 0.2.8
every SPARQL evaluation runs within a budget, and a scoped caller with no
`urn:cap:store:budget:<ms>` grant gets the store's 5 s base. The timer fires under
`backup::JOB_SCOPES` — the backup and whole-dataset read tokens, not root — and the
whole-dataset query takes longer than that: a backup of the live dataset (361,607 quads,
RocksDB) measured 15 s on a quiet machine and 27 s beside other work, and every run without
the grant was refused at 5.0 s. So the list carries `urn:cap:store:budget:120000`, the store's
ceiling. A backup over the socket runs as the owner (root), which gets the ceiling anyway. To
measure it again: `cargo run --release --example backup-cost -- <archive> <scratch-dir>`.

**And both answer grants** (ledger #993). Since `ikigai-store` 0.2.9 a scoped caller's answer is
bounded at 100,000 rows and 16 MiB, and the backup's answer is every quad in the dataset: the
2026-10-09 archive's is 361,607 rows and about 116 MiB of SPARQL JSON. Under the time grant alone
that backup was refused on bytes after 13.9–23.4 s (the `ORDER BY` sorts everything before the first
row is written), so the list also carries `urn:cap:store:answer:10000000` and
`urn:cap:store:answer:bytes:1073741824`, the store's ceilings, for the time grant's reason. A row
grant raises rows and nothing else, so the job needs both. At the single-file ceilings the
backup now retries as per-graph pieces, described below.

**A backup holds the scripts too** (ledger #1175). They are not in the dataset: they are plain
files in `~/.ikigai/scripts` (`gonk.script.dir`, ledger #939). So every backup writes two archives
under one stamp, `gonk-store-<stamp>.nq.gz` and `gonk-scripts-<stamp>.json.gz` (every file of the
scripts layout, `<name>/head.json`, `<name>/versions/<sha256>.json` and `<name>/runs/<id>.json`, as
one JSON document, paths sorted so an unchanged directory gives identical bytes), and ONE sidecar
recording both (`scripts_archive`, `scripts_names`, `scripts_files` and the digests). The status
names it, `urn:iki:gonk:backup:archive:{name}` reads either archive out, and the rotation prunes
them together. A directory that cannot be read fails the backup before anything is written. A
backup taken before this holds the dataset alone, and the status says so.

**A download is read from the file, not held whole** (ledger #2730). `urn:iki:gonk:backup:archive:{name}`
answers a body over the archive file, read 64 KiB at a time, so a download's memory does not
grow with the archive. The body is seekable, and its strong validator is the archive's content id
(`b3:…`, core's identity rule), which the sidecar records beside the SHA-256 (`archive_content_id`,
`scripts_archive_content_id`). An archive taken before that is hashed from the file the first time
it is asked for. A door that serves byte ranges, such as ikigai-web's, can therefore resume an
interrupted download with `Range` and `If-Range`. Who may download is unchanged: the endpoint still
requires `urn:cap:gonk:backup`, and gonk's HTTP door grants it to no one. An archive changed or
removed while it is being read ends the read with `Conflict`, never with a short or mixed body.

### Per-graph backups past 1 GiB

The single-file format is limited to 1 GiB of expanded N-Quads and 10 million quads.
When a scheduled or owner backup reaches those full answer ceilings (or its time ceiling),
`urn:iki:gonk:backup` automatically retries using **bounded per-graph pieces**. Call the
piecewise path directly to avoid first attempting the single-file export:

```sh
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:backup:chunks'
# Prints: backup gonk-chunks-2026-11-14T200109Z-123
ikigai --connect ~/.ikigai/gonk.sock -c \
  'sink urn:iki:gonk:restore:chunks content=gonk-chunks-2026-11-14T200109Z-123 into=/tmp/restored'
```

This is a full snapshot split by graph and bounded windows, rather than a change log.
It needs no previous backup and captures deletions naturally. One store iterator holds one
consistent snapshot while serialization groups each bounded window by graph. Every gzip
piece belongs to one graph, is at most **64 MiB of N-Quads and 100,000 quads**, and may be
smaller to honor the caller's answer grants. A large graph spans as many pieces as it needs;
the combined window, rather than every graph separately, is bounded in memory. The caller's
time grant applies to each window, including serialization and compression. A single quad
larger than the window is refused. The legacy path still refuses smaller caller limits;
automatic fallback requires both full answer grants.

A snapshot is a private `gonk-chunks-<timestamp>-<milliseconds>/` directory under
`gonk.backup.dir`, containing `manifest.json`, numbered `00000000.nq.gz` pieces, and
`scripts.json.gz` when scripts are configured. The `gonk-chunks/1` manifest records each
piece's expanded size, compressed SHA-256 and graph count, and the complete graph counts.
Files are synced before the completed directory is renamed into place. Failed exports remove
their temporary directories. The configured `gonk.backup.keep` retains that many chunked
snapshots independently of the single-file rotation. Status and startup scheduling recognize
the newest completed snapshot in either format. Copy the **whole directory**, including its
manifest, off the host; these pieces are not individual independently restorable stores.
To restore a copied snapshot, place its directory under the destination server's backup directory.
The single-file archive download endpoint continues to serve single-file archives.

Restore expands and verifies one piece at a time, independently parses its graph counts,
loads its quads into a fresh staged store, and finally compares the restored graph set and
per-graph counts with the manifest. Blank-node labels are preserved across all pieces;
renaming them independently would corrupt shared nodes. Missing pieces, digest/length/count
mismatches, invalid gzip and repeated quads across pieces all prevent publication, leave the
target absent or empty, and permit a retry. Metadata is bounded to 16 MiB and 100,000 pieces;
there is no 1 GiB bound on the complete snapshot. Store-loader working memory is configured
at 128 MB across two threads, in addition to the bounded piece and the store's own caches.
The optional scripts archive's digest is checked during the store drill. Restore and verify
scripts separately with `urn:iki:gonk:restore:scripts`, piping that snapshot's `scripts.json.gz`
from the local filesystem; the existing scripts size limits still apply.

The reproducible large-store drill is:

```sh
cargo build --release --example backup-memory
target/release/examples/backup-memory seed ./target/drill/source 10000000
target/release/examples/backup-memory chunks ./target/drill/source ./target/drill/backups
# Substitute the snapshot name printed above:
target/release/examples/backup-memory restore-chunks ./target/drill/backups <name> ./target/drill/restored
target/release/examples/backup-memory compare ./target/drill/source ./target/drill/restored
```

### A tenant's own graph export

A tenant reads its ledger through the store's scoped doors, and every answer there is refused
past **100,000 quads or 16 MiB**, which a busy ledger is already past. `urn:iki:store:dump`
streams, but it reads every graph and needs the broad `urn:cap:store:read`, which no tenant
holds. `urn:iki:gonk:export:graph` streams one named graph whole, under the tenant's own grant
(ledger #3649):

```sh
ikigai -c 'source urn:iki:gonk:export:graph graph=urn:iki:ledger:graph:acme' > acme.nq
```

The caller needs the read token for exactly that graph (`urn:cap:store:read:graph:<graph>`),
which a ledger's `Read`, `Audit`, `Worker`, `Write`, `Delete` and `Purge` grants all hold, at
every door. The export is read from one snapshot as N-Quads, 64 KiB at a time, and cut into
windows of at most 100,000 quads and 16 MiB (further bounded by the caller's answer grants).
Each window must be produced within the caller's time budget. **The streamed total has no
ceiling beyond those per-window bounds**: a 5,000,000-quad ledger is about 928 MiB. A window
past a bound, or a read error, ends the stream with an error, so a failed export is never
mistaken for a complete one. At most two exports read at once; a third is refused `RetryAfter`.

Reading an export back is the operator's restore path, not the tenant's. No tenant grant holds
a raw write of a ledger graph, and `urn:iki:store:load` is bounded per call, so an operator
loads a large export in pieces.

### The format is N-Quads, and the easy mistake is Turtle

**CONSTRUCT returns triples.** This dataset is partitioned by named graph — one per named
ledger, its graveyard beside it, and browse's own (`urn:iki:browse:graph:default`,
`src/browse.rs`'s `Graph`) — and that partition is what every per-graph capability is written
against. A backup serialized as Turtle or N-Triples collapses every graph into one: the quad
count still matches, every triple round-trips, and the restored dataset has every tenant's
statements in the default graph with the tenancy boundary gone — which is also, exactly, the
shape a browse-graph migration has to avoid producing.

So an archive is N-Quads, gzipped, and every comparison this server makes about one is
**per graph**. The dump reads every quad of every graph from one snapshot of the store and
writes it with oxigraph's own N-Quads serializer — never string surgery, which matters because
ledger bodies contain newlines, quotation marks and trailing periods, and those are exactly the
rows a hand-rolled writer corrupts.

★ **The dump is streamed** (ledger #1699). It used to be `urn:iki:store:select` with
`ORDER BY`, so the store sorted the whole dataset and answered it as SPARQL JSON, and the backup
held the N-Quads parsed out of that plus a copy of them for `urn:compress:gzip`: about 517 MB
of peak memory for 375,000 quads, 1.8 GB for 1.5 million, and at 3 million the sorted query ran
past the store's 120 s ceiling, so no backup could be taken at all. Now each quad goes straight
into a gzip encoder and what is held is the archive: 129 MB, 233 MB and 276 MB for the same three
stores, in 2.8 s, 11–13 s and 20 s (`examples/backup-memory.rs`, synthetic RocksDB stores, release
build, 2026-10-16). The encoder writes the level and the pinned header `urn:compress:gzip`
writes, and a test pins that an archive is byte for byte what `urn:compress:gzip` gives for its
N-Quads, so two backups of unchanged data are still byte-identical and "has anything changed" is
still a digest comparison. The order is the store's own (a function of the contents on RocksDB),
not the sorted one, so the first backup after this change differs from the one before it even
over unchanged data. The store's time and answer bounds still apply, read from the caller's
grants as the store reads them; the byte bound now counts the N-Quads, not SPARQL JSON.

### Rehearsing the restore (`gonk.backup.rehearse`, opt-in)

A backup that has never been restored is a hope. With one key, the scheduled job restores the
archive it has just written, by name, into a fresh private directory, runs the restore's own
verification, checks the result against what the backup recorded, writes the result into the
backup's record and removes the directory (ledger #4837). It is **off by default**:

```toml
gonk.backup.rehearse = "every"          # every scheduled backup
# gonk.backup.rehearse = "every 7"      # every 7th scheduled backup
# gonk.backup.rehearse = "once per 7d"  # at most once a week (a duration like 24h or 7d)
# gonk.backup.rehearse = "off"          # the default: nothing is rehearsed
```

"Every 7th" and "once per" are counted in a small file of their own,
`<backup dir>/.rehearsal-state.json` (mode 0600, written atomically), which pruning never
removes: when the last rehearsal ran, its result, and how many scheduled backups were taken
since. So the cadence holds however few archives the rotation keeps (with the defaults, keep 5
and daily, `every 7` rehearses every 7th backup). The first scheduled backup after the key is
turned on is rehearsed, then each 7th after the last one rehearsed, or the first one a period
after it. **After a failed or not-run rehearsal, the next scheduled backup is rehearsed
whatever the cadence says**, and so is the next one when the file is missing or unreadable.
A config without the key behaves as before. **Turning the key on never rehearses an archive
taken before**, only the ones the schedule writes from then on. A key set with no backup
scheduled (`gonk.backup.every = "off"` or `--no-backup`) stops the start with a sentence
saying so, since it could never act. **Turning the key off** (removing it, or setting it to
`"off"`) stops rehearsals and drops the standing failure kept in the state file, whose archive
may since have been pruned: it asks for no attention, and the status says it as history
(`rehearsal is off (gonk.backup.rehearse is unset or "off"); the last one failed <when>:
<archive> did not restore: <what failed>`). It does not drop the newest archive's own failed
record: that is a fact about the backup an operator would restore from, so the System tab keeps
"Needs attention" for it, saying that the newest backup failed its restore rehearsal, that
rehearsal is now off so no later backup will be checked, and to take a new backup or set the
key again; a newer backup replaces it. The state file is kept, so turning the key back on
rehearses the next scheduled backup.

What it does, in order: the archive's bytes against the SHA-256 its sidecar recorded; the
restore's own input check; the gzip decompressed directly (bounded as the restore bounds it,
not through `urn:compress:gzip`) and its quads counted per graph; a new store built under
`<backup dir>/.rehearsal` through the restore's own staging, load and verification; those
counts against the ones the sidecar recorded when the backup was taken; and the scripts
archive through the scripts restore's verifier. A chunked snapshot goes through `urn:iki:gonk:restore:chunks`'s own restore
(every piece digest and count), and its scripts archive the same way.

- **Only in the scheduled job, never from a request.** It runs in the backup timer's thread,
  after the tick that took the backup. No resource starts one. A backup taken by hand is never
  rehearsed. When a backup outlives the job's 60-second deadline (the job's call returns while
  the backup goes on in its own thread), the rehearsal waits for it and rehearses the archive
  when it publishes. A panic inside a rehearsal is recorded as a failure, and the schedule goes
  on. Each outcome is one line on stderr, and so is a record that could not be written. It never touches the live store,
  refuses a directory that is not its own and new (a symbolic link at `.rehearsal`, or a backup
  directory inside the live store or scripts directory, is recorded as not run), and removes
  the directory whether it passes or fails. A directory left by a crash is removed at the next
  start.
- **No overlap.** The backup and its rehearsal run one after the other in the timer's thread.
  A rehearsal still running when the next backup is due delays that backup until it finishes;
  the backup then fires at once. The rehearsal's time is taken out of the wait, so the
  cadence does not drift. The rotation lock is held throughout, so a backup taken by hand over
  the socket waits to publish, and the archive cannot be pruned mid-rehearsal.
- **Room.** Before it starts, a rehearsal asks for 16 times the archive's N-Quads bytes free
  on the backup volume (plus the scripts). With less, or if the disk fills during it, it is
  recorded as **not run** with the reason, and the backup stands: the job's answer is the
  backup's. On a platform with no `statvfs` (Windows), free space cannot be read, so every
  rehearsal there is recorded **not run** ("the free space on the backup volume could not be
  read").

**What it costs**, measured on 2026-12-22 with a release build, three runs per size, the median
shown. Machine: an 11th Gen Intel Core i7-11800H (8 cores, 16 threads, 2.3 GHz), 62 GB of
memory, a Samsung 980 PRO 1 TB NVMe SSD (ext4 on LVM), Linux. The command, from the test's own
doc comment:

```sh
REHEARSAL_QUADS=300000 REHEARSAL_RUNS=3 cargo test --release --lib \
  a_rehearsal_measures_its_cost -- --ignored --nocapture
```

| Quads | N-Quads | Archive | Time (median; runs) | Disk while it runs | The rehearsal's own peak memory (median; runs) |
|---|---|---|---|---|---|
| 30,000 | 2.3 MB | 0.18 MB | 1.37 s (1.37, 1.37, 1.39) | 32.9 MB (14.3 × the N-Quads) | 79 MB (79, 83, 19) |
| 300,000 | 23.6 MB | 1.8 MB | 13.1 s (13.1, 12.9, 13.2) | 327 MB (13.9 × the N-Quads) | 483 MB (710, 386, 483) |

Memory is the rehearsal's own: the test resets the process's peak resident set
(`/proc/self/clear_refs`) just before each run and reports the peak less the resident set at
that moment, so the source dataset the test holds is not counted. The first run is the
highest; later runs reuse memory the allocator kept from the one before, so plan on the first
run's figure (about 30 times the N-Quads bytes at 300,000 quads). Disk is the restored store,
oxigraph's indexes on RocksDB before compaction, about 14 times the N-Quads bytes (the
sidecar's `nquads_bytes`), all removed when the rehearsal ends. A rehearsal holds the archive,
its decompressed N-Quads and the loader's batch, as a restore by name does. For a store of the
live dataset's 2026-10 size (361,607 quads, about 80 MB of N-Quads, 3.4 times the
300,000-quad row's), expect about 1.1 GB of free disk for the duration; if time and memory
scale with the N-Quads as they did between the two rows (not measured at that size), about
45 s and 2.4 GB.

**What the status says.** `urn:iki:gonk:backup:status` says it for the newest archive, and for
each archive in the rotation:

```
    rehearsal      passed 2026-12-16T13:00:00Z: gonk-store-2026-12-16T120000Z.nq.gz restored into a fresh directory and verified in 4s (2 quads in 2 graph(s) match what the backup recorded); the directory was removed
  rotation  1 archive(s)
          60  gonk-store-2026-12-16T120000Z.nq.gz — rehearsal passed 2026-12-16T13:00:00Z
```

A failed rehearsal reads `⚠ rehearsal    FAILED <when>: <archive> did not restore: <what
kind of failure>. <the detail>. Do not count on this archive. The next scheduled backup is
rehearsed whatever the cadence says, and the System tab shows this failure until a rehearsal
passes. A backup taken by hand is never rehearsed: to check one sooner, take it (Source
urn:iki:gonk:backup) and restore it by name (urn:iki:gonk:restore) into a directory of your
own`. Until a later rehearsal passes, the status also says `⚠ rehearsal failing until one
passes: <that sentence>`, even once the failed archive is pruned (JSON: `rehearsal_failing`,
with its `archive` and `record`). One not run says why and that the backup was kept. An archive
never rehearsed (the key off, the cadence skipped it, taken by hand, or a sidecar from an older
release) says `never rehearsed`, and is not a failure. The JSON face carries the record: the
sidecar's new `rehearsal` key under `newest` (`result` `passed`, `failed` or `not run`;
`class`, unless it passed; `at`, `at_ms`, `took_ms`, `sentence`), and `rehearsal` on each
`rotation` entry (null when never rehearsed). A chunked snapshot's record is `rehearsal.json`
beside its manifest, which is never rewritten.

The System tab's backup lines show a **Rehearsal** row in words, and **Needs attention** from
a failed rehearsal (while the key is on) until a later rehearsal passes, said after a failing
or late backup schedule when both hold: a newer backup taken by hand, one the
cadence skipped, or a not-run rehearsal does not clear it. `urn:iki:gonk:system:store`
(`backup.rehearsal` for the newest archive, `backup.rehearsal_failing` for an unpassed failure)
carries only the result, the times and the kind of failure in words (`cause`, for example "the
restored dataset did not match the archive"), never the sentence: a failure's detail can name a
graph the reader of that page may not read, and the backup host's paths. The detail is in
`urn:iki:gonk:backup:status`, over the owner's socket.

### A merge is not a restore

Loading an archive into a store that already holds quads is a **union**: it resurrects
everything either side deleted and can never reproduce the backed-up state. So a restore
builds a **new** store directory, and refuses a target that is not empty — or that is the
live store, by name.

Restore an archive in this host's backup directory **by name** (from the release after
`ledger-v0.27.2`; an older gonk has no `archive=`):

```
ikigai --connect ~/.ikigai/gonk.sock -c \
  'sink urn:iki:gonk:restore archive=gonk-store-2026-09-16T172813Z.nq.gz into=/tmp/restored'
```

gonk reads the archive in process, through `urn:iki:gonk:backup:archive:{name}` under your
capability, and the name is checked as that resource checks it. Give exactly one of `archive`
and `content`.

⚠ **The by-name form needs `urn:cap:gonk:backup` as well as `urn:cap:gonk:restore`, and only
the by-name form.** The piped form needs `urn:cap:gonk:restore` alone, as before. The restore's
contract declares only `urn:cap:gonk:restore`, so the manifold offers the restore to a holder of
that grant alone, who is then denied `archive=`. It will be declared on the `archive` argument
once ikigai-core's per-argument capabilities (`ArgSpec::requires`, ikigai-core 0.5.11) are
released; gonk pins 0.5.8, which has none.

**The pipe is for an archive that is NOT in this host's backup directory**, and it carries at
most **67108864 bytes** (64 MiB) of archive: the archive travels as one collected answer, and a
collected answer crosses a connection in one wire frame (`ikigai_wire::MAX_FRAME`). Past that the
source is refused ("past the 67108864-byte frame a collected answer travels in"). The backup's
answer, its status and `urn:iki:gonk:system:store` say so for an archive past it, with the
by-name command (ledger #4832; `tests/restore_by_name_4832.rs`).

```
ikigai --connect ~/.ikigai/gonk.sock -c \
  'source <an archive under 64 MiB> | sink urn:iki:gonk:restore into=/tmp/restored'
```

That leaves a complete dataset beside the live one and tells you the graph set and the
per-graph counts it verified. Adopting it is an operator's act, with the server stopped:
swap the directories and start gonk. The destructive step is visible, manual, and happens
when nothing is writing.

`urn:iki:gonk:restore` is also the **verifier**: it compares the restored dataset's graph set
and per-graph counts against the archive it was built from and fails if they differ. A backup
you have not restored is not a backup, so `tests/backup.rs` restores one on every run.

**The byte budget's ceiling is the restore bound: 1 GiB.** A restore has `urn:decompress:gzip`
expand the whole archive into the run, and a run buffers under the kernel's byte budget. gonk
builds the hub and every door kernel with a base of 64 MiB (ikigai-core's default, what a caller
gets with no grant) and a ceiling of **1 GiB** (`STREAM_MEMORY_CEILING`), which is what root gets
and the most a grant `urn:cap:stream:memory:<bytes>` can raise a caller to. The ceiling is the
restore bound, `RESTORE_MAX_BYTES`, and a compile-time assert in `src/backup.rs` keeps it at
least that, so every archive a backup can write fits its own restore. Before (ledger #3715) the
ceiling was core's 64 MiB, and a backup past 64 MiB of N-Quads was refused by its restore ("over
budget ... at least 67125248 needed"); `tests/backup.rs` restores a gzip archive past 64 MiB on
every run.

The scripts archive has its own restore and verifier, `urn:iki:gonk:restore:scripts`, under the
same `urn:cap:gonk:restore`:

```
ikigai --connect ~/.ikigai/gonk.sock -c \
  'sink urn:iki:gonk:restore:scripts archive=gonk-scripts-2026-10-10T120000Z.json.gz into=/tmp/restored-scripts'
```

(By name from the release after `ledger-v0.27.2`, with `urn:cap:gonk:backup` as well; the piped form, `source <archive> | sink urn:iki:gonk:restore:scripts
into=…`, carries at most 67108864 bytes, as above.)

It checks every path against the layout before it writes anything (a `..`, an absolute path or
a file that is no script's is refused), writes the files into a NEW directory (never the live
one, never one that holds something), and then reads every one back through `ikigai-script`'s own
`DirBackend`: each head, every version it or its history names, every version file against the
digest it is named by, every run. An edited version, or a head naming a version the archive does
not hold, does not verify. `tests/script_backup_1175.rs` restores one on every run and runs a
script from the copy.

### The two most dangerous grants in the system

A backup reads **every** graph, which is precisely the authority the per-graph boundary
exists to avoid handing out; a restore builds a store from bytes the caller supplies. Both
live behind the **owner-only socket**, whose caller can read the dataset's files anyway —
its own door, not a flag on the public one:

| token | what it is | who can hold it |
| --- | --- | --- |
| `urn:cap:gonk:backup` | take a backup, read the status, read an archive | the socket door's root capability, and nothing else |
| `urn:cap:gonk:restore` | build a store from an archive, or a scripts directory from a scripts archive | the same |
| `urn:cap:store:read` | every graph (declared by `urn:iki:gonk:backup`, because it really reads them) | the same |

`gonk/grants.json` is **refused at startup, and on every use,** if it names any of them, exactly as it is for
the store's broad tokens and the offering wildcards: a grant a reader could mistake for a
narrowing must not be silently the opposite. `tests/doors.rs` drives the real HTTP door and
asserts a `403` on every one of these, alongside `urn:iki:store:info` — the posture that had
to survive this feature.

### The schedule, and why it is not `urn:time:schedule`

The job runs in an `ikigai-time` `JobRegistry` inside this process. **The control plane is
deliberately not bound**: `urn:time:schedule` fires an arbitrary target under the registry's
own capability, so binding it behind three doors would be a way to have this server issue any
request as itself. The target set is fixed at startup by `main`; the registry fires under
exactly `urn:cap:gonk:backup` and `urn:cap:store:read`, so a scheduled backup can read every
graph and write the rotation, and cannot write a single quad.

It lives here rather than on the host daemon's scheduler for one reason: **a backup job must
not be able to outlive the thing it protects.** An external scheduler's failure mode is "gonk
is healthy, data is changing, backups stopped, nobody knows". If gonk schedules its own
backup, "gonk is down" also means "nothing is being written", and a missed backup is harmless.

Two things make the schedule trustworthy rather than merely present:

- **A recurring timer's first tick is one whole interval away.** A daily job on a
  `KeepAlive` daemon restarted more often than daily never reaches it — silently, with a
  schedule that looks correct in every readout — and even one restart puts the next backup
  off by up to a day. So the timer is phased to the ROTATION, not the process: startup reads
  the newest sidecar and the first run is due one cadence after that archive was taken, a
  minute out at the soonest (at once, in effect, when there is none or it is already
  overdue). A restart costs a backup nothing.
- **`urn:iki:gonk:backup:status` answers from both sides.** A scheduled job that *hangs*
  reads stale forever and never reads failing, and gonk is not heartbeat-watched. The status
  reports the newest archive actually on disk with its per-graph counts and digests, the
  whole rotation, and the timer's own health — runs, time since the last run, time since the
  last **success**, failures in a row, and when the **next run** is due. A next run that is
  past due says OVERDUE, which is a wedged timer; a job that fires and fails shows as
  "failures in a row". `as=application/json` gives
  the same thing to a machine.

### Lapsed leases, recorded on a timer

A worker that stops renewing leaves its claim behind: the lease runs out, the item stays held,
and until someone sent `sink urn:iki:ledger:{ledger}:lapse` its history said nothing about it
(ledger #3790). One config line has this server send it for every ledger in the store, on the
same timer machinery as the backup:

```toml
gonk.ledger.lapse.every = "5m"
```

- **It records and never releases.** Each sweep writes one `ledger:LapseEvent` per lapsed lease
  not recorded yet, and a lapse already recorded is left alone, so a sweep every minute still
  records each lapse once. No claim is released, reaped or relabeled: the holder can still
  renew, and another worker can still take it over.
- **Off unless the line is there.** With no line nothing is scheduled and gonk behaves as before.
  A duration this server cannot parse, zero, or one under a second stops it at start, naming the
  line. The first sweep runs one cadence after start, a minute out at the latest.
- **Its own narrow authority.** Each ledger's sweep is sent under exactly what that Sink requires:
  `urn:cap:ledger:close:{ledger}` and the read and write grants of the ledger's graph at the
  store, as the principal `urn:iki:gonk:recorder:lapse`. That principal is the committer on
  every lapse event it records, so the history says this server noticed it, not a person.
- **What it did:** `ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:lapse:status'`
  (it needs `urn:cap:gonk:system:read`) says when the next sweep is due and, per ledger, when it
  was last swept, how many lapses it recorded and how many were already recorded, or why it
  failed. A ledger whose sweep fails is logged in words, and the other ledgers and the next run
  go on. The log names ledgers, item numbers and counts, never a title.
- **Cheap when there is nothing to do:** over 5 ledgers of 800 items each (400 on running leases,
  10 lapses already recorded), a sweep that recorded nothing took a median of 33 ms (22.7 to
  39.2 ms over 10 runs, release build, RocksDB). To measure it again:
  `cargo run --release --example lapse-cost -- <scratch-dir> [ledgers] [items-per-ledger] [runs]`.

## Configuration

Flags override config wholesale; there is no environment-variable channel. The config home
is `~/.config/ikigai` (or `$XDG_CONFIG_HOME/ikigai`). ⚠ A comment goes on a line of its own: the
`key = "value"` grammar every ikigai process reads has no trailing comment, so one after a
value becomes part of the value.

```toml
# ~/.config/ikigai/config.toml
# or gonk.port = 1062, which always means loopback
gonk.bind = "127.0.0.1:1062"
gonk.socket = "~/.ikigai/gonk.sock"
# gonk.quic.bind = "0.0.0.0:1062"     # unset: QUIC opens on UDP at the HTTP port once a certificate is enrolled;
                                      # set: QUIC must open, or gonk refuses to start
# repeatable
gonk.http.ledger = "default"
# repeatable; unset, no browse family
gonk.browse.root = "core=~/git-personal/ikigai-core"
# repeatable; the GitHub repository a root's "On GitHub" links name when its origin does not
# gonk.browse.github = "core=ikigai-rs/ikigai-core"
# repeatable, first match wins; which row a holder counts in on the Dashboard's Agents tab
# gonk.holder.alias = "lawnboy -> lawnboy-claude before 2026-10-21"
# gonk.holder.alias = "lawnboy -> lawnboy-codex"
gonk.mount = "prefer urn:llm:=quic://127.0.0.1:4433 ~/.config/ikigai/gonk/quic/peers/plasma"
# repeatable, one line per prefix; any prefix but gonk's own (see "Mounting a peer under any prefix")
# gonk.mount = "prefer urn:dashboard:=~/.ikigai/dashboard.sock"
# gonk.explain.file.provider = "urn:llm:coder:ask"     # the tiers, and the per-call ceilings
# gonk.explain.file.max_tokens = 400                   # file 400, dir 600, review 800, pr 600
# gonk.explain.dir.provider = "urn:llm:ask"            # .dir / .review / .pr take the same pair
# gonk.explain.max_prompt_bytes = 16384
# the cadence; "off" (or --no-backup) takes none
gonk.backup.every = "24h"
# gonk.backup.keep = 5                # how many archives the rotation keeps
# gonk.backup.dir = "~/.ikigai/backups"
# gonk.ledger.lapse.every = "5m"      # record lapsed leases in every ledger on a timer; never
                                      # releases one (no line: no sweep, as before)
# gonk.script.dir = "~/.ikigai/scripts"   # where published scripts and their runs live
# gonk.script.anonymous_runs_per_minute = 30  # anonymous runs, all together (0 for none)
# gonk.nl.ask = "urn:llm:coder:ask"   # the model door urn:nl:sparql drafts through (default urn:llm:ask)
# gonk.review.space = "reviews"       # bind the git-event review QUEUE; arms nothing
# gonk.review.grant = "reviewer"      # the grant a pass runs under; naming it arms nothing
# gonk.review.arm = true              # ⚠ and the word that arms it; needs the grant above
# gonk.review.root = "~/.ikigai/spaces"
# gonk.queue.serious = "critical,major" # the severities the Queue page asks a human about
# gonk.review.judge = "urn:llm:coder-next:ask"  # the judge; the Queue orders by its verdict
# gonk.log.access = false             # no door lines in the log segment (ON by default)
# gonk.store.text_index = false       # no word index for ledger search (ON by default; see below)
# gonk.kernel.prefix_shadow = true    # count what a consulted-prefix cache key would share (OFF
                                      # by default; changes no answer; "Measure the hub's ...")
# gonk.http.anonymous_sparql_budget_ms = 1000  # an anonymous caller's SPARQL time budget, 1..5000
# gonk.http.session_max_hours = 12   # a passkey session ends this long after its sign-in, 1..720;
                                      # its write lapses after 12 h whatever this says, reads go on
# gonk.http.session_idle_minutes = 60   # a passkey session with no request for this long ends,
                                      # 1..(60 × session_max_hours)
# gonk.http.sessions.max = 1024     # the most passkey sessions held at once, 1..16384
# gonk.http.sessions.per_person = 8 # the most one person holds over all their passkeys,
                                      # 1..sessions.max; a sign-in past it ends their least
                                      # recently used session
# gonk.toolbox.dist = "~/.local/share/ikigai-toolbox/dist"  # the RDF Toolbox's build; unset, no /toolbox
# gonk.http.public_origin = "https://box.tail1.ts.net"  # a TLS proxy's origin (`tailscale serve`),
# gonk.http.public_bind = "127.0.0.1:1063"              # and the loopback port it forwards to: both or neither
```

The store's evaluation slots can be tuned in `config.toml`. These are example
values, not defaults. Restart gonk to apply them.

```toml
gonk.store.max_overdue = 8
gonk.store.reserve = 2
gonk.store.caller_share = 4
```

- `gonk.store.max_overdue` caps reads in flight and, separately, updates running.
  Raising it allows more work in parallel, but lets more evaluations that have
  timed out and cannot yet be canceled keep using CPU or holding writer threads.
  The default is a quarter of the parallelism available to gonk, rounded down,
  with a minimum of 2. An explicit cap must be at least 1.
- `gonk.store.reserve` protects slots for root and callers with
  `urn:cap:store:reserve`, such as the backup job. Raising it leaves less room
  for other callers. It defaults to 1 where the cap allows it. Set it to 0 for
  no reserve, or up to `max_overdue - 1` to leave at least one slot for callers.
- `gonk.store.caller_share` limits what one principal can hold from the
  non-reserved slots. All requests without a principal count as one caller.
  Raising the share gives each caller more parallelism at the cost of letting
  one caller occupy more of the shared pool. It defaults to half the
  non-reserved slots, rounded down, with a minimum of 1. An explicit share
  must be between 1 and `max_overdue - reserve`, inclusive.

Omitted keys keep the store's defaults, calculated against any cap or reserve
you set. gonk refuses to start if an explicit value would be clamped. The
Dashboard's operator-only System tab shows the effective values under Store.

`urn:cap:store:lane:name:agent` is the agent lane's token (ledgers #5072, #5079). A
grant in `grants.json` may name it, and `gonk.store.agent_lane` is the whole number
of evaluation slots kept for its holders (default 0, no lane). A holder takes a
free lane slot first and, with the lane full, falls back to the pool; a lane
holder keeps to the same caller share. The lane may be at most
`max_overdue - reserve - 1`, so callers without the token keep a slot; gonk refuses
to start on a larger value, naming the key. `gonk.store.caller_share` must fit the pool
the lane leaves (`max_overdue - reserve - agent_lane`). The Dashboard's System tab shows
the lane's slots and how many grants hold the token (a count, never their names). A
refusal for want of a slot names these `gonk.store.*` keys. The HTTP door removes the token
from every request, so only clients on the QUIC door or the local socket use the
lane, whatever their grant says. Script and plan runs never carry it. A downgrade is
safe: an older gonk reads the token as a scope that grants nothing.

`gonk.store.max_scoped_copy_quads` sets the store's scoped-update copy bound at boot,
before its spaces are composed. Omit it to keep the store default of 250,000 quads;
set it once to a positive whole number of quads, then restart:

```toml
gonk.store.max_scoped_copy_quads = 1000000
```

This is a stopgap for delete and purge on large ledgers: raising the bound permits
larger copies, but does not make those operations proportional to the item. A
whole-graph scoped update holds its copy in memory three times. The
[store README](https://github.com/ikigai-rs/ikigai-store#readme) measures **+538 MB / 3.7 s
at 250,000 quads** and **+2.2 GB / 9.3 s at 1,000,000 quads** in release builds.
Choose a bound the host can afford; updates exceeding it are refused without applying
partial changes. Zero, invalid or overflowing values, and repeated lines are refused
at startup with an explanation.

A `gonk.browse.root` line is what composes `urn:repo:*` and `ikigai-repo`'s facades at all.
The name is spliced into `urn:repo:<name>:…`, so it may not contain `:`, `/`, `{` or `}`, may
not repeat, and may not be `pr` or `style` (those read as the other family's names); the
directory must exist. Each is refused at startup with the line to edit — `ikigai-browse`
would assert instead, which arrives as a panic where the banner should be.

### Checking out the repositories it browses

On a new machine the roots have to be cloned before gonk will start. `ikigai-gonk checkout`
does that and writes the lines:

```sh
ikigai-gonk checkout https://github.com/ikigai-rs/ikigai-gonk.git kata=git@github.com:kenn-io/kata.git --write-config
```

```text
cloned     ikigai-gonk at 5050879  ~/.ikigai/checkouts/ikigai-gonk
cloned     kata at 1c2d3e4  ~/.ikigai/checkouts/kata

browse roots:
  gonk.browse.root = "ikigai-gonk=~/.ikigai/checkouts/ikigai-gonk"
  gonk.browse.root = "kata=~/.ikigai/checkouts/kata"

/Users/you/.config/ikigai/config.toml:
  added      gonk.browse.root = "ikigai-gonk=~/.ikigai/checkouts/ikigai-gonk"
  added      gonk.browse.root = "kata=~/.ikigai/checkouts/kata"
  backup     /Users/you/.config/ikigai/config.toml.1791302400.bak

a running gonk mounts the new root(s) with no restart (it watches config.toml; `ikigai-gonk browse list` says what is in force).
```

- **Where.** Each URL is cloned into `~/.ikigai/checkouts/<name>` (`--dir` for another
  directory). `<name>` is the URL's last path segment without `.git`, and it is also the
  browse root's name, so `name=url` sets both. It is checked like any root name.
- **Again.** Run it again with the same URLs (or with `--all`, below) and each clone is fetched and its default branch
  **fast-forwarded**, and nothing else. A checkout with local changes (untracked files
  included), on another branch, or with commits that upstream does not have is **refused and left
  exactly as it was**: nothing is reset, stashed, merged or discarded. Each URL is reported on
  its own and the rest still run; any refusal or failure makes the exit status 1. A root gonk
  already serves needs no restart after an update: gonk watches it, and a fast-forward is a
  change on disk like any other.
- **The config.** Without `--write-config` the lines are only printed. With it, the missing
  ones are appended to the config home's `config.toml` (or `--config PATH`): the previous file
  is copied beside it first, no other line is touched, a name already configured for the same
  directory is left as it is, and a name configured for a DIFFERENT directory is a conflict
  that writes nothing for it.
- **No prompts.** git runs with stdin closed and `GIT_TERMINAL_PROMPT=0`, and ssh in
  `BatchMode` unless `GIT_SSH_COMMAND` or `core.sshCommand` already says how to run it, so a
  repository that needs credentials fails with git's message instead of waiting. Credential
  helpers and ssh agents work as usual.

It is a command, like `review request`: it opens no store and binds no door, and the server
itself has no code that fetches anything.

**No restart.** A running gonk watches `config.toml` and mounts a root whose line appears
there, so `--write-config` is all it takes (ledger
[#2154](http://localhost:1062/l/default/item/2154); see "Adding and removing a root while gonk
runs", below). The one exception is a gonk that started with NO root: it composed no browse
family, and its first root takes one restart.

### Adding and removing a root while gonk runs

```sh
ikigai-gonk browse add ui=~/git-personal/ikigai-ui    # writes the line, mounts it
ikigai-gonk browse remove ui                          # comments the line out, unmounts it
ikigai-gonk browse list                               # what is in force, and what was refused
```

```text
browse roots from /Users/you/.config/ikigai/config.toml (live: an edit mounts or unmounts with no restart)
  ikigai-core	/Users/you/git-personal/ikigai-core	watched
  ui	/Users/you/git-personal/ikigai-ui	watched
  refused	json=~/git-personal/ikigai-jsno	/Users/you/git-personal/ikigai-jsno is not a directory
1 re-arrangement(s) since start
```

Root listings sort by name without regard to case, including roots added live. Names that
differ only in case sort by their exact spelling to keep the order deterministic.

The set of roots is DATA: `config.toml`'s `gonk.browse.root` lines are the one place it is
held, and everything the browse family serves is rebuilt from them. A change mounts or
unmounts with **no restart**, so no worker's connection, no passkey session and no review in
flight is dropped for it. Either way of changing the file works:

- **The command**, over the owner-only socket: `add` writes the line through the same
  append-only writer `checkout --write-config` uses (the old file copied beside it first; the
  same name at the same directory writes nothing; the name at a DIFFERENT directory is refused),
  `remove` comments the root's lines out (its `gonk.browse.root`, and any `gonk.browse.github`
  naming it, which the next start would otherwise refuse), and each answers the new status.
  With no gonk answering on the socket, `add` and `remove` write the file and say that nothing
  was mounted.
- **An edit by hand.** gonk watches the file's directory and re-reads it a moment after it
  changes.

The resources behind it, all owner-only (`urn:cap:gonk:browse:roots`, which gonk mints for
nobody, so the socket door's root reaches them and no other door does):

```text
urn:iki:gonk:browse:roots          Source  the roots in force, each refused line and why, the source
urn:iki:gonk:browse:root:{name}    Source  one root's status
                                   Sink    add it: content = its directory (~/ allowed)
                                   Delete  remove it
```

- **A line that does not mount is refused, and the rest keep serving.** A directory that is not
  there, a name used twice, a name a root cannot have: each is a `refused` line in the status
  with its reason, and the roots in force are untouched. (At START the same line still stops
  gonk, as before: a typo should not come up half-configured. So fix or remove it before the
  next restart.)
- **What a change cuts.** Every answer the browse family served hangs from one thread,
  `urn:iki:gonk:browse:roots`, and a change cuts it: the coarse cut, the one core's dynamic
  spaces make. Nothing cached under the old roots survives, including a read of a root that was
  removed and added back at another directory. A file that cannot be read keeps the roots in
  force.
- **When it is not live.** Roots given as `--browse-root` flags override the file for the whole
  run, so the status says they are fixed and every write is refused. A gonk started with no root
  composes no browse family; the status says its first root takes a restart, and `add` still
  writes the line for it.

### Keeping them current

`--all` updates every checkout already in the managed directory without the URL list:

```sh
ikigai-gonk checkout --all            # or --dir DIR, --config PATH
```

```text
updated    ikigai-gonk 5050879..9b182ff (3 commit(s), fast-forward)  ~/.ikigai/checkouts/ikigai-gonk
REFUSED    kata  ~/.ikigai/checkouts/kata
  it has local changes (1 path(s); `git -C /Users/you/.ikigai/checkouts/kata status`). A managed checkout is fast-forwarded only; nothing was fetched or changed
current    tools at 1c2d3e4  ~/.ikigai/checkouts/tools

coverage of ~/.ikigai/checkouts by the roots in /Users/you/.config/ikigai/config.toml:
  unused     tools  ~/.ikigai/checkouts/tools  no gonk.browse.root points into it: gonk does not browse it (`checkout <url> --write-config` adds its line)
```

- **What it updates.** Every directory under the managed directory, each from its own
  `origin`, under its own directory name. The per-repository lines, the refusals (local
  changes, untracked files included; another branch or a detached HEAD; commits of its own;
  diverged) and the exit status are the ones above: any refusal or failure is exit 1, and the
  rest still run. A directory there that is not a git checkout is refused like any other
  surprise; names starting with `.` are skipped.
- **What it never does.** It clones nothing (a missing managed directory is an error, not
  created), writes no config (`--all --write-config` is refused), and takes no URLs (`--all`
  with URLs is refused). Bare `checkout` with no URLs is an error that names `--all`, rather
  than a quiet `--all`: a command that fetches every repository should say so on its line.
- **Coverage.** After the updates it reports, changing nothing, how the checkouts and the
  config's roots cover each other: `unused` for a checkout no `gonk.browse.root` points into
  (gonk does not browse it), and `missing` for a root that points into the managed directory
  at nothing (gonk refuses to start until it exists). Roots elsewhere are not its business.
  Paths are compared with symlinks resolved, and a root inside a checkout counts as using it.
  Coverage lines are information and do not change the exit status.

**On a timer.** Nothing in the server fetches, so a periodic update is this command run by the
system's scheduler. gonk needs no restart for it: every root it serves is watched, and a
fast-forward is a change on disk like any other, so the next read sees it. A refusal leaves
that checkout where it was, and the log says why.

macOS, a `launchd` agent beside gonk's own (`~/Library/LaunchAgents/dev.ikigai-rs.gonk-checkout.plist`),
every 15 minutes:

```xml
<plist version="1.0"><dict>
  <key>Label</key><string>dev.ikigai-rs.gonk-checkout</string>
  <key>ProgramArguments</key><array>
    <string>/bin/sh</string>
    <string>-c</string>
    <string>date; exec /Users/you/.cargo/bin/ikigai-gonk checkout --all</string>
  </array>
  <key>StartInterval</key><integer>900</integer>
  <key>StandardOutPath</key><string>/tmp/ikigai-gonk-checkout.log</string>
  <key>StandardErrorPath</key><string>/tmp/ikigai-gonk-checkout.log</string>
</dict></plist>
```

```sh
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/dev.ikigai-rs.gonk-checkout.plist
```

Linux, a crontab line (`crontab -e`), the same interval and log:

```text
*/15 * * * * (date; $HOME/.cargo/bin/ikigai-gonk checkout --all) >> /tmp/ikigai-gonk-checkout.log 2>&1
```

The log is `/tmp/ikigai-gonk-checkout.log` in both, one `date` line before each run's report:
the command prints no time of its own, and neither scheduler adds one. (Plain `date` in the
crontab on purpose: cron reads `%` as a newline.) Under either scheduler git runs without a terminal:
an HTTPS remote needs a credential helper and an SSH remote a key the agent already holds,
or that checkout is a `FAILED` line (git's own message) rather than a hang.

⚠ **A managed clone shows its default branch.** Work in progress in other branches or
worktrees (a kata-flight loop's worktrees, for one) is not what gonk browses there; point a
root at that worktree by hand if that is what you want to read.

| file | what it holds |
| --- | --- |
| `store.toml`, `gonk.store.toml` | `path = "…"` — where the dataset lives, read by `ikigai-store` |
| `gonk/clients.json` | identity → grant name: certificate fingerprints under `clients` (the same shape `ikigai serve quic://…` reads), passkeys under `passkeys` |
| `gonk/grants.json` | grant name → capability scopes (the same shape as the cli's `grants.json`) |
| `gonk/invites.json` | outstanding passkey invites, by the SHA-256 of their codes |
| `gonk/passkeys.log` | one `gonk:PasskeyRevoked` line per `passkey revoke` and one `gonk:PasskeySessionsEnded` line per `passkey logout --all`, one `gonk:PasskeyInviteCanceled` line per canceled invite, append-only, owner-only; the running server reads what is appended |
| `gonk/display-rules.ttl` | this deployment’s display-rule table; invalid or unsupported rules stop startup |
| `gonk/render-rules.ttl` | this deployment's render rules, replacing the shipped table wholesale |
| `gonk/quic/` | `server.crt`, `server.key`, and one `clients/<name>/` bundle per client |
| `~/.ikigai/backups/` | the rotation: `gonk-store-<stamp>.nq.gz` and a `.meta.json` sidecar each, owner-only; any other file there is never listed or pruned |

## What it composes

The manifest is the module manifest: gonk links
[`ikigai-store`](https://github.com/ikigai-rs/ikigai-store) with its RocksDB backend,
[`ikigai-ledger`](https://github.com/ikigai-rs/ikigai-ledger),
[`ikigai-browse`](https://github.com/ikigai-rs/ikigai-browse) and
[`ikigai-repo`](https://github.com/ikigai-rs/ikigai-repo), the `ikigai-web`, `ikigai-ipc` and
`ikigai-quic` transports, and `ikigai-resolve` for the mount. For the backup family it adds
[`ikigai-compress`](https://github.com/ikigai-rs/ikigai-compress) — whose four resources ARE
bound, because the scripts archive is gzipped and every archive is expanded on restore by
resolving them through this kernel (the store archive is streamed into the same encoder,
ledger #1699) —
and `ikigai-time`, whose `JobRegistry` fires the schedule and whose `urn:time:*` control plane
is deliberately **not** bound. For the browser face it adds two libraries it calls as
functions and binds no resources from: `ikigai-xslt` (the stylesheet engine) and
`ikigai-passkey` (the assertion verifier). **No LLM client** — the model is mounted, never
linked. For [scripts](#scripts-saved-queries-and-plans-ledger-939) it adds
[`ikigai-script`](https://github.com/ikigai-rs/ikigai-script), `ikigai-engine`'s plan doors
(`urn:plan:*`, nothing else of the engine) and
[`ikigai-shacl`](https://github.com/ikigai-rs/ikigai-shacl), whose validator the plan doors
compose and no door serves. For [natural language](#natural-language-a-query-drafted-from-a-sentence-ledger-1138)
it adds [`ikigai-nl`](https://github.com/ikigai-rs/ikigai-nl) (`urn:nl:*`, drafting through the
mount, so no model client) and binds `ikigai-vocab`'s `urn:ikigai:vocab`, the vocabulary its
grounding states.

⚠ **That is a correction, and it has now been made twice.** Through 0.1.0 this section said
"no filesystem module, no process execution and no outbound network client is compiled in, so
none is reachable whatever a grant says". The browse family made two of those three false:
`urn:repo:{root}:file` and `:tree` read the filesystem under a configured root, and
`urn:repo:{status,log,branch}` and `urn:repo:pr:*` spawn `git` and `gh`. (`urn:system:exec`, which
ran a named tool, is no longer compiled in: ikigai-repo 0.3.0 dropped it, ledger #1706.)

**The third has now changed too, and it is worth stating exactly rather than dropping.** With
a `gonk.mount` line, gonk opens an outbound connection — QUIC, or a Unix socket — **to one
peer named in its config, presenting one client certificate, speaking ikigai's own wire
protocol**. That is narrower than what the old sentence ruled out in three ways that matter:

- **No HTTP client is reachable, and since ledger #1176 none is linked again.** From ledger
  #939 until then `ikigai-shacl` brought rudof, and rudof brought `reqwest` and turned on
  oxigraph's `http-client` (its SPARQL `SERVICE` handler). gonk now links ikigai-shacl with
  its `rudof` feature off, and the installed binary's dependency graph holds neither
  (`cargo tree -e no-dev -i reqwest` prints nothing). The refusals stay as well: `urn:httpGet`
  and its family are not bound, `ikigai-llm` is not a dependency, the validator is served to
  no caller and refuses a `SERVICE` in a shape itself, and the store refuses `SERVICE` and
  `LOAD` at every door (0.2.10). ⚠ The TEST build still links rudof, through the
  `ikigai-layers` dev-dependency, so this is a statement about the binary, not about `cargo test`.
- **The address is config, not an argument.** A caller cannot say where to connect. The peer
  is the one `gonk.mount` names, and the only IRI prefix a mount line may claim is
  `urn:llm:` — so even an operator cannot quietly put another namespace behind these doors.
- **The peer's own ceiling is the far end.** `ikigai serve quic://… --cap urn:cap:net:localhost`
  admits gonk's certificate to inference and to nothing else on that machine.

What it is NOT narrower in: reaching the peer at all is a capability question now
(`urn:cap:net:{host}`), not a linkage question — and that capability spends tokens. See
[The three doors](#the-three-doors). All three families are **off unless configured**: with no
`gonk.browse.root` line neither browse nor the facades are bound, and with no `gonk.mount`
line the explanation families are not bound either, because an action no kernel in this
process can satisfy is an over-offer.

`tests/conformance.rs` pins the socket and QUIC catalog to the store's thirteen resources, the
ledger's twenty-two and gonk's own five (the chunk renderer and the four `urn:sparql:*` forms,
which are a mapping onto the store and link nothing new), pins the HTTP door's to those plus its
pages, and walks
`ikigai-conformance` over the hub, a door, and the HTTP door, scoped by `Suite::own` to gonk's
own resources, with the store's and the ledger's pinned exactly as inherited (each crate walks
its own suite). `tests/browse.rs` pins the
browse composition's twenty more, in the hub and through a door, pins the five the mount adds
(and their absence without one), and pins the spend gate per capability. `tests/backup.rs`
pins the backup composition's eight more — gonk's four and compress's four — asserts that
`urn:time:schedule`, `urn:time:cancel` and `urn:time:jobs` are bound by nothing, and restores
a real archive, comparing the graph set and the per-graph counts rather than a total.
`tests/scripts_939.rs` pins the script family's twelve — the library's eight, the plan doors'
three and the validator — in the hub, and the validator's absence at every door.
`tests/nl_1138.rs` pins the natural-language family's five (four without a mount, which binds no
drafter).
`tests/topology.rs` sources `urn:kernel:topology` through the hub and both door shapes, pins the
named nodes and their order, asserts nothing of this crate's is opaque, and runs the §12.5
reachability walk over the result.

### One dataset, and what it costs

The annotation family takes a handle on the store, so its quads land in the same dataset the
ledgers live in and a ledger item joins an annotation on a repo file in one local query — the
point of composing them here rather than federating.

`ikigai-store` answers a bare handout (`open_shared`) by making **every** read
`Expiry::Always`, because a handle it cannot see is a writer it cannot see; and expiry
propagates, so that would have de-cached every ledger read as a side effect of adding a browse
face. Measured on a 247-item ledger, `urn:iki:ledger:items` goes from **11.9µs to 12.9ms** that
way — a thousandfold, with every test still passing and the types identical.

gonk does not accept that, and it does not have to, because it knows something the store
cannot: **who the other holder is and where it writes.** Since `ikigai-browse` 0.4.0 it knows
it the strongest way available — by **choosing**. `src/browse.rs`'s `Graph` is that choice,
made once in `main`, and the two statements that must agree about it are two readings of the
one value: `graph.sharer_writes()` opens the store, `browse::wire(…, &graph)` puts the same
value on the mount. There is no second place to edit.

Before 0.4.0 the promise was TRANSCRIBED: `main` wrote `SharerWrites::only_the_default_graph()`
because someone had read browse's three writers and found `GraphName::DefaultGraph` hard-coded
in each. That is a fact about a dependency's internals, re-typed in a consumer, with a comment
asking the next person to keep it true — and a transcribed invariant drifts. Today `main` does
not name `SharerWrites` at all.

The choice since 2026-09-16 is **`urn:iki:browse:graph:default`** (see *Giving browse its own
graph* below, and read it before upgrading a store that has one), so the store answers
freshness per read from that promise: a scoped read
(`urn:iki:store:graph-{select,ask,construct,describe}`), whose universe is one NAMED graph by
construction, is cacheable under the store's own three write threads **for every graph the
promise does not name** — and that is what every ledger read is made of. Declared, the same
read is **10.9µs**. The broad faces stay uncacheable, by name:
`urn:iki:store:{select,ask,construct,describe}`, `urn:iki:store:info`, and therefore
`urn:iki:ledger:ledgers`, which asks *which graphs exist* through the broad door.

★ **What naming a graph costs is that graph's cacheability, and nothing else's.** A scoped
read of `urn:iki:browse:graph:default` is `Expiry::Always` — the sharer may write it, and the
store says so per read rather than this crate declaring it anywhere. The ledger's reads are
untouched, and that is measured rather than argued: the same 247-item corpus, the same
composition, once with browse in the default graph and once with it in its own.

```
--- 247 items, mean of 20 reads ---
  owned     (open — no browse face)                  items    12.16µs  next    13.42µs
  shared    (open_shared, undeclared)                items    12.63ms  next    22.60ms
  declared  (browse in the DEFAULT graph)            items    10.82µs  next    12.70µs
  declared  (browse in its NAMED graph — shipped)    items    10.85µs  next    12.43µs
```

⚠ **A false promise there would be silent, unbounded staleness** — reads of a graph the sharer
does write, cached against threads its writes never cut. So the promise is not left to a
comment: `tests/browse.rs` prints all three numbers and takes the store's own
`reserved_graphs_fingerprint()` either side of a real browse write, which fingerprints the
**quads** of every reserved graph rather than the set of graph names, and errors rather than
passing vacuously on a store that promised nothing.

⚠⚠ **And either side of a real browse READ**, which is why the manifest takes 0.4.0 rather
than staying where it was. Through 0.3.2, browse's annotation reads passed no graph at all —
in `quads_for_pattern` that means *every graph* — and `annotate::refresh` rewrites a drifted
annotation **during a Source**. Together those made a plain read destructive across a graph
boundary: it re-anchored an annotation-shaped quad sitting in another writer's named graph and
persisted the move. gonk, with one dataset shared between browse and a graph-scoped ledger, is
exactly the host that had something to lose, and it would have lost it twice — the other
writer's quads relocated, and this server's coverage promise false from that moment on.
`a_browse_read_touches_no_reserved_graph` states it; built against 0.3.2 it fails on the
visibility half and, with that assertion removed, again on the write-back half.

### The ledgers' word index, and what it costs

gonk builds `ikigai-store` with its `text-index` feature and enrolls **each ledger's own graph**
(`urn:iki:ledger:graph:{name}`), and in it only `dcterms:title` (weighted 2x) and `ledger:body`
(item bodies and comments). A ledger's graveyard (`…:deleted`) and its session summaries
(`…:session`, which have their own grant) are never enrolled, so a search can never reach them
through the index ([`src/text_index.rs`](src/text_index.rs)). The index is a tantivy index per
graph in `<store>/text-index`, and a search through it is gated by the same per-graph read
grant as every other ledger read.

It is on by default. `gonk.store.text_index = false` turns it off; any other value, or the line
given twice, stops the start with the line to fix. With it off, every search still answers the
same rows by scanning, and only "most relevant first" is refused.

What it changes for a person:

- On a ledger page, a search (the title field or **Exact phrase in the title**, `phrase=`)
  offers **Show the most relevant items first** (`sort=relevance`) when every listed ledger's
  index is ready. When one is not, the page says so in a sentence instead, and the results keep
  the Sort field's order. With the order in effect, the count line says "Most relevant items
  first."
- `sort=relevance` with no search, or while an index is missing or rebuilding, lists nothing
  and says why in the ledger's own words; it never shows the same rows in another order.

**How big it is, and why it rebuilds itself.** The start banner prints the line
`search  word index of every ledger's titles, bodies and comments at <store>/text-index — N MiB
on disk now`. The index is **derived**: it holds no text (excerpts still come from the store),
it is never backed up, and losing it costs a rebuild, never data. The store commits it without
`fsync` and writes a clean-close marker when it shuts down with nothing pending, so **after an
unclean shutdown (a crash, `kill -9`, power loss) it rebuilds each ledger's index in the
background on the next start**. Searches scan until that rebuild is done, so they return the
same rows, and only "most relevant first" waits. The same happens when the index is missing or
its format or enrollment changed. A restored store directory brings its index with it, or
starts without one and rebuilds.

Measured on a scratch store with a generated 10,000-item ledger
(`cargo run --release --example text-index-cost`, never the live gonk):

| search (`urn:iki:ledger:default:items`, page of ~50) | before: no index | after: index |
|---|---|---|
| `text=staff` (titles; 627 items) | 317 ms | 316 ms |
| `text=healthiness` (titles; 5 items) | 259 ms | 261 ms |
| `search=healthiness whole_word=true match=title,body` (169) | 996 ms | 744 ms |
| `phrase="lease parser"` (titles; 3) | 911 ms | 722 ms |
| `phrase="lease parser" match=title,body` (212) | 999 ms | 999 ms |
| `text=staff sort=relevance` | refused | 503 ms cold, 8.7 ms warm |
| `search=healthiness whole_word=true match=title,body sort=relevance` | refused | 214 ms cold, 24 ms warm |

Medians of 7 runs, each with a different `limit`, so the listing itself is never a cache hit.
The "cold" figure is the first run. A ranked listing's later runs reuse the cached index query
and candidate check, so its median is a warm figure. Seeding 10,000 items (13.5 MiB of title and
body text) gave **20,002 index documents, 7.6 MiB on disk**, and the first build, from open to
`state: ready`, took **1.8 s**. That is the cost of the rebuild after an unclean shutdown on a
ledger this size. Substring searches (`text=`, `search=` without `whole_word`) still scan, as
the ledger's design says, so they cost the same. Whole-word and phrase searches use the index to
narrow the candidates the ledger checks. Ranking is new: without the index it is refused.
These are in-process timings on a shared Linux machine, release build, RocksDB in a temporary
directory, and not the end-to-end latency of a page.

### Giving browse its own graph — and upgrading a store that predates it

**Since 2026-09-16 browse's quads live in `urn:iki:browse:graph:default`.** Before that they
were in the store's default graph, which has no IRI: no `urn:cap:store:*:graph:` token could
name them, so every query over an annotation or an archived explanation was a root one, and
the ledger↔browse join was reachable from the socket door and from nowhere else.

⚠⚠ **This is a data migration, not a setting, and the failure mode is silence.** A binary
carrying this choice reads and writes ONE graph. Quads an older gonk wrote into the default
graph are still on disk and are no longer visible to any browse read — the annotation panel is
empty, the archive is empty, a review's findings are gone, and **nothing errors, at any
layer**. New explanations land in the named graph and never join the old ones.

So gonk counts them before the doors open, using `ikigai-browse`'s own counting function — the
number in the banner is the number `migrate-annotation-ns` prints:

```
ikigai-gonk: ⚠⚠ THE BROWSE ARCHIVE IS INVISIBLE — 10 quad(s) are outside <urn:iki:browse:graph:default>
```

**The upgrade, in order. gonk must be STOPPED for step 4** — it holds the RocksDB write lock,
so the migration cannot run beside it, and it should not: the migration is a rewrite of the
dataset this server is serving.

```sh
# 1. the migration tool (a feature-gated binary of ikigai-browse, not shipped with gonk)
cargo install ikigai-browse --version 0.4.0 --locked --features migrate --bin migrate-annotation-ns

# 2. a backup, taken through the running server — it is the only thing that can export the
#    dataset, and `--commit` in step 5 cannot be undone by restarting
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:backup'
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:backup:status'   # confirm it succeeded

# 3. what is there now, read-only, through the socket — no lock taken
ikigai --connect ~/.ikigai/gonk.sock -c \
  'source urn:iki:store:select query="SELECT (COUNT(*) AS ?n) WHERE { ?s ?p ?o }"'

# 4. STOP gonk — the store has one writer
launchctl bootout gui/$(id -u)/dev.ikigai-rs.gonk        # or however it is supervised

# 5. migrate: dry run first, and it prints PASS/FAIL with the four counts
migrate-annotation-ns ~/.ikigai/store --graph urn:iki:browse:graph:default
migrate-annotation-ns ~/.ikigai/store --graph urn:iki:browse:graph:default --commit

# 6. install the new binary, THEN start it — a gonk with the new choice must not run against
#    an unmigrated store, and a gonk with the old one must not run against a migrated one
cargo install --path . --locked                          # or the released version
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/dev.ikigai-rs.gonk.plist

# 7. the banner says where the quads land, and says nothing about a migration
#      browse  urn:repo:{…}:* — annotations and archive in <urn:iki:browse:graph:default>
```

⚠ **Steps 5 and 6 are one window, in that order.** Migrating first and starting the OLD binary
strands the quads the other way (it reads the default graph and the data is now in the named
one) — gonk says so too, but the window is a window either way. Keep it short.

**After the migration**, two things are an operator's and neither is automatic:

- **Grants.** Nobody holds the browse graph's tokens until someone mints them —
  `ikigai-gonk grants --browse-graph read`, or `--browse-graph read` on `passkey invite` /
  `client add`. See *The three doors*.
- **Saved queries.** Any query of yours that read browse's quads as a bare pattern now
  matches nothing, silently. Wrap that half in `GRAPH <urn:iki:browse:graph:default> { … }`.
  Backups need no change: an archive is N-Quads and every comparison this server makes about
  one is per graph, so the browse graph simply appears as a graph.

### Importing an archive from another host's store

A gonk that starts with browse roots configured has an **empty** browse graph, and pays in
inference for the first explanation of everything. If another host has already derived that
archive over the SAME directories — a standalone `ikigai-dev-server`, or another gonk — the
archive can be carried across rather than re-derived. The tool is `migrate-archive-roots`, a
second feature-gated binary of `ikigai-browse`, and it is a different operation from the
in-place move above on every axis: two stores, only the target written; a source that may stay
LIVE, because it is opened read-only; and roots RENAMED on the way, because the two hosts
need not have named the same directories the same thing.

★ **The root name is inside the data, in five places, and a partial rewrite is silent.** The
subject IRI (`urn:ikigai:browse:explain:{root}:…`, `…:review:{root}:…`), the `ik:repo`
literal, and three object positions (`ik:about`, `ik:annotates`, `prov:used`) — plus
`prov:wasGeneratedBy` on an annotation, pointing at the review pass whose IRI also carries the
root, which is the one an obvious list misses. Rewrite some and not the others and the archive
is present, countable, SPARQL-visible and **answered by nothing**, because a read builds its
IRI from THIS host's root name. The tool keys on the IRI position rather than on a list of
predicates, and it refuses rather than guessing: every root the source mentions must be
mapped or dropped, every browse-minted subject must be assignable to a root, and no two roots
may be renamed onto one name.

⚠ **Identical root names on both hosts is the cheap way out of all of that**, because then
every rename is the identity and no IRI is rewritten at all. It is worth renaming this
server's roots to match the source's BEFORE the import rather than mapping afterwards; the
per-root `rewritten` column is `0` for every row when you have.

**The import, in order. gonk must be STOPPED for step 4 — it holds the target's writer
lock. The SOURCE host does not have to stop**: two different store paths, two different
locks, and the source is never written.

```sh
# 1. the tool — feature-gated, and NOT the same binary as the in-place move above. It arrived
#    in ikigai-browse 0.4.1; until that is on crates.io, build it from a checkout.
cargo install ikigai-browse --version 0.4.1 --locked --features migrate --bin migrate-archive-roots
#    or, from a checkout of ikigai-browse:
cargo build --release --features migrate --bin migrate-archive-roots

# 2. a backup, taken through the running server — `--commit` cannot be undone by restarting
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:backup'
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:gonk:backup:status'

# 3. the SURVEY: run it with no --root and no --drop at all. It prints one row per root the
#    source holds, with quad and explanation/review/annotation counts, and then refuses.
#    Both stores are open read-only here, so this runs against a live pair.
migrate-archive-roots <source-store> ~/.ikigai/store --graph urn:iki:browse:graph:default

# 4. STOP gonk — the store has one writer
launchctl bootout gui/$(id -u)/dev.ikigai-rs.gonk        # or however it is supervised

# 5. decide every root, dry run, then commit. The dry run's "would be" column is the same
#    counting function over a projection of the plan, not a second prediction.
migrate-archive-roots <source-store> ~/.ikigai/store \
  --root ikigai-core=ikigai-core --root ikigai-cli=ikigai-cli \
  --drop some-root-this-host-does-not-serve \
  --graph urn:iki:browse:graph:default
#   … then the same line again with --commit

# 6. start gonk. The banner's unmigrated-quads check is about the GRAPH, not about this
#    import, so it says nothing either way — step 7 is the acceptance.
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/dev.ikigai-rs.gonk.plist
```

⚠ **A root this host does not serve is a DROP, and a drop is a decision to state, not to
discover.** Carried under a name no root of this host produces, an archive is unreachable by
every read — which is the failure the tool exists to prevent — so it refuses the carry and
makes you write `--drop`. The survey's quad and explanation counts for that root are what the
drop costs, and they are worth reading before you type it.

⚠ **The import is a one-shot, not a sync.** Anything the source derives after it is not here.
Re-running is safe and cheap — the transfer is idempotent, and a second run reports every
quad as `already in target` and `new to target 0` — so re-run it immediately before retiring
the source rather than trusting the first run's numbers.

#### Verifying it — and the three ways a `0` lies

★ **The counts prove a copy happened; only a resolution proves the rewrite was right**, and
on this server the obvious count is the one thing that cannot tell you. Read an entry back:

```sh
# derives NOTHING by declaration, and joins on ik:about rather than the working tree —
# so an empty answer here for a path the archive holds is a migration defect
ikigai --connect ~/.ikigai/gonk.sock \
  -c 'source urn:repo:ikigai-core:explain-versions:src/lib.rs as=application/json'
```

⚠ **Never verify with a bare `explain`**: with a `gonk.mount` LLM peer configured it derives,
spends, and answers — which looks exactly like success. `explain-versions` derives nothing;
`explain … version={tag}` answers `NotFound` on a miss rather than falling back to a model.
Both are safe; `explain` alone is not.

And when you do count, count IN THE GRAPH, through a door that can see it. A `0` from this
server means three different things and only one of them is "the import did not run":

| what you ran | why it says `0` |
| --- | --- |
| `SELECT (COUNT(*)) WHERE { GRAPH <urn:iki:browse:graph:default> { ?s ?p ?o } }` at `/sparql`, anonymously | the browse graph is **outside the caller's scope** — the anonymous HTTP door holds its ledgers' tokens and nothing else, and a scoped read answers a graph outside the set *emptily rather than erroring* (see *Not built*) |
| `SELECT (COUNT(*)) WHERE { ?s ?p ?o }` through the socket | the pattern matches the store's **default graph**, which holds nothing: every quad here is in a named graph, and `urn:iki:store:select` does not union them into the default one |
| either of the above, correctly scoped | the import really did not run |

So the one query that answers the question is graph-named AND run where the graph is readable
— the socket door, or an identity holding `urn:cap:store:read:graph:urn:iki:browse:graph:default`:

```sh
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:store:select as=text/csv \
  query="SELECT ?g (COUNT(*) AS ?n) WHERE { GRAPH ?g { ?s ?p ?o } } GROUP BY ?g"'
```

A per-root breakdown of what landed is the `ik:repo` literal, which the import rewrote to this
host's names — so it is also the check that the rename took:

```sh
ikigai --connect ~/.ikigai/gonk.sock -c 'source urn:iki:store:select as=text/csv \
  query="SELECT ?repo (COUNT(*) AS ?n) WHERE { GRAPH <urn:iki:browse:graph:default> { \
         ?s <https://ikigai-rs.dev/ns#repo> ?repo } } GROUP BY ?repo ORDER BY ?repo"'
```

A dropped root must not appear in it, and no root this server does not serve may either.

★ **A backup's own metadata is the cheapest before/after you will get**, and it needs no
query at all: `urn:iki:gonk:backup:status` prints per-graph counts, so a backup taken at step
2 and another after step 6 bracket the import in numbers this server produced itself.

### Watched roots, and why the reads are cached at all

`ikigai-browse` declares its `tree`, `file`, `hash` and `state` reads live and uncacheable,
which is the only honest declaration a *library* can make: caching is a promise that something
will notice when the file changes, and a library cannot know whether its host is watching. A
server can. gonk watches every configured root (FSEvents/inotify, recursively) and cuts two
golden threads per root: `urn:iki:gonk:browse:root:{name}`, which the `tree` and `file` reads
hang from, and `urn:iki:gonk:browse:root:{name}:wide`, which `hash` and `state` hang from
because each can see a file a `.gitignore` hides.

★ **The watch ignores what git ignores** (ledger #667): every `.gitignore` under the root,
`.git/info/exclude` and the global excludes file, plus — always — anything inside a `target/`
directory and anything inside `.git/` except the files `git status` reads (`HEAD`, `index`,
`packed-refs`, `config`, `info/exclude`, `refs/…`). A change inside `target/` or `.git/`
cuts nothing; a change inside a directory a `.gitignore` hides cuts only the wide thread; an
ignored entry directly in a listed directory (`Cargo.lock` in a library, `target` itself)
still cuts both, because a cached listing shows it. And because an ignored change cuts
nothing, no read of an ignored path is cached: `tree:target`, `file:book/index.html` and
`hash:target` are served live. Before this, with every ikigai repository a root, one cargo
build cut its root 28,467 times in 90 seconds.

Only a **watched** root's reads are declared cacheable, and only for a plain `Source` with no
arguments: the HTML and `annotations=include` faces read the annotation overlay, which browse
rewrites during a read when a file has drifted, and that is state this thread does not track.
A root whose watcher fails to start is named on the banner as `live, unwatched` and its reads
are served exactly as browse declares them. There is no composition in which a read is cached
and unwatched — the failure the ecosystem already had once, where `urn:file:*` was cacheable
on a kernel with no watcher and a replaced stylesheet was served stale until restart, is the
failure this ordering exists to make impossible. Measured on a scratch root, a watched
`tree` read goes from 33.9µs to 6.7µs and a `file` read from 31.0µs to 8.3µs.

⚠ **Invalidation is asynchronous**, with the platform's own latency between the write and the
notification (FSEvents coalesces; a read issued in the same instant as the edit can still be
served from the cache). It is a bound of well under a second, not a correctness hole — the cut
always arrives — but a script that writes a file and reads it back with no gap can see the
previous version once.

`urn:repo:style` is browse's own: it is cacheable with a thread per `a11y.toml` candidate, and
gonk starts the watch that crate ships for them (`Mount::space_watched`), so an edit to
`~/.config/ikigai/gonk.a11y.toml` lands on the next read rather than the next restart.

★ **The browse page links TWO of browse's stylesheets, and both are that family's own
resources rather than anything of gonk's.** `urn:repo:style` is the syntax theme for the
`hl-` classes inside a file view; `urn:repo:style:layout` (`ikigai-browse` 0.4.2) is the page
furniture — crumbs, entry lists, the action strip, the disclosure menus, annotation cards,
the pull-request listings. Until that release the only copy of those rules anywhere was a
const string inside `ikigai-web`'s binary, so every other host served browse's markup
unstyled and this door rendered a tree as a cascade of gonk chips (ledger #441). Both links
are withheld from a caller who cannot read them, together, for the same reason.

`gonk.css` defines **no `browse-*` rule** and must not grow one: a rule here would silently
win against the family's own sheet and drift the moment browse changed its markup. (It does set
the sheet's `--browse-*` palette under a chosen theme, which is the override that sheet offers
a door: its palette follows only the system's scheme.) When this
door knows the caller cannot annotate, it states that as a FACT on the shell —
`data-browse-posture="read-only"` — and the layout sheet decides what to hide. Presentation
only: the annotation Sink requires `urn:cap:annotate` whatever the page shows.

★ **Looking at these pages is a tool, not a ceremony:**
`cargo run --example page-preview -- <out-dir> [root=<path>]` writes the root list, a tree
page and a file page as files — the same bytes the door serves, with htmx's first swap
already done and both stylesheets beside them — under a capability the example states in one
place. It exists because the browse pages cannot be opened by hand: the only way to hold
`urn:cap:browse:read:*` over HTTP is a passkey ceremony in a browser. ⚠ It shows how a page
LOOKS and never what a caller may do; `tests/browse.rs` holds the second half. Serve the
directory with something that answers `/k…` a 403 and the page also shows what a caller who
may not use one affordance sees.

⚠ **A refusal from one affordance is not a page failure.** Every browse page fetches its
parts through affordances of its own, including a recent-pull-requests block that loads
itself; a caller without `urn:cap:exec:read:gh` gets a typed 403 there while the tree underneath
is fine. `ikigai-ui`'s shell script writes such a message where the request came FROM — in place of that
block's "loading…", or beside the control that issued it — and only a 403 disables the
control, because an authority refusal is permanent for that grant while a 404 or a 503 is
not. ⚠ What this door still cannot do is decide UP FRONT whether a caller may use a control:
the kernel's rule for a wildcard requirement is `pub(crate)`, so "may this caller?" has no
public answer (ledger #439). Catching the refusal is the achievable half.

For the resources themselves — named ledgers, the grant table, delete versus purge, ordering
policies — see `ikigai-ledger`'s README.

## Port 1062

Port 1062 is the default for both HTTP (TCP) and QUIC (UDP), which are separate namespaces, so
one number names the server. `--port` and `--bind` move both doors (the QUIC door takes the HTTP
door's port unless a QUIC bind is named); `--quic-bind` moves QUIC alone.

**Until 2026-10-12 the default was 1060.** What the move changes for a server already running:

- **Clients name the new port.** A browser opens `http://localhost:1062/`; a QUIC client
  connects to `quic://<host>:1062` and a `mount` line names it; `roborev file` and
  `kata import` file over the socket and name no port. Passkeys are registered to the
  relying party `localhost`, which carries no port, and the origin a sign-in is checked against
  follows the port the server is serving on.
- **A server that must stay on 1060** says so: `gonk.port = 1060` (or `--port 1060`).
- **Old links still work.** Item and comment bodies carry thousands of links like
  `http://localhost:1060/l/default/item/739`. The store keeps every body exactly as written;
  when a page RENDERS one, a link at `http://localhost:1060` or `http://127.0.0.1:1060` whose
  path is one of this server's own routes (`/l/…`, `/iki/…`, `/browse…`, `/queue…`, the
  rest of `doors::GONK_PATHS`) gets a root-relative href, so it opens on the server showing the
  page, whatever port that is. Its visible text is unchanged, and a 1060 link to any other
  path is left alone (`render::rehome`).

The name and the number are one tribute. GONK carries NK in order; the GNK power droid plods
around carrying charge so the rest of the scene can work. And 1060 is XML read as Roman
numerals and summed — X + M + L — for the orientation NetKernel 3 was built around.

## Running it as a service

### Linux allocator settings

Starting with the planned `ledger-v0.27.1` release, gonk limits glibc's malloc allocator
to two arenas at server startup. This reduces memory retained after bursts of allocations
on many threads. It does not set a limit on total process memory. macOS and Linux builds
that use musl are unchanged.

The startup log says whether gonk set the limit or left it to the environment. To
override it, set `MALLOC_ARENA_MAX` before starting gonk (for example, add
`Environment=MALLOC_ARENA_MAX=4` to a systemd unit). A value of `0` leaves glibc's
CPU-based default in effect. An explicit `glibc.malloc.arena_max` in `GLIBC_TUNABLES`
also takes precedence over gonk's default. After upgrading, you can remove an existing
`MALLOC_ARENA_MAX=2` workaround from the unit, reload systemd, and restart gonk to use
the built-in setting. Nothing on disk needs to change.

### macOS launchd

A `launchd` agent needs only the binary; everything else comes from the config home. Its log
lives in an owner-only directory — create it once, before loading the agent:

```sh
mkdir -m 700 -p ~/Library/Logs/ikigai-gonk
```

```xml
<plist version="1.0"><dict>
  <key>Label</key><string>dev.ikigai-rs.gonk</string>
  <key>ProgramArguments</key><array><string>/Users/you/.cargo/bin/ikigai-gonk</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardOutPath</key><string>/Users/you/Library/Logs/ikigai-gonk/gonk.log</string>
  <key>StandardErrorPath</key><string>/Users/you/Library/Logs/ikigai-gonk/gonk.log</string>
</dict></plist>
```

⚠ **Until ledger #3159 the log was `/tmp/ikigai-gonk.log`**, which launchd creates `0644`:
every local account could read who called gonk and when. Moving an existing install: create the
directory above, change both paths in the plist, `launchctl bootout` and `bootstrap` the agent,
then delete `/tmp/ikigai-gonk.log` (or move it into the new directory as `gonk.log.1` if its
lines are still wanted, and `chmod 600` it).

**The log file is owner-only and rotated by gonk** (ledger #3159, [`src/logfile.rs`](src/logfile.rs)).
At start `serve` sets its stdout and stderr to `0600` when they are regular files, whatever mode
launchd created them with, and warns when the directory they are in is open to anyone else.
Once a day (UTC midnight, and at a start on a later day than the file was last written) it
renames `gonk.log` to `gonk.log.1`, shifts the older ones up by one, deletes `gonk.log.15`, and
writes on in a fresh `0600` `gonk.log`. **What it holds is kept for 14 days** after the day it
was written, plus the current day; nothing older than `gonk.log.14` is kept. Since ledger #383
that includes the startup banner, diagnostic and error messages, QUIC client refusals, and a
QUIC client's grant on its first admitted connection in this process, whenever its grant name
changes, and on its first admission after a refusal (as well as any access lines an older gonk wrote there). Request access lines are in
the log segments below, rotated by their own `[rotation]`.
A pipe or a terminal on stderr is left alone and never rotated.

### The access log

Every door writes one `log:Access` entry per request into gonk's **log segment**, a
hash-chained `ikigai-log` file in `gonk/log/` beside `clients.json` (ledger #739, #383). It is
the one record of who did what: request access lines went to stderr until ledger #383;
stderr now carries startup and other diagnostics instead. The entry is written by `ikigai-log`'s own
door-line helper, so every column is declared in its vocabulary and a segment transrepts to
Turtle as it stands:

```text
2026-11-10T04:57:53.855Z log:Access urn:iki:gonk:page:ledger:default seq=7 door=http verb=source outcome=ok bytes=3943 dur=1468 principal=anon credential=https://ikigai-rs.dev/ns/log#anonymous q=as=text/html&status=all
2026-11-10T04:57:55.323Z log:Access urn:iki:ledger:append seq=8 door=http verb=sink outcome=ok bytes=48 dur=2 principal=urn:iki:gonk:person:id:… credential=https://ikigai-rs.dev/ns/log#passkey
2026-11-10T04:57:53.886Z log:Access urn:iki:ledger:items seq=9 door=socket verb=source outcome=ok bytes=46 dur=2 principal=urn:iki:host:gonk:owner credential=https://ikigai-rs.dev/ns/log#socketOwner
```

`dur` is milliseconds and the time is when the request started; `grep ' dur=[0-9]\{4,\} '
gonk/log/*` is every request that took a second or more. `outcome` is `ok` or the kernel's
error kind — **not the HTTP status**, which `ikigai-web` decides after the kernel returns and
does not report back.

**Who is the door's, per request** (ledger #383). Each door names the caller IT authenticated,
and how (`credential`): the socket's is the owner (`urn:iki:host:gonk:owner`,
`log:socketOwner`); the QUIC door's is the client its certificate named,
`urn:iki:host:gonk:client:<fingerprint>` (`log:clientCertificate`); an HTTP request's is the
signed-in passkey the door minted into its capability (`log:passkey`), on reads as well as
writes. Anyone else is `principal=anon credential=https://ikigai-rs.dev/ns/log#anonymous` — explicitly, so "nobody said
who" is in the record, and with nothing that identifies the caller. A `?principal=` a reader
types, or a `principal` argument any client sends, is never written as one (ledger #864, R6).
gonk installs no kernel tracer: the principal comes from the capability each door minted, not
from a process-wide setting.

A refusal the door kernel makes before dispatch (a capability floor, a name nothing binds)
writes no line. A foreign `Host`, a cross-site write and (ledger #880) a GET another page loads
are refused at the EDGE, before the kernel, and the edge writes their line itself (ledger
#894): `outcome=denied dur=0`, under the IRI the route table would have mapped the path to,
with the query in `q` and the anonymous caller whatever cookie it carried (a refused request's
session is not believed). No entry ever carries a cookie, a token or a form body.
`gonk.log.access = false` turns the door lines off; [`src/access.rs`](src/access.rs) has the
rest.

**The segments.** `log.toml`, then `gonk.log.toml`, in the ikigai config home configure them
(`directory`, `level`, `destination = "off"`, `[seal]`, `[rotation]`); with neither, they are
in `gonk/log/` at the default level. Reading them is the owner's: `urn:log:segments`,
`urn:log:verify` (the hash chain, across rotations and restarts), `urn:log:<segment>` and
`urn:log:config` answer the socket, and need `urn:cap:log:*`, which no grant may carry — the
HTTP door answers `403` and the QUIC door refuses, as for the backup. ⚠ **The backup does not
include them**: they live outside the store. Their chain is their own tamper evidence, but a
lost disk loses them, so copy `gonk/log/` beside the archives if the record must outlive the
machine.

★ **The Queue badge's poll is sampled** (ledger #767). Every open page fetches
`/queue/depth` every ten seconds, so one forgotten tab wrote 360 lines an hour into a file
launchd never rotates — 64% of the live log's lines on 2026-10-10. A poll now writes its line
only when it fails, when it takes a second or more (so the `dur=[0-9]\{4,\}` grep above still
finds every slow one), or when that poll has written no quiet line for ten minutes, to show it
is alive. The sample is per polled resource and by time (ledger #1718): the Queue badge, the
header's Layers count, an open Layers page's three-second poll and every page's once-a-minute
`/instance` check (ledger #375) each write one quiet line per ten minutes, however many pages ask. Every other request is still one line. Rotation is the
segment's (`[rotation]` in `gonk.log.toml`), sealed and verified by `ikigai-log`.

### Reads after an upgrade

Ask `Source urn:iki:gonk:upgrade:timing` over the owner socket. Add `as=application/json`
for JSON. Like `urn:iki:gonk:upgrade:status`, it needs `urn:cap:gonk:system:read`. Startup
only says how to ask. If a report is already running, try again in three seconds.

With the file log on, gonk records its version and commit at each start. The report compares
the running build with the last different one, even across restarts and log rotations. A
`log:ProcessStart` with a different `pid` clears the previous build until a start entry gives
the new one. A rotation repeats the same process ID and keeps the build. Lines from a release
that wrote no build entry count as having no version, as do lines before the first known
build. If the running build's entry was lost with an older segment, gonk can still identify
its reads after the most recent process start.

Only successful Source reads count. The log cannot identify cache hits. A read under 1 ms
(`dur=0`) counts as quick and stays out of the median and the 90th percentile, the boundary
of the slowest tenth. Each row shows both builds' counts, times and shares of quick answers.
If the quick share fell by at least a quarter, gonk may be recomputing the answer more often.

Each build needs at least 30 reads of that kind, including at least 10 that took 1 ms or
more. The report counts the groups that have fewer, and their reads, and does not judge them:
a page that nearly always answers in under 1 ms is one of these. It lists a read
when the running build's slowest tenth took at least 100 ms and at least twice as long as
before. If all the earlier reads were quick, there is no earlier time to double. Those reads
still qualify at 100 ms with 30 earlier reads and the usual counts on the running build.
They appear in `no_longer_quick` in JSON. The slowest reads come first.

gonk groups reads by the most specific template in its hub and HTTP catalogs. For example,
`urn:iki:ledger:next` and `urn:iki:ledger:default:next` share one row,
`urn:iki:ledger:{ledger}:next`. Only known local patterns can appear. Configured bindings,
mounted peers and unknown names count as “other names” and are never judged. The report
omits clients, principals, addresses, arguments, ledger names, browse roots and script names.

A separate thread scans lines newest first, up to 256 MB (256,000,000 bytes) and 14 days.
It skips a line with an older timestamp and stops at a segment whose own date is older
than the cutoff. The report says which limit stopped it. Log sampling, changes in workload
and the estimate of quick answers can all affect the comparison.

## Upgrading past audit round 4 (ledger #864)

What changed for an operator, in one place (ledger #864, #805, #816, #799):

**Now refused at startup**

- a `grants.json` grant naming a door's marker (`urn:iki:gonk:door:*`: a refusal, or the
  other-page label of ledger #880) or a
  QUIC client's name (`urn:iki:host:gonk:client:*`, or the old `urn:iki:gonk:client:*`) —
  both are computed by a door, never granted;
- an ARMED reviewer (`gonk.review.arm = true`) whose net grant names a host other than the
  one `gonk.mount` dials — `urn:cap:net:localhost` for a `quic://127.0.0.1:…` peer is the
  usual case. Write `urn:cap:net:<the mount's host>` (the refusal prints the stanza).

**Now refused at use, where it used to work**

- ⚠ **a net grant for another host.** A passkey or certificate whose grant holds
  `urn:cap:net:localhost` while the mount is `quic://127.0.0.1:4433` could explain and review
  through the kernel's prefix match on browse's wildcard; the mount now refuses it by name.
  Re-mint the role (`passkey invite <name> --browse derive --force`, which names this server's
  mount host and prints what it replaced) or edit the token in `grants.json` — it is re-read
  per request, no restart;
- the backup family on any grant, per connection and per request, not only at startup;
- a foreign `Host` (any method) and a cross-site write, before anything runs, the pages and
  the passkey ceremonies included: a `421 Misdirected Request` for the foreign `Host` (since
  ledger #2) and a `403` for the cross-site write;
- (ledger #880) a GET another page LOADS (an image, a `fetch`, a frame) from another site or
  another localhost port: a `403` at the edge. A GET another page NAVIGATES to gets only the
  read half of the caller's grant, so a link to an explanation from another page answers
  `403` and says why; open it from gonk's own page or type the address;
- a write whose `author` is not its own principal and is not enrolled in the participants graph,
  on every route (since ledger #2836 plain text too, and the client's own old spelling);
- a raw write to `urn:iki:alias:graph` or `urn:collab:participants` (ledger #2836).

**Moved**

- the QUIC door's default port follows the HTTP port. A server started with `--port N` (or
  `gonk.port = N`) and an enrolled certificate now listens on UDP `N`, not 1060 — clients of
  such a server connect to `N`. A server on the default port is unchanged;
- `client add --force` keeps the client's identity (it replaces the grant); `--rotate`
  replaces the identity.

**New surface**: `client list`, `client remove <name> | --fingerprint <fp>`, `client add
--rotate | --port | --quic-bind`, and `--config-home`, `--data-home`, `--store` (see [Install
and run](#install-and-run)). The access log names a QUIC request's client as its `principal`.

## Not built

- **Layer bindings (ledger #1190) have no status resource and no `urn:iki:gonk:feed`.** A
  binding says what it does on stderr (once per distinct problem); the change feed of ledger
  #1144 is not built from the mirror's listener here. Nor is an auto-take policy, nor a way
  for a gonk to ask the layer door who it is (a lost-reply take before this server's first
  take cannot be told apart from someone else's).
- **No manifold-driven forms yet.** The forms are hand-written in the stylesheet. They post
  only actions and inputs the ledger declares, and `/act` refuses anything else, but a new
  ledger input does not appear on the page until the stylesheet names it.
- **No graph visualization**, no live updates (a change made elsewhere shows on the next
  load), and no page without JavaScript for the in-place forms.
- **No certificate lifecycle beyond the commands.** `client list`, `client remove` and
  `client add --rotate` exist; there is no CA, no expiry and no distribution. See the QUIC
  section for what admission means.
- **No live reload of trusted certificates.** Grants and enrolments are re-read per QUIC
  connection; the certificate set is read at startup.
- **One trace per door.** A traced call through a door records the forward, not the hub's
  resolution beneath it.
- **No browse graph on the `/sparql` page — the join is reachable, the EDITOR is not where.**
  Since `ikigai-store` 0.2.5 a scoped read takes a set of graphs, so the join runs through
  every door: the socket door's owner holds root, and a QUIC certificate or a passkey identity
  whose grant carries both read tokens runs it with no root anywhere — over HTTP as the
  store's own resource under **this server's** mechanical path mapping
  (`GET /iki/store/graph-select?graph=<A>%20<B>&query=…` on port 1062, which
  `the_join_runs_through_the_http_door_under_a_signed_in_grant` drives end to end). ⚠ An
  earlier revision credited that path to `ikigai-web`. It is gonk's own door's mapping;
  `ikigai-web` writes the whole IRI in the path instead (`GET
  /urn:iki:store:graph-select?graph=…`, over a `mount = "prefer urn:iki:store:=…gonk.sock"`
  line), and mixing the two spellings earns a 404 that reads like a missing resource. What is
  not built is the join from the PAGE: the editor's box picks a LEDGER and the query runs
  against that ledger's graph alone, so `urn:iki:browse:graph:default` is invisible there
  whatever tokens the caller holds. A graph selector rather than a ledger selector is what
  that would take, and it is its own decision — the page would have to offer the graphs a
  capability can read (`urn:iki:store:graphs` answers exactly that) rather than the ledgers.
- **No refusal for a graph outside the set.** `GRAPH <other>` inside a scoped read matches
  nothing rather than erroring, so a query naming a graph the `graph=` argument left out is
  answered, emptily. `ikigai-store` reports it; nothing here can see it.
- **No archived explanation without a net grant.** `urn:repo:{root}:explain` is ONE action
  whether it derives or serves an entry the archive already holds, so the `urn:cap:net:*` it
  declares is required either way. `version=` provably derives nothing (`ikigai-browse`
  answers `NotFound` on a miss rather than falling back to a model), so through that ROW there
  is still no way to grant "may read what was already paid for" without also granting "may
  spend". ★ Since the graph decision there is a way around it that is not a hole:
  `--browse-graph read` reads the archive as QUADS through `urn:iki:store:graph-select`, with
  no net grant — the text without the spending. It is not the browse face (no rendering, no
  `version=` resolution, no file), so the grain the HTTP browse face has to answer is
  narrower than it was, not gone.
- **No explanation archive to start from, and no sync with one.** A gonk with browse roots
  configured begins with an empty browse graph and pays in inference for the first explanation
  of everything. An archive another host already derived over the same directories can be
  CARRIED in — see *Importing an archive from another host's store* — but that import is a
  one-shot: it is an operator running a tool with the server stopped, not a subscription.
  Anything the source derives afterwards stays there until the import is run again, and
  nothing here notices the difference. ⚠ Two hosts serving the same roots from two archives
  therefore DIVERGE silently, which is an argument for retiring the source rather than
  running both.
- **No rate limit on derivation.** The bounds on spending are the per-call `max_tokens`
  ceilings, the archive (once per content version, reused forever), and who holds a net
  grant. Nothing counts calls or spend over time; `ikigai-throttle`'s `RateLimit` overlay is
  the shape that would, and it is not linked.
- **No trace across the mount for a first call.** The tracer is forwarded to the peer only
  when it is already connected, because `set_tracer` is called on the resolve path and
  dialling from there would turn `trace` into a connect attempt.
- **Coarse browse invalidation.** One golden thread per ROOT: any change under a root
  recomputes every cached read of it. A per-file thread would have to be built from the file's
  own IRI, and the percent-encoding that produces it is private to `ikigai-browse`; a thread
  computed one way at the read and another way at the cut is worse than invalidating too much.
- **Backups sit on the disk they protect.** Off-machine is a separate decision and has not
  been made. `urn:iki:gonk:backup:archive:{name}` is what makes one copyable through the
  socket without linking a filesystem family into the process that holds the dataset, so the
  mechanism exists and the policy does not.
- **No encryption at rest.** An archive is mode `0600` and is the whole dataset in one file —
  every graph the per-graph capabilities exist to separate.
  [`ikigai-encrypt`](https://github.com/ikigai-rs/ikigai-encrypt) is the shape that would fix
  it and is not linked.
- **A backup is whole, never incremental.** Five rotations of the whole dataset, on a store
  measured in megabytes. Nothing here would scale to a store measured in gigabytes: the dump
  is materialized in memory and ordered, which is what buys byte-identical archives.
- **No RocksDB checkpoint.** The fast, engine-coupled snapshot (hard links, consistent,
  opaque) is the right tool before a risky migration and is not built; the portable RDF
  archive is the one that still works when the engine has moved or the store will not open.
- **A restore does not adopt.** It builds a store beside the live one and tells you what it
  verified; swapping it in is manual, with the server stopped.
- **No fetching in the server.** gonk browses what is on disk and watches it; it never pulls.
  Keeping managed checkouts current is `ikigai-gonk checkout --all` on a timer (see
  *Keeping them current*), a command outside the server.

The page's htmx is htmx 2.0.4 (Zero-Clause BSD), `ikigai-ui`'s vendored copy, pinned by digest and by the page's `integrity=`.

## Linking Git evidence to code

Item pages recognize full `urn:git:commit:<sha>` and `urn:git:blob:<sha>` IRIs in
`about` targets and close evidence, including evidence retained after reopening.
Configure local clones and optional web URL templates in `config.toml`:

```toml
gonk.repository = "core=~/git/ikigai-core"
gonk.repository.commit = "core=https://github.com/ikigai-rs/ikigai-core/commit/{sha}"
gonk.repository.blob = "core=https://github.com/ikigai-rs/ikigai-core/blob/{commit}/{path}"
gonk.repository.file = "core=https://github.com/ikigai-rs/ikigai-core/blob/HEAD/{path}"
```

Each key is repeatable, keyed by repository name. `{sha}` is the object's full SHA;
for blobs, `{commit}` and `{path}` name its first appearance in retained reachable
history. `gonk.repository.file` takes `{path}` only: it is where a working-tree file IRI,
`urn:repo:file:{name}/{path}`, resolves when the viewer may not read the browse root of that
name (or there is none). Each path segment is URL encoded. Templates must use HTTP or HTTPS, without
credentials. Unknown names, duplicate names/templates, missing directories and unknown
placeholders stop startup. Repository map changes take a restart.

Configured repositories are searched in configuration order, followed by the browse roots.
For a browse root without an explicit commit or blob template, links use the GitHub
repository resolved from its `remote.origin.url` or `gonk.browse.github` override:
`{repository}/commit/{sha}` or `{repository}/blob/{commit}/{path}`. Each explicit template
wins independently. Other origins supply no external fallback.
A `gonk.browse.root` also supplies a local fallback when no external link is available:
the link opens gonk's object view, which identifies the commit or shows the blob's
historical file contents. Its separate
"current working tree" link explicitly names that destination; the commit view does not
show a diff. A blob without a path in retained history is identified without file contents.

### Resolving a name: `/resolution/iri/{iri}`

Stored text keeps the NAME, never a URL. A full IRI in an item's body or comments
(`urn:git:commit:<sha>`, `urn:git:blob:<sha>`, `urn:repo:file:{root}/{path}`,
`urn:iki:ledger:{ledger}:item:{id}`, `urn:layer:{layer}:entry:{id}`, any other `urn:` or
`tag:` IRI) and a `gh:{owner}/{repo}#{n}` alias link to `/resolution/iri/{iri}`, the IRI
percent-encoded as one segment. Rendering does no lookup. When the link is followed, gonk
resolves the name under the viewer's own grants: a Git object as `about` links do; a file to
browse when the viewer may read the root, else to the root's `gonk.repository.file` template;
a ledger item when the viewer may read the ledger; a layer entry when the viewer may read the
layer on the Layers page; a `gh:` alias to its GitHub issue. Any other name is unknown.

For now the answer is a `200` page with an instant refresh to the target and a visible link
(ikigai-web lets only a write's answer redirect); the target is always a gonk path or a
configured template, never a URL taken from the name. An unknown name and a name the viewer
may not read get the same `404`.
An external blob template using only `{sha}` can link such an object directly.

Resolution requires the viewer's `urn:cap:browse:read:<name>` (or the all-roots grant)
**and** `urn:cap:exec:read:git`, which ikigai-repo requires. No grant is minted or widened by
rendering a page. Clones are queried through ikigai-repo, with no network fetch. Positive
lookups are cached by full SHA; missing objects can be retried after they arrive. Wrong
object types, unreadable clones, invalid IRIs and unresolved objects remain plain text.
Only a configured clone that is also the same named browse root has a local fallback.

## Page budgets

Run `cargo test --locked --test page_budget -- --nocapture` to see each measurement
as **actual/limit**. The same test runs in CI with `cargo test`. Elapsed time is
informational. A missing page, asset, poll or budget fails the test.

The test serves a scratch store on a private loopback port. It renders the default
50-row list over 5,000 items, one long item with 100 comments, a full review Queue,
the Dashboard, and the decision page over the same ledger with the Queue's row (after the Queue,
so its counts are in the Queue's memo). Each page starts with an empty client cache. The server is
shared in that order, so later reads can hit the server cache.

- `raw` counts the page or poll body in bytes. The door currently answers
  `Accept-Encoding: gzip` with identity. For a repeatable compression comparison,
  `gzip` measures that body with flate2's default gzip level after substituting
  a fixed value of the same length for the random server instance ID.
- `js` and `css` count external script and stylesheet body bytes. `wire` totals
  the actual HTTP responses, including headers and all first-load requests.
- `requests` counts GETs. The test follows the HTML's resources and htmx load
  triggers and replays the localhost session check and initial revision read from
  `web/gonk.js`. Keep the replay in sync when adding JavaScript requests.
- `calls` counts hub kernel trace events, including cache hits. Each poll row
  measures one unchanged request. The list and item read the same revision.
  The Queue badge and instance check are shared across pages. The decision page's poll (`/rev/decision`) reads only memory: zero calls. The Dashboard
  sends the chart's previous ETag and expects a 304 with no body.

For an intentional increase, inspect the extra work first. In
[`tests/page-budgets.toml`](tests/page-budgets.toml), change only the affected
`[last measured, maximum]` pairs. Record the new measurement, allow about 10%
headroom rounded to a whole number, and explain the increase in the section's
comment. Keep zero limits and one-request polls tight. Rerun the command twice
and include the matching figures and reason in the pull request.

## Accessibility

The browser face aims at WCAG 2.2 AA and makes no conformance claim.
[ACCESSIBILITY.md](ACCESSIBILITY.md) says what is in scope, what has been tested and with what,
the barriers we know about, and how to report one (an issue with the `accessibility` label).

## License

MIT OR Apache-2.0.
