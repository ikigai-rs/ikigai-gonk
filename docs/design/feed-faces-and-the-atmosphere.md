# Feed faces from one graph, and publishing and reading on the Atmosphere

Ledger item `default#5007`. A design spike: this note, with decisions for the owner. It builds
nothing, publishes nothing and posts nothing, on atproto or anywhere else. Every public presence
described below is a proposal that waits for a decision.

Read on 2026-12-16. Where a claim rests on a page I could not read, or on memory, it says so.
Nothing here was measured; section 7 says what a measurement must show.

## 0. What prompted it, and what I could and could not confirm

The prompt was two public posts: the Google Open Source blog offering "Subscribe on the
Atmosphere" beside RSS, and a reader that resolves a bare handle URI to a DID and then to a
`site.standard.publication` record.

- I confirmed the blog's sidebar widget text: "Follow this blog in any standard.site-compatible
  AT Protocol reader by pasting the blog URL or publication URI", with the handle
  `opensource.google` (`https://opensource.googleblog.com/`, read 2026-12-16).
- I could **not** find a post of that title (the blog's own search returned nothing), and I did
  not confirm that its whole archive is on its data server, or the reader's behavior. Those are
  the item's claims about other people's products; the design below needs none of them. It needs
  only the lexicons and the protocol, which I did read.

## 1. Sources

| Source | Read | Used for |
| --- | --- | --- |
| `https://standard.site/` and `/docs/{introduction,lexicons/*,verification,permissions}/` | 2026-12-16 | the lexicons, verification, permission sets |
| `https://tangled.org/standard.site/lexicons` (README and the four `.ts` sources) | 2026-12-16 | exact fields, constraints, record keys |
| `https://atproto.com/specs/{did,handle,oauth,record-key,repository,sync}` | 2026-12-16 | identity, resolution, OAuth profile, firehose |
| `https://github.com/bluesky-social/jetstream` and `https://bsky.network/docs/jetstream/` | 2026-12-16 | filtering, cursors, limits |
| `https://github.com/bluesky-social/pds` | 2026-12-16 | what self-hosting asks of us |
| `ikigai-feed` 0.7.0 README (crates.io) | 2026-12-16 | the graph form and its mapping table |
| `ikigai-layers` 0.14.1 README, `src/feeds/{graph.rq,atom.xsl}` (crates.io) | 2026-12-16 | the feed layer, its `graph` and Atom faces |
| `ikigai-name` 0.10.0 and `ikigai-secret` 0.6.0 READMEs (crates.io) | 2026-12-16 | where resolution and keys belong |

Not read, so not relied on: the atproto rate-limit page (it redirected and returned an empty body),
`plc.directory`'s limits and the did:plc specification, the `com.atproto.repo.*` XRPC reference
(the write calls in section 4 are named from memory and must be checked before a build),
granular OAuth scope syntax, and `theme.basic`/`authFull` sources.

## 2. Outbound faces from one graph (question 1)

### 2.1 What exists

A feed layer already serves its entries as one graph: `urn:layer:{layer}:graph`, in ikigai-feed's
form (`rss:item`, `rss:title`, `content:encoded`, `dcterms:issued`, `dc:creator`,
`dcterms:subject`, `dcterms:isPartOf`), from one SPARQL CONSTRUCT (`src/feeds/graph.rq`). It
already serves an Atom face, `entries as=application/atom+xml`, but that face comes from the
`entries` SELECT through `atom.xsl`, **not** from the graph. So today there are two readers of
the same stored entries (the CONSTRUCT and the SELECT) and a third would be a third copy of the
mapping. That is the thing to avoid.

Neither `graph.rq` nor `atom.xsl` mentions a license or rights: an Atom face of a public feed
carries no license today. (Checked by grep, `ikigai-layers` 0.14.1.)

### 2.2 The design

The graph is the only source. Every face is a transreption of the graph (or of one entry's
subgraph), declared lossy, in the direction ikigai-feed already uses for the reverse.

```text
entry (stored, host-stamped)
   └─ graph (ikigai-feed form, one CONSTRUCT)          urn:layer:{layer}:graph
        ├─ RSS 2.0     application/rss+xml             transreptor: text/turtle -> rss+xml
        ├─ Atom 1.0    application/atom+xml            transreptor: text/turtle -> atom+xml
        └─ document    application/json (site.standard.document), one per entry
```

Names, singular and type first, with the partition key last: a face is
`urn:gonk:feed:{feed}:graph` with `as=` for the syntax (the layer's own shape, so no new verb),
and the per-entry record is `urn:gonk:feed:{feed}:entry:{key}:document`, where `{key}` is the
entry's key as ikigai-feed defines it (its IRI, else its link). The prefix `gonk` versus
`layer` is Decision 1.

Round trip is the test that proves "never three copies": `lift(rss(G))` and `lift(atom(G))`
equal `G` on the preserved fields, with ikigai-feed itself as the checker. A mapping that
cannot pass it is wrong in one place, not three.

### 2.3 What is lossy, by direction

Graph to syntax (outbound):

| Graph field | RSS 2.0 | Atom | `site.standard.document` |
| --- | --- | --- | --- |
| `rss:title` | `title` | `title` | `title` (max 500 graphemes: longer is cut and flagged) |
| `rss:description` | `description` | `summary` | `description` (max 3000 graphemes) |
| `content:encoded` | `content:encoded` | `content` | `textContent` after stripping markup; `content` left out |
| `rss:link` | `link` | `link rel=alternate` | `site` + `path` (split on the publication URL) |
| `dc:identifier` / item IRI | `guid` | `id` | none; the record's own AT-URI is the id |
| `dcterms:issued` | `pubDate` | `published` | `publishedAt` (**required**) |
| `dcterms:modified` | `atom:updated` | `updated` | `updatedAt` |
| `dc:subject` | `category` | `category` | `tags` |
| `dc:creator` | `author`/`dc:creator` | `author` | `contributors` only when a DID is known (see 2.4) |
| `dc:rights`, `iana:license` | `copyright` (channel), `atom:link rel=license` | `rights`, `link rel=license` | **no field** |
| `enc:enclosure` | `enclosure` | `link rel=enclosure` | `coverImage` only for an `image/*` blob under 1 MB |
| `dcterms:source`, `dcterms:relation` | `source` | `source`, `link` | `links` (open union, no members defined) |

Syntax to graph (the lift, which ikigai-feed does): the form keeps its listed fields and drops
the rest (iTunes, MediaRSS, unknown extensions); ikigai-feed declares itself lossy for this
reason. For the reverse, a `site.standard.document` lifts to an item whose key is its AT-URI
(an absolute IRI, so key rule 1 applies); `content` (an open union we do not know) and
`labels` are dropped on lift; `bskyPostRef` is kept as `dcterms:relation`.

What no direction can carry: reader counts (a feed layer deliberately has none), a layer's
SKOS scheme beyond the term (RSS and `tags` flatten `skos:broader`; Atom keeps only the term
and optional scheme IRI), and the host's sequence number (`ik:seq`), which is a cursor and
not an identity.

### 2.4 Attribution and license

- **License.** Today none travels. The channel's license is one fact about the feed, so the
  graph states it once on the channel, `dc:rights` (text) and `iana:license` (IRI), both already
  in ikigai-feed's form: no new term. RSS carries it as `copyright`, Atom as `rights` and
  `link rel=license`. A per-entry license (an entry from a third party) is `dc:rights` on the
  item and overrides the channel's. `site.standard.document` has **no** license field, so it
  cannot travel in the record; it travels in the canonical page the record verifies against
  (the document's `<link rel="site.standard.document">` page already has to exist), plus a
  line at the end of `textContent`. A record without it is not an exception to the rule, it is
  a face that cannot carry it, and the note says so.
- **Attribution.** `dc:creator` today is "the stamp the host wrote": a principal of the ledger,
  possibly a person's name. A public face must not publish a principal. The rule: a public face
  names the **publisher** (the feed's own identity) as the author, unless the entry's author
  has been explicitly marked public in the feed's configuration, in which case their chosen
  display name is used. For `contributors` a DID is required; we have a DID only for the
  publisher, so entries carry none until an author opts in with their own.
- **Authority.** Each face states the same canonical URL for the entry, so a reader following
  the RSS, Atom or atproto face finds one page and one license.

## 3. The `site.standard` lexicons (question 2)

Versions and stability: **none is stated.** No lexicon carries a version, the repository has no
tags or releases, and the site says "minimal governance" and that "the schema evolves as the
ecosystem does". The only markers are "New" and "Updated" badges on the docs pages. So a
build must pin by validating against a copy of the lexicon JSON it vendored on a date, and
treat any later change as a diff to review, never as an automatic update. Repository:
`tangled.org/standard.site/lexicons` (MIT; not GitHub).

All record keys are `tid`.

### `site.standard.publication`

| Field | Required | Our source | Note |
| --- | --- | --- | --- |
| `url` | **yes** | the feed's public base URL | no trailing slash |
| `name` | **yes** | `rss:title` of the channel | 500 graphemes |
| `description` | no | channel `rss:description` | 3000 graphemes |
| `icon` | no | none (no image in the form) | needs a blob upload; needs `enc:enclosure` on the channel |
| `basicTheme` | no | cannot fill | four colors; we have no theme in the graph; omit |
| `preferences.showInDiscover` | no | decision | default true; set false until the owner decides |
| `labels` | no | cannot fill | self-labels; omit |

Verification is part of the contract: the domain must serve
`/.well-known/site.standard.publication` returning the publication's AT-URI. So publishing
needs a web change on the public host as well as a repo write.

### `site.standard.document`

| Field | Required | Source | Gap |
| --- | --- | --- | --- |
| `site` | **yes** | the publication's AT-URI | |
| `title` | **yes** | `rss:title` | length limits |
| `publishedAt` | **yes** | `dcterms:issued` | |
| `path` | no | `rss:link` minus the base | |
| `description` | no | `rss:description` | |
| `textContent` | no | stripped `content:encoded` | no length limit stated |
| `tags` | no | `dc:subject` | no `#`; 128 graphemes each |
| `updatedAt` | no | `dcterms:modified` | |
| `coverImage` | no | `enc:enclosure` image | blob upload |
| `contributors` | no | `dcterms:creator` as a DID | **needs a vocabulary term** or an existing DC one (below) |
| `content` | no | none | open union of unnamed types; leave out |
| `bskyPostRef`, `labels`, `links` | no | none | cannot fill |

**Needs a vocabulary term.** None of it is a new class. Two links want a published term:
(a) an author as a DID: `dcterms:creator` with an IRI object (`did:plc:...`), which Dublin Core
terms already defines, so this is a use, not a mint, and ikigai-feed already says it mints
nothing; (b) the AT-URI of the record, as `dcterms:hasFormat` or `owl:sameAs` from the item.
If neither fits, the fallback is a term in an ikigai vocabulary, and that is a decision, not
something to do silently.

### `site.standard.graph.subscription`

`publication` (an AT-URI, **required**, of a `site.standard.publication` record) and
`createdAt` (optional). That is the whole record. It is the one record in this note that tells
the world something about a **reader**, which is why section 6 is separate.

Others in the set (read, not used): `graph.recommend` (a document AT-URI and `createdAt`,
both required), `theme.basic`, `theme.color`, and two permission sets,
`authFull` (create, update, delete on publication, document, subscription, recommend) and
`authSocial` (subscription and recommend only).

## 4. Publishing (question 3)

**Nothing here is done in the spike.** The proposal assumes a public presence only after
Decision 2.

### 4.1 Identity

| Option | For | Against |
| --- | --- | --- |
| `did:web:ikigai-rs.dev` | no directory in the path; DID document is a file we serve | atproto supports hostname DIDs only; "no mechanism for migration or recovery if you lose the domain" (spec); handle and identity are the same domain |
| `did:plc` with our domain as the handle | recovery and migration through rotation keys; the handle can change without changing the identity | depends on the PLC directory service operated by a third party; rate limits and policy unread (not in the pages I got) |

Recommendation: **`did:plc`, handle set to our domain by DNS TXT** (`_atproto.<domain>`). Our
rule for names elsewhere (ikigai-name) is that an identifier outlives the machine and the
domain that first served it, and `did:web` ties it to the domain by construction. The cost is
a dependency on a directory we do not run; the exit is that rotation keys let us move.

### 4.2 Data server

| Option | For | Against |
| --- | --- | --- |
| self-hosted PDS | our repo on our machine | public IPv4, ports 80/443, a wildcard DNS name, SMTP, invite codes, patching; the project does not support an operator's own reverse proxy; weeks of ops for one account |
| hosted account on another operator's PDS | nothing to run; start now | that operator holds the repo and signing key until we move |

Recommendation: **a hosted account first, with a documented migration to a self-hosted PDS**
(account migration is documented by the PDS project). One publication is a few hundred
records a year. Trigger to self-host: a second publication, or the hosted operator's terms
changing. The repo's signing key (`#atproto`) lives on the PDS in either case; what we hold
is the **rotation key** and the OAuth client key.

### 4.3 Credentials (a `## Tokens` summary for the build)

Proposed: atproto OAuth, confidential client. The spec requires DPoP for every client
(server nonces, a unique `jti`), PKCE `S256` and PAR; a confidential client signs with
`private_key_jwt` (ES256) and its sessions are bound to that key (removing it from the
client metadata revokes them). Access tokens are short (the spec says under 30 minutes);
a confidential client's refresh token lasts at most 180 days, single use.

So the credential is **holder-bound twice**: to the DPoP key the session was created with and
to the client key. Both live in the ikigai-secret keystore. A one-time consent by the account
owner in a browser creates the session; after that gonk refreshes it unattended. Refresh is
single-use, so the refreshed token is stored before it is used, behind a lock.

**An app password is not proposed.** It is a bearer token; the OAuth spec itself calls the
transitional scope "equivalent to the previous 'App Password' authorization level" and says
the goal is to remove it.

The scope: the narrowest that creates, updates and deletes our two collections. The
`include:site.standard.authFull` set also covers subscription and recommend records, which a
publisher does not need. Granular repo scopes exist in the OAuth profile but I did not read
their syntax; the build item verifies it.

### 4.4 Keys and the keystore (a gap)

`ikigai-secret` 0.6.0 stores any named bytes through its `Backend` trait, but
`urn:secret:generate` mints only `ed25519` and `age`. atproto rotation keys are secp256k1
or P-256, and the OAuth client key is ES256 (P-256). So storing is supported and generating is
not: the build needs either P-256 and K-256 key types in ikigai-secret, or a one-off key made
elsewhere and imported. Recommendation: add the key types to ikigai-secret (a bounded item),
because an imported key leaves a copy.

### 4.5 Keeping records in step

The graph is the truth, the repo is a projection of it.

- **Record key.** Derive it, do not store it: a TID whose timestamp is the entry's
  `dcterms:issued` and whose clock bits are a hash of the entry key. The key is then a pure
  function of the entry, a lost mapping cannot happen, and a rebuild writes the same keys.
  (A TID is a 13-character timestamp key; collisions need the same microsecond and the same
  hash bits, so the build checks for one and refuses.) The alternative is a stored mapping;
  Decision 4.
- **Create and update** are one operation: write the record at its derived key. A change to the
  entry produces a different record body; an unchanged one produces the same body and is
  skipped by comparing a hash of the body we last wrote, kept in the ledger beside the entry.
- **Delete.** An entry withdrawn from the feed deletes its record. Say plainly to the owner
  that deletion removes it from our repo, not from relays, archives, or anyone's copy.
- **Reconcile.** A periodic and a startup diff: list our collection, compare with the
  graph, fix the difference. It is what repairs a failed write, so there is no queue to
  trust.
- **Order.** Publication first, then documents; delete documents before a publication.

## 5. Reading (question 4)

### 5.1 Resolution

For a bare handle URI such as `at://opensource.google`:

1. **Handle to DID**: `_atproto.<handle>` TXT (`did=...`) and `https://<handle>/.well-known/atproto-did`;
   when both answer and disagree, DNS wins (spec). Syntax-check first (ASCII, lowercase, at
   most 253, no disallowed TLDs).
2. **DID to document**: the DID document must claim the handle back (`alsoKnownAs`); if not,
   the handle is invalid and only the DID is kept.
3. **Document to data server**: the `#atproto_pds` service endpoint (HTTPS).
4. **Publication records**: list the collection `site.standard.publication` in that repo
   (a public read, no credential).
5. **Verify**: for each publication, fetch the `url` plus `/.well-known/site.standard.publication`
   and compare the AT-URI it returns. An unverified publication is shown as unverified, never
   silently trusted.

Canonical form: `at://{did}/site.standard.publication/{rkey}`. The handle is a display name and
is rechecked, never stored as the identity. A blog URL works too: fetch its `.well-known`
and read the AT-URI.

### 5.2 One DID, several publications

A repo may hold several publication records (the key is a TID). The rule:

- exactly one: use it;
- several: keep those that verify (step 5); if exactly one has a `url` whose host is the handle
  or its registrable domain, use it;
- otherwise **ask the person** and show each publication's name and url. Never pick the first.

A subscription to a bare handle is stored as the choice made, not as the handle: the handle
may later point to another set.

### 5.3 Where it lives

| Home | For | Against |
| --- | --- | --- |
| `ikigai-feed` | the graph form is there; documents lift into it | it is pure and wasm-ready; this adds network, DNS and credentials |
| `ikigai-name` | handle to DID is persistent-identifier resolution | `urn:name:*` resolves a curated registry we own, and refuses what breaks its promise; atproto resolution is live, federated and cached for minutes; different job despite the similar shape |
| a new public `ikigai-atproto` | resolution, record reads, the document lift, later the writer; one place for the protocol | a new crate |

Recommendation: **a new public `ikigai-atproto`**, whose lift writes ikigai-feed's form and
which depends on ikigai-feed (not the reverse). ikigai-name is unchanged. This is a
recommendation only: ikigai-feed and ikigai-name are read-only for this spike.

## 6. Privacy (question 5)

A `site.standard.graph.subscription` in a public repo tells anyone who looks who follows what,
and a relay replicates it. Nothing here may track individuals.

**Default: a subscription is a local fact.** A reader's subscription is a row in the reader's
own store (private to that reader), made without writing anything to atproto. Reading a
publication needs no credential, so a subscription needs no account.

- **Shared fetching.** Our server fetches a publication once for all its readers (one cached
  copy, like a feed layer), under a generic client name, so neither the data server nor the
  publisher can tell who among us follows what, nor how many.
- **No counting.** We do not crawl subscription records to count or list followers of our
  own publication, and our faces keep no reader counts (as a feed layer already does not).
- **Opt in to write one.** Per subscription, never a global setting, behind a screen that says
  in plain words that the record is public and who can see it. It is written under the **reader's
  own** atproto OAuth session (DPoP-bound, `authSocial` scope or narrower), never by our
  service identity, and removing the subscription deletes the record. The screen also says
  that a delete does not recall copies.
- **The reader's session** is the reader's credential: stored only if they agree, and
  dropped when they sign out.

## 7. Freshness and cost (question 6)

### Outbound

Hang every face from the graph's own dependency thread, so a change recomputes only what read
it. A feed layer already does it for the graph: the reads hang from the say thread, a publish
cuts it, then recomputes the default page and the graph once for every reader. The faces
read the graph and nothing else, so one say recomputes: the graph, then RSS, Atom, and each
document record that read it.

The honest limit: the thread is **per feed**, so one say marks all of a feed's per-entry
documents stale, not just one. That is cheap (a string transform each), but a repo write is not.
So the recompute is not what we bound: the **write** is, by comparing the body hash with the last
written one (4.5), so an unchanged document costs no request. I did not measure either the
recompute or the write amplification; build item 8 does, and it fails if one say to a feed
of N entries makes more than one write.

### Inbound

| Way | For | Against |
| --- | --- | --- |
| poll `listRecords` per publication, cursor kept | no third party beyond the data server; a conditional read per publication | one request per publication per interval |
| Jetstream, `collections=site.standard.document` and `dids=` the subscribed set | live; no per-publication requests | an unauthenticated live tail run by one operator; JSON events are not signed records; limits: 100 collections, 10,000 DIDs per subscription; at-least-once delivery |

Recommendation: poll first (fewest moving parts, nothing is lost when a stream drops). Move to
Jetstream when the subscribed set passes a threshold we measure. Treat each Jetstream event as
a hint and fetch the record by its AT-URI before lifting, since the event is not the signed
record. Dedupe by AT-URI: delivery is at-least-once.

Rate limits: **unknown to me**; the page returned nothing. A self-hosted PDS has its own
(`PDS_RATE_LIMITS_ENABLED`), and relays throttle hosts whose account counts grow abnormally
(not relevant to one account). Fix numbers only after reading the documented limits.

## 8. Resource map

| Resource | Kind | Reads | Cached on |
| --- | --- | --- | --- |
| `urn:gonk:feed:{feed}` | set (a feed's channel) | stored entries | the say thread |
| `urn:gonk:feed:{feed}:entry:{key}` | atom (one entry) | the stored entry | the say thread |
| `urn:gonk:feed:{feed}:graph` | composition (the graph form) | the set | the say thread |
| `...:graph as=application/rss+xml` / `application/atom+xml` | views | the graph | the graph |
| `urn:gonk:feed:{feed}:entry:{key}:document` | view (a record body) | the graph's entry subgraph | the graph |
| `urn:atproto:publication:{did}:{rkey}` | set (a followed publication) | handle resolution, repo read | a TTL, then re-resolved |
| `urn:atproto:document:{did}:{rkey}` | atom (a followed document) | the data server | its CID |
| `urn:atproto:reader:subscription:{reader}:{publication}` | atom, private | the reader's own store | none |
| `urn:atproto:publisher:state:{feed}` | atom (what we last wrote, by hash) | the graph and the repo listing | the say thread |

The first four exist in some form in `ikigai-layers`; the rest are new. `gonk` versus `layer` and
`atproto` versus a `urn:iki:` form are Decision 1.

## 9. Build items (each boundable)

Each lands as its own pull request with its own test.

1. **RSS 2.0 face** from `graph` (one transreptor, XSLT file). Test: `lift(rss(G))` equals
   `G` on the preserved fields, over the sample entries. Bound: one stylesheet and one test.
2. **Atom face from the graph**, replacing the `entries` SELECT path for `as=atom`. Same round-trip
   test; the old output is the golden file for the diff. Bound: removes a second mapping.
3. **Rights and license on the channel** (`dc:rights`, `iana:license`) in the graph and in
   both faces. Test: a feed with a license carries it in RSS and Atom.
4. **`site.standard.document` face and `publication` view**, with a validator for the vendored
   lexicon JSON (the required fields, length limits in graphemes). Test: every sample entry
   validates; an over-long title is cut and flagged. No network.
5. **`ikigai-atproto` read side**: handle resolution, publication listing, verification,
   the multi-publication rule, the document lift. Test with recorded responses, no live
   network in CI. Bound: reads only.
6. **Local reader subscription** in the river, no atproto write. Test: subscribing causes no
   outbound request but the fetch of the publication.
7. **P-256 and K-256 key types in `ikigai-secret`.** Test: a generated key signs and
   verifies; the keystore holds only the private bytes.
8. **Bench: one say to a feed of N entries**: counts recomputes and would-be writes. It fails
   above one write.
9. **Publisher** (OAuth confidential client, DPoP, reconcile). Blocked on Decisions 2 and 3.
   Test against a local PDS in a container, never a public one.
10. **Opt-in public subscription writer** under the reader's own session. Blocked on Decision 5.

## 10. Deferrals, with triggers

| Deferred | Trigger |
| --- | --- |
| Self-hosted PDS | a second publication, or the hosted operator's terms change |
| Jetstream for reading | a measured subscribed set where polling cost passes what Decision 6 allows |
| `content` (rich text) in documents | a published, stable content type that carries our entries' markup |
| `coverImage` and `icon` blobs | a feed that carries images |
| Recommend records | a reader asks, with the same opt-in as subscriptions |
| A vocabulary term for a DID author | a second author who wants a public DID credit |
| Granular OAuth scopes | when the exact syntax is read and confirmed |

## 11. Decisions for Brian

1. **Names.** `urn:gonk:feed:...` or the layer host's own `urn:layer:{layer}:...` for the faces?
   The faces belong in the layer host (it serves the public feeds); gonk is a client of them.
   Recommendation: do 1 to 4 in `ikigai-layers` under its names, and use `urn:gonk:` only for
   what gonk itself publishes.
2. **Publish at all?** Create a public atproto presence for the release and feature feeds, or
   only build the faces and the reader? Recommendation: build 1 to 6 now; decide publishing
   when you have seen the document face on real entries.
3. **Identity and data server.** `did:plc` with our domain as handle on a hosted PDS (recommended),
   `did:web`, or self-hosted from the start? And which operator, if hosted.
4. **Record keys.** Derived TIDs (recommended) or a stored mapping.
5. **Public subscription records.** Offer the opt-in at all? Recommendation: yes, but last,
   after the local subscription has shipped.
6. **Reading transport.** Poll first, move to Jetstream on a measured threshold (recommended),
   or Jetstream from the start.
7. **Author attribution.** Publisher as the only public author (recommended), or opt-in names
   per author.
8. **Home of the read side.** A new `ikigai-atproto` (recommended) over ikigai-feed or
   ikigai-name.
9. **Keys.** Add P-256 and K-256 to ikigai-secret (recommended) or import.
10. **`showInDiscover`.** Publish the publication as discoverable or not.
