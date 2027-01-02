# Identity as a library: people, grants, sessions, invites and the session proof

For ledger #4802, on the ledger `default`. A design note with no code: nothing moves in this item. Decided by
the owner on 2026-12-06: gonk's identity is extracted into one library crate, gonk adopts it
with no change in behavior, and a second host is its second consumer. This note designs that
extraction. It opens with 14 decisions for the owner and ends in build items, each sized for
one worker, for the owner to file.

Checked on `main` at `8f4f09f` (2026-12-09). Each fact names the file and the line or symbol
it was read from. A fact that could not be confirmed says so where it appears. Every line
number is true AT `8f4f09f` and is not meant to follow `main` past it: a later move of `main`
is not by itself a reason to refresh this note.

## Decisions for the owner

There are 14. Each has a recommendation first, then an alternative and what it costs, and can
be answered in one line.

1. **Where does the crate live?** Recommend a new crate, `ikigai-identity`, in the `ikigai-cli`
   workspace beside `ikigai-passkey` and `ikigai-web`, with its own version line (decision 8). The other choices are a repository of
   its own or a module left in gonk. See [The crate's name and home](#the-crates-name-and-home).
2. **Does the library own the QUIC certificate map (`clients.json` → `"clients"`)?** Recommend
   yes. It is in the same file, under the same lock, as the passkeys and people, and it maps
   to the same grant names. Leaving it in the host would mean two writers of one file.
   Its three writers (`enrol`, `unenrol`, `rotate_enrolment`) keep today's behavior in the
   library: they read the file with `read_object` and do NOT run the people step (see
   [Upgrade from older versions](#upgrade-from-older-versions)). Running it there too would
   have one cost and one gain. The cost: a `client add`, `client remove` or onboard write
   would then rewrite an unmigrated file's passkeys and write `clients.json.before-people`,
   which is a change of behavior that item 0's snapshots would flag, so it would need an item
   of its own. The gain: every writer would behave the same way.
3. **Are the IRI spellings a parameter?** Recommend yes, as one `IriScheme` of prefixes. gonk
   passes its own, so its people stay `urn:iki:gonk:person:id:<id>`, its passkeys
   `urn:iki:gonk:passkey:<id>` and its certificates `urn:iki:host:gonk:client:<fingerprint>`
   (with the legacy `urn:iki:gonk:client:` still read), byte for byte. A second host passes
   its own, so its people never collide with gonk's. The alternative is to derive every
   prefix from one host name (`urn:iki:<name>:…`). Its cost: gonk's own spellings follow no
   one pattern (`urn:iki:gonk:person:id:` beside `urn:iki:host:gonk:client:` and the legacy
   `urn:iki:gonk:client:`), so the derivation either special-cases gonk or renames gonk's
   IRIs, which is a ledger migration of every claim and cursor keyed by them.
4. **Do the `passkeys.log` line classes (`gonk:PasskeyRevoked` and the rest) stay literal?**
   Recommend yes. They are a file format inside a host's own state directory, not IRIs any
   other process reads. Making them a parameter only adds a migration.
5. **Does the session proof's verification move to `ikigai-sign`?** Recommend no, for now. The
   proof is a raw P-256 P1363 signature over a fixed string. `ikigai-sign` (gonk pins
   `"0.7.0"` at `Cargo.toml:1556`; `Cargo.lock` resolves 0.7.1) verifies signature graphs
   through the kernel. Its one P-256 verifier, `verify_es256` (0.7.1's `src/lib.rs:1103`), is
   private, and it refuses a high-S signature by design (its comment cites ledger #857).
   WebCrypto's ECDSA does not normalize S, and gonk's `proof_verifies` accepts either S
   (`p256`'s `VerifyingKey::verify`). Routed through a low-S-only check, browser proofs with
   a high S would fail. How many browser proofs have a high S was not measured.
   So the library calls `p256` directly, as gonk does today. If `ikigai-sign` later exports a
   raw verify that accepts either S, the library switches to it.
6. **Do two hosts on one machine ever share people?** Recommend no. Each host has its own state
   directory, cookie name, relying party and IRI namespace (decision 9 says how two hosts on
   one machine get separate relying parties and cookies). The alternative is one people
   store both hosts read. Its cost: a file two processes write, so a lock protocol across two
   binaries; a person would still enroll a passkey per host, because each passkey is bound to
   one relying party; and one table keyed by a principal would be shared between services,
   against the rule below. If one person should be one identity across both hosts, that is a
   later item about federation, not this extraction.
   This also keeps the pairwise-identifier rule (`quic::client_iri`, ledger #4555): no table
   keyed by a principal is shared with another service.
7. **Does the library ship the browser half (the ceremony and signing script in `web/gonk.js`)?**
   Recommend not in the first two items. The script stays the host's. Once the second host
   needs the same script, the library exports it as a `&'static str` asset (item 4). The
   alternative is to ship it in item 1. Its cost: item 2 then changes what gonk serves to a
   browser, so the adoption PR carries a page change and its accessibility checks, and the
   script's interface is fixed in `0.1.0` before any second host has used it.
8. **Is the crate's first release gated on gonk's adoption, through a pre-release?** Recommend
   yes, and the crate gets its OWN version line in the workspace (as `ikigai-time` has,
   `version = "0.10.0"`), whose first release is `0.1.0`, preceded by the pre-release
   `0.1.0-rc.1`, not `version.workspace = true` (as
   `ikigai-passkey` and `ikigai-web` have, both at the workspace's `0.7.0` at `ikigai-cli` main
   `3e34075`). No git or path dependency is allowed, so "green on a branch" means: gonk's item 2
   branch pins an exact PRE-RELEASE from crates.io (`ikigai-identity = "=0.1.0-rc.1"`), and
   that branch's CI is green with no test edited and every item 0 snapshot unchanged. A
   pre-release is a real crates.io publish (it can be yanked, never deleted), but no `^0.1`
   requirement selects it. A lockstep member cannot publish a pre-release of itself alone,
   which is one reason for the own version line. Proved BEFORE the final publish: the
   library's own tests in `ikigai-cli`'s CI, and gonk's whole suite and snapshots against the
   exact source of the rc. Proved only AFTER it: that `0.1.0`'s source is the rc's (the two
   `.crate` archives differ only in their `Cargo.toml` version fields, checked by unpacking
   both and diffing), and gonk's CI is green again on the branch re-pinned to `"0.1.0"`, which
   is what merges. So the owner publishes twice: `0.1.0-rc.1`, then `0.1.0`. The alternative
   is to publish `0.1.0` straight after item 1 and fix forward. Its cost: one publish instead
   of two, but a defect that gonk's adoption finds ships in `0.1.0`, which can only be yanked,
   and a fix that changes the API is `0.2.0`, a breaking version under `0.x`.
9. **How do two hosts on one machine keep their sessions and passkeys apart?** Recommend: the
   second host is served at a name of its own (for example `<host>.localhost`), never at
   `localhost` on another port, and gonk stays at `localhost` so no enrolled passkey has to
   move. Cookies ignore the port (`src/doors.rs:1643`): two hosts at `localhost` on two ports
   each receive the other's cookie on every request, and a second host that used the name
   `gonk_session` would make gonk see two cookies and drop both (`src/doors.rs:1649`). Both
   would also share the relying-party id `localhost`, so a page of either can ask for an
   assertion by the other's passkeys. gonk's cookie names no `Domain` (`Site::session_cookie`),
   so it is host-only and a host at another name neither receives it nor shares its relying
   party. The alternative is to accept that the two hosts trust each other fully. What a
   browser does with a `*.localhost` relying party was not tested for this note. The name is
   chosen once: every passkey the second host enrolls is bound to its relying-party id (the
   host name, stored as `rp_id` and checked at every sign-in through `ikigai-passkey`), so
   renaming the host later strands every enrolled passkey, and each person must enroll again.
10. **Are the per-tag fixtures generated by the old binaries?** Recommend yes, for the nine
   boundary tags in the fixture table, once, by a script that builds each tag and drives it
   over HTTP with a software authenticator. The cost: nine full builds of old tags (how long
   one takes was not measured for this note), a generator that must work against binaries
   with no clock or random seam (so the fixtures hold real random bytes, fixed once committed),
   and old tags' dependency pins that must still resolve. The alternative is today's way,
   fixtures written by hand from each tag's source (`tests/upgrade_from_tags.rs`), which is
   cheaper but guesses key order and whitespace, and already has one wrong comment (below).
11. **Does the exec respelling move into the library while `client refresh` stays gonk's?**
   Recommend yes. The respelling is the first step of the migration chain over `grants.json`,
   which the library owns, so it runs inside `Identity::open` with its backup (gonk also runs
   that step alone where it runs today, at its start before it checks its grants; item 2's
   draft says how); the spellings
   come from the host through a new `ScopePolicy::respelling(&str) -> Option<String>`
   (gonk: `grants::exec_respelling`). `client refresh --write` computes grants from gonk's
   roles, so it stays gonk's and writes through `operator::set_grant`'s store. The
   alternative is to leave `respell_exec` in gonk, run before `Identity::open`, as today. Its
   cost: a writer of `grants.json` outside the library, so the grants lock and the private
   write are used from two crates, and the library's fixtures for tags `ledger-v0.24.1` and
   older, whose grants may hold the old spellings, read as gonk reads them only after gonk's
   respelling has run first.
12. **Do typed errors replace today's refusal sentences?** Recommend yes, with today's words
   kept: the library returns `IdentityError` variants that carry the values, and their
   `Display` renders today's sentence with `Host::cli_name` and `Host::config_prefix`, so
   gonk's text is byte for byte today's and the item 0 snapshots prove it. The alternative is
   `Result<_, String>`, as today, which leaves a second host no way to tell refusals apart.
13. **Is the site shape fixed at one local site plus an optional public one?** Recommend yes
   for the first release: it is gonk's shape, and the `Secure` cookie, the public-site marker
   and the rp-id check depend on which site is public. The alternative is a list of named
   sites now. Its cost: item 1 designs and tests the public marker, `Secure` and the rp-id
   check for any number of sites, which gonk, with one or two, never exercises, so that code
   lands with no consumer. (Taken later instead, it is a breaking change to `Host`.)
14. **Is item 0 (snapshots in gonk before anything moves) its own item?** Recommend yes: item 2
   has nothing to prove against without it. The alternative is to fold it into item 2, where
   the snapshots would be taken by the code they are meant to check.

## What identity is today: the inventory

### Source files

| File | Lines | What it holds |
| ---- | ----- | ------------- |
| `src/identity.rs` | 4855 | All of it: people, passkeys, the `Site` (relying party and origin), challenges, registration, login, sessions and their two bounds, the session proof, invites, revoke, attach, grant add and remove, `passkeys.log`, the people migration and the sessions format-1 migration |
| `src/quic.rs` | 2147; `Layout`, `FileLock`, `read_object`, `write_private`, `grant_refusal`, `Enrolment`, `parse_enrolment`, `enrol`, `unenrol`, `rotate_enrolment`, `put_grant`, `client_iri`, `CLIENT_IRI_PREFIXES` | The state directory's paths, the per-file locks, the private atomic write, the certificate map in `clients.json`, grant reading and writing (`put_grant` at `:1358`, `enrol` at `:1556`) |
| `src/refresh.rs` | 841 | Three more writers of `grants.json`, each under `lock_grants` with a backup: `refresh` (`client refresh --write`, `:346`), `respell_exec` (at every start, `:555`, called from `src/main.rs:354`) and `set_grant` (`grant set`, `:623`) |
| `src/file_cache.rs` | 183 | The parse cache `quic.rs` reads `clients.json`, its passkeys and `grants.json` through (`src/quic.rs:59` to `:61`). It is keyed by device, inode, length, nanosecond mtime and ctime, mode and owner (`Stamp`, `:10` to `:18`), not by mtime alone |
| `src/onboard.rs` | 3060 | Enrolls and unenrolls certificates and their grants from verified entitlements (`quic::enrol_refusal`, `enrol`, `unenrol` at `:2170`, `:2188`, `:2184`, `:2205`) |
| `src/participants.rs` | 162 | The participants graph keyed by principal (`ledger enroll`); names a certificate's principal through `quic::client_iri_of` (`:103` to `:104`) |
| `src/backup.rs` | 4151 | `stamp_compact` and `stamp_iso_ms`, which name the people backup (`src/identity.rs:846`) and stamp every `passkeys.log` line (`:1208`); `CAP_BACKUP` and `CAP_RESTORE`, which no grant may hold (`src/grants.rs:1080`) |
| `src/upgrade.rs` | 465 | The startup plan that names `client refresh --write` when a stored grant lacks what newer roles mint (module docs, `:11`) |
| `src/dashboard.rs` | 1584 | `Tab::proof_bound` (`:181`), which asks `identity::split_unproven` whether a tab's read needs a proof |
| `src/grants.rs` | 1506 | gonk's grant COMPUTATION: from `--ledger`, `--browse` and other flags to scopes, over gonk's own modules; `RETIRED_EXEC` (`:1004`) and `CAP_GONK_ADMIN` (`:1080`). It stays the host's. |
| `src/doors.rs` | `http_identity`, `proof_gated`, `http_proven_identity`, `session_token`, `session_key`, `SESSION_MARKER_PREFIX`, `PUBLIC_SITE_MARKER`, `carries_token_in_url` | The HTTP door's use of identity: the cookie, the proof gate, the per-request capability |
| `src/web.rs` | the `urn:iki:gonk:passkey:{op}` resource (about lines 5420 to 5810), `session_answer`, `names_a_body_token` | The ceremonies and session answers as a kernel resource |
| `src/admit.rs` | `UNPROVEN_PREFIX` | The marker that tells a page which writes a bare cookie held back |
| `src/person_claims.rs` | | Moves live ledger claims from a passkey IRI to its person (a ledger migration, not a file one) |
| `src/layers_view.rs` | the per-viewer cursor and subscription stores | Keyed by principal, and re-keyed from passkey to person (`tests/upgrade_from_tags.rs`) |
| `src/config.rs` | `passkey …`, `client …` and `grant set` subcommands, the `gonk.http.*` keys | The CLI and the config |
| `src/main.rs` | `passkey_list`, `Command::Passkey*` | The CLI's actions |
| `src/access.rs` | `Record` | The access-log segment that login and logout lines go to |
| `web/gonk.js` | | The browser half: WebAuthn ceremonies, the non-extractable proof key, the `gonk-proof` header |

### Persisted files

Every file is under the state directory, `<config home>/gonk/` (`quic::Layout::in_config_home`).

| File | Written by | Locked by |
| ---- | ---------- | --------- |
| `clients.json` | `quic::enrol`, `unenrol`, `rotate_enrolment` (and through them `onboard`). Every identity write goes through `Staged::commit` (`src/identity.rs:824` to `:836`): `migrate_locked` (`:766`) and `revoke` (`:1128`, through `committed_by_cli`) reach it directly; `remove_grant` (`:1327`), `add_grant` (`:1400`) and `attach` (`:1489`) through `write_staged`; and through `write_passkey` (which stages, then calls `write_staged`, `:1003` to `:1008`): `add_grant`'s and `attach`'s put-back of the entry before (`:1404`, `:1496`), `register_at` (`:2712`), `sign_in` (`:2769`, the sign count), `widen` (`:3115`, `:3124`, the session's `add-grant`) and `reassert_session` (`:3300`) | `Layout::lock_clients` |
| `grants.json` | `quic::put_grant` (`src/quic.rs:1358`, from `identity::invite` and the grant flags), `quic::enrol` (`:1556`), `refresh::refresh`, `refresh::respell_exec` and `refresh::set_grant` (`src/refresh.rs:346`, `:555`, `:623`) | `Layout::lock_grants` |
| `invites.json` | `identity::invite`, `invite_person`, `redeem` | `Layout::lock_invites` |
| `sessions.json` | `Passkeys::save` | no file lock: the in-process `Mutex<State>`, because one server writes it |
| `passkeys.log` | `identity::record_with` (append, from the CLI and the server) | none; append-only lines, opened `0600` (`src/identity.rs:1605`) |
| `clients.json.before-people` | `identity::people_backup_of`, before the first people rewrite | |
| `clients.json.before-people-<stamp>` and `-<stamp>-<n>` | `people_backup_of` when `clients.json.before-people` already holds a different file, a re-upgrade after a rollback (`src/identity.rs:841` to `:859`, ledger #4368) | |
| `sessions.json.format-1.bak` | the format-1 to format-2 rewrite (`sessions_backup`, `src/identity.rs:1872`) | |
| `grants.json.bak-<stamp>-refresh`, `-exec-split`, `-grant-set` | `refresh::refresh`, `respell_exec`, `set_grant` | |
| `.<name>.<pid>-<n>.tmp` | `quic::write_private`'s temporary for each file above, renamed over the target and removed on a failed write (`src/quic.rs:1644` to `:1662`) | |
| `.clients.json.lock`, `.grants.json.lock`, `.invites.json.lock` | `Layout::lock_beside` (`src/quic.rs:160`) | they are the locks |
| `quic/server.crt`, `quic/server.key` | `quic::server_identity`, made on first use (`src/quic.rs:209` to `:222`) | |
| `quic/clients/<name>/client.crt`, `server.crt`, `client.key` (when minted here) | `quic::add_client` (`src/quic.rs:284` to `:333`) | |

**Locks.** Each lock is an exclusive `flock` on a separate file beside its target, held from the
read to the rename, because the rename replaces the target's inode. They are taken in one
order, clients, then grants, then invites, and never twice in one thread
(`src/quic.rs:138` to `:171`). `sessions.json` has none.

**File modes.** Every file written through `write_private` is created `0600` and set to `0600`
again if a temporary was left over (`src/quic.rs:1698` to `:1710`); the lock files are opened
`0600` (`:1684`); the state and `quic/` directories are made `0700` (`private_dir`, `:1718`);
`passkeys.log` is opened `0600` (`src/identity.rs:1605`). The non-Unix arms set no mode
(`src/quic.rs:1689`, `:1714`).

**The `passkeys.log` line.** One line per event:
`<stamp_iso_ms> <class> <passkey IRI> label=<encoded> grant=<encoded>,<encoded>…<extra>` and,
for `gonk:PasskeyGrantAdded` and `gonk:PasskeyGrantRemoved`, ` person=<encoded person IRI>`
at the end (`record_with`, `src/identity.rs:1193` to `:1213`).

### The shapes each tag wrote

This repository's release tags are `ledger-v0.18.0` through `ledger-v0.27.2` (33 tags). The
table below comes from `git grep` over `src/identity.rs` at each tag. It groups the tags that
wrote the same shapes.

| Tags | Passkey in `clients.json` | `sessions.json` | `invites.json` entry |
| ---- | ------------------------- | --------------- | -------------------- |
| `ledger-v0.18.0` | `grant`, `label`, `public_key`, `sign_count` | none (sessions were in memory only) | `grant`, `expires` |
| `ledger-v0.20.0` to `ledger-v0.21.6` | as above | format 1: `log_seen`, `sessions` keyed by SHA-256 → `principal`, `grant`, `issued`, `last_seen`, `expires` | `grant`, `expires` |
| `ledger-v0.21.7` to `ledger-v0.25.0` | `grants` (a list), `label`, `public_key`, `sign_count` | format 1 with `grants` (a list) | `grant`, `expires` |
| `ledger-v0.25.1` to `ledger-v0.26.2` | `person`, `rp_id` and the mirrored `grants`, beside a `people` map (`label`, `grants`) | format 1 with `grants` | adds `person` for a second device's invite |
| `ledger-v0.26.3` to `ledger-v0.27.2` (and `main`) | as above | format 2: adds `proof_key` | as above |

The `clients` section of `clients.json` (the certificate map decision 2 gives the library) has
three forms per fingerprint, beside an optional top-level `"default"` grant name:
`"<fingerprint>": "<grant>"`, `"<fingerprint>": {"grant": "<grant>", …}`, and an object with
no `grant` (for example only a `label`), which is served under `"default"` and refused with the
file when there is no `"default"` (`parse_enrolment`, `src/quic.rs:740` to `:782`).

| Tags | `clients` section and `"default"` |
| ---- | --------------------------------- |
| `ledger-v0.18.0` to `ledger-v0.27.2` (and `main`) | the three forms above and `"default"`; `parse_enrolment` is byte-identical at all 33 tags (checked by hashing the function's text at each tag) |

`grants.json` (grant name → scope list, or an object with `scopes`) has the same shape at every
tag. Its rewrites leave backups named `grants.json.bak-{stamp}-refresh` (from
`ledger-v0.23.1`) and `-exec-split` and `-grant-set` (from `ledger-v0.24.2`). Starting at
`ledger-v0.24.2`, `refresh::respell_exec` rewrites `urn:cap:exec:git` and `urn:cap:exec:gh` to
`urn:cap:exec:read:git` and `urn:cap:exec:read:gh` at every start (`grants.rs` `RETIRED_EXEC`).
That rewrite is a file migration of its own, the first of the chain (number 0 in
[Migrations that exist today](#migrations-that-exist-today)). Where it goes is decision 11.

**A downgrade risk.** Tags up to `ledger-v0.21.6` read only `grant`. `mirror_grants` writes
`grant` only for a person with exactly one grant. So a person with several grants cannot be
loaded after a downgrade to `ledger-v0.21.6` or older. This comes from reading the code and
was not tested. The library keeps today's behavior and its tests say so. `passkeys.log` is
appended at every tag. Its line classes grew over time, each first seen by `git grep` at the
tag named: `gonk:PasskeyRevoked` and `gonk:PasskeySessionsEnded` (`ledger-v0.18.0`),
`gonk:PasskeyGrantAdded` and `gonk:PasskeyGrantRemoved` (`ledger-v0.21.7`), then
`gonk:PasskeyAttached` (`ledger-v0.25.1`). `main` adds `gonk:PasskeyInviteCanceled`, whose
third field is `-` when no passkey's revocation canceled the invite, and a `had_passkey` flag
on a person's entry in `invites.json`; both are skipped by every tag above.

**Two facts checked beyond the tags:**

- **No crates.io release.** There is no `ikigai-gonk` crate on crates.io:
  `https://crates.io/api/v1/crates/ikigai-gonk` answered `404` on 2026-12-06. So the 33 tags
  are every release, and no published crate wrote a shape not listed here.
- **A conflict with an existing test's comment.** `tests/upgrade_from_tags.rs` says
  `v0.24.1` and `v0.24.2` wrote a passkey with one `grant`. At those tags `write_passkey`
  writes `grants` (the change is at `ledger-v0.21.7`). The test still passes, because a
  single `grant` is read too. But its fixtures for `v0.24.x` are not what those tags wrote.
  The library's fixtures below follow the tags, not that comment.

### Config keys

All are under the host's prefix, `gonk.` (the key list, `src/config.rs:174` to `:194`):

- `gonk.http.session_max_hours`: a whole number of hours from 1 to 720, default 12
  (`config::session_max_seconds`, `src/config.rs:3021`; 12 is `identity::SESSION_SECONDS`, 720
  is `READ_ONLY_SESSION_SECONDS / 3600`, `src/identity.rs:298`, `:303`)
- `gonk.http.session_idle_minutes` (default 60, `DEFAULT_IDLE_SECONDS`)
- `gonk.http.public_origin` (the public site's origin, and so its relying party)
- `gonk.http.public_bind` (where the public listener binds; the host's, not identity's)
- `gonk.port` (the local site's origin is `http://localhost:<port>`)
- `gonk.bind` (where the local HTTP listener binds, read at `src/config.rs:3484`; the cookie
  is accepted there)
- `gonk.socket` (the owner's Unix socket, read at `src/config.rs:2515`; the one door where a
  session token may be named in a body)
- `gonk.quic.bind` (the QUIC listener, read at `src/config.rs:3131`; it serves the
  certificates in `clients.json`'s `clients` section)
- `gonk.onboard` and `gonk.onboard.door` (the onboarding controller, which enrolls and
  unenrolls certificates and their grants, `src/onboard.rs`)

Constants that are not config today: `CHALLENGE_SECONDS` (5 min), `INVITE_MINUTES` (30, and
`--minutes` overrides it per invite), `MAX_PENDING` (256),
`PROOF_SKEW_SECONDS` (120), `SEEN_WRITE_SECONDS` (60). The session limits became settings
in ledger #5357: `gonk.http.sessions.max` (1024) and `gonk.http.sessions.per_person` (8, over
every passkey of one person; it replaced `MAX_SESSIONS_PER_PASSKEY`, 16 per passkey).

### Capability spellings

- Identity holds no capability of its own. It stores grant names and scope lists, and it
  classifies scopes:
  - `read_only` and `split_past_write` (`src/identity.rs:400`; `split_reads`, `:344`, is its
    reads half) decide which scopes survive the write bound: every read, and every scope
    under `BUDGET_PREFIX` (`urn:cap:store:budget:`, `src/identity.rs:381`, ledger #4810).
  - `split_unproven` decides which survive a missing proof: every read (`read_only`, one
    scope at a time), every scope under `UNPROVEN_KEEPS` (four entries: `urn:cap:net:`,
    `urn:cap:script:run:`, `urn:cap:store:answer:` and `urn:cap:store:budget:`,
    `src/identity.rs:373`) and gonk's own
    `urn:cap:gonk:…:read` (`src/identity.rs:419` to `:427`).
  - `refuse_broad` (`src/identity.rs:3681`) is `quic::grant_refusal`
    (`src/quic.rs:1029` to `:1100`), which refuses a whole grant that names any of:
    `urn:cap:store:read` or `urn:cap:store:write` (`grants::broad_store_scopes`); the exec
    wildcards `urn:cap:exec:*`, `urn:cap:exec:read:*`, `urn:cap:exec:write:*` and the net
    wildcard `urn:cap:net:*` (`wildcard_refusal`, `src/quic.rs:1107`); the retired
    `urn:cap:exec:git` and `urn:cap:exec:gh` (`retired_exec_refusal`, `:1139`); a door marker
    (anything under `urn:iki:gonk:door:`); a principal's name (a scope under
    `CLIENT_IRI_PREFIXES` or `urn:cap:principal:`); the owner's tokens in `CAP_GONK_ADMIN`
    (`urn:cap:gonk:backup`, `urn:cap:gonk:restore`, `urn:cap:gonk:onboard:admin`,
    `urn:cap:gonk:browse:roots`, `urn:cap:log:read`, `urn:cap:log:write`,
    `urn:cap:log:config`, `src/grants.rs:1080`); and the store's host reserve
    `urn:cap:store:reserve` (`budget::store_reserve_scopes`).
- The door markers are scopes no grant may name (all under `admit::DOOR_PREFIX`,
  `urn:iki:gonk:door:`, `src/admit.rs:147`): `urn:iki:gonk:door:session:<key>`,
  `urn:iki:gonk:door:site:public`, `urn:iki:gonk:door:unproven:<scope>`,
  `urn:iki:gonk:door:http` (`doors::HTTP_DOOR_MARKER`, `src/doors.rs:1376`, on every HTTP
  capability, so the passkey resource refuses a session token in an HTTP body) and
  `urn:iki:gonk:door:refused:token-in-url` (`admit::REFUSED_TOKEN_IN_URL`,
  `src/admit.rs:143`).
- The retired `urn:cap:exec:git` (and `urn:cap:exec:gh`) may still sit in an old
  `grants.json`. At every start `refresh::respell_exec` rewrites each to its read spelling,
  with a backup (`src/refresh.rs:555`, called at `src/main.rs:354`). One met after that (a hand
  edit, a `--scope`) makes `grant_refusal` refuse the WHOLE grant (`src/quic.rs:1139`), so it
  is not a scope that lapses at the write bound: the grant holding it grants nothing.

### Routes, cookies and headers

- `/auth/{op}` → `urn:iki:gonk:passkey:{op}` (`doors.rs:1904`). It is also reachable as
  `/iki/gonk/passkey/{op}` and as a `/k` command, which name a person but no session. The ops
  are `register-options`, `login-options`, `register`, `login`, `add-grant-options`,
  `add-grant`, `reassert-options`, `reassert`, `logout`, `logout-all`, `session` (Source and
  Sink) and `site` (Source).
- The cookie is `gonk_session`, set with `Path=/; HttpOnly; SameSite=Strict; Max-Age=…`, plus
  `Secure` at the public site (`Site::session_cookie`). It is cleared with `Max-Age=0`. When
  a request carries more than one `gonk_session` cookie, it has no session (`doors.rs:1641`).
- The header is `gonk-proof: <unix seconds>.<nonce>.<signature>`, over
  `gonk-proof-1\n<METHOD>\n<path>\n<timestamp>\n<nonce>` (`identity::proof_message`).
- The invite link is `http://localhost:<port>/#invite=<code>`. The code rides in the fragment,
  so it is never sent to a server in a request line.
- A body or query `content=` token is refused over HTTP (`names_a_body_token`,
  `carries_token_in_url`). Only the owner's Unix socket may name a token.

### Migrations that exist today

0. **The exec respelling** (`refresh::respell_exec`, `src/refresh.rs:555`; from
   `ledger-v0.24.2`). It runs FIRST at a server start and nowhere else: its one caller is
   `src/main.rs:354`, before `Passkeys::new` (`src/main.rs:1175`). It runs under
   `lock_grants`, with a `grants.json.bak-<stamp>-exec-split` backup, and returns what it
   moved. `main.rs` then prints three `ikigai-gonk:` lines and writes one access-log entry per
   rewritten scope (`Respelling::entry`), or a fourth line when the log is off
   (`src/main.rs:356` to `:381`); `respell_exec` itself writes no log.
   `tests/upgrade_from_tags.rs` runs it in this order (`start`, `:101` to `:104`).
1. **People** (`identity::migrate`, `migrate_locked`, `migrate_doc`; ledger #4305 and ledger #4368).
   It runs at every start (`Passkeys::new_at`) and before each identity write to
   `clients.json`: those writers read through `Staged::read` (the six sites in
   `src/identity.rs`, `:761`, `:1007`, `:1131`, `:1310`, `:1381`, `:1477`), which migrates in
   memory, and the migrated file is written only together with the writer's own change
   (`Staged::commit`). The three certificate writers do NOT run it: `quic::unenrol`
   (`src/quic.rs:411` to `:423`), `rotate_enrolment` (`:439` to `:478`) and `enrol`
   (`:1556` to `:1585`) read the file with `read_object` and write it back with
   `write_private`, leaving its passkeys as they found them. `client add`, `client remove`
   and onboard reach them. It is idempotent, and
   it backs up `clients.json` once before its first rewrite (`people_backup_of`). It runs
   second at a start, inside `Passkeys::new_at` (`src/identity.rs:2271`). It gives
   each passkey without a `person` a person of its own, and it mirrors `grants` (and a single
   `grant`) onto the passkey for an older reader.
2. **Sessions format 1 to 2** (`load_sessions`, `src/identity.rs:2000`; ledger #4543). It runs
   third, after the people migration, in the same `new_at` (`:2282`, its one caller), so only
   at a server start. It reads `grant` or `grants`,
   backs up to `sessions.json.format-1.bak` once, and rewrites the sessions without a key.
   Fixtures are in `tests/fixtures/sessions_4543/`.
3. **Claims from a passkey to its person** (`person_claims::run`). This is a LEDGER migration
   over the store. It stays the host's: the library does not know about ledgers.
4. **Layers-view stores keyed by a passkey IRI** (`layers_view`). This stays the host's.
5. **Not migrations, but read-compatible:** `parse_passkeys` reads `grant` or `grants`. The
   sessions loader drops expired entries. The log offset `log_seen` is reset when the log is
   shorter than it.

## The boundary

**The library** (no kernel server, no routes, no pages; it links `ikigai-core`, below):

- Types: `Person`, `Passkey` (today's `Enrolled`), `Grant` (a name and a scope list),
  `Invite`, `Session`, `Site`, `Authenticated`, `Bounds`, `Proof`.
- Stores, each over a path the host gives and each with its lock: `ClientStore`
  (`clients.json`: people, passkeys and certificates), `GrantStore` (`grants.json`, stored
  and read, never computed), `InviteStore`, `SessionStore` (`sessions.json` plus the log
  offset), `PasskeyLog` (`passkeys.log`).
- Verification: challenges (sealed, single-use), registration by invite, login through
  `ikigai_passkey::verify`, re-assertion, the session proof, the two bounds.
- The migration chain for every file above, with its backups and fixtures.
- Scope classification as a policy the host supplies (`ScopePolicy`, below). The library ships
  the default for `read_only`. gonk's `urn:cap:gonk:` rule is gonk's.

**Taken from the sibling crates, not reimplemented:**

| Need | Provided by | What the library does |
| ---- | ----------- | --------------------- |
| WebAuthn assertion verification (signature, rp id hash, flags, sign count) | `ikigai-passkey::verify`, `RegisteredCredential`, `Assertion`, `Policy` (gonk pins `ikigai-passkey = "0.6.0"`, `Cargo.toml:1418`) | Calls it, as `identity.rs` does today. It parses no authenticator data of its own beyond what registration needs to build a `RegisteredCredential`. |
| Carrying `Set-Cookie` on an answer, with its header-injection check and its cacheability rule | `ikigai-web::with_headers` and `EndpointHeader::SetCookie` (gonk pins `ikigai-web = "0.7.0"`, `Cargo.toml:1227`; `entity.rs`) | Returns the cookie VALUE only (`cookie()`, `clear_cookie()`). The host attaches it with `with_headers`, as `web.rs` does at line 5378 today. |
| Signature graphs, `urn:sign:` | `ikigai-sign` (gonk pins `"0.7.0"`, `Cargo.toml:1556`) | Nothing. The session proof is not a signature graph (decision 5). |

The private atomic write, the per-file locks and the random source (`getrandom`) have no
equivalent in those three crates, at the versions gonk's `Cargo.lock` resolves its pins to
(`ikigai-web` 0.7.0, `ikigai-sign` 0.7.1, `ikigai-passkey` 0.6.3): a `grep` of their sources
for `rename(`, `sync_all`, `flock` and `getrandom` finds only in-memory `Mutex` locks, and
`getrandom` only as `ikigai-sign`'s wasm-target dependency. So they move from `quic.rs` into
the library.

**What the code to move links today.** It is not kernel-free. `principal_refusal` builds an
`ikigai_core::Capability` to check that a credential id fits a principal
(`src/identity.rs:497` to `:499`), and the sign-in lines are `ikigai_log::Entry` values with
`ikigai_log::ANONYMOUS_PRINCIPAL` (`src/identity.rs:2407` to `:2414`); `grant_refusal`
reads `ikigai_core::PRINCIPAL_SCOPE_PREFIX` and `ikigai_log`'s capability names. The plan:
the library depends on `ikigai-core` for `Capability` and the principal limits, because a
person's IRI must fit what the kernel accepts and a copy of that rule would drift; the
`ikigai_log::Entry` building stays in the host, behind the `AuditSink` below, so the library
does not depend on `ikigai-log`. It runs no kernel server and serves no route.

**The host**:

- Route paths (`/auth/{op}`), the kernel resource and its IRIs, the pages and the browser
  script.
- The config prefix and the reading of its keys. The library reads no config file: it takes
  the values, and takes the prefix only to NAME a key in a refusal (`Bounds::parse`).
- Grant COMPUTATION (`grants.rs`, the `--ledger` and other flags) and `grant_refusal`'s
  host-specific checks.
- The per-request capability: from `Authenticated` plus `GrantStore`, through its own clamps
  (workspace partition, door markers, the proof gate).
- Ledger-side migrations (`person_claims`, layers-view re-keying) and the access log.
- The CLI's words. The library offers the operations that the CLI calls.

## The crate's name and home

| Option | What it costs at release time | The publish sequence for the first release |
| ------ | ----------------------------- | ------------------------------------------ |
| **`ikigai-identity` in the `ikigai-cli` workspace, with its own version line** (recommended) | One more crate in a workspace that already releases `ikigai-passkey` and `ikigai-web`, and a fix lands in one PR beside the verifier it calls. Cost: every identity fix waits for an `ikigai-cli` release, and gonk takes a pin bump for it. gonk pins `ikigai-passkey = "0.6.0"` (`Cargo.toml:1418`) while crates.io has `0.7.0`, so that lag already exists. With its own version line (as `ikigai-time` has, `0.10.0`) it moves only when it changes. | Item 1 merges unpublished; `0.1.0-rc.1` is published alone; gonk's item 2 branch pins `=0.1.0-rc.1` and goes green; `0.1.0` is published from the same source; the branch re-pins `"0.1.0"`, goes green again and merges (decision 8). |
| The same workspace, as a lockstep member (`version.workspace = true`) | Released at the workspace's version (`0.7.0` at `ikigai-cli` main `3e34075`), so it takes a new MINOR at every cascade from `ikigai-core`, whether it changed or not. Under `0.x` a new minor is a breaking version to Cargo, so every cascade forces every host to bump its pin, and the version stops saying when a crate that OWNS PERSISTED STATE changed its files or its migration chain: a ceiling on what the version can tell a host. | A pre-release of one member alone is not possible; the first publish is the workspace's next release, after item 2 is proved some other way. |
| A repository of its own (`ikigai-rs/ikigai-identity`) | Its own release cadence, tags and CI. Cost: one more repository to tag, sign and verify (the shared signer workflow), and a second place `ikigai-passkey` breaking changes must be chased. | As the recommended row, from its own repository's release workflow. |
| A workspace member inside `ikigai-gonk` | The least work on day one. Cost: gonk's repository becomes the second host's dependency, gonk's release becomes its release, and the name says gonk. | Published with a gonk release. |

Whichever is chosen, the crate's own tests carry the per-tag fixtures below, so a host never
has to.

## The API

These signatures are a sketch. Names are singular, with the type first. Every partition is by
a named key (`PersonId`, `CredentialId`, `SessionHash`, `GrantName`, `InviteHash`).

```rust
/// Everything a host decides. Two hosts with two `Host`s share no file, no cookie, no IRI.
pub struct Host {
    /// The state directory: `<config home>/gonk` for gonk. Every file is inside it.
    pub state_dir: PathBuf,
    /// The IRI spellings, each a prefix: gonk's are `urn:iki:gonk:person:id:`,
    /// `urn:iki:gonk:passkey:`, and for a certificate `urn:iki:host:gonk:client:` with the
    /// legacy `urn:iki:gonk:client:` still read (`quic::CLIENT_IRI_PREFIXES`).
    pub iri: IriScheme,
    /// The cookie name: `gonk_session`.
    pub cookie_name: String,
    /// The local site and the public site, if any. Each has an rp_id, an origin and Secure.
    pub local_site: Site,
    pub public_site: Option<Site>,
    /// The host's config prefix, `gonk.` for gonk: used to NAME a key in a refusal
    /// (`gonk.http.session_max_hours = … is not …`). The host still reads its own file.
    pub config_prefix: String,
    /// The session bounds, built by `Bounds::parse` from the host's two values.
    pub bounds: Bounds,
    /// How scopes are classified for the write bound and the proof gate.
    pub scope_policy: Arc<dyn ScopePolicy>,
    /// Where login, logout and session-end records go (gonk: `access::Record`).
    pub audit: Option<Arc<dyn AuditSink>>,
    /// The words that name the host in refusals and stderr (Strings that name the host):
    /// `ikigai-gonk`, `ikigai-gonk:` and `gonk:` for gonk.
    pub cli_name: String,
    pub log_prefix: String,
    pub log_prefix_short: String,
    /// The proof's header name and domain separator: `gonk-proof` and `gonk-proof-1`.
    pub proof_header: String,
    pub proof_domain: String,
    /// The random source (the OS for a server; fixed bytes in a snapshot test).
    pub random: Arc<dyn Random>,
}

/// No free fields: today the write bound is DERIVED, `min(max, 12 h)`
/// (`Passkeys::write_seconds`, `src/identity.rs:2327`), and the two others are validated
/// (`src/config.rs:3021` to `:3071`). `parse` moves that validation into the library, so a
/// second host cannot set a write bound past 12 h or an idle bound past the absolute one.
pub struct Bounds { max_seconds: u64, idle_seconds: u64 }
impl Bounds {
    /// `max_hours`: 1 to 720, absent 12. `idle_minutes`: 1 to the absolute end, absent 60.
    pub fn parse(config_prefix: &str, max_hours: Option<&str>, idle_minutes: Option<&str>) -> Result<Bounds, IdentityError>;
    pub fn write_seconds(&self) -> u64; // min(max_seconds, 12 h)
}

pub trait ScopePolicy: Send + Sync {
    /// Kept past the write bound (gonk: `identity::read_only` per scope, or a scope under
    /// `BUDGET_PREFIX`: the rule of `split_past_write`).
    fn keeps_past_write_bound(&self, scope: &str) -> bool;
    /// Kept without a proof (gonk: `split_unproven`'s rule, `urn:cap:gonk:…:read` included).
    fn keeps_without_proof(&self, scope: &str) -> bool;
    /// Refused in any stored grant (gonk: `refuse_broad` plus `quic::grant_refusal`).
    fn refuse(&self, grant: &GrantName, scopes: &[String]) -> Result<(), String>;
    /// A retired spelling's replacement, for the chain's first step over `grants.json`
    /// (gonk: `grants::exec_respelling`; decision 11). `None` keeps the scope.
    fn respelling(&self, scope: &str) -> Option<String>;
}

pub trait AuditSink: Send + Sync {
    fn login(&self, record: &SessionRecord);
    fn logout(&self, record: &SessionRecord, why: &str);
}

impl Identity {
    /// Run the migration chain, then load sessions and tail the log.
    pub fn open(host: Host, now: u64) -> Result<(Identity, MigrationReport), IdentityError>;

    pub fn challenge(&self, site: &Site, purpose: Purpose, now: u64) -> Result<Challenge, IdentityError>;
    pub fn register(&self, site: &Site, body: &[u8], now: u64) -> Result<Passkey, IdentityError>;
    pub fn login(&self, site: &Site, body: &[u8], now: u64) -> Result<(SessionToken, Authenticated), IdentityError>;
    /// Each REPLACES the session and returns the new token (the only copy), as
    /// `Passkeys::reassert` returns `(String, Identity)` (`src/identity.rs:3232`) and
    /// `Passkeys::add_grant` `(String, Identity, String)`, the last the grant added (`:2991`).
    /// `door` is today's `SignedIn`: the HTTP door's session key and principal, from the cookie.
    pub fn reassert(&self, site: &Site, body: &[u8], door: SignedIn<'_>, now: u64) -> Result<(SessionToken, Authenticated), IdentityError>;
    pub fn add_grant(&self, site: &Site, body: &[u8], door: SignedIn<'_>, now: u64) -> Result<(SessionToken, Authenticated, GrantName), IdentityError>;
    pub fn logout(&self, token: &SessionToken);
    pub fn logout_all(&self, token: &SessionToken, now: u64) -> Option<usize>;

    /// The page's sign-out (`Passkeys::logout_credential`, `src/identity.rs:3444`): ends
    /// every session of ONE passkey, since an HttpOnly page cannot name its token. `op` is the
    /// log line's operation. Returns how many ended.
    pub fn logout_credential(&self, credential: &CredentialId, op: &'static str) -> usize;
    /// The options before a ceremony, spending nothing. Both match today's signatures.
    /// `reassert_options` (`:3199` to `:3205`) takes what the route passes today
    /// (`src/web.rs:5673`): the body's `session` token and `sessionId`, each optional, and the
    /// door; it finds the session to replace (`reassert_target`), authenticates it, and
    /// returns its passkey's credential id (for `allowCredentials`) and a fresh sealed
    /// challenge, as today's `(String, String)`.
    pub fn reassert_options(&self, token: Option<&SessionToken>, session_id: Option<&str>, door: SignedIn<'_>, now: u64) -> Result<(CredentialId, Challenge), IdentityError>;
    /// Today's `add_grant_preview_as` (`:2946` to `:2959`), which the route calls
    /// (`src/web.rs:5608`): it refuses before any ceremony when the session is not live, the
    /// invite names a person, the invite is not valid, or the person already holds the grant;
    /// it returns the grant and the credential id of the session's passkey, as today's
    /// `(String, String)`. Today's token-only `add_grant_preview` (`:2936`) is this with
    /// `SignedIn::Token`, so the library has the one function and gonk's adapter keeps both
    /// names. The challenge is the route's next call, `challenge(…, Purpose::AddGrant, …)`.
    pub fn add_grant_preview(&self, signed_in: SignedIn<'_>, invite: &InviteCode, now: u64) -> Result<(GrantName, CredentialId), IdentityError>;
    /// Reads the server makes for its pages and doors:
    pub fn check_label(&self, label: &str) -> Result<(), IdentityError>;      // `:2502`
    pub fn invite_grant(&self, invite: &InviteCode) -> Result<GrantName, IdentityError>; // `:2515`
    pub fn none_enrolled(&self) -> bool;                                       // `:2551`
    pub fn labels(&self) -> BTreeMap<CredentialId, String>;                    // `:2561`
    /// Every credential a principal names: one for a passkey IRI, each passkey of a person.
    pub fn credentials_of(&self, principal: &str) -> Vec<CredentialId>;       // `:3410`
    /// Whether the session has bound a proof key.
    pub fn bound(&self, token: &SessionToken) -> bool;                         // `:3520`

    /// AUTHENTICATION ONLY: who holds this session, which passkey, its bounds and proof key.
    /// The host reads no scope from it. In today's order (`Passkeys::identity_at`,
    /// `src/identity.rs:3529` to `:3633`):
    /// 1. It tails `passkeys.log` (`:3532`), which ends the sessions a CLI revoke or logout
    ///    named. No session under this key: `Ok(None)`.
    /// 2. It ENDS this session when it is past its idle bound or its stored end
    ///    (`Session::over`, `:3537` to `:3555`): removed, saved, and one session-end record
    ///    through `AuditSink` (`why` `idle` or `expired`). `Ok(None)`.
    /// 3. It ends EVERY session of a passkey no longer enrolled (`:3564` to `:3590`), with a
    ///    record (`why` `unenrolled`). `Ok(None)`. When `clients.json` cannot be read at this
    ///    step, today's `current_passkeys().ok()?` (`:3567`) returns `None` and ends nothing;
    ///    the library returns `Err(IdentityError::ClientsUnreadable)`, which the host treats
    ///    as no session, and neither this session nor any other is ended.
    /// 4. Only then does it resolve the grant's scopes (`:3591`), to compute the lifetime.
    ///    When that fails it returns `Err(IdentityError::GrantUnresolved)` and does nothing
    ///    more: steps 1 to 3 have already run, but this session is not ended and its idle
    ///    clock does not advance.
    /// 5. It ends the session past the absolute end that lifetime gives (`:3595`, `:3604`),
    ///    with a record (`why` `expired`). `Ok(None)`.
    /// 6. Only then does it advance `last_seen` (`:3627`), saving at most once a minute.
    /// The scopes read at step 4 stay inside the returned value, for `scopes` on THIS request
    /// only (one read of `grants.json` per request, as today); the session never stores them.
    pub fn authenticate(&self, token: &SessionToken, now: u64) -> Result<Option<Authenticated>, IdentityError>;
    /// ISSUE a nonce for one signed write, sealed like a challenge (`src/identity.rs:3471`).
    pub fn proof_nonce(&self, now: u64) -> Result<String, IdentityError>;
    /// Verify a proof against the session's bound key and SPEND its nonce (`:3480`).
    pub fn proven(&self, token: &SessionToken, method: &str, target: &str, proof: Option<&str>, now: u64) -> bool;

    /// The person's grants' scopes as `authenticate` read them for this request from
    /// `grants.json` (through the `file_cache` stamp), with the WRITE BOUND already applied:
    /// past it, `scopes` holds only what `ScopePolicy::keeps_past_write_bound` keeps and
    /// `restore` the rest, as
    /// `Passkeys::identity_at` does today (`src/identity.rs:3597` to `:3601`).
    pub fn scopes(&self, who: &Authenticated, now: u64) -> Result<Scoped, IdentityError>;
    /// The proof gate, by `ScopePolicy::keeps_without_proof`: with `proven == false`, what it
    /// keeps and the rest, which the host turns into its unproven markers.
    pub fn gate(&self, scopes: Vec<String>, proven: bool) -> Gated;

    /// The `Set-Cookie` VALUE. The host carries it with `ikigai_web::with_headers`.
    pub fn cookie(&self, site: &Site, token: &SessionToken, seconds: u64) -> String;
    pub fn clear_cookie(&self, site: &Site) -> String;

}

/// The operator's operations (the CLI's actions), FREE functions as they are today: today they
/// take `&Layout` (`identity::revoke(layout, which, now_ms)`, `src/identity.rs:1128`), because
/// the CLI runs in another process with no `Passkeys` open. In the library they take `&Host`
/// (which holds the state directory) and write the same `passkeys.log` line the server tails.
pub mod operator {
    /// Writes the grant FIRST (`quic::put_grant`, refused unless `force` when it would replace
    /// a different one), then the invite, as `identity::invite` does (`src/identity.rs:1617`).
    pub fn invite(host: &Host, grant: &GrantName, scopes: &[String], force: bool, minutes: u64, now: u64) -> Result<InviteCode, IdentityError>;
    /// Returns today's triple (`:1650`): the code, the person's IRI and the person, which
    /// `passkey invite --person` prints. `person` is any key `resolve_person` accepts.
    pub fn invite_person(host: &Host, person: &str, minutes: u64, now: u64) -> Result<(InviteCode, PersonId, Person), IdentityError>;
    pub fn revoke(host: &Host, which: Which<'_>, now: u64) -> Result<Passkey, IdentityError>;
    pub fn end_sessions(host: &Host, which: Which<'_>, now: u64) -> Result<Passkey, IdentityError>;
    /// Returns the passkey and the person it left (today `(Enrolled, String)`, `:1470`).
    pub fn attach(host: &Host, which: Which<'_>, person: &PersonId, now: u64) -> Result<(Passkey, PersonId), IdentityError>;
    pub fn add_grant(host: &Host, which: Which<'_>, grant: &GrantName, now: u64) -> Result<Passkey, IdentityError>;
    pub fn remove_grant(host: &Host, which: Which<'_>, grant: &GrantName, now: u64) -> Result<Passkey, IdentityError>;
    /// `ikigai-gonk grant set` (`refresh::set_grant`, `src/refresh.rs:623`), with today's
    /// `now_millis` (it stamps the `-grant-set` backup's name) and today's answer: `GrantSet`
    /// (`:594` to `:602`) is the diff (`GrantDiff`), whether the file was written, and the
    /// backup's path, which the CLI prints.
    pub fn set_grant(host: &Host, grant: &GrantName, scopes: &[String], force: bool, now_millis: u64) -> Result<GrantSet, IdentityError>;
    /// Reads the CLI and the host's other modules make today:
    pub fn resolve_person(host: &Host, key: &str) -> Result<(PersonId, Person), IdentityError>; // `:1419`
    pub fn grant_changes(host: &Host) -> Result<Vec<GrantLogLine>, IdentityError>;            // `:1252`
    /// Person by passkey IRI, for the ledger-side re-keying (`:2226`).
    pub fn passkey_people(host: &Host) -> Result<BTreeMap<String, PersonId>, IdentityError>;
    /// The passkey IRIs a person was known by before people (`:2237`), for dispatch cursors.
    pub fn former_principals(host: &Host, principal: &str) -> Vec<String>;
}

pub mod migration {
    /// The chain's first step alone, today's `refresh::respell_exec` (`src/refresh.rs:555`):
    /// what moved and the backup, or `None` when nothing did. `Identity::open` runs it too.
    pub fn respell_grants(host: &Host, now_millis: u64) -> Result<Option<(Vec<Respelling>, PathBuf)>, IdentityError>;
}

/// The QUIC certificate map in `clients.json` (decision 2) and the grant write beside it,
/// today's `src/quic.rs` functions over `&Host` in place of `&Layout`. None runs the people
/// step: each reads `clients.json` as an object and writes it back, as today.
pub mod certificate {
    pub fn parse_enrolment(text: &str) -> Result<Enrolment, IdentityError>;            // `:740`
    pub fn enrol_refusal(host: &Host, grant: &GrantName, fingerprint: Option<&str>, scopes: &[String], force: bool) -> Result<GrantDiff, IdentityError>; // `:1512`
    pub fn enrol(host: &Host, grant: &GrantName, fingerprint: &str, scopes: &[String], force: bool) -> Result<(), IdentityError>; // `:1556`
    pub fn unenrol(host: &Host, fingerprint: &str) -> Result<bool, IdentityError>;      // `:411`
    pub fn rotate_enrolment(host: &Host, old: &str, new: &str) -> Result<Option<GrantName>, IdentityError>; // `:439`
    pub fn remove_client(host: &Host, key: &str, by_name: bool) -> Result<Removed, IdentityError>; // `:552`
    pub fn client_iri(host: &Host, fingerprint: &str) -> String;                       // `:626`
    pub fn client_iri_of(host: &Host, name: &str) -> Result<String, IdentityError>;    // `:345`
}
// `operator::put_grant(host, grant, scopes, force) -> Result<(), IdentityError>` is today's
// `quic::put_grant` (`src/quic.rs:1358`): `grant_refusal` through `ScopePolicy::refuse`,
// then a refusal unless `force` when it would replace a different grant, under `lock_grants`.

pub trait Random: Send + Sync { fn fill(&self, bytes: &mut [u8]); }

/// Today's `identity::Which` (`src/identity.rs:1083`) and `SignedIn` (`:259`), unchanged.
pub enum Which<'a> { Label(&'a str), Credential(&'a str) }
pub enum SignedIn<'a> {
    Token(&'a str),
    Principal(Option<&'a str>),
    Session { key: &'a str, principal: Option<&'a str> },
}

/// What `authenticate` answers. Its fields are `pub` except the scopes it read for THIS
/// request, which only `Identity::scopes` hands out.
pub struct Authenticated {
    pub person: PersonId,
    pub passkey: Passkey,           // today's `Identity::enrolled`
    pub session: SessionHash,       // the session's key, SHA-256 of the token, hex
    pub issued: u64,
    pub expires: u64,               // the absolute end
    pub write_expires: u64,         // the write bound, never past `expires`
    pub proof_bound: bool,
    grant_scopes: Vec<String>,      // private: read at step 4, for this request only
}

/// What `scopes` answers: today's `Identity::scopes` and `Identity::restore` (`:2179`, `:2188`).
pub struct Scoped { pub scopes: Vec<String>, pub restore: Vec<String> }
/// What `gate` answers: what a request without a proof keeps, and what it held back.
pub struct Gated { pub kept: Vec<String>, pub unproven: Vec<String> }
/// What `AuditSink` is given: the session's principal, its passkey, its key, and the op.
pub struct SessionRecord { pub principal: String, pub credential: CredentialId, pub session: SessionHash, pub op: &'static str }

/// `GrantSet` is today's `refresh::GrantSet`: `change: GrantDiff`, `wrote: bool`,
/// `backup: Option<PathBuf>`. `MigrationReport` holds, per step, what it rewrote and the
/// backup's path: the respelling's `Vec<Respelling>`, the people step's `migrated` and
/// `mirrored` counts, and whether the sessions were rewritten from format 1.
```

**`GrantChange` is two types today, and the library names them apart.** `quic::GrantChange`
(`src/quic.rs:1241`) is the diff a grant write makes (`existed`, `removed`, `added`), and
`identity::GrantChange` (`src/identity.rs:1230`) is one `gonk:PasskeyGrantAdded` or
`…Removed` line read back from `passkeys.log` (`at`, `credential_id`, `added`, `grant`,
`invite`, `by`, `person`, `src/identity.rs:1230` to `:1246`). In the library they are
`GrantDiff` and `GrantLogLine`. gonk's adapter (item 2) keeps both old names as aliases.

**A session caches authentication, never authority.** `authenticate` returns a person, a
credential, a session key, `issued`, the write bound and whether a proof key is bound. The
host reads no scope from it: the scopes read at its step 4 are carried inside the returned
value, private to the library, and reach the host only through `scopes`, for this request
only; the session never stores them. For every request, the host:

1. calls `authenticate`, which runs today's `identity_at` steps in today's order: the log
   tail, the end of a session past its idle bound or stored end, the end of an unenrolled
   passkey's sessions, the grant's resolution, the end past the absolute end, and last the
   idle clock; an `Err` or `None` is no session;
2. calls `scopes`, which takes the grant's scopes `authenticate` read for this request from
   `grants.json` and `clients.json` through their caches, so a narrowed grant or a revoked
   passkey takes effect on the next request, and applies the write bound to the GRANT's
   scopes only;
3. adds its own host-derived scopes and decides their lapse itself (gonk:
   `grants::workspace_grants`, added when the grant writes somewhere, `writes_somewhere`
   at `src/doors.rs:868`; past the write bound only a scope under
   `urn:cap:ui:workspace:write:` goes to `restore`, `:884` to `:894`. A read-only grant holds
   no workspace scope, EXCEPT that a person with saved workspaces (`has_saved`, ledger #4768)
   gets `workspace_store::READ` plus the person's id, whatever the grant is, `:872` to
   `:881`: the read of their own partition alone, never the save);
4. calls `proven` and then `gate`, which applies the proof gate by the host's `ScopePolicy`
   to everything, the host's scopes included;
5. adds its door markers (gonk: `urn:iki:gonk:door:session:<key>`, `…:site:public`,
   `…:unproven:<scope>`, `…:http`) and builds the capability.

**This is today's order, kept on purpose.** The write bound is applied inside
`Passkeys::identity_at` (`src/identity.rs:3597` to `:3601`) BEFORE `http_proven_identity` adds
the workspace scopes (`src/doors.rs:868`), and the proof gate runs last (`proof_gated`). If the
write bound ran after step 3 instead, the workspace READ scope
`urn:cap:ui:workspace:read:person:<id>` would lapse at the write bound too, because
`read_only` takes only a scope whose FOURTH part is `read` (`urn:cap:<family>:read…`,
`src/identity.rs:322` to `:331`), and this scope's fourth part is `workspace`: a signed-in person would stop reading their own workspace
12 hours after sign-in, a change of behavior. The absolute end still depends on the grant:
`authenticate` resolves the grant's scopes to compute the session's lifetime
(`Passkeys::lifetime`, `src/identity.rs:2335`, used at `:3595`), and hands them on only
through `scopes`. It resolves them AFTER the log tail (`:3532`), the idle and stored-end check
(`:3537` to `:3555`) and the unenrolled-passkey check (`:3564` to `:3590`), as `identity_at`
does today. So a session past its idle bound is ended, saved and recorded even when its grant
no longer resolves. When the resolution fails (`scopes_of_all(…).ok()?`, `:3591`),
`authenticate` returns `Err(IdentityError::GrantUnresolved)`: the absolute-end check
(`:3604`) and the `last_seen` advance (`:3627`) do not run, so the request neither ends this
session nor keeps it alive. The library keeps that order; the host treats the `Err` as no
session (see [When the grant does not resolve](#tokens)).

## Upgrade from older versions

The chain moves into the library whole, and each step runs where it runs today, no more
often:

- **At a server start, all three, in this order.** Today the exec respelling over
  `grants.json` (its one caller, `src/main.rs:354`), then `Passkeys::new` (`src/main.rs:1175`),
  which runs people over `clients.json` (`src/identity.rs:2271`) and then sessions format 1
  to 2 (`:2282`, `load_sessions`'s one caller). In the library all three run in
  `Identity::open`, in that order (the first only if decision 11 is taken). gonk runs the
  respelling before `Identity::open` either way: under decision 11 through the adapter
  `refresh::respell_exec`, which calls `migration::respell_grants`, kept at
  `src/main.rs:354` so its stderr lines and access-log entries stay where they are, after
  which `Identity::open`'s step finds nothing to rewrite; otherwise with its own body, as
  today.
- **Before an identity write to `clients.json`, people only.** The identity writers read
  through `Staged::read` (`src/identity.rs:761`, `:1007`, `:1131`, `:1310`, `:1381`,
  `:1477`), which migrates in memory; the migrated file is written only together with the
  command's own change (`Staged::commit`, `:824` to `:836`), and a refused command writes
  nothing. The library's operator functions do the same.
- **Never before a certificate write.** `quic::unenrol` (`src/quic.rs:411` to `:423`),
  `rotate_enrolment` (`:439` to `:478`) and `enrol` (`:1556` to `:1585`), which `client
  add`, `client remove` and onboard reach, read `clients.json` with `read_object` and write it
  with `write_private`, so they run no migration and leave the passkeys as they were. The
  library's certificate-map functions keep that (decision 2 gives the cost of the other
  choice).
- **Never from an operator command: the exec respelling and the sessions migration.** The
  library keeps that. `sessions.json` has no file lock (its one writer is the server's
  in-process `Mutex`), so a CLI rewrite of it could be undone by the server's next save; and a
  respelling's stderr lines and access-log entries are written by the server's start. Running
  either from the CLI would be a change of behavior, so it is not part of the extraction.

It keeps these four properties:

- **It reads every shape any tag wrote.** The fixtures are listed below.
- **It is idempotent.** A second run makes no write, which the test checks by mtime and by
  bytes.
- **Each rewrite is atomic.** It writes a temporary file in the same directory and renames it
  over the old file, under the file's lock (`quic::write_private`, `src/quic.rs:1644`). On
  Unix the temporary is synced before the rename: `create_private` ends in
  `file.sync_all()` (`src/quic.rs:1710`). Two gaps remain. The directory is not synced after
  the rename, so after a power loss the rename itself may not have reached the disk and the
  old file is what is found (the old file or the new one, never a torn one). And the non-Unix
  arm is a plain `std::fs::write` of the temporary with no sync (`src/quic.rs:1714` to
  `:1716`). The library keeps both as they are, so adoption changes nothing; syncing the
  directory after the rename is a later item of its own, with its own test.
- **It backs up before its first rewrite.** `clients.json` gets `clients.json.before-people` and
  `sessions.json` gets `sessions.json.format-1.bak`, each written once and never overwritten.

**The crash and re-upgrade tests that exist today move with the chain:**
`a_crash_between_backup_and_rename_finishes_at_the_next_start` (`tests/upgrade_from_tags.rs:335`:
the backup written, the rename not; the next start finishes and writes no second, stamped
backup) and `a_re_upgrade_names_a_fresh_backup` (`:366`: the backup restored, the old server
writes, the re-upgrade keeps the first backup and writes a stamped one). They are ported
unchanged, and run from each fixture below as well as from the `v0.24.2` and `v0.25.0` seeds
they use today.

The downgrade property also stays. A migrated `clients.json` still starts the newest tag that
read only `grant` or `grants` (`old_reader_single` and `old_reader_list` in
`tests/upgrade_from_tags.rs`).

**Fixtures, one directory per shape, under the library's `tests/fixtures/tag/`:**

| Fixture | Shape it holds |
| ------- | -------------- |
| `ledger-v0.18.0` | A single `grant` per passkey, no `sessions.json`, an invite |
| `ledger-v0.20.0` | A single `grant`, format-1 sessions with `grant`, an invite |
| `ledger-v0.21.6` | The last tag with a single `grant` (the same shape as `v0.20.0`, kept as the boundary) |
| `ledger-v0.21.7` | `grants` lists on passkeys and sessions, and grant-change log lines |
| `ledger-v0.25.0` | The last tag before people |
| `ledger-v0.25.1` | People, `person`, `rp_id`, a person invite, an attach log line; format-1 sessions |
| `ledger-v0.26.2` | The last format-1 tag with people |
| `ledger-v0.26.3` | Format-2 sessions with `proof_key` |
| `ledger-v0.27.2` | The newest tag; the no-op case (a second open writes nothing) |
| a public-site enrollment | `rp_id` other than `localhost`, from `ledger-v0.27.x` |
| torn and odd files | An empty `clients.json`, `log_seen` past the log's end, a format the library does not know (dropped, the safe direction, as `load_sessions` does) |

If decision 10 is taken, each fixture is generated by running that tag's own binary through
invite, register, login and revoke, not written by hand, so it holds the tag's real key order
and its whitespace. The generator script and the tag it ran are recorded beside each fixture.
The cost is decision 10's: nine builds of old tags and a generator that drives binaries with no
seam. Otherwise the fixtures are written from each tag's source, as today.

Each fixture holds the identity files exactly as that tag wrote them. Each test starts a
library `Identity` over a copy and asserts three things: the migrated bytes, the backups, and
a second open that writes nothing. The test also asserts that a session from the fixture still
authenticates (or is dropped, for an expired one) and that its token's hash is unchanged. The
fixtures in `tests/upgrade_from_tags.rs` and `tests/fixtures/sessions_4543/` are COPIED into
the library. gonk keeps its own where they are: they run unedited through the adapter in
item 2, which is how gonk proves the adopted chain reads them as its own did, and they stay
after item 3 (which edits only their call lines), beside gonk's ledger-side migrations
(`person_claims`, layers-view).

## Tokens

There are two bearer credentials. Neither can be bound to its holder at the moment it is
used, for the reasons below. That is why each has narrow limits.

| | The session cookie (`gonk_session`) | The invite code |
| - | - | - |
| What it authorizes | READS under the person's grants, for its lifetime. Writes need a proof by the key bound at sign-in. | Enrolling ONE passkey: under its grant (a new person), under an existing person (`--person`), or adding its grant to the signed-in person (`add-grant`). |
| Why it cannot be bound to a holder | The browser presents it with no key of its own. The proof binds WRITES to a non-extractable WebCrypto key, but a cookie copied from the browser still reads, because a navigation cannot sign. | It is the trust anchor before there is any key to bind to. Whoever opens the link is the enrollee, by design (no attestation). |
| Its limits | 256 random bits (`random_b64(32)`); only its SHA-256 is stored; `HttpOnly`, `SameSite=Strict`, `Path=/`, `Secure` at the public site; at most `gonk.http.sessions.per_person` (8) per person over all their passkeys and `gonk.http.sessions.max` (1024) in all; ends at idle (`gonk.http.session_idle_minutes`, default 60 min), at the absolute end (`gonk.http.session_max_hours`, a whole number of hours from 1 to 720, default 12, `src/config.rs:3021`), and at revoke or logout (deleted, never just refused); never accepted in a body or a URL over HTTP; writes lapse at the write bound, 12 h or the absolute end if that is shorter (`Passkeys::write_seconds`, `src/identity.rs:2327`); a cookie without a proof keeps its reads, every scope under `urn:cap:net:`, `urn:cap:script:run:`, `urn:cap:store:answer:` and `urn:cap:store:budget:` (`UNPROVEN_KEEPS`, four entries, `src/identity.rs:373`) and gonk's `urn:cap:gonk:…:read`, and loses the rest. A store budget grant survives both a missing proof and the write bound (`split_past_write`, `src/identity.rs:400`); it only lengthens the store time of a read the grant already allows. | 192 random bits (`random_b64(24)`); only its SHA-256 is stored; single-use, with the redemption race closed under the invites lock (`tests/invite_redeem_race_2777.rs`); 30 minutes by default; rides in the URL fragment. A registration checks the sealed challenge, three fields of `clientDataJSON` (its type, challenge and origin, `check_client_data`, `src/identity.rs:3642`) and that the public key parses as ES256 (`register_at`, `src/identity.rs:2648` to `:2668`). It verifies NO signature and no authenticator flag: user verification is required on assertions only (`require_user_verified: true`, `src/identity.rs:2822`). So whoever holds the code enrolls any ES256 key they can present at the site's origin, and that passkey's first sign-in is the first check of its flags. |

**Where each is accepted, and what the proof covers.**

| Credential | Accepted at | Refused at |
| ---------- | ----------- | ---------- |
| Session token | the `gonk_session` cookie on BOTH HTTP listeners (`gonk.bind` and `gonk.http.public_bind`), when the request carries exactly one such cookie (`session_token`, `src/doors.rs:1649`); in a body on the owner's Unix socket (`gonk.socket`), in the two forms `names_a_body_token` names (`src/web.rs:5350`): the WHOLE body for `session`, `logout` and `logout-all`, and a `session` field in the JSON body of `add-grant-options`, `add-grant`, `reassert-options` and `reassert` | a body token, in either form, when the capability carries the `urn:iki:gonk:door:http` marker (`src/web.rs:5477`); a `content=` query on `/auth/…`, which carries a body token in a URL (`carries_token_in_url`, `src/doors.rs:1010`, decided at `http_refusal`, `:973`, marker `urn:iki:gonk:door:refused:token-in-url`). QUIC: no code refuses a body token on a QUIC capability (the only check is the HTTP marker), and whether a QUIC caller reaches the `urn:iki:gonk:passkey:{op}` resource at all was NOT established for this note; item 0's QUIC snapshots (below) settle it |
| Invite code | the `invite` field of the JSON body of four operations: `register-options` (optional, to name the grant before the ceremony, `src/web.rs:5563`), `register` (`src/identity.rs:2668`), `add-grant-options` (`src/web.rs:5608`) and `add-grant` (`src/identity.rs:3049`), at every door that reaches `urn:iki:gonk:passkey:{op}` | no code looks for an invite in a URL. The link carries it in the fragment (`#invite=`), which a browser does not send. `carries_token_in_url` (`src/doors.rs:1010`) refuses ANY `content=` query on `/auth/…`, so a `/k` or `/auth` request with the invite's body as its `content=` argument is refused with the rest; a query named anything else is not looked at |

The proof (`gonk-proof: <timestamp>.<nonce>.<signature>`) signs
`gonk-proof-1\n<METHOD>\n<target>\n<timestamp>\n<nonce>` (`proof_message`,
`src/identity.rs:1892`), where the target is the path up to any `?`. It covers the method, the
path without the query, a timestamp within 120 s and a door-issued nonce spent on first use. It
does NOT cover the query or the body. It is required on every method, `GET` and `HEAD`
included, for anything beyond what a cookie alone keeps (`src/doors.rs:798` to `:808`).

**Limits that live in host code today.** Each is either the library's, `ikigai-web`'s, or on
the second host's list, so a second host does not silently go without it:

| Limit | Where today | Placed |
| ----- | ----------- | ------ |
| An invite lasts 1 to 1440 minutes (24 h) | `--minutes` parsing, `src/config.rs:2234`, `:2291` | the library: `invite` refuses past 24 h |
| Session bounds: 1 to 720 h, idle 1 min to the absolute end, write at most 12 h | `src/config.rs:3021` to `:3071`, `src/identity.rs:2327` | the library: `Bounds::parse` |
| Exactly one session cookie, else no session | `session_token`, `src/doors.rs:1649` | the library: `SessionToken::from_cookie_header(name, headers)` |
| A session token in an HTTP body or a URL is refused | `names_a_body_token`, `carries_token_in_url` | the library exports the two checks; the host's door calls them (the second host's list) |
| Cross-site and foreign-page refusals (`REFUSED_CROSS_SITE`, `REFUSED_FOREIGN_HOST`, `foreign_page_scopes`) | decided in `http_refusal`, `src/doors.rs:971` to `:982` (`REFUSED_FOREIGN_HOST` at `:971`, `REFUSED_CROSS_SITE` at `:982`); the foreign-page half is `admit::foreign_page_scopes` (`src/admit.rs:214`) and its sentence (`:248`) | the second host's list: they are door policy over a capability, not identity. Whether `ikigai-web` should own them is a question for that crate, not this extraction |

**`check_client_data` moves to `ikigai-passkey`, not into the new crate.** It repeats
`ikigai-passkey`'s `clientDataJSON` checks (type, challenge, origin) for registration
(`src/identity.rs:3642`), without the `crossOrigin` and `topOrigin` refusals
`ikigai-passkey`'s own check has. The plan: `ikigai-passkey` exports its check for a
`webauthn.create` ceremony, the library calls it, and registration gains those two refusals.
That is a behavior change, so it is its own item, before item 1, not part of the adoption.

**When the grant does not resolve.** Today a request's principal is stamped only when its
grants resolve: `http_principal_of` returns the person only through `http_identity`, which is
`None` when `scopes_of_all` fails (`src/doors.rs:793` to `:796`, `src/identity.rs:3591`).
With `authenticate` split from `scopes`, the host keeps that: on
`Err(IdentityError::GrantUnresolved)` it treats the request as having no session and stamps
no principal. What `authenticate` did before the resolution (the log tail and the ends of
idle, expired and unenrolled sessions) has happened, as today; this session is not ended
and its idle clock does not advance, as today. `Err(IdentityError::ClientsUnreadable)`
(`clients.json` unreadable at the unenrolled check, today `current_passkeys().ok()?`,
`src/identity.rs:3567`) is treated the same way, and by then nothing of the unenrolled check
has been done.

**Strings that name the host.** Today they are literals:

| String | Where | Decided |
| ------ | ----- | ------- |
| Refusals naming `ikigai-gonk passkey …` (for example `src/identity.rs:1322`, `:1393`, `:1439`) | operator functions | a `Host::cli_name` (`ikigai-gonk`), so gonk's text is byte for byte today's |
| The refusal naming `gonk.http.public_origin` | `check_client_data`, `src/identity.rs:3655` to `:3661` | built from `Host::config_prefix` |
| The stderr prefix `gonk:`: `migration_line` (`src/identity.rs:718`, printed at `:1075` by the CLI and `:2274` at a start) and the failed people migration (`:2277`) | the people migration | a `Host::log_prefix_short` (`gonk:`), so both lines stay byte for byte |
| The stderr prefix `ikigai-gonk:` in `src/identity.rs`: a passkey put back from before people (`:906`), a passkey's `grants` rewritten to its person's (`:943`), the five sessions-loading lines (`:2007`, `:2017`, `:2026`, `:2041`, `:2048`) and `sessions not saved` (`:2362`) | the migration and the sessions store | a `Host::log_prefix` (`ikigai-gonk:`) |
| The stderr prefix `ikigai-gonk:` in `src/quic.rs`: `quic client … → grant …` (`:1471`) and `REFUSED a trusted client certificate` (`:1488`) | `minter`, the QUIC door's per-connection grant | STAYS the host's: `minter` is the QUIC door, not the certificate map, so decision 2 does not move it. Checked against gonk PR 484 (QUIC grants reported only when they change): the two line texts are byte for byte the same, but `quic client … → grant …` is now printed only on a client's first admitted connection in the process, when its grant name differs from the remembered one, and on the first admission after a refusal (a scope change under the same name prints nothing; `minter` holds a `Mutex`-guarded map keyed by normalized fingerprint). `current_authority` now delegates to the new private `read_authority`. None of the three is in decision 2's list, so its functions and signatures are unchanged |
| The exec respelling's three `ikigai-gonk:` stderr lines (each rewrite, `wrote … ; the file as it was is …`, and `respelling_summary`), its access-log entries (`Respelling::entry`, one per rewritten scope) and the fourth line when the log is off (`src/main.rs:356` to `:381`) | `main.rs`, around its call of `respell_exec`, which itself writes none of them | STAYS the host's under decision 11. The library's step returns each `Respelling` (`grant`, `from`, `to`) and the backup's path (from `migration::respell_grants`, and in `Identity::open`'s `MigrationReport`). gonk's `main.rs` keeps its call where it is (`:354`, before `check_grants`), through the adapter `refresh::respell_exec`, and prints the same lines and writes the same entries from the answer; `Identity::open` later finds nothing to rewrite. So the library needs no `ikigai-log` and the bytes are today's |
| `ikigai-gonk client list` in the refusals of `client_iri_of` (`src/quic.rs:350`) and `remove_client` (`:572`) | the certificate map | the library, rendered with `Host::cli_name`: `remove_client` is a writer of the map decision 2 moves |
| `ikigai-gonk client add` in `open_door`'s refusals (`src/quic.rs:850`, `:869`) and in `minter`'s (`:1490`) | the QUIC door | STAYS the host's, with the door |
| `ikigai-gonk client refresh --write` in `retired_exec_refusal` (`src/quic.rs:1151`) and `ikigai-gonk grants <ledger> <authority>` in `broad_refusal` (`:1161`) | `grant_refusal`, which is gonk's `ScopePolicy::refuse` | STAYS the host's: these are gonk's own scope rules |
| `gonk-proof-1` and the header name `gonk-proof` | `proof_message`, `PROOF_HEADER` | the header name is a `Host` field; the domain separator too, so a proof made for one host never verifies at another; gonk passes today's values |

**The extraction changes neither, and the tests check that.** The library's tests carry over
the cases that pin these limits today: `passkey_sessions_1824`, `session_proof_4543`,
`session_body_4542`, `session_body_routes_4594`, `write_lapse_3841`, `invite_redeem_race_2777`,
`invite_scope_3401` and `public_origin_4367`. gonk's copies stay and run against the adopted
library unchanged. Three checks are new:

- A `Set-Cookie` snapshot for each site: the exact bytes `cookie()` and `clear_cookie()` give.
- A stored-form test: a token and an invite code appear in no file, only their hashes.
- A cross-host test: two `Host`s over two state directories, where a cookie minted by one
  does not authenticate at the other, and an invite from one does not register at the other.

## Proof of no change in behavior

1. **gonk's existing tests pass with no edit** after adoption: every `tests/*.rs` that names
   `identity::` or `/auth/`, and `src/identity.rs`'s unit tests moved to the library.
   `git diff --stat tests/` on the adoption PR shows no change to an existing test file.
2. **Add before adoption, in a PR of its own: a snapshot of every identity route.** The test
   drives a fixed sequence (invite, register-options, register, login-options, login,
   session, add-grant-options, add-grant, reassert-options, reassert, logout, logout-all,
   site) with fixed random bytes (`Passkeys::with_random`) and a software authenticator, on
   the wall clock, which the routes read and no test fixes (`src/web.rs:5431`; see the table
   below). It records status, headers (`Set-Cookie` included) and body, with any value left
   random and every clock-derived value replaced by a stable name, and their relations
   asserted. The snapshot is committed BEFORE the library exists and must be unchanged after.
3. **Refusals, each snapshotted the same way.** At least one request per refusal the door or
   the resource makes today: an expired, spent and foreign challenge; an expired, spent and
   unknown invite; a passkey of another relying party; an invite already redeemed in a race;
   two `gonk_session` cookies; a body token over HTTP in each of its two forms
   (`names_a_body_token`); a `content=` query on `/auth/…`; a cross-site write and a foreign
   host (`http_refusal`, `src/doors.rs:971` to `:982`); a write without a proof, with a stale
   timestamp, with a spent nonce and with a wrong signature; a session past its write bound,
   past its idle bound and past its absolute end; a revoked passkey's session; a grant that
   `grant_refusal` refuses.
4. **The stored files after each operation, byte for byte.** The same sequence snapshots
   `clients.json`, `grants.json`, `invites.json`, `sessions.json` and `passkeys.log` after each
   step, and the backup files each migration and grant writer leaves
   (`clients.json.before-people`, the stamped one, `sessions.json.format-1.bak`, and
   `grants.json.bak-<stamp>-exec-split`, `-refresh` and `-grant-set`), with their names.
   JSON key order is pinned by the snapshot, so a serializer change shows up as a diff. On
   Unix, the mode of every file and directory is asserted too (`0600` files and lock files,
   `0700` directories, as in [Persisted files](#persisted-files)).
5. **The log lines.** The access-log entries for sign-in, sign-out and session end
   (`ikigai_log::Entry` values today, `src/identity.rs:2407` to `:2414`; through `AuditSink`
   after), and every stderr line the sequence and the upgrade fixtures print (the `gonk:` and
   `ikigai-gonk:` lines in [Strings that name the host](#tokens)), byte for byte.
6. **The QUIC side that decision 2 moves.** For the certificate map: a connection with an
   enrolled certificate under each of the three `clients` forms and under `"default"`, one
   with an unknown certificate, and one after `client remove`, each snapshotting the grant
   the QUIC door resolved and the stderr line `minter` prints (only when the grant name changes, so the snapshot connects twice and records one line, then a changed grant and records another); and whether a QUIC caller
   reaches `urn:iki:gonk:passkey:{op}` (the open question in the Tokens table).
7. **Every CLI command that touches identity**, run as the built binary in a subprocess with
   its stdout, stderr, exit status and the files after: `passkey list`, `passkey invite`
   (by grant and `--person`), `passkey revoke`, `passkey logout` (which ends every session of a passkey),
   `passkey remove-grant`, `passkey attach`, `passkey grant add`, `passkey grant remove`,
   `client add`, `client list`, `client remove`, `client refresh` (with and without
   `--write`) and `grant set`, each in its success case and in each refusal its parser or
   its function makes.
   And `onboard` (`Command::Onboard`, `src/config.rs:809`, and the controller it configures):
   `Onboard::apply` (`pub struct Onboard`, `src/onboard.rs:453`; `apply`, `:2080`), which the server runs on a thread of its own
   (`start`, `:1075`) and the `urn:iki:onboard:*` resource's apply operation calls (`:2506`),
   enrolls a certificate and its grant through `enroll` (`:2148`: `quic::enrol_refusal`,
   `unenrol` of a rotated fingerprint, `enrol`) and removes one through `unenroll` (`:2203`).
   Not a subprocess: the snapshot calls `apply` in-process from a fixed verified entitlement,
   and records `clients.json`, `grants.json`, any backup and the stderr lines after each
   path, refusals included.
8. **The upgrade fixtures** (above) run against gonk before adoption and against the library
   after it, with the same expected bytes.

**How an integration test reaches the random and the clock.** A test in `tests/` links gonk as
an outside crate, so a `#[cfg(test)]` seam is invisible to it, and CI runs a plain `cargo
test`, so a cargo feature would leave the tests off. Each source of randomness and each clock
read, and how a test fixes it:

| Site | Reached by | How a test fixes it |
| ---- | ---------- | ------------------- |
| `getrandom::fill` for the seal key and a challenge's bytes (`src/identity.rs:2575`, `:2582`), and `random_b64` (`:3703`) when a `Passkeys` method calls it: the session token (`:2847`) and a new person's id (`new_person_id`, `:538`, from `register_at`, `:2701`) | `Passkeys` methods | item 0 adds one `pub`, `#[doc(hidden)]` constructor, `Passkeys::with_random(layout, port, now, random)`, `random` an `Arc<dyn Fn(&mut [u8]) + Send + Sync>`, held by the `Passkeys` and passed down to `random_b64` and `new_person_id`, which take it as an argument; `Passkeys::new_at` passes the OS source |
| `random_b64` (`:3703`) in the FREE functions `invite` (`:1626`) and `invite_person` (`:1652`), which take only a `&Layout`, so no `Passkeys` constructor reaches them | the CLI, and tests calling them directly | item 0 adds `#[doc(hidden)]` `invite_with_random` and `invite_person_with_random`, each today's function with a `random` argument; `invite` and `invite_person` keep their signatures and call them with the OS source |
| the CLI's random values (the invite code, 32 base64url characters) | the built binary in a subprocess, which no seam reaches | replaced by stable names in the snapshot |
| the wall clock in the passkey resource (`identity::now_seconds()`, `src/web.rs:5431`) and in the HTTP door (`src/doors.rs:753`, `:788`) | every route-level snapshot | NOT fixed: the route runs on the wall clock. Each clock-derived value in an answer or a file (`issued`, `expires`, `last_seen`, the `passkeys.log` stamp) is replaced by a stable name, and the snapshot asserts the relations instead (an `expires` minus its `issued` equals the bound) |
| time passing at the route: idle, the write bound, the absolute end, an expired invite, a stale proof timestamp | route-level refusals | the state is SEEDED in the past: `sessions.json` with an old `issued` or `last_seen`, `invites.json` with a past `expires`, a proof stamped 121 s ago; no waiting |
| an expired challenge (sealed under an in-memory key, `now + CHALLENGE_SECONDS`) | not reachable at the route without waiting 5 minutes | snapshotted one level down, a `Passkeys` method called with a `now` past the challenge's end; the route answer for it is NOT covered |
| `access::now()` stamping each sign-in and session-end entry (`src/identity.rs:2412`), even when the method was given a `now` | the access-log snapshot | the entry's time is replaced by a stable name; its class, fields and their order are compared byte for byte, its time is not |
| `now_seconds()` in the stamped people backup's name (`people_backup_of`, `src/identity.rs:846`) | the backup snapshot | the stamp in the name is replaced by a stable one |
| `ikigai_quic::generate()` in `client add` (`src/quic.rs:318`: a new client certificate and key, so a random fingerprint, the `clients.json` key) and in `server_identity` (`:220`, the server's certificate, made on first use) | the CLI subprocess and the QUIC snapshots | NOT fixed: no seam reaches it. The fingerprint is replaced by a stable name everywhere it appears (the `clients` key, the stdout line, the certificate's IRI), and the PEM files are compared by presence and mode, not bytes; a test that needs a known fingerprint imports a committed certificate with `client add --cert` |
| the CLI's clock, `identity::now_seconds()` passed to `invite_person` and `invite` (`src/main.rs:2783`, `:2914`), and so the invite's `expires` and the `passkeys.log` stamps a CLI command writes | the CLI subprocess | NOT fixed: replaced by stable names, with relations asserted (`expires` minus the command's start is the `--minutes` asked, within the run's duration) |

So the proof does not cover the exact clock values gonk writes, nor the route's answer for an
expired challenge. In the library the random seam is a `Host` field, `random: Arc<dyn
Random>`, which the operator functions reach through their `&Host`.

If any snapshot changes in the adoption PR, the change is a behavior change, and it needs its
own item.

## The order of work

Each item is sized for one worker. Items 1 and 2, the library and gonk's adoption, have draft
text below. Item 0 comes first because item 2 needs something to compare against, so it has a
short draft too.

0. **Snapshots first (gonk).** Add the route, file and CLI snapshots of
   [Proof of no change in behavior](#proof-of-no-change-in-behavior), points 2 to 7, with
   the random seam they need. No behavior change. Without this, item 2 has nothing
   to prove against.
1. **The library lands with its tests** (draft below).
2. **gonk adopts it** (draft below), proved against the pre-release `0.1.0-rc.1`, which the
   owner publishes from item 1's merge.
   - **Item 2a, `0.1.0` is released (`ikigai-cli`).** Once item 2's branch is green on the
     rc: one pull request whose only change is `crates/ikigai-identity/Cargo.toml`'s
     `version`, `0.1.0-rc.1` → `0.1.0` (and the lock file's line for it); the owner publishes
     `0.1.0` from its merge, and item 2's branch re-pins `"0.1.0"` (decision 8).
3. **The old code is deleted.** Item 2 keeps an ADAPTER with today's names and signatures,
   because 53 calls of `identity::invite(` in 41 test files and 94 of `Passkeys::new` or
   `new_at` in 79 call today's signatures. So item 3 cannot delete the adapter without editing
   tests, and it does edit them: each call is rewritten to the library's form
   (`identity::invite(&layout, …)` → `operator::invite(&host, …)`), mechanically, with no
   assertion line changed and no snapshot file changed; so is each call of
   `refresh::respell_exec` and `refresh::set_grant`. Then the adapter in `src/identity.rs`,
   the identity half of `src/quic.rs` and those two adapters in `src/refresh.rs` are deleted. The proof is that `git diff` on
   `tests/` touches only call lines, and every snapshot from item 0 is unchanged.
4. **The browser half becomes an asset** (only if decision 7 is taken). The ceremony and proof
   script is exported by the library, and `web/gonk.js` loads it, with no visible change.
5. **The second host adopts it.** This is that host's item, against the list in
   [What a second host must supply](#what-a-second-host-must-supply).

### Draft: item 0, snapshots before anything moves

> **Snapshot gonk's identity routes, refusals, stored files, logs, QUIC map and CLI output
> before the extraction**
>
> Repository: `ikigai-rs/ikigai-gonk`, a branch from `main`. One pull request with green CI
> (`cargo fmt`, `cargo clippy --all-targets -D warnings`, `cargo test`); never merge it.
>
> Add one `pub`, `#[doc(hidden)]` constructor, `Passkeys::with_random(layout, port, now,
> random)`, and route the `getrandom::fill` calls that `Passkeys` methods reach through it
> (the seal key, a challenge, and `random_b64` for the session token and a new person's id);
> `Passkeys::new_at` passes the OS source. Add `#[doc(hidden)]` `invite_with_random` and
> `invite_person_with_random`, today's free functions with a `random` argument, which
> `invite` and `invite_person` call with the OS source. A running server and the CLI do
> exactly what they did. The routes keep the wall clock: route snapshots replace
> clock-derived values by stable names and assert their relations, and reach time-based
> refusals by seeding the files with past times; an expired challenge is snapshotted at the
> `Passkeys` level only. Then add snapshot tests, committed with their expected files under `tests/snapshots/identity/`:
> every `/auth/{op}` answer in a fixed sequence (status, headers, body); one request per
> refusal the door or the passkey resource makes; the identity files, the backups and their
> modes after each step, byte for byte; the access-log entries and stderr lines; the QUIC
> certificate map's resolved grants; every `passkey`, `client` and `grant set` command
> as a subprocess; and onboard, in-process: `Onboard::apply` (`pub struct Onboard`,
> `src/onboard.rs:453`; `apply`, `:2080`) called from a fixed verified entitlement through
> each path it takes, enrolling through `enroll` (`:2148`: `quic::enrol_refusal`, the
> `unenrol` of a rotated fingerprint, `enrol`) and removing through `unenroll` (`:2203`),
> refusals included, recording `clients.json`, `grants.json`, any backup and the stderr lines
> after each. Random values, certificate fingerprints and stamps are replaced by stable
> names.
>
> Done when CI is green, the snapshots are committed, and no existing test file changes
> (`git diff --stat origin/main -- tests/` shows only added files).

### Draft: item 1, the library lands with its tests

**This draft assumes the recommended answers to decisions 10 to 14.** If the owner answers
otherwise: decision 10 no, the fixtures are written by hand from each tag's source, as
`tests/upgrade_from_tags.rs` does, and the generator script is dropped; decision 11 no, the
chain starts at people, `ScopePolicy::respelling` and `migration::respell_grants` are dropped,
and `respell_exec` stays in gonk; decision 12 no, every error is today's `String` and
`IdentityError` is dropped; decision 13 no, `Host` takes a list of named sites in place of
`local_site` and `public_site`; decision 14 no, there is no item 0, so the test against gonk's
snapshots is dropped from this item and item 2 takes the snapshots before it switches.

> **`ikigai-identity`: people, passkeys, grants, sessions, invites and the session proof as a
> library**
>
> Repository: `ikigai-rs/ikigai-cli`, a branch from `main`. A new crate, `crates/ikigai-identity`
> beside `ikigai-passkey`, with its OWN version line, `version = "0.1.0-rc.1"` (not
> `version.workspace = true`): the owner publishes that pre-release from this item's merge,
> and gonk's adoption (item 2) is proved against it before `0.1.0` exists. One pull request
> with green CI; never merge it, and do not publish. Names are singular with the type first;
> every partition is by a named key (`PersonId`, `CredentialId`, `SessionHash`, `GrantName`,
> `InviteHash`); American spelling.
>
> **What moves.** From `ikigai-gonk` at the commit named in this item's filing: the logic of
> `src/identity.rs` (people, passkeys, the relying-party `Site`, sealed single-use
> challenges, registration by invite, login, re-assertion, sessions with their idle,
> absolute and write bounds, the session proof and its nonces, invites, revoke, attach, grant
> add and remove, `passkeys.log`); from `src/quic.rs` the state-directory paths, the per-file
> `flock` locks (order: clients, grants, invites), `write_private` (temporary, `sync_all`,
> rename, `0600`), `read_object`, the certificate map of `clients.json` (`parse_enrolment`,
> `enrol`, `unenrol`, `rotate_enrolment`, `remove_client`, `client_iri`, `client_iri_of`,
> `CLIENT_IRI_PREFIXES`), `put_grant`; from `src/refresh.rs` `respell_exec` and `set_grant`;
> and `src/file_cache.rs`. Copy, do not change: every rule, limit and message stays as it is.
>
> **Rules.** Reimplement nothing `ikigai-passkey` (`verify`, `RegisteredCredential`,
> `Assertion`, `Policy`), `ikigai-web` (`with_headers`, `EndpointHeader::SetCookie`) or
> `ikigai-sign` provide. Depend on `ikigai-core` for `Capability` and the principal limits;
> do not depend on `ikigai-log`. Run no kernel server and serve no route. Everything a host
> decides is a field of one `Host`: `state_dir`, `iri` (an `IriScheme` of prefixes),
> `cookie_name`, `local_site` and `public_site: Option<Site>`, `config_prefix` (only to name a
> key in a refusal), `cli_name`, `log_prefix` and `log_prefix_short`, `proof_header` and the
> proof's domain separator, `bounds` (`Bounds::parse(config_prefix, max_hours, idle_minutes)`:
> 1 to 720 h, default 12; idle 1 min to the absolute end, default 60; the write bound derived
> as `min(max, 12 h)`), `scope_policy: Arc<dyn ScopePolicy>` (`keeps_past_write_bound`,
> `keeps_without_proof`, `refuse`, `respelling`), `audit: Option<Arc<dyn AuditSink>>` and
> `random: Arc<dyn Random>`. Errors are typed (`IdentityError`), and their `Display` renders
> today's sentences byte for byte from `cli_name` and `config_prefix`.
>
> **The API.** Each item keeps today's arguments and today's answer (named after the arrow
> where it is more than one value):
>
> - `Identity::open(host, now) -> (Identity, MigrationReport)`. `MigrationReport` says, per
>   step of the chain, what it rewrote and the backup's path: the exec respelling's list of
>   `Respelling` (`grant`, `from`, `to`), the people migration's counts (`migrated`,
>   `mirrored`), and whether the sessions were rewritten from format 1.
> - `Identity` methods: `challenge`, `register`, `login`, `reassert` and `add_grant` (each
>   returns the new session token, the only copy; `add_grant` also the grant added),
>   `logout`, `logout_all`, `logout_credential`, `reassert_options(token, session_id, door,
>   now) -> (CredentialId, Challenge)`, `add_grant_preview(signed_in, invite, now) ->
>   (GrantName, CredentialId)`, `check_label`, `invite_grant`, `none_enrolled`, `labels`,
>   `credentials_of`, `bound`, `authenticate`, `proof_nonce`, `proven`, `scopes`, `gate`,
>   `cookie`, `clear_cookie`.
> - `operator`, free functions over `&Host` (the CLI runs with no `Identity` open): `invite`
>   (the grant first, then the invite), `invite_person -> (InviteCode, PersonId, Person)`,
>   `revoke`, `end_sessions`, `attach -> (Passkey, PersonId)`, `add_grant`, `remove_grant`,
>   `set_grant(host, grant, scopes, force, now_millis) -> GrantSet`, `resolve_person`,
>   `grant_changes -> Vec<GrantLogLine>`, `passkey_people`, `former_principals`.
> - `migration::respell_grants(host, now_millis) -> Option<(Vec<Respelling>, PathBuf)>`, the
>   chain's first step alone, which a host may run earlier than `Identity::open` (gonk does,
>   before it checks its grants).
> - Types: `GrantDiff` (`existed`, `removed`, `added`: what a grant write changes),
>   `GrantLogLine` (`at`, `credential_id`, `added`, `grant`, `invite`, `by`, `person`: one
>   grant-change line of `passkeys.log`), `GrantSet` (`change: GrantDiff`, `wrote`, `backup`),
>   `SessionToken::from_cookie_header(name, headers)` (exactly one cookie of that name, else
>   none), and the two checks `names_a_body_token` and `carries_token_in_url`.
> - `certificate`, the QUIC certificate map, and `operator::put_grant`, which `ikigai-gonk`'s
>   `src/quic.rs` will call in place of its own bodies. Each keeps today's arguments, with
>   `&Host` for `&Layout`, except `client_iri`, which takes no layout today and gains a
>   `&Host` for its `IriScheme` (decision 3). None runs the people step: like today's `src/quic.rs`, each reads
>   `clients.json` as a plain object and writes it back, leaving its passkeys as they were.
>   `Enrolment` and `Removed` are today's `quic::Enrolment` (`src/quic.rs:679`) and
>   `quic::Removed` (`:540`), field for field.
>
> ```rust
> pub mod certificate {
>     pub fn parse_enrolment(text: &str) -> Result<Enrolment, IdentityError>;
>     pub fn enrol_refusal(host: &Host, grant: &GrantName, fingerprint: Option<&str>, scopes: &[String], force: bool) -> Result<GrantDiff, IdentityError>;
>     pub fn enrol(host: &Host, grant: &GrantName, fingerprint: &str, scopes: &[String], force: bool) -> Result<(), IdentityError>;
>     pub fn unenrol(host: &Host, fingerprint: &str) -> Result<bool, IdentityError>;
>     pub fn rotate_enrolment(host: &Host, old: &str, new: &str) -> Result<Option<GrantName>, IdentityError>;
>     pub fn remove_client(host: &Host, key: &str, by_name: bool) -> Result<Removed, IdentityError>;
>     pub fn client_iri(host: &Host, fingerprint: &str) -> String;
>     pub fn client_iri_of(host: &Host, name: &str) -> Result<String, IdentityError>;
> }
> // In `operator`: refused by `ScopePolicy::refuse`, then unless `force` when it would replace
> // a different grant; written under the grants lock.
> pub fn put_grant(host: &Host, grant: &GrantName, scopes: &[String], force: bool) -> Result<(), IdentityError>;
>
> pub trait ScopePolicy: Send + Sync {
>     fn keeps_past_write_bound(&self, scope: &str) -> bool;
>     fn keeps_without_proof(&self, scope: &str) -> bool;
>     fn refuse(&self, grant: &GrantName, scopes: &[String]) -> Result<(), String>;
>     fn respelling(&self, scope: &str) -> Option<String>;
> }
> pub trait AuditSink: Send + Sync {
>     fn login(&self, record: &SessionRecord);
>     fn logout(&self, record: &SessionRecord, why: &str); // "idle", "expired", "unenrolled", or the op
> }
> pub trait Random: Send + Sync { fn fill(&self, bytes: &mut [u8]); }
>
> pub enum Which<'a> { Label(&'a str), Credential(&'a str) }
> pub enum SignedIn<'a> {
>     Token(&'a str),
>     Principal(Option<&'a str>),
>     Session { key: &'a str, principal: Option<&'a str> },
> }
> pub struct Authenticated {
>     pub person: PersonId,
>     pub passkey: Passkey,
>     pub session: SessionHash,
>     pub issued: u64,
>     pub expires: u64,
>     pub write_expires: u64,
>     pub proof_bound: bool,
>     grant_scopes: Vec<String>, // private: read for this request only, handed out by `scopes`
> }
> pub struct Scoped { pub scopes: Vec<String>, pub restore: Vec<String> }
> pub struct Gated { pub kept: Vec<String>, pub unproven: Vec<String> }
> pub struct SessionRecord { pub principal: String, pub credential: CredentialId, pub session: SessionHash, pub op: &'static str }
> ```
>
> `Which` and `SignedIn` are today's `identity::Which` and `identity::SignedIn`, with the
> same variants and meaning: `Which` names a passkey by its label (refused unless exactly one)
> or its credential id; `SignedIn::Session` is the HTTP door's session key and principal,
> answering that session only, and `SignedIn::Principal` answers no session at all.
>
> A session caches authentication, never authority: `Identity::authenticate` returns who,
> which passkey, the bounds and whether a proof key is bound, and no scope the host reads. It
> runs today's `identity_at` in today's order: it tails `passkeys.log`; it ends the session
> when it is past its idle bound or its stored end, with a session-end record; it ends every
> session of a passkey no longer enrolled, with a record (when `clients.json` cannot be read
> there, it returns `Err(IdentityError::ClientsUnreadable)` and ends nothing, as today's
> `current_passkeys().ok()?` does); only then it resolves the grant's
> scopes, to compute the lifetime, and when that fails it returns
> `Err(IdentityError::GrantUnresolved)` and does nothing more; it ends the session past the
> absolute end, with a record; and last it advances the idle clock. `Identity::scopes` takes
> the scopes read for that request and applies the write bound to them; `gate` applies the
> proof gate.
>
> **Tests.** Port `src/identity.rs`'s unit tests and the tests named
> `passkey_sessions_1824`, `session_proof_4543`, `session_body_4542`,
> `session_body_routes_4594`, `write_lapse_3841`, `invite_redeem_race_2777`,
> `invite_scope_3401` and `public_origin_4367`, as far as they test the library and not a
> route. Add: the exact `Set-Cookie` bytes for each site; that no token or invite code
> appears in any file, only its SHA-256; two `Host`s over two state directories, where a
> cookie of one does not authenticate at the other and an invite of one does not register at
> the other; that an idle session whose grant no longer resolves is still ended, with its
> record; and that a `Host` with gonk's values produces the IRIs, cookies and file bytes in
> gonk's item 0 snapshots (copied into this crate's `tests/snapshots/`).
>
> ## Upgrade from older versions
>
> The crate reads every shape any `ikigai-gonk` release (`ledger-v0.18.0` to
> `ledger-v0.27.2`) wrote. `Identity::open` runs the chain in this order: the exec respelling
> over `grants.json` (`urn:cap:exec:git` and `urn:cap:exec:gh` to their `read` spellings,
> through `ScopePolicy::respelling`, backup `grants.json.bak-<stamp>-exec-split`); people over
> `clients.json` (each passkey without a `person` gets one, grants mirrored onto the passkey,
> backup `clients.json.before-people` once, or `clients.json.before-people-<stamp>` on a
> re-upgrade); sessions format 1 to 2 (backup `sessions.json.format-1.bak` once). An
> `operator` function that writes `clients.json` runs the people step in memory first and
> writes its result only with its own change, as gonk does today; the `certificate`
> functions (`enrol`, `unenrol`, `rotate_enrolment`, `remove_client`) do NOT run it, as gonk's
> do not today, so a certificate write leaves an unmigrated file's passkeys unmigrated and
> writes no people backup; no `operator` function runs
> the exec respelling or the sessions step (`sessions.json` has no file lock, and its one
> writer is the open `Identity`). Each step is idempotent (a second run writes nothing,
> checked by bytes and mtime) and atomic (temporary, sync, rename, under the file's lock).
> Fixtures, one directory per shape under `tests/fixtures/tag/`, generated by running each
> tag's own binary (the script and the tag it ran recorded beside each). The worker on THIS
> item writes the generator, in `crates/ikigai-identity/tools/fixture-tag/` (a script plus a
> small Rust binary that is a software authenticator: it makes an ES256 key, answers the
> registration and login options with `none` attestation, and signs the `gonk-proof` header
> where the tag asks for a proof key). For each tag it checks out `ikigai-rs/ikigai-gonk` at
> the tag in a scratch directory, builds it with `cargo build --locked`, and runs it with
> `HOME` and `XDG_CONFIG_HOME` pointed at an empty scratch directory (so its state directory
> is `<scratch>/ikigai/gonk`, never the machine's) and umask `077`; it creates the invite
> with that binary's `passkey invite` CLI, registers and logs in over HTTP at
> `http://localhost:<port>/auth/{op}`, runs `passkey revoke` on a second passkey, stops the
> binary, and copies the state directory's identity files into the fixture. It is run by
> hand once, not in CI, and its output is committed. Where a tag lacks a step (no sessions
> file at `ledger-v0.18.0`, no `--person` before `ledger-v0.25.1`), the generator skips it and
> says so beside the fixture. That `/auth/` exists at every tag was checked at
> `ledger-v0.18.0`, `ledger-v0.21.7` and `ledger-v0.25.1` only; the generator confirms the
> rest. The fixtures: `ledger-v0.18.0`,
> `ledger-v0.20.0`, `ledger-v0.21.6`, `ledger-v0.21.7`, `ledger-v0.25.0`, `ledger-v0.25.1`,
> `ledger-v0.26.2`, `ledger-v0.26.3`, `ledger-v0.27.2`, a public-site enrollment, and torn
> files (an empty `clients.json`, `log_seen` past the log's end, an unknown sessions format).
> Copy also gonk's fixtures in `tests/upgrade_from_tags.rs` and
> `tests/fixtures/sessions_4543/`; gonk keeps its own. Each test asserts the migrated bytes,
> the backups, a second open that writes nothing, and that the fixture's sessions still
> authenticate with unchanged token hashes. Port
> `a_crash_between_backup_and_rename_finishes_at_the_next_start` and
> `a_re_upgrade_names_a_fresh_backup` and run them from each fixture.
>
> Done when the crate builds and its tests pass in the workspace's CI. `ikigai-gonk` is not
> changed in this item.

### Draft: item 2, gonk adopts it

**This draft assumes the recommended answers to decisions 10 to 14.** If the owner answers
otherwise: decision 10 changes nothing here; decision 11 no, `refresh::respell_exec` keeps its
own body in gonk instead of calling the library; decision 12 no, the adapter passes the
library's `String` errors through instead of rendering `IdentityError`; decision 13 no, the
`Host` lists gonk's two sites by name; decision 14 no, this item first commits item 0's
snapshots against `main`, in a commit of its own before the switch, and the proof is that
they do not change after it.

> **gonk adopts `ikigai-identity` with no change in behavior**
>
> Repository: `ikigai-rs/ikigai-gonk`, a branch from `main`. One pull request with green CI
> (`cargo fmt`, `cargo clippy --all-targets -D warnings`, `cargo test`); never merge it. It
> needs the item 0 snapshots on `main` and `ikigai-identity` `0.1.0-rc.1` published. No
> git or path dependency: the branch pins `ikigai-identity = "=0.1.0-rc.1"` and is proved
> green against it; after `0.1.0` is published from the same source (item 2a), the branch
> re-pins `ikigai-identity = "0.1.0"`, is green again, and is handed back. gonk's version line
> takes a patch bump (no behavior change).
>
> **What changes.** `src/identity.rs` becomes an ADAPTER: every `pub` name and signature it
> has today stays (`Passkeys`, `Passkeys::new` and `new_at`, `invite(layout, grant, scopes,
> force, minutes, now)`, `invite_person`, `revoke`, `end_sessions`, `attach`, `add_grant`,
> `remove_grant`, `grant_changes`, `resolve_person`, `passkey_people`, `former_principals`,
> the `Passkeys` methods `logout_credential`, `reassert_options`, `add_grant_preview` and
> `add_grant_preview_as`, `check_label`, `invite_grant`, `labels`, `none_enrolled`,
> `credentials_of`, `bound`, `identity`, and the rest), each body a call into
> `ikigai-identity`, and `GrantChange` in both `identity` and `quic` kept as aliases of
> `GrantLogLine` and `GrantDiff`. `refresh::respell_exec(layout, now_millis)` and
> `refresh::set_grant` stay too, with today's signatures and answers, calling
> `migration::respell_grants` and `operator::set_grant`: tests call `respell_exec`
> (`tests/upgrade_from_tags.rs:102`, `tests/exec_split_3820.rs:89`, `:183`, `:187`). Tests
> call these names 53 + 94 times and more, so re-exports alone cannot keep them compiling.
> The identity half of `src/quic.rs` calls the library the same way. One `Host` is built in
> `src/main.rs`: `state_dir` `<config home>/gonk`; `iri` `urn:iki:gonk:person:id:`,
> `urn:iki:gonk:passkey:`, `urn:iki:host:gonk:client:` and the legacy
> `urn:iki:gonk:client:`; `cookie_name` `gonk_session`; the sites from `gonk.port` and
> `gonk.http.public_origin`; `config_prefix` `gonk.`; `cli_name` `ikigai-gonk`; the log
> prefixes `ikigai-gonk:` and `gonk:`; `proof_header` `gonk-proof` and separator
> `gonk-proof-1`; the bounds from `gonk.http.session_max_hours` and
> `gonk.http.session_idle_minutes`; a `ScopePolicy` of gonk's `read_only` plus the budget prefix (`split_past_write`),
> `split_unproven`, `grant_refusal` and `exec_respelling`; an `AuditSink` that builds the `ikigai_log::Entry`
> lines `access::Record` writes today. `doors::http_proven_identity` and `proof_gated` call
> `authenticate`, `scopes`, the workspace scopes (the person's own workspace when the grant
> writes somewhere, and its read alone for a person with saved workspaces, whatever the grant),
> `proven` and `gate`, in that order. Unchanged: routes, pages, `web/gonk.js`, CLI words,
> `src/grants.rs`, `person_claims`, the layers-view re-keying, `minter` and the QUIC door.
>
> ## Upgrade from older versions
>
> A gonk upgraded across this change runs the library's chain where it ran its own, no more
> often. At a server start: `main.rs` keeps its call of `refresh::respell_exec` where it is
> (`src/main.rs:354`, before `check_grants` at `:385`), and prints the same `ikigai-gonk:`
> lines and writes the same access-log entries from its answer; then `Identity::open`, where
> `Passkeys::new` is today, runs the chain, whose respelling step finds nothing left to
> rewrite, then people, then sessions. Before an identity write to `clients.json` (the
> `passkey` commands, through the library's `operator` functions, which read through what is
> today `Staged::read`, `src/identity.rs:761`, `:1007`, `:1131`, `:1310`, `:1381`, `:1477`):
> people only, in memory, written with the command's change. Before a certificate write
> (`client add`, `client remove` and onboard, through `certificate::enrol`, `unenrol` and
> `rotate_enrolment`, today `src/quic.rs:1556`, `:411`, `:439`): no migration at all, as
> today. The exec respelling and the sessions step never run from the CLI. The same backups are left under the same names. Its upgrade tests
> (`tests/upgrade_from_tags.rs`, `tests/exec_split_3820.rs`, the
> `tests/fixtures/sessions_4543/` sessions) stay in gonk with their fixtures and run unedited
> through the adapter, which proves the adopted chain reads them as gonk's own did; the
> library holds copies. A downgrade to the release before this one reads the files this one
> writes, because the bytes are the same: the item 0 file snapshots prove it.
>
> Done when CI is green with no edit to an existing test file (`git diff --stat origin/main
> -- tests/` shows only additions) and every item 0 snapshot is byte for byte unchanged.

## What a second host must supply

- A state directory of its own, never gonk's.
- IRI prefixes of its own (`urn:iki:<host>:person:id:` and the rest).
- A cookie name of its own, and its sites: a relying-party id and an origin for each listener.
  A different port does NOT keep two hosts apart: cookies ignore the port
  (`src/doors.rs:1643`), and two hosts at `localhost` share the relying-party id `localhost`.
  It is served at a host name of its own (decision 9).
- Its session bounds, from its own config prefix.
- A `ScopePolicy` for its own capability spellings, and its own grant computation to fill
  `grants.json`.
- An `AuditSink`, or `None`.
- Its routes and pages for the ceremonies and the session answer, and its own browser script
  until decision 7 ships one.
- The per-request step that turns `Authenticated` plus `scopes` into its capability, adding
  its own markers.
- Its own ledger-side migrations, if it keys anything by principal.
