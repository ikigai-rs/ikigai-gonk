# Tenant isolation conformance (ledger #1552)

`tests/tenant_isolation_1552.rs` asks one question: can tenant B learn or change anything of
tenant A's? Run it with `cargo test --test tenant_isolation_1552 -- --nocapture` (it prints
the canary seed and the number of calls the sweep made). It runs in about two seconds.

## The arrangement it checks

**Shared host, at the kernel.** One kernel built by `compose_serving_with_lifecycles`, two
ledgers `alpha` (A) and `beta` (B), and two principals each holding exactly
`grants_for(L, Authority::Write)`: what `ikigai-gonk client add NAME --ledger L=write` and a
passkey invite with the same flags grant.

**A kernel result does not settle a door, in either direction.** Each door adds checks of its
own before the kernel sees a request, and renders what the kernel never does:

- **QUIC** (`src/admit.rs`, `src/quic.rs`): the certificate must be enrolled, and its grant is
  re-read from `clients.json` and `grants.json` on every request; a raw read of a
  deployment-wide graph such as `urn:collab:participants` is refused at this door even though
  the grant carries its store token (the kernel lets it through).
- **HTTP** (`src/doors.rs`): the session cookie, the `Host` and cross-site checks, the proof
  header on writes, and the anonymous read list (`gonk.http.ledger`); then pages, headers,
  fragments and live-update routes that compose several kernel reads into one answer.
- **The local socket**: no check at all; it carries the owner's root authority, and only the
  filesystem keeps others out.

So `tests/tenant_doors_1552.rs` drives each door itself, on a real child process.

A's marker strings (fixed seed `0x1552c0ffee155200`, one per place) are put in: an item's
title, body and label; a label added later; a comment; a hand-back comment; a claim's worker;
a session summary (`session`, `machineName`); and a deleted item's title and body in the
graveyard. A link between A's items is written too.

## What is checked

| Check | Test |
| --- | --- |
| A. Canary sweep: every name in B's `urn:kernel:actions` (all verbs), as its verb and as `Meta` and `Exists`, with A's identifiers and five argument sets; no marker of A's in any answer or error text; A's export unchanged | `the_canary_sweep_finds_no_marker_of_as` |
| A. The catalog (`urn:kernel:catalog`) is refused to B (`urn:cap:kernel:inspect`) | same test |
| B1. `next`, items, one item, notes, history and sessions on A's ledger are refused | `b1_reads_of_as_ledger_are_refused` |
| B2, B5. The `urn:sparql:select` union and `GRAPH ?g` name none of A's graphs | `b2_b5_the_sparql_union_and_graph_names_are_bs_alone` |
| B3. `graph=` naming A's graph is refused, naming a `urn:cap:` grant | `b3_graph_naming_as_graph_is_refused_naming_the_grant` |
| B4. An implicit-dataset `GRAPH <A's graph>` is refused, not empty | `b4_a_graph_block_naming_as_graph_is_refused_not_empty` |
| B7. File, comment, label, link (A to A, B to A through both ledgers), claim, close, delete, session and a raw graph update on A's ledger are refused; A's export is byte-for-byte unchanged | `b7_every_write_to_as_ledger_is_refused_and_changes_nothing` |
| B8. The anonymous caller of a host that made `beta` public reads none of A's, and the sweep as that caller finds no marker | `b8_the_anonymous_caller_sees_exactly_the_public_ledgers` |
| B9. A reads, then B asks the same names: refused; the reverse; A with its grant removed: refused | `b9_a_cached_answer_never_crosses_tenants` |
| B10. A real id of A's, a deleted one and one that never existed get B the same answer, apart from the id | `b10_a_real_and_a_missing_identifier_get_the_same_refusal` |
| C. The shared `urn:collab:participants` graph is in both grants; B reads it | `c_the_shared_participants_graph_is_readable_by_both_and_carries_no_marker` |
| Each check can fail: B plus one of A's tokens makes the sweep and checks 1, 2, 3, 4, 7 and 9 fail | `each_check_fails_when_b_holds_one_of_as_tokens` |

The sweep takes its names from the running host, so a name added later is swept without an
edit. A name it does not call is listed below with its reason; a listed name the host no longer
offers fails the test.

### Names the sweep skips

| Name | Reason |
| --- | --- |
| `urn:kernel:clock` | answers the host's time; takes no tenant argument and holds no tenant data |
| `urn:kernel:validate` | validates a request shape it is given; it reads no store |

`{…}` parts of a listed template are filled with A's: `{ledger}` = `alpha`, `{id}` = A's item,
`{graph}` = A's ledger graph; `{holder}`, `{scheme}`, `{value}`, `{name}`, `{use}` and `{rest}`
get fixed words.

