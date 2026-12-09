# A reserve a host can grant its working clients

Ledger item `default#4821`. This is a design note plus one reproduction
(`tests/store_starvation_4821.rs`). It adds no token, config key or default to `src/`. The
build items at the end are for the hub to file once the decisions below are answered.

## The claim

A collaborator runs a busy hub on `ledger-v0.27.2`. They reported this from their access log in
layer entry `urn:layer:talk-chris:entry:01m9bfpsa3000000000004z` (2026-12-08). That entry is
read at the layer door and is not copied here. Their report: with a cap of 6, a reserve of 1 and
a caller share of 3, two page readers can hold every pooled evaluation slot, so an agent's read,
such as a queue's `next`, waits behind page reads. They ask for a reserve that a host can grant
to its working clients.

## 1. Reproduction (checked on `main` at `20db016`, ikigai-store 0.7.2)

`tests/store_starvation_4821.rs` builds the store budget the way gonk does at startup. It passes
these `config.toml` lines through `config::settings`:

```toml
gonk.store.max_overdue = 6
gonk.store.reserve = 1
gonk.store.caller_share = 3
```

It then runs evaluations through `ikigai_store::budget::EvaluationBudget::run`. That function
admits evaluations with the same slot accounting that the store applies to a SPARQL read at a
door (`on_its_own_thread`, `Limits`, `Caller::of`). In the test, a slow read is an evaluation
that holds its slot until the test releases it, so the timings do not depend on the machine.

- **The pool:** 6 − 1 = 5 slots are shared by every caller except the host. One principal may
  hold up to 3 of them.
- **Two readers fill it.** `urn:iki:gonk:client:reader-a` starts 3 reads and
  `urn:iki:gonk:client:reader-b` starts 2. Every one is admitted at once. A third read from B
  would be within B's share of 3, but it would wait because the pool is full.
- **The agent waits its whole budget and is refused.** `urn:iki:gonk:client:agent` asks for
  one instant read with a budget of 800 ms. It holds 0 of its share of 3, yet it is refused
  with `Error::Unavailable` after about 930 ms (measured locally): "5 SPARQL evaluations by
  this store's callers are running, and the most its callers may run together is 5 … none
  ended within this request's time budget of 800 ms."
- **The host is not starved.** At the same moment, a capability holding
  `urn:cap:store:reserve` is admitted at once on the reserved slot.
- **How long the agent waits:** until a reader's read ends. In the second test, one reader's
  read ends after 500 ms, and the agent, with a 5 s budget, is admitted after about 514 ms. A
  reader's read may run for as long as its budget: the 5 s base, or up to the 120 s ceiling
  for a grant of `urn:cap:store:budget:<ms>`. A `next` can therefore wait up to a full page
  read's budget, and it is refused if its own budget is shorter.

The claim holds. The cause is structural and does not depend on these particular numbers.
Pick any share `s` and pool `p`. Then ⌈p / s⌉ principals fill the pool, and the only class
that a full pool cannot shut out is the host's.

What an operator can do today, and why neither is enough: they can raise
`gonk.store.max_overdue`, which pins more cores, or lower `caller_share`, which just means more
readers are needed to fill the pool. Neither keeps a slot for agents.

## 2. Why the host's reserve stays ungrantable (ledger #1600)

