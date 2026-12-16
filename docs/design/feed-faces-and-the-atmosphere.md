# Feed faces from one graph, and publishing and reading on the Atmosphere

Ledger #5007. A design spike: this note, with decisions for the owner. It builds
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

| `https://docs.bsky.app/docs/rate-limits` (redirects to `https://bsky.network/docs/rate-limits`) | 2026-12-16 | write points, per-IP limits, blob size (section 7) |
| `ikigai-secret` 0.6.0 source, `src/lib.rs`, `src/store.rs`, `README.md` (the registry copy) | 2026-12-16 | what the keystore can generate (section 4.4) |

Not read, so not relied on: `https://docs.bsky.app/docs/advanced-guides/rate-limits` (a redirect that
returned an empty body; the page above is the one that answered), the PDS project's own rate-limit
settings, `plc.directory`'s limits and the did:plc specification, the `com.atproto.repo.*` XRPC reference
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

Names are singular, type first, and every partition is a named key. A face is
`urn:iki:gonk:feed:name:{feed}:graph` with `as=` for the syntax (the layer's own shape, so no new
verb), and the per-entry record is `urn:iki:gonk:feed:name:{feed}:entry:key:{key}:document`,
where `{key}` is the entry's key as ikigai-feed defines it (its IRI, else its link). gonk's prefix
on main is `urn:iki:gonk:` (for example `urn:iki:gonk:feeds:join`, `urn:iki:gonk:page:feed`). The
layer host's existing names (`urn:layer:{layer}:graph`, `{layer}:entry:...`) are its own and stay as
they are; whether the new faces take gonk's names or the host's is Decision 1.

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
| `dcterms:subject` | `category` | `category` | `tags` |
| `dc:creator` (the host's attribution stamp) | `author`/`dc:creator` | `author` | `contributors` only when a DID is known (see 2.4) |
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

#### What the layer graph can fill today

`graph.rq` (`ikigai-layers` 0.14.1) emits, per entry: `rdf:type rss:item`, `rss:title`,
`content:encoded`, `dcterms:issued`, `dc:creator`, `dcterms:subject`, `dcterms:isPartOf` and
`ik:seq`. It emits **no** `rss:link`, `rss:description`, `dcterms:modified`, enclosure,
`dc:rights` or `iana:license`. So today:

| Face field | Filled today? | How the required field is met |
| --- | --- | --- |
| RSS `title`, `category`, `pubDate`, `content:encoded` | yes | direct |
| RSS `link` | no | the canonical page URL is computed from the feed's public base and the entry key; adding `rss:link` to the graph is build item 1's first step |
| RSS `description` / Atom `summary` / document `description` | no | omitted (all optional); a prefix of the stripped body is a later, explicit choice |
| Atom `id` (required) | yes, from the entry IRI | the entry IRI itself (`urn:layer:{layer}:entry:...`), which is stable and unique |
| Atom `updated` (required) | no `dcterms:modified` | `dcterms:issued` until entries are editable; once an edit exists the graph must carry `dcterms:modified` (build item 1) |
| Atom `author` (required unless the feed has one) | `dc:creator` is a principal | the publisher, per 2.4; the feed-level author is set once on the channel |
| Document `title`, `publishedAt` (required) | yes | `rss:title`, `dcterms:issued`; an entry without a title is not published as a record |
| Document `site` (required) | n/a | the publication's AT-URI, known after Decision 2 |
| Document `path` (optional) | no `rss:link` | the link minus the publication `url`; omitted until `rss:link` exists |
| License | no | channel-level `dc:rights` and `iana:license`, build item 3 |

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
| `tags` | no | `dcterms:subject` | no `#`; 128 graphemes each |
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

### 4.4 Keys and the keystore

What `ikigai-secret` 0.6.0 does (source read 2026-12-16):

- `urn:secret:generate` mints only `ed25519` and `age`; it cannot mint a P-256 or K-256 key
  into a software store. Any named bytes can be **stored** through the `Backend` trait.
- The `secure-enclave` store kind (macOS only; `STORE_KINDS` in `src/store.rs`) has a backend,
  `SecureEnclaveBackend`, whose `generate_signing_key` mints a **non-extractable ES256 (P-256)**
  key and returns its SPKI public key. The private half never leaves the chip; the store signs
  on the caller's behalf (`sign`, ES256 in the 64-byte r||s form). It cannot be set from bytes.
  (I read the published 0.6.0 source; I did not read an unreleased main.)

What atproto needs, and where each key fits:

| Key | Algorithm | Where it can live |
| --- | --- | --- |
| OAuth client key (`private_key_jwt`) | ES256 (P-256) | **Secure Enclave** on a macOS host: signing goes through the store, so the key cannot be copied off the host |
| DPoP key for the session | ES256 (P-256) | **Secure Enclave** likewise; a DPoP proof is one ES256 signature per request, and the key binds the session to that machine |
| Rotation key for `did:plc` | secp256k1 (K-256) or P-256 | **not** the Enclave: a recovery key must survive the host. K-256 in a software store (`age-file`), made once, backed up offline |
| Any key on a non-macOS host | P-256 | software P-256 in `age-file` or `keychain` |

Weighing an Enclave-held P-256 key. For: it is the strongest holder-binding available to us
(no bytes to leak, which is what a DPoP-bound credential promises); sign-through already exists
in the keystore, so no key bytes enter gonk's process. Against: the key dies with the machine,
so a lost host means a new client key and a new one-time consent (acceptable: the account owner
re-consents, and the rotation key, which is elsewhere, is unaffected); it does not exist on
Linux hosts; Enclave signing is a call per request, which the DPoP rate (one per API request)
tolerates. Recommendation: Enclave for the OAuth client and DPoP keys on macOS hosts; software P-256
elsewhere; K-256 rotation key in software, offline backup. The gap in `ikigai-secret` is therefore
narrower than "add P-256 and K-256": it is **K-256 generation and a software P-256 generation**,
plus an exposed sign-through call for DPoP (build item 7).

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
  skipped by comparing a hash of the body we last wrote. That hash lives in the publisher state
resource (`urn:iki:gonk:publisher:feed:name:{feed}:state`, section 8), not beside the entry: the
entries belong to the layer host, and the state is what the publisher alone wrote.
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
Jetstream at the number given in section 10. Treat each Jetstream event as
a hint and fetch the record by its AT-URI before lifting, since the event is not the signed
record. Dedupe by AT-URI: delivery is at-least-once.

### Rate limits (read 2026-12-16)

Source: `https://docs.bsky.app/docs/rate-limits`, which redirects to
`https://bsky.network/docs/rate-limits` ("Rate Limits | Bluesky Protocol Services"). The page
says the limits "are likely to evolve over time", so a build reads response headers and does not
hard-code these. It links no PDS settings page; the PDS project's own settings are unread.

| Limit | Stated value | Applies to |
| --- | --- | --- |
| Content writes, per account (by DID) | 5,000 points per hour and 35,000 points per day | a hosted PDS |
| Point cost | create 3, update 2, delete 1 | per record; `applyWrites` sums its record writes |
| Page's own figure for creates | at most 1,666 records per hour, 11,666 per day | same |
| All API requests | 3,000 per 5 minutes, per IP | a hosted PDS |
| `createSession` | 30 per 5 minutes, 300 per day, per account | not used by OAuth sessions |
| Blob upload | 52,428,800 bytes (50 MB) | page says this is separate from any application limit |
| Relay, new PDS defaults | 50 events per second, 2,600 per hour, 21,000 per day; 100 accounts at most | self-hosted PDS, not relevant to one account |

The page gives no maximum batch size for `applyWrites`, and states no separate limit for
`listRecords` and `describeRepo` (only the 3,000 per 5 minutes per IP). One thing differs from
what I expected: the daily budget (35,000 points) is seven times the hourly one, so an hourly
ceiling is the binding limit for a backfill.

What these numbers bound:

- **Steady state.** One say changes one entry: one update (2 points), or a create (3). Even
  100 entries changed in an hour cost 300 points, 6% of the hourly budget. The reconcile (4.5)
  lists the collection (reads, not points) and writes only differences.
- **Backfill of a whole archive.** N entries are N creates at 3 points: 5,000 / 3 = 1,666 per
  hour, 11,666 per day. A 500-entry archive fits one hour; a 10,000-entry archive takes about
  six hours. The publisher must pace itself to a **budget of, say, 60% of the hourly points**
  (3,000 points, 1,000 creates per hour), so that routine edits and deletes never meet a 429, and
  must stop and resume on a 429 or on the rate-limit headers, never retry in a loop.
- **Reconcile reads.** One `listRecords` page per 100 records (a page size I have not
  verified); for a 10,000-entry archive that is 100 requests, against 3,000 per 5 minutes per IP:
  no concern, but the reconcile runs on startup and daily, not per say.
- **Deletes** cost 1 point: withdrawing an entry is cheap; deleting a whole publication
  (10,000 records) is 10,000 points, two hours of hourly budget.
- **Blobs.** 50 MB per upload is far above the document face's 1 MB cover image rule (2.3); no
  concern. We upload no blob in the first build.
- **Inbound.** Reading is unauthenticated reads against each publication's own PDS, under that
  server's limits, which I did not read; per-IP counts on our side are under 3,000 per
  5 minutes only if the poll interval times the publication count stays below that (the poll
  budget in section 10's Jetstream trigger).

## 8. Resource map

| Resource | Kind | Reads | Cached on |
| --- | --- | --- | --- |
| `urn:iki:gonk:feed:name:{feed}` | set (a feed's channel) | stored entries | the say thread |
| `urn:iki:gonk:feed:name:{feed}:entry:key:{key}` | atom (one entry) | the stored entry | the say thread |
| `urn:iki:gonk:feed:name:{feed}:graph` | composition (the graph form) | the set | the say thread |
| `...:graph as=application/rss+xml` / `application/atom+xml` | views | the graph | the graph |
| `urn:iki:gonk:feed:name:{feed}:entry:key:{key}:document` | view (a record body) | the graph's entry subgraph | the graph |
| `urn:atproto:publication:did:{did}:rkey:{rkey}` | set (a followed publication) | handle resolution, repo read | a TTL, then re-resolved |
| `urn:atproto:document:did:{did}:rkey:{rkey}` | atom (a followed document) | the data server | its CID |
| `urn:iki:gonk:subscription:reader:{reader}:publication:{publication}` | atom, private | the reader's own store | none |
| `urn:iki:gonk:publisher:feed:name:{feed}:state` | atom (what we last wrote, by hash) | the graph and the repo listing | the say thread |

The first five exist in some form in `ikigai-layers` under its own `urn:layer:{layer}:` names; the
rest are new. In every row a partition is a named key (`name`, `key`, `did`, `rkey`, `reader`,
`publication`) and the type comes first. gonk's names use `urn:iki:gonk:`; the layer host's are
its own. Whether the new faces take gonk's or the host's, and `urn:atproto:` versus a
`urn:iki:` form for the protocol's own resources, is Decision 1.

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
7. **K-256 and software P-256 in `ikigai-secret`**, and sign-through for DPoP. The Secure
   Enclave already mints and signs ES256 on macOS (4.4), so this item is only K-256 generation
   (rotation keys), P-256 generation for non-macOS hosts, and a way for the publisher to ask the
   store to sign. Test: a generated key signs and verifies; the keystore holds only the private
   bytes; on macOS an Enclave key signs without its bytes being readable.
8. **Bench: one say to a feed of N entries**: counts recomputes and would-be writes. It fails
   above one write.
9. **Publisher** (OAuth confidential client, DPoP, reconcile). Blocked on Decisions 2 and 3.
   Prerequisites, checked before the build starts: (a) read the granular OAuth scope syntax and
   confirm a scope that creates, updates and deletes only `site.standard.publication` and
   `site.standard.document` (not `authFull`); (b) read the `com.atproto.repo.*` reference for
   `putRecord`, `deleteRecord`, `applyWrites` and `listRecords`, and its batch limit; (c) item 7.
   Paces to the point budget in section 7. Test against a local PDS in a container, never a
   public one.
10. **Opt-in public subscription writer** under the reader's own session. Blocked on Decision 5.

## 10. Deferrals, with triggers

Each trigger is a check anyone can run; each has a date by which to look again, whether or not it
has fired. Dates are 2027.

| Deferred | Trigger (checkable) | Check by |
| --- | --- | --- |
| Self-hosted PDS | a second publication exists, or the hosted operator's published terms change (diff of the terms page) | 2027-06-30 |
| Jetstream for reading | the poll count exceeds **2,000 requests per hour** (publications times polls per hour), (about 6% of the 36,000 per hour that 3,000 per 5 minutes allows, leaving room for the publisher's own calls), or the median fetch delay the readers see exceeds 15 minutes | 2027-03-31 |
| `content` (rich text) in documents | a published, stable content type in the `site.standard` repository that carries markup | 2027-06-30 |
| `coverImage` and `icon` blobs | a feed has at least one entry with an `image/*` enclosure | 2027-06-30 |
| Recommend records | a reader asks, with the same opt-in as subscriptions | 2027-06-30 |
| A vocabulary term for a DID author | a second author asks, in writing, for a public DID credit | 2027-06-30 |

(Granular OAuth scopes were a deferral in an earlier draft; they are now a prerequisite of build
item 9.)

## 11. Decisions for Brian

1. **Names.** `urn:iki:gonk:feed:name:...` or the layer host's own `urn:layer:{layer}:...` for the faces?
   The faces belong in the layer host (it serves the public feeds); gonk is a client of them.
   Recommendation: do 1 to 4 in `ikigai-layers` under its names, and use `urn:iki:gonk:` only for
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
9. **Keys.** Hold the OAuth client and DPoP keys (P-256) in the Secure Enclave on macOS hosts, with
   software P-256 elsewhere and a software K-256 rotation key backed up offline (recommended), or
   import all keys from elsewhere (leaves a copy). Accept that an Enclave key dies with its host,
   costing a re-consent.
10. **`showInDiscover`.** Publish the publication as discoverable or not.
