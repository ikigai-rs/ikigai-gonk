# Tenant isolation (ledger #1552)

Two tenants share one gonk. Can tenant B read, change or tell anything of tenant A's? Two test
files ask that question:

- `tests/tenant_isolation_1552.rs` asks the **kernel**, below every door.
- `tests/tenant_doors_1552.rs` asks a **real gonk** (the built binary) through its HTTP and QUIC
  doors, and checks who can open its local socket.

Run them with `cargo test --test tenant_isolation_1552 --test tenant_doors_1552 -- --nocapture`.
Together they take about a minute once built.

Both are needed. A door adds checks of its own before the kernel sees a request, and it renders
pages the kernel never does. So a kernel refusal does not settle a door, and neither does the
reverse.

## Leaks found, and where each stands

Five were found, and all five are fixed. Each has a check that fails if it comes back.

| What B could learn | Needs | Now | Test |
| --- | --- | --- | --- |
| The result of a script run A kept, with A's ledger content in it | A script grant on A's scripts, and no grant on A's ledger | Fixed by ikigai-script 0.7.3 | `a_kept_run_of_as_withholds_its_result_from_b` |
| Whether a named person has a passkey here | Nothing: any caller of the web door | Fixed (ledger #5398) | `a_passkey_label_is_not_told_without_an_invite` |
| How many writes other ledgers made between two of B's own | A `write` grant on B's own ledger | Fixed by ikigai-ledger 0.28.4 (ledger #5399): each ledger counts its own ids | `bs_own_ids_do_not_count_as_writes` |
| What a private script of A's says of itself: its opening comment, its parameters' notes and defaults, and the graphs it reads | The script's name, and any certificate enrolled here | Fixed by ikigai-script 0.7.4 | `as_scripts_and_runs_are_refused_to_b`, and the QUIC sweep |
| That another ledger was just written: the "checked at" time on the doctor of B's own ledger moved | Reading one ledger, so nothing where one is public | Fixed by ikigai-ledger 0.28.5 | `a_write_of_as_moves_nothing_b_is_polling` |

No way was found for B to change anything of A's.

One limit remains on the second row: somebody holding a live invite to this gonk is told when
the name they choose is taken. An expired or canceled one is answered as one never issued.

## The arrangement

- **Ledgers.** `alpha` is A's. `beta` is B's, and it is also the one ledger the host made public,
  so the anonymous caller is tested too.
- **Grants.** Each tenant holds `write` on its own ledger and, at the doors, `publish` on scripts
  in its own namespace (`alpha-*`, `beta-*`). They get them the ordinary way: `client add` for a
  certificate, an invite for a passkey.
- **More of A's people.** A also has a delegate, an importer, and an office that may audit and
  delete.
- **Markers.** A writes a random string into most places its grants let it write: titles, bodies,
  labels, comments, a hand-back, a claim, a session summary, a deleted item, scripts and drafts
  (the first line and the last), a saved workspace, and a passkey label. The host's own
  identifiers for A (item ids, the fingerprints of two of its certificates, the person id) count
  as markers too. The seed is fixed and printed.
- **Some places hold no marker.** Among them are questions and answers, revisit reasons, close
  conditions, evidence and aliases. The office certificate's fingerprint is not a marker either.

## How a check is kept honest

- **Checks have a control.** The same request as A must show the marker or do the write. A
  marker that no request shows A fails the sweep, unless it is on a list with its reason. Two
  checks have no control: the raw store update, which the network doors refuse to every tenant,
  and B's identical refusals over QUIC for a real, a deleted and a made-up item.
- **Each sweep takes its names from the running host.** The HTTP sweep sends a `GET` to
  every route in the door's table and every readable name in the caller's own action list, and
  asks for each name's description. The write checks take their names from A's action list. A new
  route or name is asked without an edit, with two exceptions that stop the test until somebody
  adds a value: a name with a variable the tests do not know, and a route that only takes a form.
- **A request that reaches nothing fails.** A path or name that never answers A is either on a
  list with its reason or an error. An entry that starts answering is an error too. Over HTTP a
  path that refuses A as well is listed apart, with the grant A lacks.
- **Each sweep is shown to fail.** B is given A's read grants, and the same sweeps must then find
  the markers.

## What is checked

| Question | Kernel | HTTP | QUIC |
| --- | --- | --- | --- |
| Sweep: no marker of A's in any answer or refusal, and A's data unchanged | `the_canary_sweep_finds_no_marker_of_as` | `the_http_door_sweep_finds_no_marker_of_as` (B and anonymous; status line, headers and body) | `the_sweep_through_the_quic_door_finds_no_marker_of_as` |
| Reads of A's ledger are refused | `b1_…` | `reads_of_as_ledger_are_refused_over_http` | `directed_checks_through_the_quic_door` |
| SPARQL names no graph of A's; naming one is refused, not empty | `b2_b5_…`, `b3_…`, `b4_…` | `sparql_over_http_names_no_graph_of_as` | same test as above |
| Every write to A's ledger is refused and changes nothing | `b7_…` | `writes_to_as_ledger_are_refused_over_http`, `every_write_a_is_offered_is_refused_to_b_over_http`, `every_form_route_is_refused_to_b` | same test as above |
| The anonymous caller sees only the public ledger | `b8_…` | the sweep and most tests in this column | not applicable: QUIC admits no anonymous caller |
| A cached answer does not cross | `b9_…` | `a_grant_removed_while_signed_in_refuses_the_next_request` | same test |
| A grant removed while A is signed in ends A's access at the next request | not applicable | same test | same test |
| A real, a deleted and a made-up item get B the same refusal | `b10_…` | `existence_is_not_told_over_http` | `directed_checks_through_the_quic_door` |
| B's polls and live reads do not move when A writes, nor does the time B's own ledger was last checked | not applicable | `a_write_of_as_moves_nothing_b_is_polling` | not checked |
| Scripts, runs, drafts, and what a script's description says | not checked | `as_scripts_and_runs_are_refused_to_b`, `a_kept_run_of_as_withholds_its_result_from_b` | same tests |
| A saved workspace | not checked | `as_workspace_is_refused_to_b` | not applicable |
| B naming A's item in its own ledger changes nothing A reads | `b7_…` | not checked | `naming_as_item_in_bs_ledger_changes_nothing_of_as` |

A report is a saved script run on request or on a clock, so the script checks cover reports.

Two more checks stand alone:

- **The local socket.** It carries the owner's full authority, so what separates tenants from it is
  the filesystem. `the_local_socket_is_the_owners_alone` checks that no other user can open it.
- **One gonk per tenant.** `a_process_per_tenant_refuses_as_credentials_at_bs_door` takes A's
  certificate, passkey session and invite to B's gonk. Each is refused.

## What tenants of one host share

- **Who acts for whom.** The graph `urn:collab:participants` holds every delegate and importer on
  the host, and every writer's grant can read it at the kernel. The network doors refuse that raw
  read in every form tried (`c_the_participants_graph_is_refused_at_the_doors`). A program embedded
  in the host, below the doors, could read it.
- **That a script's name is taken.** Whoever asks for the description of a private script's result
  is told that the name is published, what kind of script it is, and its parameters' names and
  types. So a script's name is no place for a secret. A draft's description reads as that of a
  name nobody holds.
- **That a run happened.** Somebody with a grant on A's scripts is told that a run was made, when,
  and by whom. That is what the grant is for. The result is withheld.

## What is not checked

- **A deployed gonk.** Everything runs on a scratch host. A check that takes the address of a
  deployed one waits for the first hosted gonk (ledger #5400).
- **Timing.** Whether a refusal takes longer when the thing exists was not measured.
- **Load.** One tenant slowing another down is a different question, and not asked here.
- **Optional modules a deployment adds.** The sweep covers what the scratch host mounts. The
  harness pages have no repository to read here, so they answer nobody.
- **Pages that refuse A too.** The queue, layers, feeds, saved views and the operator's pages need
  grants neither tenant holds here. B is refused on them, and so is A, so that says nothing about
  what separates two tenants who both hold such a grant.
- **Backups.** A backup of a shared gonk holds every tenant's data.