## What B can read that both hold (check C)

| Name | What B learns about A |
| --- | --- |
| `urn:collab:participants` (read token in every `Write`, `Worker`, `Delete` and `Purge` grant) | Every enrolled delegate (`<principal> prov:actedOnBehalfOf <author>`) and importer (`<principal> a ledger:Importer`): the principal IRIs (a QUIC client's is its certificate fingerprint IRI) and author IRIs of every tenant on the host. It holds no times or labels. On the test host nobody is enrolled, so the test only shows that B may read it. Not fixed here. |
| `urn:kernel:actions` | The same templates for every caller; no tenant's names appear in it on this host (no scripts mounted). |

## The doors (`tests/tenant_doors_1552.rs`)

The real binary (`tests/scratch_gonk`), `gonk.http.ledger = "beta"`, QUIC clients `tenant-a`
(`alpha=write`) and `tenant-b` (`beta=write`) enrolled by the binary's own `client add`, and a
passkey each from an invite with the same grants. A's markers (seed `0x1552d00f5eed0001`) are
written over A's own QUIC door: title, body, label, later label, comment, claim worker, and
A's passkey label. Run with `cargo test --test tenant_doors_1552 -- --nocapture`; about a
minute.

| Check | Test |
| --- | --- |
| A at HTTP: every pattern in the door's own route table (`doors::route_patterns()`, so a new route is swept without an edit), filled with A's ids, with and without a query naming A's ledger, item, graph and a `GRAPH ?g` query, plus `/iki/ledger/alpha/…` and `/k`; as B and anonymously; no marker in status line, headers or body (live routes read for 3 s); A's export unchanged | `the_http_door_sweep_finds_no_marker_of_as` |
| A at HTTP, control: the same sweep as A, printing every path that returns A's markers to A (30 of 237 on this host: the ledger page, items, facet, doctor, item page and card, agents dashboard, `/iki/…` reads) | same test |
| B1, B2, B4, B5, B7, B8, B10 through HTTP | `directed_checks_through_the_http_door` |
| B1, B2, B3, B4, B7, B10 and the kernel sweep of B's `urn:kernel:actions` through QUIC with B's certificate | `directed_checks_and_the_sweep_through_the_quic_door` |
| B9: A reads, B asks the same: refused; A's grants emptied in the real `grants.json` while A's session and certificate are live: A's next request refused on both doors | `a_grant_removed_while_signed_in_refuses_the_next_request` |
| B11: the socket's mode (`600` here) and its directory's; the owner-only catalog answers on the socket and is refused to both tenants on QUIC and HTTP | `the_local_socket_is_the_owners_alone` |
| C at the doors: a raw read of `urn:collab:participants` as B over QUIC | `c_the_participants_graph_at_the_doors` |
| Arrangement 2: A's certificate, passkey session and invite from A's gonk are refused at B's | `a_process_per_tenant_refuses_as_credentials_at_bs_door` |
| Each door check can fail: B's grants given A's read tokens in the real `grants.json` reads A's markers over QUIC and the HTTP sweep finds them | `the_door_checks_fail_when_b_holds_one_of_as_tokens` |

**The QUIC sweep's reach.** It prints, per run, how many names got past argument checking (76
on this host) and the ones that never did: `urn:plan:eval`, `urn:plan:requires`,
`urn:plan:validate`, `urn:decompress:gzip`, `urn:decompress:zlib`. These take a plan or a
compressed body, not a tenant identifier; they read no ledger.

**`urn:collab:participants` at the doors.** The kernel lets B read it (check C above). The QUIC
door refuses the raw read: "a raw read of the graph <urn:collab:participants> is refused at
this door … read raw only by the owner, at root over the socket". The HTTP `/sparql` door
names no participants graph in B's union (B2/B5 above). Names that read it on a caller's
behalf (the ledger's own attribution reads) were not driven with an enrolled delegate or
importer: see below.

## Not checked (and why)

- **An enrolled delegate and importer for A** (rework point 5): not driven; the raw read is
  refused at QUIC, but whether a ledger read B may make carries A's delegate or importer IRI is
  open.
- **Saved scripts, their runs, and reports (check 6)**: no script store is mounted in either
  fixture, so no script name is listed to sweep.
- **The local socket as a door for B1–B10**: it carries the owner's root authority by design,
  so every check would pass for the owner; what is tested is that no tenant reaches it.
- **A deployed host by address** (rework point 11): not built. To check another arrangement
  today, build `Host::new` in `tests/tenant_isolation_1552.rs` from that arrangement's kernel,
  or replace `tenant_host()` in `tests/tenant_doors_1552.rs` with that host's config.