`urn:cap:store:reserve` (`budget::STORE_RESERVE`, ledger #1598) puts its holder in the store's
**host class**, `Caller::Host`. A holder in that class:

- has **no per-caller share**: only the store-wide cap bounds it;
- may use **the reserved slots** that exist so the backup, the judge backfill, the armed
  reviewer and a layer binding's mirror and taker can always run.

`quic::grant_refusal` refuses `urn:cap:store:reserve`, and every token under
`urn:cap:store:reserve:`, in `grants.json`, in `client add` and in a passkey invite
(`tests/store_reserve_1600.rs`). The reason is that on a certificate or a passkey, the token
would let a client fill every slot, the host's included, and refuse the backup. That is the
failure ledger #1002 fixed.

**This design must not weaken that guarantee.** A working client must never land in
`Caller::Host`, must never take the host's reserved slots, and must never escape its
per-principal share. Any new token is a separate class, and the host class keeps its slots
whatever the new class does.

## 3. Options

| Option | What it is | Risk |
| --- | --- | --- |
| **A. A second, grantable class** | A new token, `urn:cap:store:lane:agent`, and a size, `gonk.store.agent_lane`. Holders may use that many slots carved out of the pool, plus the pool itself. | Granting it to every client recreates one pool, so it needs the controls in §4. It also needs a store release, because admission lives in `ikigai-store`. |
| **B. A per-class share** | Replace the single caller share with a cap per class, for example "readers together hold at most half the pool". | The store sees capabilities, not "readers". Something has to mark the class, which means a token, which is option A in reverse. Marking the *readers* is weaker, because an unmarked principal would be privileged by default. The anonymous share already works this way (`Caller::Unnamed`), but passkey readers are named principals. |
| **C. Priority by request kind** | Admit a queue read ahead of a page read when both are waiting. No new token. | It reorders waiters but cannot free a slot. Oxigraph cannot stop a read in flight, so with the pool full the agent still waits for the first read to end. The second test measures exactly that wait. The store also sees SPARQL text, not "`next`", so gonk would have to tag the kind, and a tag a caller can influence is a priority the caller can claim. |
| **D. Separate pools per door** | One pool for QUIC (agents) and one for HTTP (pages). | It halves each side's ceiling. People also use the QUIC door (`gonk` CLI on a laptop), and agents can reach HTTP. The store has no notion of a door, so gonk would need a door marker in the capability, which is option A with the token minted by the door instead of granted. |

### The token's name

`urn:cap:store:lane:agent` follows the singular, type-first naming rule
(`docs/grants/roles-and-assignments.md`): the type `lane`, then its key `agent`. It cannot be
confused with the host's reserve:

- **It is not in the reserve's family.** `store_reserve_scopes` refuses
  `urn:cap:store:reserve` and `urn:cap:store:reserve:…`. A token spelled there would be
  refused by design, and it would read as the host's own class. `lane` is a sibling of
  `reserve`, not a child of it.
- **It cannot be widened into the host class.** The store decides the host class with
  `Capability::allows(CAP_RESERVE)`, an exact match (`tests/store_reserve_1600.rs`,
  `no_store_wildcard_reaches_the_reserve`). Holding the lane token does not satisfy that
  check, and no lane holder becomes `Caller::Host`.
- **No wildcard reaches it either,** for the same reason. A grant of `urn:cap:store:*` is not a
  grant of the lane.

## 4. Recommendation: option A, the agent lane

**Shape, in the store (`ikigai-store`, upstream).** Add a third class:

- The host class keeps `reserve` slots, unchanged.
- The **lane** gets `lane` slots, taken from what was the pool:
  `pool = cap − reserve − lane`.
- A lane holder may use a free lane slot or a pool slot, and it stays bounded by **its own
  principal's share**, as today. The lane is a priority on slots, never an exemption from the
  share.
- Everyone else uses the pool alone.
- The store checks `lane ≤ cap − reserve − 1`, so there is always at least one pool slot.

In the reproduction with `agent_lane = 1`, the pool would be 4, the readers would hold all 4,
and the agent would take the lane slot at once.

**Who may grant it.** The operator, and only on grants they write: `grants.json`, and
`gonk client add … --scope urn:cap:store:lane:agent`. These restrictions apply:

- `grant_refusal` keeps refusing it **in a passkey invite**. A passkey is a browser session,
  which is exactly the page reader that the lane exists to step ahead of.
- The HTTP door never mints it (`doors::http_scopes_for`), so anonymous and session requests
  never hold it.
- Gonk's own jobs do not need it, because they hold the host reserve.

**What stops every client from being given it.** Three things:

1. **The share still binds.** One lane holder holds at most `caller_share` slots in total, so a
   single agent cannot take the lane and the pool.
2. **The surface is narrow.** The token is grantable only on QUIC client grants, never on
   passkeys or the HTTP door, so page readers cannot hold it whatever the operator does.
3. **It is visible.** Granting it to everyone would be the operator's own visible choice: the
   holders are listed on the dashboard (below), and the lane's size is fixed, so it is never
   more than `agent_lane` slots.

A fourth control is put to Brian below: refuse it at startup when more than a set number of
grants hold it.

**How a host sees who holds it (`/dashboard`).** On the System tab (`crate::operator`), next to
"Host-only slots" and "Slots per caller", add "Agent-lane slots" (`agent_lane`). Also list the
`grants.json` grant names that hold `urn:cap:store:lane:agent`, read from the file the way
the QUIC door reads it. Showing "in use now" counts needs a per-class readout from the store,
which it does not expose today (see decision 5).

**The default with the key absent.** `agent_lane = 0`. With a lane of 0, the pool is
`cap − reserve` and the lane token matches no slot. That is today's behavior exactly: same
pool, same share, same refusals. The `tests/store_slots_4720.rs` readout would gain
`"agent_lane": 0`, and nothing else would move.

**What an operator sees when the lane is exhausted.** A lane holder that finds the lane and the
pool both full waits within its budget, as today. If it is then refused, the
`Error::Unavailable` sentence names the lane: "the 1 agent-lane slot and the 4 pool slots are
all in use; of this store's cap of 6, 1 is reserved for the host and 1 for holders of
`urn:cap:store:lane:agent` (`gonk.store.agent_lane`)". The sentence then points to raising
`gonk.store.agent_lane` or `gonk.store.max_overdue`. The access log's `wait=<ms>` note
(ledger #4728) already records the wait, so an operator can see agent `next` waits fall after
the change.

## 5. Persisted shapes

**`config.toml`** (new, optional, once):

```toml
gonk.store.agent_lane = 1
```

This would be a whole number of slots from 0 up to `max_overdue − reserve − 1`. It would be
checked the way `gonk.store.reserve` is checked (`config::store_time_budget`): a value the
store would clamp stops the start with a sentence that names the key.

**`grants.json`** (unchanged shape; a new token is allowed in a grant's list):

```json
{
  "agent": ["urn:cap:ledger:read:default", "urn:cap:ledger:write:default", "urn:cap:store:lane:agent"]
}
```

### Upgrade from older versions

- **A host with neither line behaves as before.** No `gonk.store.agent_lane` means a lane of
  0, and no grant holding the token means no lane holders. The pool, share and refusals are
  exactly today's.
- **An older gonk reading a newer `grants.json` with the token ignores it.** Today
  `grant_refusal` refuses only the broad store tokens, the reserve family, wildcards, retired
  exec scopes, door markers and client IRIs, and `urn:cap:store:lane:agent` is none of these.
  So an older gonk admits the grant and carries the token. The older store's `Caller::of`
  never asks for it, so the holder is an ordinary named principal in the pool. **That is
  acceptable:** the token grants no authority, only a priority, so ignoring it loses the
  priority and widens nothing. The only visible effect of a downgrade is that agents wait
  behind readers again.
- **An older gonk reading a newer `config.toml` with `gonk.store.agent_lane` refuses to
  start** ("unknown config key(s)", pinned by `startup_still_refuses_unknown_store_keys`).
  That is the right failure, because the operator learns the setting is not in effect instead
  of believing it is.
- **Order of release.** The store release must come first. Gonk then takes it, and adds the
  key, the grant check and the dashboard row in one change, with tests. Until then, accepting
  the key would be a setting that does nothing.

## Decisions for Brian

1. Adopt option A (a grantable agent lane) over B, C and D? (Recommended: A.)
2. Token name `urn:cap:store:lane:agent`, or another under the type-first rule?
3. Config key `gonk.store.agent_lane`, default 0 (today's behavior)?
4. Refuse the token in passkey invites, so it is allowed only on QUIC client grants? (Recommended: yes.)
5. Ask `ikigai-store` for a per-class "slots in use" readout, so `/dashboard` shows lane use, not only lane size?
6. Cap how many grants may hold the token (refuse at startup above N), or rely on the dashboard listing alone?
7. Is it acceptable that an older gonk ignores the token in `grants.json`, so agents lose priority after a downgrade but nothing widens?
8. Should a lane holder whose lane is full fall back to the pool (recommended), or wait only for the lane?

## Build items (after the decisions)

1. `ikigai-store`: a lane class in `TimeBudget` (`with_lane`, `lane()`), `Caller::of`
   recognizing `CAP_LANE_AGENT`, the lane in the refusal sentence, and the `wait=` note
   unchanged. Tests: the reproduction above, with a lane of 1, admits the agent at once; a
   lane of 0 is byte-for-byte today's limits.
2. gonk: `gonk.store.agent_lane` in `config::store_time_budget` with clamp refusals; the
   readout in `system.rs` and the System tab row; the grant-holder list; the passkey-invite
   refusal; `tests/store_starvation_4821.rs` turned around to assert the agent is admitted.
