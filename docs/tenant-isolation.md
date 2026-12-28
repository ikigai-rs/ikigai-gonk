# Tenant isolation conformance (ledger #1552)

`tests/tenant_isolation_1552.rs` asks one question: can tenant B learn or change anything of
tenant A's? Run it with `cargo test --test tenant_isolation_1552 -- --nocapture` (it prints
the canary seed and the number of calls the sweep made). It runs in about two seconds.

## The arrangement it checks

**Shared host, at the kernel.** One kernel built by `compose_serving_with_lifecycles`, two
ledgers `alpha` (A) and `beta` (B), and two principals each holding exactly
`grants_for(L, Authority::Write)`: what `ikigai-gonk client add NAME --ledger L=write` and a
passkey invite with the same flags grant. Every door (HTTP, QUIC, socket) mints a capability
from a caller's scopes and issues it to this kernel, so a refusal here is the refusal every
door gives. The door's own work (minting, pages, headers, live events) is not driven here; see
"Not checked".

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

## Not checked (and why)

- **The HTTP pages, headers, live-update routes and feeds**, signed in and anonymous: not
  driven in this pass (time). The fixture to drive them lives in `tests/web.rs`; a sweep of
  every route with the canary set is the next step.
- **The QUIC door and the local socket**: they hand the same kernel a capability minted from
  the same scopes; their minting is covered by `tests/authz_cache_2458.rs` and
  `tests/doors.rs`, not by this file. The local socket carries the owner's root authority:
  what separates tenants there is the filesystem permission on the socket in the owner's config
  home, which no network tenant can reach; that is not tested here.
- **Saved scripts, their runs, and reports (check 6)**: this host mounts no script store
  (`scripts: None`), so no script name is listed to sweep.
- **A's identity label** (a passkey's label): it lives in the identity files, not in the
  kernel; a page that renders it is HTTP-door work, above.
- **A process per tenant**: two processes with their own config homes. Not run here; to run
  this suite against another arrangement, build `Host::new` from that arrangement's kernel and
  keep the checks.
