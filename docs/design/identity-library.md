# Identity as a library: people, grants, sessions, invites and the session proof

Ledger item `default#4802`. A design note with no code: nothing moves in this item. Decided by
the owner on 2026-12-06: gonk's identity is extracted into one library crate, gonk adopts it
with no change in behavior, and a second host is its second consumer. This note designs that
extraction. It ends in build items, each sized for one worker, for the hub to file.

Checked on `main` at `387eab7` (2026-12-06). Each fact names the file and the line or symbol
it was read from. A fact that could not be confirmed says so where it appears.

## Decisions for the owner

Each has a recommendation first and can be answered in one line.

1. **Where does the crate live?** Recommend a new crate, `ikigai-identity`, in the `ikigai-cli`
   workspace beside `ikigai-passkey` and `ikigai-web`. The other choices are a repository of
   its own or a module left in gonk. See [The crate's name and home](#the-crates-name-and-home).
2. **Does the library own the QUIC certificate map (`clients.json` → `"clients"`)?** Recommend
   yes. It is in the same file, under the same lock, as the passkeys and people, and it maps
   to the same grant names. Leaving it in the host would mean two writers of one file.
3. **Are the IRI spellings a parameter?** Recommend yes, as one `IriScheme` of prefixes. gonk
   passes its own, so its people stay `urn:iki:gonk:person:id:<id>`, its passkeys
   `urn:iki:gonk:passkey:<id>` and its certificates `urn:iki:host:gonk:client:<fingerprint>`
   (with the legacy `urn:iki:gonk:client:` still read), byte for byte. A second host passes
   its own, so its people never collide with gonk's in a ledger both of them write.
4. **Do the `passkeys.log` line classes (`gonk:PasskeyRevoked` and the rest) stay literal?**
   Recommend yes. They are a file format inside a host's own state directory, not IRIs any
   other process reads. Making them a parameter only adds a migration.
5. **Does the session proof's verification move to `ikigai-sign`?** Recommend no, for now. The
   proof is a raw P-256 P1363 signature over a fixed string. `ikigai-sign` 0.7.1 verifies
   signature graphs through the kernel. Its one P-256 verifier, `verify_es256` (`lib.rs`
   around line 1103), is private, and it refuses a high-S signature by design (its comment cites ledger #857).
   WebCrypto's ECDSA does not normalize S, and gonk's `proof_verifies` accepts either S
   (`p256`'s `VerifyingKey::verify`). Routed through a low-S-only check, browser proofs with
   a high S would fail. By that reasoning that is about half of them; it was not measured.
   So the library calls `p256` directly, as gonk does today. If `ikigai-sign` later exports a
   raw verify that accepts either S, the library switches to it.
6. **Do two hosts on one machine ever share people?** Recommend no. Each host has its own state
   directory, cookie, relying party (or port) and IRI namespace. If one person should be one
   identity across both hosts, that is a later item about federation, not this extraction.
   This also keeps the pairwise-identifier rule (`quic::client_iri`, ledger #4555): no table
   keyed by a principal is shared with another service.
7. **Does the library ship the browser half (the ceremony and signing script in `web/gonk.js`)?**
   Recommend not in the first two items. The script stays the host's. Once the second host
   needs the same script, the library exports it as a `&'static str` asset.
8. **Is the version-1 release of the crate gated on gonk's adoption?** Recommend yes. Publish
   `0.1` only after item 2 is green, so the first published API is one that a real host
   adopted with no change in behavior.

## What identity is today: the inventory

### Source files

| File | Lines | What it holds |
| ---- | ----- | ------------- |
| `src/identity.rs` | 4706 | All of it: people, passkeys, the `Site` (relying party and origin), challenges, registration, login, sessions and their two bounds, the session proof, invites, revoke, attach, grant add and remove, `passkeys.log`, the people migration and the sessions format-1 migration |
| `src/quic.rs` | `Layout`, `FileLock`, `read_object`, `write_private`, `grant_refusal`, `Enrolment`, `client_iri`, `CLIENT_IRI_PREFIXES` | The state directory's paths, the per-file locks, the private atomic write, the certificate map in `clients.json`, grant reading and writing (`set_grant`) |
| `src/grants.rs` | 1506 | gonk's grant COMPUTATION: from `--ledger`, `--browse` and other flags to scopes, over gonk's own modules. It stays the host's. |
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
| `clients.json` | `quic`, `identity::write_passkey`, `identity::migrate_locked` | `Layout::lock_clients` |
| `grants.json` | `quic::set_grant` and the grant flags | `Layout::lock_grants` |
| `invites.json` | `identity::invite`, `invite_person`, `redeem` | `Layout::lock_invites` |
| `sessions.json` | `Passkeys::save` | the in-process `Mutex<State>`. One server writes it, so there is no file lock. |
| `passkeys.log` | `identity::record_with` (append, from the CLI and the server) | append-only lines |
| `clients.json.before-people` | `identity::people_backup_of`, before the first people rewrite | |
| `sessions.json.format-1.bak` | the format-1 to format-2 rewrite (`sessions_backup`) | |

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

`grants.json` (grant name → scope list, or an object with `scopes`) has the same shape at every
tag. Its rewrites leave backups named `grants.json.bak-{stamp}-refresh` (from
`ledger-v0.23.1`) and `-exec-split` and `-grant-set` (from `ledger-v0.24.2`). Starting at
`ledger-v0.24.2`, `refresh::respell_exec` rewrites `urn:cap:exec:git` and `urn:cap:exec:gh` to
`urn:cap:exec:read:git` and `urn:cap:exec:read:gh` at every start (`grants.rs` `RETIRED_EXEC`).
That rewrite is a sixth migration. It is grant data, so it moves with `GrantStore`, and the
scope spellings come from the host's `ScopePolicy`.

**A downgrade risk.** Tags up to `ledger-v0.21.6` read only `grant`. `mirror_grants` writes
`grant` only for a person with exactly one grant. So a person with several grants cannot be
loaded after a downgrade to `ledger-v0.21.6` or older. This comes from reading the code and
was not tested. The library keeps today's behavior and its tests say so. `passkeys.log` is
appended at every tag. Its line classes grew over time, each first seen by `git grep` at the
tag named: `gonk:PasskeyRevoked` and `gonk:PasskeySessionsEnded` (`ledger-v0.18.0`),
`gonk:PasskeyGrantAdded` and `gonk:PasskeyGrantRemoved` (`ledger-v0.21.7`), then
`gonk:PasskeyAttached` (`ledger-v0.25.1`).

**What could not be confirmed:**

- **The crates.io releases.** `Cargo.toml` says `0.1.3`, and the changelog has a `0.1.3`
  section, but no `v0.1.x` tag exists in this repository and the crate is not in the local
  registry. Whether a crates.io release wrote a shape not listed here was not checked.
- **A conflict with an existing test's comment.** `tests/upgrade_from_tags.rs` says
  `v0.24.1` and `v0.24.2` wrote a passkey with one `grant`. At those tags `write_passkey`
  writes `grants` (the change is at `ledger-v0.21.7`). The test still passes, because a
  single `grant` is read too. But its fixtures for `v0.24.x` are not what those tags wrote.
  The library's fixtures below follow the tags, not that comment.

### Config keys

All are under the host's prefix, `gonk.` (`config.rs` around line 183):

- `gonk.http.session_max_hours` (default 12, `identity::SESSION_SECONDS`, at most 720 by
  `READ_ONLY_SESSION_SECONDS`)
- `gonk.http.session_idle_minutes` (default 60, `DEFAULT_IDLE_SECONDS`)
- `gonk.http.public_origin` (the public site's origin, and so its relying party)
- `gonk.http.public_bind` (where the public listener binds; the host's, not identity's)
- `gonk.port` (the local site's origin is `http://localhost:<port>`)

Constants that are not config today: `CHALLENGE_SECONDS` (5 min), `INVITE_MINUTES` (30, and
`--minutes` overrides it per invite), `MAX_PENDING` (256), `MAX_SESSIONS_PER_PASSKEY` (16),
`PROOF_SKEW_SECONDS` (120), `SEEN_WRITE_SECONDS` (60).

### Capability spellings

- Identity holds no capability of its own. It stores grant names and scope lists, and it
  classifies scopes:
  - `read_only` and `split_reads` decide which scopes survive the write bound.
  - `split_unproven` decides which survive a missing proof. Its keeps are `UNPROVEN_KEEPS`
    (`urn:cap:net:`, `urn:cap:script:run:`, `urn:cap:store:answer:`) plus gonk's own
    `urn:cap:gonk:…:read`.
  - `refuse_broad` and `quic::grant_refusal` refuse `urn:cap:store:read` and
    `urn:cap:store:write` in any grant.
- The door markers are scopes no grant may name: `urn:iki:gonk:door:session:<key>`,
  `urn:iki:gonk:door:site:public` and `urn:iki:gonk:door:unproven:<scope>`.
- The retired `urn:cap:exec:git` may still sit in an old `grants.json`. It never passes
  `read_only` (`identity.rs` around line 4536), so past the write bound it lapses like any
  write. `upgrade.rs` explains why a published script's copy of it costs nothing.

### Routes, cookies and headers

- `/auth/{op}` → `urn:iki:gonk:passkey:{op}` (`doors.rs:1836`). It is also reachable as
  `/iki/gonk/passkey/{op}` and as a `/k` command, which name a person but no session. The ops
  are `register-options`, `login-options`, `register`, `login`, `add-grant-options`,
  `add-grant`, `reassert-options`, `reassert`, `logout`, `logout-all`, `session` (Source and
  Sink) and `site` (Source).
- The cookie is `gonk_session`, set with `Path=/; HttpOnly; SameSite=Strict; Max-Age=…`, plus
  `Secure` at the public site (`Site::session_cookie`). It is cleared with `Max-Age=0`. When
  a request carries more than one `gonk_session` cookie, it has no session (`doors.rs:1607`).
- The header is `gonk-proof: <unix seconds>.<nonce>.<signature>`, over
  `gonk-proof-1\n<METHOD>\n<path>\n<timestamp>\n<nonce>` (`identity::proof_message`).
- The invite link is `http://localhost:<port>/#invite=<code>`. The code rides in the fragment,
  so it is never sent to a server in a request line.
- A body or query `content=` token is refused over HTTP (`names_a_body_token`,
  `carries_token_in_url`). Only the owner's Unix socket may name a token.

### Migrations that exist today

1. **People** (`identity::migrate`, `migrate_locked`, `migrate_doc`; ledger #4305 and #4368).
   It runs at every start (`Passkeys::new_at`) and before every write. It is idempotent, and
   it backs up `clients.json` once before its first rewrite (`people_backup_of`). It gives
   each passkey without a `person` a person of its own, and it mirrors `grants` (and a single
   `grant`) onto the passkey for an older reader.
2. **Sessions format 1 to 2** (`load_sessions`; ledger #4543). It reads `grant` or `grants`,
   backs up to `sessions.json.format-1.bak` once, and rewrites the sessions without a key.
   Fixtures are in `tests/fixtures/sessions_4543/`.
3. **Claims from a passkey to its person** (`person_claims::run`). This is a LEDGER migration
   over the store. It stays the host's: the library does not know about ledgers.
4. **Layers-view stores keyed by a passkey IRI** (`layers_view`). This stays the host's.
5. **Not migrations, but read-compatible:** `parse_passkeys` reads `grant` or `grants`. The
   sessions loader drops expired entries. The log offset `log_seen` is reset when the log is
   shorter than it.

## The boundary

**The library** (no kernel, no routes, no pages):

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
| WebAuthn assertion verification (signature, rp id hash, flags, sign count) | `ikigai-passkey::verify`, `RegisteredCredential`, `Assertion`, `Policy` | Calls it, as `identity.rs` does today. It parses no authenticator data of its own beyond what registration needs to build a `RegisteredCredential`. |
| Carrying `Set-Cookie` on an answer, with its header-injection check and its cacheability rule | `ikigai-web::with_headers` and `EndpointHeader::SetCookie` (0.7.0, `entity.rs`) | Returns the cookie VALUE only (`cookie()`, `clear_cookie()`). The host attaches it with `with_headers`, as `web.rs` does at line 5378 today. |
| Signature graphs, `urn:sign:` | `ikigai-sign` | Nothing. The session proof is not a signature graph (decision 5). |

The private atomic write, the per-file locks and the random source (`getrandom`) have no
equivalent in those three crates (checked by `grep` over `ikigai-web` 0.7.0, `ikigai-sign`
0.7.1 and `ikigai-passkey` 0.7.0 in the local registry), so they move from `quic.rs` into the
library.

**The host**:

- Route paths (`/auth/{op}`), the kernel resource and its IRIs, the pages and the browser
  script.
- The config prefix and the reading of its keys. The library takes values, not key names.
- Grant COMPUTATION (`grants.rs`, the `--ledger` and other flags) and `grant_refusal`'s
  host-specific checks.
- The per-request capability: from `Authenticated` plus `GrantStore`, through its own clamps
  (workspace partition, door markers, the proof gate).
- Ledger-side migrations (`person_claims`, layers-view re-keying) and the access log.
- The CLI's words. The library offers the operations that the CLI calls.

## The crate's name and home

| Option | What it costs at release time |
| ------ | ----------------------------- |
| **`ikigai-identity` in the `ikigai-cli` workspace** (recommended) | It is one more crate in a workspace that already releases `ikigai-passkey` and `ikigai-web` together. Its version moves with that workspace's release train, and a fix lands in one PR beside the verifier it calls. Cost: every identity fix waits for an `ikigai-cli` release, and gonk takes a pin bump for it. gonk pins `ikigai-passkey = "0.6.0"` today while `0.7.0` is published, so that lag already exists. |
| A repository of its own (`ikigai-rs/ikigai-identity`) | It gets its own release cadence, tags and CI. Cost: one more repository to tag, sign and verify (the shared signer workflow), and a second place `ikigai-passkey` breaking changes must be chased. |
| A workspace member inside `ikigai-gonk` | It needs the least work on day one. Cost: gonk's repository becomes the second host's dependency, gonk's release becomes its release, and the name says gonk. |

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
    /// The session bounds read from the host's config (`gonk.http.session_*`).
    pub bounds: Bounds,
    /// How scopes are classified for the write bound and the proof gate.
    pub scope_policy: Arc<dyn ScopePolicy>,
    /// Where login, logout and session-end records go (gonk: `access::Record`).
    pub audit: Option<Arc<dyn AuditSink>>,
}

pub struct Bounds { pub write_seconds: u64, pub max_seconds: u64, pub idle_seconds: u64 }

pub trait ScopePolicy: Send + Sync {
    /// Kept past the write bound (gonk: `identity::read_only` per scope).
    fn keeps_past_write_bound(&self, scope: &str) -> bool;
    /// Kept without a proof (gonk: `split_unproven`'s rule, `urn:cap:gonk:…:read` included).
    fn keeps_without_proof(&self, scope: &str) -> bool;
    /// Refused in any stored grant (gonk: `refuse_broad` plus `quic::grant_refusal`).
    fn refuse(&self, grant: &GrantName, scopes: &[String]) -> Result<(), String>;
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
    pub fn reassert(&self, site: &Site, session: SessionKey<'_>, body: &[u8], now: u64) -> Result<Authenticated, IdentityError>;
    pub fn add_grant(&self, site: &Site, session: SessionKey<'_>, body: &[u8], now: u64) -> Result<Authenticated, IdentityError>;
    pub fn logout(&self, token: &SessionToken);
    pub fn logout_all(&self, token: &SessionToken, now: u64) -> Option<usize>;

    /// AUTHENTICATION ONLY: who holds this session, which passkey, its bounds and proof key.
    /// It holds no scope.
    pub fn authenticate(&self, token: &SessionToken, now: u64) -> Option<Authenticated>;
    /// Spend a door-issued nonce against the session's bound key.
    pub fn proof_nonce(&self, now: u64) -> Result<String, IdentityError>;
    pub fn proven(&self, token: &SessionToken, method: &str, path: &str, header: Option<&str>, now: u64) -> bool;

    /// The person's grants' scopes, re-read from `grants.json` at each call (cached by mtime).
    pub fn scopes(&self, who: &Authenticated) -> Result<Vec<String>, IdentityError>;
    /// The two-bound and proof filters, by the host's ScopePolicy.
    pub fn clamp(&self, who: &Authenticated, scopes: Vec<String>, proven: bool, now: u64) -> Clamped;

    /// The `Set-Cookie` VALUE. The host carries it with `ikigai_web::with_headers`.
    pub fn cookie(&self, site: &Site, token: &SessionToken, seconds: u64) -> String;
    pub fn clear_cookie(&self, site: &Site) -> String;

    // The operator's operations (the CLI's actions):
    pub fn invite(&self, grant: &GrantName, minutes: u64, now: u64) -> Result<InviteCode, IdentityError>;
    pub fn invite_person(&self, person: &PersonId, minutes: u64, now: u64) -> Result<InviteCode, IdentityError>;
    pub fn revoke(&self, which: Which<'_>, now: u64) -> Result<Passkey, IdentityError>;
    pub fn end_sessions(&self, which: Which<'_>, now: u64) -> Result<Passkey, IdentityError>;
    pub fn attach(&self, which: Which<'_>, person: &PersonId, now: u64) -> Result<Passkey, IdentityError>;
    pub fn grant_add(&self, which: Which<'_>, grant: &GrantName, by: &str, now: u64) -> Result<(), IdentityError>;
    pub fn grant_remove(&self, which: Which<'_>, grant: &GrantName, by: &str, now: u64) -> Result<(), IdentityError>;
    pub fn grant_set(&self, grant: &GrantName, scopes: &[String], force: bool) -> Result<GrantChange, IdentityError>;
}
```

The operator functions are free functions over `&Host` today (`identity::revoke(layout, …)`),
because the CLI runs in another process with no `Identity` open. They stay free functions
(`ikigai_identity::operator::revoke(&host, …)`), and they write the same log line the server
tails.

**A session caches authentication, never authority.** `authenticate` returns a person, a
credential, a session key, `issued`, the write bound and whether a proof key is bound. It
returns no scope. For every request, the host:

1. calls `authenticate` (the idle clock and the log tail run here, as `Passkeys::identity` does
   today);
2. calls `scopes`, which re-reads `grants.json` and `clients.json` through their mtime caches,
   so a narrowed grant or a revoked passkey takes effect on the next request;
3. adds its own host-derived scopes (gonk: the workspace partition,
   `grants::workspace_grants`);
4. calls `proven` and then `clamp`, which applies the write bound and the proof gate by the
   host's `ScopePolicy`, giving the kept scopes, the lapsed ones (`restore`) and the unproven
   ones;
5. adds its door markers (gonk: `urn:iki:gonk:door:session:<key>`, `…:site:public`,
   `…:unproven:<scope>`) and builds the capability.

Steps 3 and 5 are gonk's `http_proven_identity` and `proof_gated` with the identity calls
pulled out. The order is the same, so the proof still gates the workspace scopes.

## Upgrade from older versions

The chain moves into the library whole, and it runs in `Identity::open` and before any
operator write, as it does today. It keeps these four properties:

- **It reads every shape any tag wrote.** The fixtures are listed below.
- **It is idempotent.** A second run makes no write, which the test checks by mtime and by
  bytes.
- **Each rewrite is atomic.** It writes a temporary file in the same directory and renames it
  over the old file, under the file's lock (`quic::write_private` today). Today's write does
  not fsync before the rename (checked at `quic.rs` around line 1610). The library should add
  that fsync: it changes no stored byte, and it closes a power-loss window.
- **It backs up before its first rewrite.** `clients.json` gets `clients.json.before-people` and
  `sessions.json` gets `sessions.json.format-1.bak`, each written once and never overwritten.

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

Each fixture is generated by running that tag's own binary through invite, register, login and
revoke, not written by hand, so it holds the tag's real key order and its whitespace. The
generator script and the tag it ran are recorded beside each fixture.

Each fixture holds the identity files exactly as that tag wrote them. Each test starts a
library `Identity` over a copy and asserts three things: the migrated bytes, the backups, and
a second open that writes nothing. The test also asserts that a session from the fixture still
authenticates (or is dropped, for an expired one) and that its token's hash is unchanged. The
fixtures in `tests/upgrade_from_tags.rs` and `tests/fixtures/sessions_4543/` move to the
library. gonk keeps a copy only for its ledger-side migrations (`person_claims`, layers-view).

## Tokens

There are two bearer credentials. Neither can be bound to its holder at the moment it is
used, for the reasons below. That is why each has narrow limits.

| | The session cookie (`gonk_session`) | The invite code |
| - | - | - |
| What it authorizes | READS under the person's grants, for its lifetime. Writes need a proof by the key bound at sign-in. | Enrolling ONE passkey: under its grant (a new person), under an existing person (`--person`), or adding its grant to the signed-in person (`add-grant`). |
| Why it cannot be bound to a holder | The browser presents it with no key of its own. The proof binds WRITES to a non-extractable WebCrypto key, but a cookie copied from the browser still reads, because a navigation cannot sign. | It is the trust anchor before there is any key to bind to. Whoever opens the link is the enrollee, by design (no attestation). |
| Its limits | 256 random bits (`random_b64(32)`); only its SHA-256 is stored; `HttpOnly`, `SameSite=Strict`, `Path=/`, `Secure` at the public site; at most 16 per passkey; ends at idle (60 min), at the absolute end (12 h to 30 days), and at revoke or logout (deleted, never just refused); never accepted in a body or a URL over HTTP; writes lapse at 12 h; a cookie without a proof keeps only reads. | 192 random bits (`random_b64(24)`); only its SHA-256 is stored; single-use, with the redemption race closed under the invites lock (`tests/invite_redeem_race_2777.rs`); 30 minutes by default; rides in the URL fragment; a registration still needs a WebAuthn ceremony with user verification at the site's relying party. |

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
2. **Add before adoption, in a PR of its own: a snapshot of every identity route.** For each
   op of `/auth/{op}`, the test drives a fixed sequence (invite, register, login, session,
   add-grant, reassert, logout, logout-all, site) with a fixed clock, a fixed seed for the
   random bytes (behind a test-only `Rng` seam) and a software authenticator. It records
   status, headers (`Set-Cookie` included) and body, with random values replaced by stable
   names. The snapshot is committed BEFORE the library exists and must be unchanged after.
3. **Add before adoption: the stored files after each operation, byte for byte.** The same
   sequence snapshots `clients.json`, `grants.json`, `invites.json`, `sessions.json` and
   `passkeys.log` after each step. JSON key order is pinned by the snapshot, so a serializer
   change shows up as a diff.
4. **The upgrade fixtures** (above) run against gonk before adoption and against the library
   after it, with the same expected bytes.
5. **The CLI's output**: `passkey list`, `passkey invite`, `passkey revoke` and `grant set`
   are snapshotted the same way.

If any snapshot changes in the adoption PR, the change is a behavior change, and it needs its
own item.

## The order of work

Each item is sized for one worker. Items 1 and 2, the library and gonk's adoption, have draft
text below. Item 0 comes first because item 2 needs something to compare against, so it has a
short draft too.

0. **Snapshots first (gonk).** Add the route, file and CLI snapshots of
   [Proof of no change in behavior](#proof-of-no-change-in-behavior), items 2, 3 and 5, with
   the `Rng` and clock seams they need. No behavior change. Without this, item 2 has nothing
   to prove against.
1. **The library lands with its tests** (draft below).
2. **gonk adopts it** (draft below).
3. **The old code is deleted.** Remove what item 2 left as forwarding shims in
   `src/identity.rs` and the identity half of `src/quic.rs`. Keep
   `pub use ikigai_identity::…` only where a test or a doc example names the old path.
4. **The browser half becomes an asset** (only if decision 7 is taken). The ceremony and proof
   script is exported by the library, and `web/gonk.js` loads it, with no visible change.
5. **The second host adopts it.** This is that host's item, against the list in
   [What a second host must supply](#what-a-second-host-must-supply).

### Draft: item 0, snapshots before anything moves

> **Snapshot gonk's identity routes, stored files and CLI output before the extraction**
>
> Repository: `ikigai-rs/ikigai-gonk`. Design: `docs/design/identity-library.md`, "Proof of no
> change in behavior", points 2, 3 and 5.
>
> Add a test-only clock and `Rng` seam to `src/identity.rs`, with no change to what a running
> server does. Drive the sequence in point 2 with a software authenticator. Commit three kinds
> of snapshot: each `/auth/{op}` answer (status, headers, body), the five identity files after
> each step byte for byte, and the CLI output of `passkey list`, `passkey invite`,
> `passkey revoke` and `grant set`. Random values are replaced by stable names.
>
> Done when CI is green, the snapshots are committed, and no existing test file changes.

### Draft: item 1, the library lands with its tests

> **`ikigai-identity`: people, passkeys, grants, sessions, invites and the session proof as a
> library**
>
> Repository: `ikigai-rs/ikigai-cli` (decision 1), a new crate beside `ikigai-passkey`.
> Design: `ikigai-gonk` `docs/design/identity-library.md`.
>
> Move the logic of `ikigai-gonk`'s `src/identity.rs`, and the identity half of `src/quic.rs`
> (`Layout`'s identity paths, the locks, `write_private`, the certificate map, grant storage),
> into a new crate with the API in the design note's "The API" section: `Host`,
> `Identity::open`, `authenticate` (authentication only, no scopes), `scopes`, `clamp`,
> `proven`, the ceremonies, and the operator functions. Every gonk-specific spelling is a
> `Host` field: the state directory, the IRI namespace, the cookie name, the sites, the bounds,
> the `ScopePolicy` and the `AuditSink`. The crate depends on `ikigai-passkey` for assertion
> verification and reimplements none of it. It links no kernel and serves no route.
>
> Done when the crate builds and its tests pass in the workspace's CI. The tests are:
> - `src/identity.rs`'s unit tests, ported.
> - The per-tag upgrade fixtures listed in the design note, each asserting the migrated bytes,
>   the backups, and a second open that writes nothing.
> - The token tests in the note's Tokens section, including the two-host isolation test.
> - A test that `Host { iri: gonk's IriScheme, cookie_name: "gonk_session", … }` produces
>   the exact IRIs, cookies and file bytes that gonk's snapshots (item 0) hold.
>
> Not published until item 2 is green (decision 8). gonk is not changed in this item.

### Draft: item 2, gonk adopts it

> **gonk adopts `ikigai-identity` with no change in behavior**
>
> Repository: `ikigai-rs/ikigai-gonk`. Depends on item 1 (a git or path dependency until it is
> published) and item 0 (the snapshots).
>
> Replace the bodies in `src/identity.rs` with calls into `ikigai-identity`, built from one
> `Host` in `main.rs` and `doors.rs`:
> - `state_dir` is `<config home>/gonk`, `iri` is gonk's prefixes (`urn:iki:gonk:person:id:`,
>   `urn:iki:gonk:passkey:`, `urn:iki:host:gonk:client:` and the legacy client prefix) and
>   `cookie_name` is `gonk_session`.
> - The sites come from `gonk.port` and `gonk.http.public_origin`, and the bounds from
>   `gonk.http.session_*`.
> - `ScopePolicy` is gonk's `read_only`, `split_unproven` and `grant_refusal` rules, and
>   `AuditSink` is `access::Record`.
>
> `doors::http_proven_identity` and `proof_gated` call `authenticate`, `scopes`, `proven` and
> `clamp` in the order the design note gives. gonk's routes, pages, CLI words, grant
> computation (`grants.rs`), `person_claims` and layers-view migrations are unchanged. Old
> public paths (`ikigai_gonk::identity::*`) stay as re-exports so that no test changes.
>
> Done when CI is green with no edit to an existing test file (`git diff --stat tests/` shows
> only additions), and every snapshot from item 0 is byte for byte unchanged.

## What a second host must supply

- A state directory of its own, never gonk's.
- IRI prefixes of its own (`urn:iki:<host>:person:id:` and the rest).
- A cookie name of its own, and its sites: a relying-party id and an origin for each listener.
  On `localhost`, a different port or cookie name keeps the two hosts' cookies apart.
- Its session bounds, from its own config prefix.
- A `ScopePolicy` for its own capability spellings, and its own grant computation to fill
  `grants.json`.
- An `AuditSink`, or `None`.
- Its routes and pages for the ceremonies and the session answer, and its own browser script
  until decision 7 ships one.
- The per-request step that turns `Authenticated` plus `scopes` into its capability, adding
  its own markers.
- Its own ledger-side migrations, if it keys anything by principal.
