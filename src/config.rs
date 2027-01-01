//! Flags and the config home — never environment variables.
//!
//! Settings live in the machine's shared `config.toml` (`$XDG_CONFIG_HOME/ikigai`, else
//! `~/.config/ikigai`), under keys this server owns by prefix, in the same `key = "value"`
//! line grammar every ikigai process reads. The store's directory is NOT a key here: it is
//! `ikigai-store`'s own layered `store.toml` (with `gonk.store.toml` beside it), so one
//! setting has one spelling.
//!
//! ```toml
//! # gonk.store.max_scoped_copy_quads = 1000000  # scoped updates; default 250000; see README cost
//! # gonk.store.text_index = false       # no word index for ledger search (ON by default)
//! # gonk.kernel.prefix_shadow = true    # count what a consulted-prefix cache key would share
//!                                       # (OFF by default; changes no answer; src/shadow.rs)
//! # the HTTP door (loopback only; this IS the default)
//! gonk.bind = "127.0.0.1:1062"
//! # gonk.port = 1062                    # shorthand for gonk.bind = "127.0.0.1:<port>"
//! # the owner-only socket (this IS the default)
//! gonk.socket = "~/.ikigai/gonk.sock"
//! # gonk.quic.bind = "0.0.0.0:1062"     # set it to REQUIRE the QUIC door; unset, it opens on
//!                                       # UDP at the HTTP port once a certificate is enrolled
//! # ledgers the HTTP door's anonymous loopback caller may READ; repeatable
//! gonk.http.ledger = "default"
//! # gonk.http.session_max_hours = 12   # a passkey session ends this long after its sign-in
//!                                       # (this IS the default; 1 to 720); its write lapses
//!                                       # 12 h after the sign-in whatever this says, and past
//!                                       # that it only reads
//! # gonk.http.session_idle_minutes = 60   # a passkey session with no request for this long
//!                                       # ends (this IS the default; 1 to 60 × the line above)
//! # gonk.http.sessions.max = 1024   # the most passkey sessions held at once (this IS the
//!                                   # default; 1 to 16384)
//! # gonk.http.sessions.per_person = 8   # the most one person holds; a sign-in past it ends
//!                                       # that person's least recently used session (this IS
//!                                       # the default; 1 to the line above)
//! # a browsable repository; repeatable
//! gonk.browse.root = "core=~/git-personal/ikigai-core"
//! # the GitHub repository a root's "On GitHub" links name, when its origin does not; repeatable
//! # gonk.browse.github = "core=ikigai-rs/ikigai-core"
//! # which row a holder counts in on the Agents tab; repeatable, first match wins (src/holders.rs)
//! # gonk.holder.alias = "lawnboy -> lawnboy-claude before 2026-10-21"
//! gonk.mount = "prefer urn:llm:=quic://127.0.0.1:4433 ~/.config/ikigai/gonk/quic/peers/plasma"
//! # a mount's optional last word names the peer's sector (ledger #4555): `sector=<name>`
//! # (urn:iki:gonk:sector:name:<name>) or a whole IRI; with none, the certificate directory's
//! # name (`plasma` above) or the socket file's stem
//! # gonk.mount.calls_per_hour = 2000   # calls that reach the mounted model, every caller
//!                                       # together (this IS the default; 0 for none)
//! # any other prefix a peer serves, but never one gonk serves itself; repeatable
//! # gonk.mount = "prefer urn:dashboard:=~/.ikigai/dashboard.sock"
//! # a ledger bound to a task layer, offering its items (or taking them: `take`); repeatable
//! # gonk.layer = "tasks-bobby offer quic://ikigai-rs.dev:4434 ~/.config/ikigai/gonk/layers ledger=bobby collab=bobby"
//! # gonk.layer.deny = "~/.config/ikigai/gonk/layer-deny.txt"   # words an offer never carries
//! # the Layers page: a layer door, and the certificates of the PERSON it reads and posts as
//! # gonk.layers.view = "quic://ikigai-rs.dev:4434 ~/.ikigai/layers-client/brian"
//! # who else writes on this host's side, so a bare `ledger #N` they write links to `default`
//! # (default: only the page's own identity; anyone else's bare reference is their own ledger)
//! # gonk.layers.local = "hub, plasma-gonk"
//! # the onboarding controller (`ikigai-gonk onboard init` writes both lines)
//! # gonk.onboard = "quic://ikigai-rs.dev:4434 ~/.ikigai/layers-client/brian"
//! # gonk.onboard.door = "plasma.local:1062"   # where an entitlement says gonk is; or "socket"
//!                                       # (default: <short host name>.local:<QUIC port>)
//! # gonk.explain.file.max_tokens = 400   # the per-call spend ceilings, per grain
//! # bind the git-event review QUEUE (urn:space:reviews)
//! gonk.review.space = "reviews"
//! # gonk.review.grant = "reviewer"     # the grant a pass runs under; naming it arms NOTHING
//! # gonk.review.arm = true             # ⚠ ARM it: watch the queue and review on every drop
//! # gonk.review.root = "~/.ikigai/spaces"   # the spaces tree (this IS the default)
//! # gonk.review.judge = "urn:llm:coder-next:ask"   # the JUDGE on each serious finding a pass
//!                                       # mints (default urn:llm:coder:ask, browse's); "off" for none
//! # gonk.review.judge_max_tokens = 4000   # the judge's per-call ceiling (default 400, browse's);
//!                                       # a REASONING judge answers empty at 400
//! # gonk.queue.serious = "critical,major"   # the severities the Queue page asks a human about
//!                                       # (this IS the default); the rest are minted, not queued
//! # the backup cadence (this IS the default; "off" for none)
//! gonk.backup.every = "24h"
//! # gonk.backup.keep = 5               # how many archives the rotation keeps (this IS the default)
//! # gonk.backup.dir = "~/.ikigai/backups"   # where they land (this IS the default)
//! # gonk.backup.rehearse = "off"      # restore each scheduled backup to check it: "every",
//! #                                   # "every 7" (every 7th) or "once per 7d" (off IS the default)
//! # gonk.script.dir = "~/.ikigai/scripts"   # where the scripts live (this IS the default)
//! # gonk.script.anonymous_runs_per_minute = 30   # anonymous runs, all together (this IS the
//!                                       # default; 0 for none): scripts, plans, draft dry runs
//! # gonk.sensor.every = "15m"         # how often the query sensors (`harness-*` scripts) run
//!                                       # (this IS the default; "off" for none)
//! # gonk.sensor.ledger = "default"     # file an item there when one fires (default: record only)
//! # gonk.ledger.lapse.every = "5m"   # record every ledger's lapsed leases on a timer; records,
//!                                       # never releases (default: no line, no sweep)
//! # the constraint sampler (ledger #4094): `urn:kernel:constraint` into the log every 15 minutes
//! # and at shutdown (default: off; `src/constraint.rs`)
//! # gonk.constraint.sample = true
//! # gonk.constraint.every = "15m"      # this IS the default; a minute or more
//! # gonk.constraint.host = "gonk"      # the host's configured name (this IS the default)
//! # gonk.constraint.deny = "user-inbox"   # an endpoint id whose rows are dropped; repeatable
//! # gonk.nl.ask = "urn:llm:coder:ask"  # the model door urn:nl:sparql drafts through
//!                                       # (default urn:llm:ask, the peer's default backend)
//! # one `log:Access` entry per request in gonk/log/ (this IS the default; `false` for none)
//! # gonk.log.access = true
//! # how long a page (and a framed face) keeps trying through a restart before it shows the
//! # error, and its first wait (these ARE the defaults; the limit may be "off")
//! # gonk.ui.retry.limit = "90s"
//! # gonk.ui.retry.base = "1s"
//! ```
//!
//! With no `gonk.browse.root` line this server composes exactly what it composed before: the
//! store and the ledgers. Each line adds `urn:repo:<name>:…` over that directory — and the
//! first one also binds `ikigai-repo`'s facades, which run `git` and `gh`. That is a real
//! widening of what is compiled in and reachable, so it is opt-in, per root, by path.
//!
//! **Flags override config wholesale**, the rule standalone `ikigai-web` set: `--port 9000`
//! against `gonk.bind = "127.0.0.1:1070"` serves loopback 9000, and a repeatable flag
//! replaces every line of its key rather than adding to them. A key under `gonk.` that this
//! server does not know is an error, not a no-op — a misspelled setting that silently did
//! nothing would look exactly like one that is in effect.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ikigai_store::budget::TimeBudget;

use crate::grants::{Authority, BrowseRole, ScriptAuthority};
use crate::mount::{self, Mount};

/// The HTTP door's default port — and the QUIC door's, on UDP, which follows whatever port
/// the HTTP door takes ([`quic_bind`]). See the README, "Port 1062".
pub const DEFAULT_PORT: u16 = 1062;

/// The port gonk defaulted to until 2026-10-12, when the default moved to [`DEFAULT_PORT`]
/// (1060 is a registered port another service uses). Stored bodies carry thousands of links
/// at this port; [`crate::render::rehome`] points the ones naming gonk's
/// own routes back at the server that renders them. Nothing listens on it by default.
pub const LEGACY_PORT: u16 = 1060;

/// The ledger the HTTP door serves when no `gonk.http.ledger` line names one.
pub const DEFAULT_LEDGER: &str = "default";

/// The socket's file name under the data home.
pub const SOCKET_NAME: &str = "gonk.sock";

/// The longest Unix socket path accepted, exclusive: `sun_path` on macOS (Linux allows 108;
/// the smaller bound is taken so a config that works on one works on both).
pub const SOCKET_PATH_LIMIT: usize = 104;

/// How often a backup is taken when no `gonk.backup.every` line says otherwise, and the
/// requirement this feature was built to: every 24 hours, compressed, keep the last five.
pub const DEFAULT_BACKUP_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// How many archives the rotation keeps by default.
pub const DEFAULT_BACKUP_KEEP: usize = 5;

/// The rotation directory's name under the data home.
pub const BACKUP_DIR_NAME: &str = "backups";

/// The severities the Queue page asks a human about when no `gonk.queue.serious` line says
/// otherwise — `ikigai-browse`'s own `SERIOUS_SEVERITIES` prefix of its severity list, spelled
/// here because that constant is `pub(crate)` there.
///
/// ★ **This is the ONLY place this crate spells a severity word**, and it is checked rather
/// than trusted: `main` validates every word against the finding contract's own `one_of`
/// before a door opens ([`crate::queue::check_serious`]), so a browse release that renames a
/// severity stops this server at start, naming both lists, instead of serving an empty queue.
pub const DEFAULT_QUEUE_SERIOUS: &str = "critical,major";

/// Every key this server reads.
const KEYS: [&str; 88] = [
    CACHE_POLICY_KEY,
    crate::shadow::KEY,
    CACHE_ENTRIES_KEY,
    CACHE_BYTES_KEY,
    CACHE_PROTECTED_KEY,
    CACHE_PARTITION_KEY,
    crate::constraint::SAMPLE_KEY,
    crate::constraint::EVERY_KEY,
    crate::constraint::HOST_KEY,
    crate::constraint::DENY_KEY,
    crate::packs::DESCRIPTION_KEY,
    crate::packs::PACK_KEY,
    crate::packs::FIRINGS_KEY,
    "gonk.holder.alias",
    "gonk.store.max_scoped_copy_quads",
    MAX_OVERDUE_KEY,
    RESERVE_KEY,
    CALLER_SHARE_KEY,
    AGENT_LANE_KEY,
    TEXT_INDEX_KEY,
    "gonk.log.access",
    "gonk.onboard",
    "gonk.onboard.door",
    "gonk.layer",
    "gonk.layer.deny",
    "gonk.layers.view",
    "gonk.layers.local",
    crate::inquiry::KEY,
    crate::inquiry::LAYERS_KEY,
    crate::inquiry::EMBED_ENDPOINT_KEY,
    crate::inquiry::EMBED_MODEL_KEY,
    "gonk.feeds.door",
    "gonk.queue.serious",
    "gonk.bind",
    "gonk.port",
    "gonk.socket",
    "gonk.quic.bind",
    "gonk.http.ledger",
    "gonk.ledger.lifecycle",
    "gonk.http.anonymous_sparql_budget_ms",
    "gonk.http.session_idle_minutes",
    "gonk.http.session_max_hours",
    "gonk.http.sessions.max",
    "gonk.http.sessions.per_person",
    "gonk.http.public_origin",
    "gonk.http.public_bind",
    "gonk.browse.root",
    "gonk.browse.github",
    "gonk.repository",
    "gonk.repository.commit",
    "gonk.repository.blob",
    "gonk.repository.file",
    "gonk.mount",
    "gonk.mount.calls_per_hour",
    "gonk.explain.file.provider",
    "gonk.explain.file.max_tokens",
    "gonk.explain.dir.provider",
    "gonk.explain.dir.max_tokens",
    "gonk.explain.review.provider",
    "gonk.explain.review.max_tokens",
    "gonk.explain.pr.provider",
    "gonk.explain.pr.max_tokens",
    "gonk.explain.max_prompt_bytes",
    "gonk.backup.dir",
    "gonk.backup.every",
    "gonk.backup.keep",
    crate::backup::rehearse::KEY,
    "gonk.script.dir",
    "gonk.script.anonymous_runs_per_minute",
    crate::sensor::EVERY_KEY,
    crate::sensor::LEDGER_KEY,
    crate::lapse::EVERY_KEY,
    crate::lapse::LABEL_KEY,
    crate::decision::LABEL_KEY,
    "gonk.nl.ask",
    "gonk.review.space",
    "gonk.review.grant",
    "gonk.review.root",
    "gonk.review.arm",
    "gonk.review.judge",
    "gonk.review.judge_max_tokens",
    crate::toolbox::KEY,
    crate::face::KEY,
    crate::projects::KEY,
    crate::page_assets::STYLE_KEY,
    crate::page_assets::SCRIPT_KEY,
    crate::ui_retry::LIMIT_KEY,
    crate::ui_retry::BASE_KEY,
];

/// How to invoke the binary.
pub const USAGE: &str = "\
ikigai-gonk — a standalone ikigai work-ledger server

usage:
  ikigai-gonk [serve] [flags]      hold the durable store and serve the ledgers
  ikigai-gonk client add <name> [--ledger <ledger>=<read|audit|worker|write|delete|purge>]... [--worker <ledger>]...
                     [--browse-graph <read|write>] [--ledger-graph <ledger>]... [--script <name>=<read|run|publish>]...
                     [--alias <ledger>=<scheme>]... [--link-in <ledger>]... [--mirror-to <ledger>]...
                     [--browse <read|derive> [--root <root>]...] [--nl draft] [--scope <urn:cap:…>]...
                     [--cert <client.crt>] [--force] [--rotate] [--print]
                     [--port N] [--quic-bind IP:PORT] [--config PATH]
                                   trust a QUIC client: mint its identity (or import the
                                   certificate it generated with --cert) into a bundle, and
                                   with --ledger, --browse-graph, --browse or --script enroll its
                                   fingerprint under a grant. An existing client KEEPS its
                                   identity: --force replaces its grant, --rotate replaces its
                                   key pair (or, with --cert, its certificate) and unenrolls the
                                   old fingerprint. --port / --quic-bind name the server's, so
                                   the printed --connect line names the right port.
                                   --scope adds a scope no other flag names, in the same write,
                                   as passkey invite's does. --print prints the scopes the flags
                                   resolve to and, for an existing grant, what they would remove
                                   and add; it mints no bundle and writes nothing
  ikigai-gonk feeds join|leave [--config PATH] [--config-home DIR] [--data-home DIR]
                                   join the public feeds of gonk.feeds.door (https://ikigai-rs.dev
                                   by default) with a certificate of this server's own, in
                                   <data home>/feeds/identity, or delete that identity. A
                                   running server notices. The same as the buttons on /feed
  ikigai-gonk client list [--config PATH]
                                   every QUIC client: each bundle and each enrolled
                                   fingerprint, its grant, and whether a connection from it is
                                   admitted
  ikigai-gonk client remove <name> | --fingerprint <fp> [--config PATH]
                                   remove a client's bundle and its enrollment (or one enrolled
                                   fingerprint with no bundle). grants.json is left alone: a
                                   grant name may be shared. Effective at its next call;
                                   its certificate stays TLS-trusted until a restart
  ikigai-gonk client refresh [--write] [--config PATH]
                                   add to every grant in grants.json what its ledger roles mint
                                   NOW, after a library upgrade widened a role: per ledger, the
                                   roles are read back from the grant's own ledger tokens (purge,
                                   delete, write, worker, audit, read) and grants_for's tokens it
                                   lacks are added. Nothing is ever removed; hand-added scopes
                                   stay; a ledger whose tokens match no role is listed and left
                                   alone. A dry run unless --write, which backs grants.json up
                                   beside itself (grants.json.bak-<UTC stamp>-refresh) and
                                   writes it atomically. Effective at the next request (HTTP)
                                   or connection (QUIC), with no restart
  ikigai-gonk grant set <name> [--ledger <ledger>=<read|audit|worker|write|delete|purge>]... [--worker <ledger>]...
                     [--browse-graph <read|write>] [--ledger-graph <ledger>]... [--script <name>=<read|run|publish>]...
                     [--alias <ledger>=<scheme>]... [--link-in <ledger>]... [--mirror-to <ledger>]...
                     [--browse <read|derive> [--root <root>]...] [--nl draft] [--scope <urn:cap:…>]...
                     [--force] [--print] [--config PATH]
                                   write grant <name>'s scopes into grants.json and nothing
                                   else: no certificate, bundle, enrollment or invite link;
                                   clients.json is untouched. The flags resolve to scopes as
                                   client add's and passkey invite's do. A new grant is written
                                   without --force; an existing one is refused or replaced as
                                   below. The write backs grants.json up beside itself
                                   (grants.json.bak-<UTC stamp>-grant-set) and is atomic.
                                   --print prints the scopes and, for an existing grant, what
                                   it would remove and add, and writes nothing. Effective at
                                   the next request (HTTP) or connection (QUIC), with no restart
  ikigai-gonk passkey list [--config PATH]
                                   every enrolled passkey: its label, its person (IRI and
                                   label), grants, credential id and IRI, each grant's scopes as grants.json stores them,
                                   and each grant an invite added to it (or that was
                                   removed), with the invite's hash
  ikigai-gonk passkey grant add <label> | --credential <id> <grant> [--config PATH]
                                   add one grant grants.json defines to one passkey, leaving
                                   every other passkey and grants.json alone, and append a
                                   gonk:PasskeyGrantAdded line (by=owner) to gonk/passkeys.log.
                                   A grant it already holds is refused. Effective at its next
                                   request; its sessions stay signed in
  ikigai-gonk passkey grant remove <label> | --credential <id> <grant> [--config PATH]
                                   take one grant off one passkey, leaving its other grants,
                                   every other passkey and grants.json alone, and append a
                                   gonk:PasskeyGrantRemoved line to gonk/passkeys.log. Its
                                   last grant is refused (revoke the passkey instead).
                                   `passkey remove-grant <label> --grant <name>` is the same
  ikigai-gonk passkey revoke <label> | --credential <id> [--config PATH]
                                   remove one passkey from clients.json and append a
                                   gonk:PasskeyRevoked line to gonk/passkeys.log. A label two
                                   passkeys share is refused (name the --credential); a
                                   malformed clients.json is refused, never rewritten.
                                   grants.json is left alone. Effective at its next request;
                                   its live sessions are deleted, so neither enrolling it
                                   again nor restoring the file revives one. Revoking a
                                   person's last passkey also cancels that person's
                                   outstanding invites and says how many
  ikigai-gonk passkey logout --all <label> | --credential <id> [--config PATH]
                                   end every session of one passkey and leave it enrolled:
                                   appends a gonk:PasskeySessionsEnded line to
                                   gonk/passkeys.log, which the running server reads at its
                                   next signed-in request or sign-in
  ikigai-gonk passkey invite <name> [--ledger <ledger>=<read|audit|worker|write|delete|purge>]... [--worker <ledger>]...
                     [--browse-graph <read|write>] [--ledger-graph <ledger>]... [--script <name>=<read|run|publish>]...
                     [--alias <ledger>=<scheme>]... [--link-in <ledger>]... [--mirror-to <ledger>]...
                     [--browse <read|derive> [--root <root>]...] [--nl draft] [--scope <urn:cap:…>]...
                     [--minutes N] [--port N] [--config PATH] [--force]
                                   write grant <name> and print a one-time
                                   http://localhost:<port>/#invite=… link; the browser that
                                   opens it enrolls a passkey under that grant. Refused on a
                                   bind localhost cannot reach (127.0.0.2); warned on [::1].
                                   --scope adds a scope no other flag names (urn:cap:exec:read:git),
                                   in the same write; a repeat, or one a flag already grants, is
                                   stored once
  ikigai-gonk passkey invite --person <person IRI | label> [--minutes N] [--port N] [--config PATH]
                                   print a one-time link that enrolls a NEW passkey of an
                                   existing person (a second device), instead of a person of
                                   its own: it holds that person's grants from its first
                                   request, and its writes are that person's. No grant is
                                   written
  ikigai-gonk passkey invite --list [--config PATH]
                                   every outstanding invite: a short id, when it expires, and
                                   the person or grant it is for. Never the code, which is not
                                   stored
  ikigai-gonk passkey invite --cancel <id> [--config PATH]
                                   cancel the one outstanding invite with that id: its link is
                                   refused from then on; appends a gonk:PasskeyInviteCanceled
                                   line to gonk/passkeys.log
  ikigai-gonk passkey attach <label> | --credential <id> --person <person IRI | label> [--config PATH]
                                   make an enrolled passkey name another person: it then
                                   holds that person's grants and writes as that person.
                                   This is how two passkeys enrolled as two people become
                                   one. The person it named before is kept (the record still
                                   names it), and so is what that person holds (a claim
                                   taken as it stays its own); appends a gonk:PasskeyAttached
                                   line to gonk/passkeys.log

  Rewriting an EXISTING grant with different scopes is refused, naming every scope it would
  remove and add; --force writes it and prints the same list. --force writes the grant WHOLE
  from the flags, narrowing included, by design: a scope no flag names stays only if a --scope
  names it. A grant name is shared by every
  certificate and passkey enrolled under it, so the change reaches all of them.

  --browse is the repositories as a ROLE (each role holds the one before it):
    read     urn:cap:browse:read:*            files, trees, git state, annotations (every
                                              root; --root <root> names one, repeatable)
             urn:cap:store:read:graph:urn:iki:browse:graph:default
                                              the browse graph's quads, through
                                              urn:iki:store:graph-*
    derive   urn:cap:annotate                 mint annotations, publish findings
             urn:cap:net:<mount host>         EXPLAIN and REVIEW: spends the mounted peer's
                                              inference. The host is this server's own
                                              gonk.mount target's (127.0.0.1 for
                                              quic://127.0.0.1:4433, localhost for a
                                              socket); with no gonk.mount, derive is refused
  It reads config.toml (or --config) for the roots and the mount. Not covered: the PR
  layers' `gh` (urn:cap:exec:read:gh) and the browse graph's WRITE door (--browse-graph write)

  --ledger <ledger>=<authority>, repeatable; each authority holds the one before, except audit
  and worker:
    read     items, an item, next, the ledger list, and the session summaries (their own graph,
             urn:iki:ledger:graph:<ledger>:session)
    audit    read, plus READ the ledger's graveyard (urn:iki:ledger:graph:<ledger>:deleted, through
             urn:sparql:* graph=…): see what was deleted without writing, deleting or purging
             anything. Purge holds it too; with delete (two --ledger lines) it is delete that can
             see the graveyard and cannot purge
    worker   read, plus claim (take, renew, release), comment (a hand-back too) and recording
             its session's summary on that hand-back: NOT close or
             reopen, filing, labeling, linking, deferring or editing. For a remote worker whose
             dispatcher closes; `--worker <ledger>` is the same. A claim it takes is its own
             (the ledger records this client's principal), so another worker cannot release it
    write    every ledger write: file, comment, claim, close, reopen, label, link, defer, edit
    delete   write, plus Delete an item (into the ledger's graveyard)
    purge    delete, plus purge an item's content from the ledger, graveyard and session graphs

  --script names ONE script (urn:script:<name>) or a NAMESPACE of them (<namespace>-*: every
  name beginning <namespace>-, e.g. team-* covers team-report, not teammate), repeatable; each
  authority holds the one before:
    read     urn:cap:script:read:<name>       its source and head record, without running it
    run      urn:cap:script:run:<name>        run it; what it reads is the caller's own --ledger
                                              grant, held to the scripts' ceiling
    publish  urn:cap:script:write:<name>      publish, replace or draft it, and retire it. On a
             urn:cap:script:delete:<name>     certificate it saves DRAFTS only: the QUIC door
                                              refuses a machine's publish and retire
    `public=run` runs and reads every script its publisher marked public (anonymous HTTP has it)

  --nl draft   urn:cap:net:<mount host>       draft a query from a sentence with urn:nl:sparql:
                                              spends the mounted peer's inference (the same host
                                              grant --browse derive carries; it also reaches
                                              urn:llm:* directly). A draft reads only what the
                                              --ledger / --browse-graph grant reads, and is saved
                                              only under a --script publish name or namespace
                                              (nl-sparql-*=publish covers its default names);
                                              with no gonk.mount, refused
  ikigai-gonk layer take <offer IRI> [--socket PATH] [--config PATH]
                                   take ONE offer from a task layer this server binds in the
                                   take role (`gonk.layer`), through the running gonk, and file
                                   it into that binding's ledger, keyed: run twice, files once
  ikigai-gonk browse add <name>=<path> | remove <name> | list [--socket PATH] [--config PATH]
                                   mount or unmount a browse root on the RUNNING gonk, with no
                                   restart: add writes its gonk.browse.root line to config.toml
                                   (a backup beside it), remove comments its lines out; both are
                                   idempotent. Over the owner-only socket; with no gonk running,
                                   add and remove only write the file. list prints the roots in
                                   force and each refused line with its reason
  ikigai-gonk review request <repo> <path> [--config PATH]
                                   drop ONE review request into the queue `gonk.review.space`
                                   names. Writes one file and exits: no store, no door, no
                                   network — so a git hook can call it per changed file and a
                                   commit never waits. Identical requests collapse to one
                                   tuple (the drop is content-addressed)
  ikigai-gonk onboard init | invite <name> --kind <k[,k]> [--out DIR] | pending | check <entry>
                    | approve <entry> | revoke <fingerprint|name> | apply | status
                                   the onboarding controller (`gonk.onboard`, ledger #2009):
                                   every subcommand but init talks to the RUNNING gonk over its
                                   owner-only socket; approve signs under the controller key.
                                   init (once, and safe to rerun) mints the key, writes the
                                   kinds file and the missing gonk.onboard lines, and prints
                                   the layer host's [onboard] table (`onboard` for its flags)
  ikigai-gonk roborev file --ledger <ledger> --root <browse root>
                     --findings <markdown|-> [--job N] [--sha SHA] [--agent NAME]
                     [--repo-path PATH] [--min-severity critical|high|medium|low] [--dry-run]
                     [--quic HOST:PORT --cert-dir DIR | --socket PATH | --config PATH]
                                   file each finding of ONE roborev review as a ledger item in a
                                   RUNNING gonk — what a roborev `[[hooks]]` entry on
                                   `review.completed` runs (README, \"Filing roborev findings\").
                                   --quic files at the QUIC door as the client whose
                                   certificate directory is --cert-dir (`client add <name>
                                   --ledger <ledger>=write` wrote it), authored by that client;
                                   without it, over the owner-only socket. --quic wins when both
                                   are configured.
                                   Each finding is ONE keyed append, so a finding already filed
                                   (or filed by a concurrent hook) is not filed again; low ones
                                   are skipped unless --min-severity low
  ikigai-gonk checkout [<name>=]<git-url>... [--dir DIR] [--write-config] [--config PATH]
                     [--config-home DIR] [--data-home DIR]
                                   clone each repository into ~/.ikigai/checkouts/<name> (or
                                   --dir, or <--data-home>/checkouts), or fetch and FAST-FORWARD the clone already there;
                                   a checkout with local changes, on another branch, or
                                   diverged is refused and left alone. Prints each
                                   `gonk.browse.root` line; --write-config appends the missing
                                   ones to config.toml (a backup beside it). No store, no door.
                                   A running gonk mounts a written root with no restart
  ikigai-gonk checkout --all [--dir DIR] [--config PATH] [--config-home DIR] [--data-home DIR]
                                   fetch and fast-forward EVERY checkout already under the
                                   managed directory, each from its own `origin`, with the same
                                   refusals; then say which checkouts no gonk.browse.root uses
                                   and which roots there have no checkout. Clones nothing,
                                   writes no config: the command a timer runs
  ikigai-gonk kata import <export.jsonl> [--ledger default] [--project NAME] [--dry-run]
                     [--quic HOST:PORT --cert-dir DIR | --socket PATH | --config PATH]
                                   file a `kata export` file's issues as ledger items in a
                                   RUNNING gonk: labels, priority, comments, closes, then links.
                                   --quic files at the QUIC door as the enrolled client in
                                   --cert-dir, authored by that client; without it, over the
                                   owner-only socket. --quic wins when both are configured.
                                   Lossy (kata's ids and times survive as text) and idempotent:
                                   each item is filed `key=urn:kata:issue:<uid>` (one atomic
                                   append), and a re-run adds only what is missing. --dry-run
                                   reads the ledger and writes nothing (README, \"Importing
                                   from kata\")
  ikigai-gonk findings file <root> [--ledger default] [--severity serious|all] [--reproduced]
                     [--dry-run] [--socket PATH] [--config PATH]
                                   file each PUBLISHED review finding of one browse root as a
                                   ledger item, over a RUNNING gonk's owner-only socket. Never a
                                   pending one; by default only the gonk.queue.serious set (and
                                   unrated ones), --severity all for every published one,
                                   --reproduced for those marked reproduced. Each is ONE keyed
                                   append (key urn:iki:finding:<id>), so a re-run files nothing
                                   new; --dry-run reads and files nothing (README, \"Filing
                                   gonk's own findings\")
  ikigai-gonk ledger enroll <client name or principal IRI> (--acts-for <iri> | --importer) [--socket PATH] [--config PATH]
                                   as the owner, over the socket: let a principal claim an
                                   author. --acts-for makes it that principal's delegate (a
                                   worker machine's author on a hand-back); --importer lets it
                                   name any foreign actor and claim authored dates. It needs a
                                   writing --ledger grant, which reads the participants graph.
                                   `ledger unenroll` takes the same arguments
  ikigai-gonk ledger backfill-keys [--ledger default] [--socket PATH] [--config PATH] [--dry-run]
  ikigai-gonk ledger canonical-file-iris [--ledger default] [--socket PATH] [--config PATH] [--apply]
                                   give the items roborev and kata filed BEFORE keyed appends,
                                   and published findings filed by hand without a key,
                                   their `ledger:key` (from their bridge `about` IRI), and list
                                   the duplicates the old race made, over a RUNNING gonk's
                                   owner-only socket. Idempotent; --dry-run writes nothing
                                   (README, \"Upgrading the bridges: backfill the keys\")
  ikigai-gonk grants <ledger> [read|audit|worker|write|delete|purge]
                                   print the capability tokens for one ledger (JSON)
  ikigai-gonk grants --browse-graph [read|write]
                                   print the tokens for the BROWSE graph — SPARQL access to
                                   annotations, archived explanations and review findings as
                                   quads, through urn:iki:store:graph-*. Not the browse
                                   endpoints: no file contents, no gh, and no deriving
  ikigai-gonk grants --ledger-graph <ledger>
                                   print the tokens for one ledger's graph as a STORE grant:
                                   raw SPARQL UPDATE of its triples through
                                   urn:iki:store:graph-update at a network door. A --ledger
                                   grant cannot: it writes through the ledger's endpoints only
                                   (README, \"Raw store writes\"). Not the graveyard
  ikigai-gonk grants --browse <read|derive> [--root <root>]... [--config PATH]
                                   print the tokens a --browse role mints on THIS server
                                   (its roots, its mount's host) — what `client add` and
                                   `passkey invite` would write, before they write it

serve flags (each overrides its config key wholesale):
  --bind IP:PORT        the HTTP door (config `gonk.bind`); loopback only — default 127.0.0.1:1062
  --port N              shorthand for --bind 127.0.0.1:N (config `gonk.port`)
  --socket PATH         the owner-only socket (config `gonk.socket`); default ~/.ikigai/gonk.sock
  --quic-bind IP:PORT   the QUIC door (config `gonk.quic.bind`); default 0.0.0.0 on the HTTP
                        door's port (UDP) — 1062, or whatever --port / gonk.port says.
                        Unset, the door opens once a client certificate is enrolled; set,
                        it must open, and gonk refuses to start when no client can be admitted
  --no-quic             do not open the QUIC door this run
  --http-ledger NAME    a ledger the HTTP door's anonymous caller may read (repeatable; config
                        `gonk.http.ledger`); default `default`
  --browse-root N=PATH  serve urn:repo:N:* over PATH (repeatable; config `gonk.browse.root`).
                        Unset, the browse family and ikigai-repo's git/gh facades are not
                        bound at all; the socket door's root capability reaches both
  --mount SPEC          `prefer <prefix>=<target> [cert-dir]` (repeatable; config
                        `gonk.mount`) — a peer serving any prefix but gonk's own. The one
                        for urn:llm: binds the explain and review families over the browse
                        roots. Unset, they
                        are not bound at all: an action no kernel can satisfy is an
                        over-offer. Deriving one requires a net grant naming this
                        mount's host, which only `--browse derive` mints — see `grants`
  --no-backup           take no SCHEDULED backup this run (config `gonk.backup.every =
                        \"off\"`). urn:iki:gonk:backup and urn:iki:gonk:restore stay bound:
                        this server is the only thing that can export the dataset
  --config PATH         read this file instead of <config home>/config.toml
  --config-home DIR     the config home (config.toml, store.toml, gonk/) instead of
                        $XDG_CONFIG_HOME/ikigai or ~/.config/ikigai. Also taken by
                        all commands that read server configuration; `grants` accepts them too
                        (ledger and graph tokens are independent of the homes)
  --data-home DIR       the data home (the socket, the store, backups, the review queue)
                        instead of ~/.ikigai; same commands
  --store DIR           the dataset's directory, outright (default: store.toml's, else
                        <data home>/store)

files (in the config home, ~/.config/ikigai unless XDG_CONFIG_HOME or --config-home says
otherwise):
  config.toml               the gonk.* keys above, and a [secret] section naming where
                            gonk keeps its secrets (ikigai-secret's stores and routes)
  store.toml, gonk.store.toml   where the dataset lives (default ~/.ikigai/store)
  gonk/clients.json         identity -> grant name: certificates under `clients` (the QUIC door
                            opens when one is enrolled), passkeys under `passkeys` (HTTP only)
  gonk/grants.json          grant name -> capability scopes
  gonk/quic/                server identity (generated on first use) and clients/<name>/ bundles
";

/// A parsed command line.
#[derive(Debug)]
pub enum Command {
    /// Serve, with these flags.
    Serve(Flags),
    /// Trust a QUIC client, and optionally enroll it.
    ClientAdd {
        /// The bundle's name.
        name: String,
        /// A certificate the client generated itself, to import instead of minting.
        cert: Option<PathBuf>,
        /// Ledgers and authorities to enroll the client under.
        ledgers: Vec<(String, Authority)>,
        /// `--browse-graph`: also grant the browse graph's store tokens at this authority.
        browse_graph: Option<Authority>,
        /// `--ledger-graph`: also grant RAW writes to each named ledger's graph
        /// ([`crate::grants::ledger_graph_grants`], ledger #878).
        ledger_graphs: Vec<String>,
        /// `--alias`, `--link-in` and `--mirror-to`: grants that reach past one ledger
        /// ([`crate::grants::Across`], ledger #2836).
        across: Vec<crate::grants::Across>,
        /// `--browse <read|derive>` and its `--root`s: the browse family, as a role.
        browse: Option<BrowseGrant>,
        /// `--script <name>=<read|run|publish>`: scripts, each by name (ledger #939).
        scripts: Vec<(String, ScriptAuthority)>,
        /// `--nl draft`: draft queries with `urn:nl:sparql` (ledger #1138).
        nl_draft: bool,
        /// `--scope <urn>`: scopes no other flag names, written into the same grant in the
        /// same write ([`scope_spec`], ledger #3652, the invite's contract from #3401).
        /// Repeats are kept once.
        scopes: Vec<String>,
        /// `--print`: print the scopes the flags resolve to and, for an existing grant, what
        /// they would remove and add; mint no bundle and write nothing (ledger #3652).
        print: bool,
        /// Replace an existing GRANT (or an enrollment under another grant). Never the key
        /// pair: that is `rotate`.
        force: bool,
        /// `--rotate`: mint (or import) a NEW identity for an existing client and take the
        /// old fingerprint out of `clients.json`.
        rotate: bool,
        /// `--config`, `--port` and `--quic-bind`: the config is read for a `--browse` role's
        /// roots and mount, and for the QUIC port the printed `--connect` line names.
        flags: Flags,
    },
    /// List the QUIC clients this server knows of: bundles and enrolled fingerprints.
    ClientList {
        /// Where the config home is read from (`--config` is accepted for symmetry).
        flags: Flags,
    },
    /// Remove a QUIC client: its bundle and its enrollment, or one enrolled fingerprint.
    ClientRemove {
        /// The bundle name, or — with `--fingerprint` — the fingerprint.
        key: String,
        /// Whether `key` is a bundle name (`true`) or a fingerprint.
        by_name: bool,
        /// `--config`.
        flags: Flags,
    },
    /// Add to every stored grant what its ledger roles mint now, never removing anything
    /// ([`crate::refresh`], ledger #3776). A dry run unless `write`.
    ClientRefresh {
        /// `--write`: back `grants.json` up and write the additions.
        write: bool,
        /// `--config`.
        flags: Flags,
    },
    /// Add, remove or list browse roots on a RUNNING gonk, with no restart (ledger #2154).
    Browse {
        /// What to do.
        op: BrowseOp,
        /// Where to read the config from, and `--socket`.
        flags: Flags,
    },
    /// Take one offer from a bound task layer into its ledger (ledger #1190).
    LayerTake {
        /// The offer's IRI, `urn:layer:{layer}:…`.
        offer: String,
        /// Where to read the config from, and `--socket`.
        flags: Flags,
    },
    /// Drop one review request into the configured queue.
    ReviewRequest {
        /// The `gonk.browse.root` name.
        repo: String,
        /// The file's path within that root.
        path: String,
        /// Where to read the config from.
        flags: Flags,
    },
    /// Every enrolled passkey: label, grant, credential id and IRI (ledger #313).
    PasskeyList {
        /// Where the config home is read from.
        flags: Flags,
    },
    /// Remove one enrolled passkey and record it (ledger #313).
    PasskeyRevoke {
        /// The label, or — with `--credential` — the credential id.
        key: String,
        /// Whether `key` is a label (`true`) or a credential id.
        by_label: bool,
        /// `--config`.
        flags: Flags,
    },
    /// Take one grant off one enrolled passkey and record it (ledger #3388).
    PasskeyRemoveGrant {
        /// The label, or — with `--credential` — the credential id.
        key: String,
        /// Whether `key` is a label (`true`) or a credential id.
        by_label: bool,
        /// `--grant`: the grant name to take off.
        grant: String,
        /// `--config`.
        flags: Flags,
    },
    /// Add one grant to one enrolled passkey and record it (ledger #3400).
    PasskeyAddGrant {
        /// The label, or — with `--credential` — the credential id.
        key: String,
        /// Whether `key` is a label (`true`) or a credential id.
        by_label: bool,
        /// The grant name to add, as `grants.json` defines it.
        grant: String,
        /// `--config`.
        flags: Flags,
    },
    /// End every session of one enrolled passkey and record it (ledger #1824).
    PasskeyLogoutAll {
        /// The label, or — with `--credential` — the credential id.
        key: String,
        /// Whether `key` is a label (`true`) or a credential id.
        by_label: bool,
        /// `--config`.
        flags: Flags,
    },
    /// Invite a browser to enroll a new passkey of an existing person (ledger #4305).
    PasskeyInvitePerson {
        /// `--person`: the person's IRI, or its label.
        person: String,
        /// How long the invite is valid.
        minutes: u64,
        /// `--config` / `--port`, so the printed URL names the port the server serves on.
        flags: Flags,
    },
    /// Every outstanding passkey invite: a short id, when it expires, and whom it is for.
    PasskeyInviteList {
        /// Where the config home is read from.
        flags: Flags,
    },
    /// Cancel one outstanding passkey invite and record it.
    PasskeyInviteCancel {
        /// The id `passkey invite --list` prints.
        id: String,
        /// `--config`.
        flags: Flags,
    },
    /// Make one enrolled passkey name another person, and record it (ledger #4305).
    PasskeyAttach {
        /// The label, or — with `--credential` — the credential id.
        key: String,
        /// Whether `key` is a label (`true`) or a credential id.
        by_label: bool,
        /// `--person`: the person's IRI, or its label.
        person: String,
        /// `--config`.
        flags: Flags,
    },
    /// Invite a browser to enroll a passkey under a grant.
    PasskeyInvite {
        /// The grant name (and the default label).
        name: String,
        /// Ledgers and authorities the grant holds.
        ledgers: Vec<(String, Authority)>,
        /// `--browse-graph`: also grant the browse graph's store tokens at this authority.
        browse_graph: Option<Authority>,
        /// `--ledger-graph`: also grant RAW writes to each named ledger's graph
        /// ([`crate::grants::ledger_graph_grants`], ledger #878).
        ledger_graphs: Vec<String>,
        /// `--alias`, `--link-in` and `--mirror-to`: grants that reach past one ledger
        /// ([`crate::grants::Across`], ledger #2836).
        across: Vec<crate::grants::Across>,
        /// `--browse <read|derive>` and its `--root`s: the browse family, as a role.
        browse: Option<BrowseGrant>,
        /// `--script <name>=<read|run|publish>`: scripts, each by name (ledger #939).
        scripts: Vec<(String, ScriptAuthority)>,
        /// `--nl draft`: draft queries with `urn:nl:sparql` (ledger #1138).
        nl_draft: bool,
        /// `--scope <urn>`: scopes no other flag names, written into the same grant in the
        /// same write ([`scope_spec`], ledger #3401). Repeats are kept once.
        scopes: Vec<String>,
        /// Replace an existing grant of that name with different scopes.
        force: bool,
        /// How long the invite is valid.
        minutes: u64,
        /// `--config` / `--port`, so the printed URL names the port the server serves on.
        flags: Flags,
    },
    /// Write one grant's scopes into `grants.json` and nothing else: no certificate, bundle,
    /// enrollment or invite (`grant set`, ledger #3852).
    GrantSet {
        /// The grant name, a key of `grants.json`.
        name: String,
        /// Ledgers and authorities the grant holds.
        ledgers: Vec<(String, Authority)>,
        /// `--browse-graph`: the browse graph's store tokens at this authority.
        browse_graph: Option<Authority>,
        /// `--ledger-graph`: RAW writes to each named ledger's graph.
        ledger_graphs: Vec<String>,
        /// `--alias`, `--link-in` and `--mirror-to`.
        across: Vec<crate::grants::Across>,
        /// `--browse <read|derive>` and its `--root`s.
        browse: Option<BrowseGrant>,
        /// `--script <name>=<read|run|publish>`.
        scripts: Vec<(String, ScriptAuthority)>,
        /// `--nl draft`.
        nl_draft: bool,
        /// `--scope <urn>` ([`scope_spec`]). Repeats are kept once.
        scopes: Vec<String>,
        /// `--print`: print the resolved scopes and, for an existing grant, what would be
        /// removed and added; write nothing.
        print: bool,
        /// Replace an existing grant with different scopes, whole.
        force: bool,
        /// `--config`.
        flags: Flags,
    },
    /// Print the tokens for one ledger, or for the browse graph.
    Grants {
        /// The ledger — `None` for `--browse-graph`, whose subject is not a ledger.
        ledger: Option<String>,
        /// The authority.
        authority: Authority,
    },
    /// Print the tokens of one ledger's graph as a STORE grant (`grants --ledger-graph …`).
    GrantsLedgerGraph {
        /// The ledger whose graph the raw grant names.
        ledger: String,
    },
    /// Print the tokens a browse ROLE mints on this server (`grants --browse …`).
    GrantsBrowse {
        /// The role and its roots.
        browse: BrowseGrant,
        /// `--config`: where this server's roots and mount are read from.
        flags: Flags,
    },
    /// File one roborev review's findings into a ledger over the owner-only socket.
    RoborevFile(crate::roborev::FileArgs),
    /// The onboarding controller's commands (ledger #2009, [`crate::onboard`]).
    Feeds {
        /// `join` or `leave`.
        op: FeedsOp,
        flags: Flags,
    },
    Onboard(crate::onboard::Args),
    /// Clone or fast-forward the repositories gonk browses, and print their root lines.
    Checkout(crate::checkout::Args),
    /// Import a `kata export` file into a ledger over the owner-only socket.
    KataImport(crate::kata::ImportArgs),
    /// Give the items the bridges filed before keys existed their key, over the socket.
    BackfillKeys(crate::keys::BackfillArgs),
    /// Rewrite findings' old-form file IRIs to the canonical form, over the socket (ledger
    /// #3657). A dry run unless `--apply`.
    CanonicalFileIris(crate::file_iris::Args),
    /// `ledger enroll` / `ledger unenroll`: write the participants graph over the socket
    /// ([`crate::participants`], ledger #2836).
    Enroll(crate::participants::EnrollArgs),
    /// File a browse root's PUBLISHED review findings as ledger items, over the socket.
    FindingsFile(crate::findings::FileArgs),
    /// Print the usage.
    Help,
}

/// `--browse <read|derive>` with its `--root`s, as given on a minting command line.
///
/// ★ A ROLE, in the house style `--browse-graph` set: the operator names what the identity
/// may DO, and [`crate::grants::browse_role_for`] turns that into tokens against this
/// server's own roots and mount. No roots means every root (`urn:cap:browse:read:*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowseGrant {
    /// What the identity may do.
    pub role: BrowseRole,
    /// The roots it may do it over; empty is every root.
    pub roots: Vec<String>,
}

/// Collect `--browse` and `--root` into one value, refusing a `--root` with no role: it
/// narrows a grant, and on its own there is nothing for it to narrow.
fn browse_grant(
    role: Option<BrowseRole>,
    roots: Vec<String>,
) -> Result<Option<BrowseGrant>, String> {
    match role {
        Some(role) => Ok(Some(BrowseGrant { role, roots })),
        None if roots.is_empty() => Ok(None),
        None => Err(
            "--root narrows a --browse role to named roots; give `--browse read` or \
             `--browse derive` with it"
                .to_string(),
        ),
    }
}

/// The serve flags, unmerged.
#[derive(Debug, Default)]
pub struct Flags {
    /// `--bind`.
    pub bind: Option<String>,
    /// `--port`.
    pub port: Option<u16>,
    /// `--config`.
    pub config: Option<PathBuf>,
    /// `--socket`.
    pub socket: Option<String>,
    /// `--quic-bind`.
    pub quic_bind: Option<String>,
    /// `--no-quic`.
    pub no_quic: bool,
    /// `--http-ledger`, in order.
    pub http_ledgers: Vec<String>,
    /// `--browse-root`, in order, unparsed (`name=path`).
    pub browse_roots: Vec<String>,
    /// `--mount`, in order, unparsed.
    pub mounts: Vec<String>,
    /// `--no-backup`: take no SCHEDULED backup this run. The backup family stays bound —
    /// see [`BackupPolicy::every`].
    pub no_backup: bool,
    /// `--config-home`: the config home (`gonk/`, `config.toml`, `store.toml`) instead of
    /// `$XDG_CONFIG_HOME/ikigai` or `~/.config/ikigai` — see [`Homes::resolve`].
    pub config_home: Option<PathBuf>,
    /// `--data-home`: the data home (the socket, the store, backups, the review queue)
    /// instead of `~/.ikigai`.
    pub data_home: Option<PathBuf>,
    /// `--store`: the dataset's directory, outright, instead of what `store.toml` says.
    pub store: Option<PathBuf>,
}

/// Everything `serve` needs, merged and validated.
#[derive(Debug)]
pub struct Settings {
    /// The validated hub cache policy, or no override of core's default.
    pub cache_policy: Option<HubCachePolicy>,
    /// Optional override of the store's scoped-update copy bound, in quads.
    /// Applied before store spaces are composed; absent preserves the store default.
    pub max_scoped_copy_quads: Option<usize>,
    /// The store's own budget with any configured evaluation slot overrides.
    pub store_time_budget: TimeBudget,
    /// Whether the store keeps a word index of every ledger's own graph (titles and bodies),
    /// which `items sort=relevance` needs (`gonk.store.text_index`, on unless a line says
    /// `false`) — see [`crate::text_index`].
    pub text_index: bool,
    /// Whether the hub runs core's consulted-prefix shadow (`gonk.kernel.prefix_shadow`, off
    /// unless a line says `true`, ledger #4986) — see [`crate::shadow`].
    pub prefix_shadow: bool,
    /// The HTTP door's address. Always loopback — see [`refuse_non_loopback`].
    pub http: SocketAddr,
    /// The public listener behind a TLS proxy (`gonk.http.public_origin` and
    /// `gonk.http.public_bind`, ledger #4367), or `None` — and then the server behaves exactly
    /// as it did before the keys existed.
    pub public_http: Option<PublicHttp>,
    /// The socket path.
    pub socket: PathBuf,
    /// The QUIC door's address, and whether anyone asked for it. Whether it actually opens
    /// is [`crate::quic::open_door`]'s decision.
    pub quic: QuicBind,
    /// The ledgers the HTTP door's anonymous loopback caller may read (ledger #1687: and not
    /// write; a signed-in passkey writes what its own grant names).
    pub http_ledgers: Vec<String>,
    /// Validated lifecycle vocabulary and assignments, fixed for this server run.
    pub lifecycles: ikigai_ledger::lifecycle::Lifecycles,
    /// The SPARQL time budget, in milliseconds, of an ANONYMOUS HTTP caller's evaluations
    /// (`gonk.http.anonymous_sparql_budget_ms`, default
    /// [`crate::budget::DEFAULT_ANONYMOUS_SPARQL_BUDGET_MS`], at most the store's 5 s base):
    /// see [`crate::budget`].
    pub anonymous_sparql_budget_ms: u64,
    /// How long a passkey session lasts with no request carrying it, in seconds
    /// (`gonk.http.session_idle_minutes`, default [`crate::identity::DEFAULT_IDLE_SECONDS`]):
    /// see [`session_idle_seconds`].
    pub session_idle_seconds: u64,
    /// How long a passkey session lasts after its sign-in at most, in seconds
    /// (`gonk.http.session_max_hours`, default [`crate::identity::SESSION_SECONDS`]): see
    /// [`session_max_seconds`]. A session's write lapses 12 h after its sign-in whatever this is.
    pub session_max_seconds: u64,
    /// The most passkey sessions held at once (`gonk.http.sessions.max`, default
    /// [`crate::identity::DEFAULT_MAX_SESSIONS`]): see [`session_limits`].
    pub sessions_max: usize,
    /// The most passkey sessions one person holds at once (`gonk.http.sessions.per_person`,
    /// default [`crate::identity::DEFAULT_SESSIONS_PER_PERSON`]): see [`session_limits`].
    pub sessions_per_person: usize,
    /// The browsable roots, `(name, directory)`, `~/`-expanded and validated. Empty means
    /// the browse family is not composed at all.
    pub browse_roots: Vec<(String, PathBuf)>,
    /// `(root, repository)` for each `gonk.browse.github` line: the GitHub repository a
    /// root's "On GitHub" links name in place of its origin's ([`crate::github`]), normalized
    /// to `https://github.com/{owner}/{repo}`.
    pub browse_github: Vec<(String, String)>,
    /// Local clone map and commit/blob URL templates (#3198).
    pub repositories: Vec<crate::git_object::Repository>,
    /// The mounted peers, longest prefix first. With none for `urn:llm:`, `urn:llm:*` resolves
    /// nowhere, and the explanation families are therefore not bound — see
    /// [`Settings::explains`].
    pub mounts: Vec<Mount>,
    /// The ledgers bound to task layers, one per `gonk.layer` line ([`crate::layer`]).
    pub layers: Vec<crate::layer::Binding>,
    /// The Layers page's door and identity (`gonk.layers.view`, [`crate::layers_view`]), or
    /// `None`: the page says it is not configured.
    pub layers_view: Option<crate::layers_view::ViewConfig>,
    /// The owner whose inquiry layers client this server mounts (`gonk.inquiry.owner`,
    /// [`crate::inquiry`]), through the Layers page's door and identity, or `None`: the client's
    /// pages say it is not configured.
    pub inquiry: Option<String>,
    /// The owner's five layers when a `gonk.inquiry.layers` line names them explicitly
    /// ([`crate::inquiry::parse_layers`], ledger #3980), or `None`: the client names them
    /// after the owner ([`ikigai_inquiry::Layers::for_owner`]).
    pub inquiry_layers: Option<ikigai_inquiry::Layers>,
    /// The optional local Ollama endpoint and model for the inquiry examples channel.
    pub inquiry_embedding: Option<crate::inquiry::EmbedConfig>,
    /// The host whose public feeds this server may join (`gonk.feeds.door`, ledger #3291).
    pub feeds_door: String,
    /// The per-kind providers and spend ceilings the explanation families derive under.
    pub explain: ExplainTiers,
    /// Where backups land, how many are kept, and how often one is taken.
    pub backup: BackupPolicy,
    /// The git-event review queue, or `None` when no `gonk.review.space` line exists.
    ///
    /// ⚠ Configuring it binds the QUEUE; it does not arm anything. See [`crate::trigger`].
    pub review: Option<crate::trigger::Trigger>,
    /// Which severities the Queue page asks a human about (`gonk.queue.serious`).
    pub queue: QueuePolicy,
    /// Which name each holder counts under on the Dashboard's Agents tab (`gonk.holder.alias`).
    pub holder_aliases: crate::holders::HolderAliases,
    /// Whether every door writes one `log:Access` entry per request into the log segment
    /// (`gonk.log.access`, on unless a line says `false`) — see [`crate::access`].
    pub access_log: bool,
    /// Where the scripts live (`gonk.script.dir`, default [`crate::script::DIR_NAME`] under the
    /// data home): one directory of plain files, this server's alone — see [`crate::script`].
    pub script_dir: PathBuf,
    /// How many runs a minute ANONYMOUS callers get, all of them together
    /// (`gonk.script.anonymous_runs_per_minute`, default
    /// [`crate::budget::DEFAULT_ANONYMOUS_RUNS_PER_MINUTE`]; `0` for none): a script's run, an
    /// ad hoc plan and a draft's dry run count alike — see [`crate::budget::AnonymousRuns`].
    pub anonymous_runs_per_minute: u32,
    /// How often the query sensors run (`gonk.sensor.every`, default
    /// [`crate::sensor::DEFAULT_EVERY`]), or `None` for `off` — see [`crate::sensor`].
    pub sensor_every: Option<Duration>,
    /// The ledger a sensor's firing files an item into (`gonk.sensor.ledger`), or `None` to
    /// record the firing only.
    pub sensor_ledger: Option<String>,
    /// Named work-item schedules fixed at startup (see [`crate::schedule`]).
    pub schedules: Vec<crate::schedule::Schedule>,
    /// How often the lapse sweep records every ledger's lapsed leases
    /// (`gonk.ledger.lapse.every`), or `None` when the line is absent: off, as before ledger
    /// #3790 — see [`crate::lapse`].
    pub lapse_every: Option<Duration>,
    /// The constraint sampler (`gonk.constraint.sample = true`, ledger #4094), or `None`: off,
    /// the default — see [`crate::constraint`].
    pub constraint: Option<crate::constraint::Settings>,
    /// Each ledger's lapse label (`gonk.ledger.lapse.label = "ledger label"`, ledger #3717):
    /// the label the lapse Sink adds to an item whose lapse it records. Empty by default: off.
    pub lapse_labels: std::collections::BTreeMap<String, String>,
    /// The label the decision page lists as needing a person (`gonk.decision.label`, default
    /// `needs-person`, ledger #5268) — see [`crate::decision`].
    pub decision: crate::decision::Settings,
    /// The model door `urn:nl:sparql` drafts through (`gonk.nl.ask`, default
    /// [`crate::nl::DEFAULT_ASK`]) — a provider under `urn:llm:`, like every one here.
    pub nl_ask: String,
    /// How many calls an hour reach the mounted model, every caller and every family together
    /// (`gonk.mount.calls_per_hour`, default [`crate::budget::DEFAULT_MODEL_CALLS_PER_HOUR`];
    /// `0` for none) — see [`crate::budget::model_calls`].
    pub model_calls_per_hour: u32,
    /// The RDF Toolbox's build directory (`gonk.toolbox.dist`, [`crate::toolbox`]), or `None`:
    /// no `/toolbox`, and nothing else changes.
    pub toolbox: Option<crate::toolbox::Toolbox>,
    /// A deployment's own pages (`gonk.face`, [`crate::face`], ledger #3199), one per line;
    /// empty for none: no `/face/name/…`, and nothing else changes.
    pub faces: Vec<crate::face::Face>,
    /// A deployment's own stylesheets and scripts on gonk's pages (`gonk.page.style`,
    /// `gonk.page.script`, [`crate::page_assets`], ledger #3379); empty for none.
    pub page_assets: crate::page_assets::PageAssets,
    /// Named sets of ledgers (`gonk.project`), expanded by each listing request.
    pub projects: crate::projects::Projects,
    /// The onboarding controller's door and files (`gonk.onboard`, [`crate::onboard`]), or
    /// `None`: no `urn:iki:onboard:*`, and nothing else changes.
    pub onboard: Option<crate::onboard::Config>,
    /// Harness packs, the root descriptions their shapes are checked against, and the firings
    /// they keep outside any tree (`gonk.browse.description`, `gonk.harness.pack`,
    /// `gonk.harness.firings`, [`crate::packs`], ledger #3786). The default binds none.
    pub harness: crate::packs::Config,
    /// How long a page keeps trying through a restart or a short outage (`gonk.ui.retry.limit`,
    /// `gonk.ui.retry.base`, [`crate::ui_retry`], ledger #3811): its own pages and the faces it
    /// frames, the same.
    pub ui_retry: crate::ui_retry::Settings,
}

/// What the Queue page asks a human about, from `gonk.queue.serious` — the SERIOUS set.
///
/// Ledger [#496](http://localhost:1060/l/default/item/496). Brian, 2026-09-21: *"the preference
/// is to highlight issues that need addressing, so narrowing the squishy stuff is the
/// priority"* — and, the same day, on praise: *"positive signal is still signal and tells us
/// something about the code."* Both hold, about different places. **Minting** keeps every
/// severity; **triage** asks a human only about these. Everything else is still minted,
/// stored, anchored, counted in the badge and listed under `severity=all` — it just does not
/// ask for a decision.
///
/// ⚠ The words are parsed here and VALIDATED in `main`, against the finding contract's own
/// `severity` `one_of` ([`crate::queue::check_serious`]): a word the contract does not declare
/// is a refusal at start, named, never a silent empty queue. This type does not hold the
/// contract, so it cannot check; it only refuses the shapes that are wrong on their face.
///
/// ★ **An unrated finding is never hidden.** The gate is on a word, and a row with no word has
/// not been classed as a suggestion by anyone — the model proposed nothing. Hiding it would be
/// a finding nobody is ever asked about, which is the worse failure. See [`QueuePolicy::queues`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuePolicy {
    /// The serious severities, in the order the line spelled them.
    pub serious: Vec<String>,
    /// Whether a `gonk.queue.serious` line was written, or the default is in effect. `main`
    /// uses it the way `gonk.review.arm` is used: a line that names a policy for a queue this
    /// server does not serve is a refusal, not a no-op.
    pub configured: bool,
}

impl Default for QueuePolicy {
    fn default() -> QueuePolicy {
        QueuePolicy {
            serious: split_words(DEFAULT_QUEUE_SERIOUS),
            configured: false,
        }
    }
}

impl QueuePolicy {
    /// Whether a severity WORD is in the serious set — the classification the serious-share
    /// number rests on ([`crate::trigger::Status`]). An unrated finding has no word and is
    /// not serious by this test; see [`QueuePolicy::queues`] for what the page shows.
    pub fn is_serious(&self, severity: &str) -> bool {
        self.serious.iter().any(|s| s == severity)
    }

    /// Whether the Queue page asks a human about a finding rated `severity` by default:
    /// serious, or unrated (`None`). ⚠ Callers pass `effective_severity` falling back to
    /// `severity`, so a human override — none exists today; 0 of 371 pending rows differed on
    /// 2026-09-21 — is what decides once one is set.
    pub fn queues(&self, severity: Option<&str>) -> bool {
        match severity {
            Some(word) => self.is_serious(word),
            None => true,
        }
    }
}

/// `gonk.queue.serious`, or the default. Refuses an empty list and a repeated word; the
/// contract check is `main`'s, once there is a kernel to ask.
fn queue_policy(text: &str) -> Result<QueuePolicy, String> {
    let Some(spelled) = value_for(text, "gonk.queue.serious") else {
        return Ok(QueuePolicy::default());
    };
    let serious = split_words(&spelled);
    if serious.is_empty() {
        return Err(format!(
            "gonk.queue.serious = `{spelled}` names no severity. It is a comma-separated list \
             of the severities the Queue page asks a human about (the default is \
             `{DEFAULT_QUEUE_SERIOUS}`); an empty list would be a queue that asks about \
             nothing, so it is refused rather than served"
        ));
    }
    for (i, word) in serious.iter().enumerate() {
        if serious[..i].contains(word) {
            return Err(format!(
                "gonk.queue.serious = `{spelled}` names `{word}` twice"
            ));
        }
    }
    Ok(QueuePolicy {
        serious,
        configured: true,
    })
}

/// A comma-separated list, trimmed, empties dropped.
fn split_words(spelled: &str) -> Vec<String> {
    spelled
        .split(',')
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// The backup rotation's settings, as configured — [`crate::backup::Settings`] is this
/// plus the live store's path, which `main` knows and this module deliberately does not
/// (the store's directory is `ikigai-store`'s own layered `store.toml`, so one setting has
/// one spelling).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupPolicy {
    /// The rotation directory.
    pub dir: PathBuf,
    /// How many archives to keep, pruned oldest-first.
    pub keep: usize,
    /// The cadence, or `None` when `gonk.backup.every = "off"` (or `--no-backup`).
    ///
    /// ★ Turning the timer off does NOT unbind the backup family. An operator who has
    /// decided not to run a schedule still has a dataset only this process can export, and
    /// a `urn:iki:gonk:backup` that vanished with the schedule would leave them with no way
    /// to take one by hand.
    pub every: Option<Duration>,
    /// `gonk.backup.rehearse` (ledger #4837): how often a scheduled backup is restored into a
    /// fresh private directory and verified, or `None` (the default) for never.
    pub rehearse: Option<crate::backup::rehearse::Cadence>,
}

impl Settings {
    /// Whether this server binds the explanation and review families at all.
    ///
    /// ★ **A mount line is the switch, and it is a `declared = enforced` switch rather than
    /// a convenience.** `urn:repo:{root}:explain`, `:review` and the PR-derived layers all
    /// resolve `urn:llm:{provider}:ask` through the kernel; with nothing bound under
    /// `urn:llm:`, every one of them would be an action the catalog offers, the manifold
    /// advertises and `urn:kernel:validate` passes, which the kernel can then never satisfy
    /// — an over-offer, which the module recipe calls the worse direction. Reachability is a
    /// different question from bindability: a CONFIGURED peer that happens to be down makes
    /// explain transiently `Unavailable`, which is an honest answer and what `prefer` means.
    pub fn explains(&self) -> bool {
        self.llm_mount().is_some() && !self.browse_roots.is_empty()
    }

    /// The `gonk.mount` line for [`crate::mount::LLM_PREFIX`] — the model peer — if there is
    /// one. Every other mount is a peer's own namespace and derives nothing (ledger #3553).
    pub fn llm_mount(&self) -> Option<&Mount> {
        self.mounts
            .iter()
            .find(|mount| mount.prefix == mount::LLM_PREFIX)
    }

    /// The host a `urn:cap:net:` grant must name to reach the mounted MODEL peer, or `None`
    /// with no `gonk.mount` line for `urn:llm:` — see [`crate::mount::Target::net_host`].
    ///
    /// ★ Derived from the mount, never typed: a grant that names `localhost` for a peer
    /// mounted at `127.0.0.1` says something the mount does not, and the first remote peer
    /// would make a hard-coded `localhost` say something false.
    pub fn mount_host(&self) -> Option<String> {
        self.llm_mount().map(|mount| mount.target.net_host())
    }
}

/// What each explanation grain asks, and at what ceiling — `ikigai-browse`'s own defaults
/// unless the config says otherwise.
///
/// ★ **These ceilings are the per-call half of the spend gate.** `max_tokens` is mandatory
/// on every ask (a thinking model with no ceiling burns the budget on reasoning and returns
/// nothing), and it is also the only bound on what ONE derivation costs. The other halves
/// are the archive — an explanation is derived once per content version and reused forever —
/// and the capability, which decides who may derive at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplainTiers {
    /// `urn:repo:{root}:explain:{file}` — the file grain.
    pub file: Tier,
    /// `urn:repo:{root}:explain[:{dir}]` — the directory rollup.
    pub dir: Tier,
    /// `urn:repo:{root}:review:{path}` — the review pass, whose findings are annotations.
    pub review: Tier,
    /// `urn:repo:{root}:pr:{n}:explain` and `:review`.
    pub pr: Tier,
    /// How much of a file (or a rollup's material) is fed to the model before truncation.
    pub max_prompt_bytes: usize,
    /// The provider the JUDGE asks about each serious finding a review pass mints
    /// (`gonk.review.judge`), or `None` for no judge (`gonk.review.judge = "off"`).
    ///
    /// ★ A key under `gonk.review`, not `gonk.explain`, because it is read as part of the
    /// review: the judge rides with the pass that mints the finding (ledger #696). It is parsed
    /// with the tiers because it is the same kind of fact — one `urn:llm:` provider an
    /// operator chose for one call — and lands in the same `ExplainConfig`.
    ///
    /// ⚠ Off means passes mint findings with no verdict, as every pass before 0.16.0 did. It
    /// does NOT unbind `urn:repo:{root}:judge-finding:{id}`: browse binds that with the review
    /// family and, with no judge configured, REFUSES it (a typed `Conflict`, since 0.16.1 —
    /// 0.16.0 fell back to the review tier).
    pub judge: Option<String>,
    /// The judge's `max_tokens` ceiling for one call (`gonk.review.judge_max_tokens`, ledger
    /// #702 item 6) — browse's 400 unless the config says otherwise.
    ///
    /// ★ A REASONING judge spends its budget thinking before it answers: gpt-oss returned
    /// EMPTY answers at 400 and was measured at 4000 (ledger #696's comments). An empty answer
    /// is not a refusal, so a ceiling too low for the model reads as a judge that has nothing
    /// to say. Set beside the judge, applied whether or not one is configured (with none, it
    /// governs nothing).
    pub judge_max_tokens: u32,
}

/// One grain's backend and ceiling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tier {
    /// The provider IRI, which must be under `urn:llm:` — the one prefix a mount may claim,
    /// so a provider outside it could never resolve.
    pub provider: String,
    /// The `max_tokens` ceiling for one call.
    pub max_tokens: u32,
}

impl Default for ExplainTiers {
    /// `ikigai-browse`'s design-of-record tiers, spelled here rather than left implicit:
    /// this is the table an operator is overriding, and the banner prints it.
    fn default() -> ExplainTiers {
        let tier = |provider: &str, max_tokens| Tier {
            provider: provider.to_string(),
            max_tokens,
        };
        ExplainTiers {
            file: tier("urn:llm:coder:ask", 400),
            dir: tier("urn:llm:ask", 600),
            review: tier("urn:llm:coder:ask", 800),
            pr: tier("urn:llm:coder:ask", 600),
            max_prompt_bytes: 16 * 1024,
            // browse 0.16.0's own default — the review tier's provider.
            judge: Some("urn:llm:coder:ask".to_string()),
            // browse 0.16.0's own default (`ExplainConfig::judge_max_tokens`).
            judge_max_tokens: 400,
        }
    }
}

/// The QUIC door's bind, and where it came from — which is half of whether it opens.
///
/// ★ The distinction exists because `gonk/clients.json` serves two doors. A passkey enrollment
/// writes that file too, so the file existing is not a decision to face the network; an
/// operator naming a bind is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuicBind {
    /// `--no-quic`.
    Off,
    /// Nobody named one: the default address, used only once a certificate is enrolled.
    Default(SocketAddr),
    /// `--quic-bind` or `gonk.quic.bind`: the operator asked for the door, so a door that
    /// cannot admit anyone stops the server rather than quietly staying shut.
    Explicit(SocketAddr),
}

impl QuicBind {
    /// The address, unless QUIC is off.
    pub fn addr(self) -> Option<SocketAddr> {
        match self {
            QuicBind::Off => None,
            QuicBind::Default(addr) | QuicBind::Explicit(addr) => Some(addr),
        }
    }
}

/// The two ikigai homes, and `$HOME` for `~/` expansion.
#[derive(Debug, Clone)]
pub struct Homes {
    /// `$HOME`.
    pub home: PathBuf,
    /// The config home (`$XDG_CONFIG_HOME/ikigai`, else `~/.config/ikigai`).
    pub config: PathBuf,
    /// The data home (`~/.ikigai`).
    pub data: PathBuf,
}

impl Homes {
    /// The homes a command runs against: `--config-home` and `--data-home` when given,
    /// otherwise the process's real ones ([`Homes::from_process`]).
    ///
    /// ★ Ledger #799: a scratch gonk used to need `env HOME=… XDG_CONFIG_HOME=…`, because
    /// nothing else moved its files — the gonk Book taught exactly that. Both homes are now
    /// flags, on `serve` and on every command that writes this server's files (`client`,
    /// `passkey invite`, `review request`, `grants --browse`), so a second instance is named
    /// rather than smuggled in through the environment. `$HOME` is still read for `~/` in
    /// config values; with both flags given and no `$HOME`, the data home's parent stands in.
    ///
    /// ```
    /// use ikigai_gonk::config::{Flags, Homes};
    /// let flags = Flags {
    ///     config_home: Some("/tmp/gk/config".into()),
    ///     data_home: Some("/tmp/gk/data".into()),
    ///     ..Flags::default()
    /// };
    /// let homes = Homes::resolve(&flags).unwrap();
    /// assert_eq!(homes.config, std::path::Path::new("/tmp/gk/config"));
    /// assert_eq!(homes.data, std::path::Path::new("/tmp/gk/data"));
    /// ```
    pub fn resolve(flags: &Flags) -> Result<Homes, String> {
        if flags.config_home.is_none() && flags.data_home.is_none() {
            return Homes::from_process();
        }
        let process = Homes::from_process().ok();
        let config = match (&flags.config_home, &process) {
            (Some(dir), _) => dir.clone(),
            (None, Some(process)) => process.config.clone(),
            (None, None) => {
                return Err("--data-home was given and no config home is known: pass \
                            --config-home too (neither XDG_CONFIG_HOME nor HOME is set)"
                    .to_string())
            }
        };
        let data = match (&flags.data_home, &process) {
            (Some(dir), _) => dir.clone(),
            (None, Some(process)) => process.data.clone(),
            (None, None) => {
                return Err("--config-home was given and no data home is known: pass \
                            --data-home too (HOME is not set)"
                    .to_string())
            }
        };
        // ★ Absolute, from the working directory the command was started in (ledger #918):
        // every path derived from a home — the socket, the store, the backups, `grants.json` —
        // is printed for an operator to paste and handed to a server that may not share this
        // working directory, so a relative `--config-home ./cfg` printed `mount = "… ./data/…"`.
        let absolute = |dir: PathBuf, flag: &str| {
            std::path::absolute(&dir)
                .map_err(|e| format!("{flag} {}: cannot make it absolute: {e}", dir.display()))
        };
        let config = absolute(config, "--config-home")?;
        let data = absolute(data, "--data-home")?;
        let home = match process {
            Some(process) => process.home,
            None => data
                .parent()
                .map(Path::to_path_buf)
                .ok_or("the data home has no parent directory")?,
        };
        Ok(Homes { home, config, data })
    }

    /// The process's real homes, from `ikigai_core::config` — the one place the ecosystem
    /// spells them. Fails rather than guessing a working-directory-relative path.
    pub fn from_process() -> Result<Homes, String> {
        let config = ikigai_core::config::config_home()
            .ok_or("no ikigai config home: neither XDG_CONFIG_HOME nor HOME is set")?;
        let data =
            ikigai_core::config::data_home().ok_or("no ikigai data home: HOME is not set")?;
        let home = data
            .parent()
            .map(Path::to_path_buf)
            .ok_or("the data home has no parent directory")?;
        Ok(Homes { home, config, data })
    }
}

/// Parse the argument vector (without the program name).
pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Command, String> {
    let mut args = args.into_iter().peekable();
    match args.peek().map(String::as_str) {
        Some("client") => {
            args.next();
            return parse_client(args);
        }
        Some("passkey") => {
            args.next();
            return parse_passkey(args);
        }
        Some("grant") => {
            args.next();
            return parse_grant_set(args);
        }
        Some("review") => {
            args.next();
            return parse_review(args);
        }
        Some("layer") => {
            args.next();
            return parse_layer(args);
        }
        Some("browse") => {
            args.next();
            return parse_browse(args);
        }
        Some("onboard") => {
            args.next();
            return crate::onboard::parse_args(args).map(Command::Onboard);
        }
        Some("feeds") => {
            args.next();
            return parse_feeds(args);
        }
        Some("roborev") => {
            args.next();
            return crate::roborev::parse_args(args).map(Command::RoborevFile);
        }
        Some("checkout") => {
            args.next();
            return crate::checkout::parse_args(args).map(Command::Checkout);
        }
        Some("kata") => {
            args.next();
            return crate::kata::parse_args(args).map(Command::KataImport);
        }
        Some("ledger") => {
            args.next();
            if let Some(word @ ("enroll" | "unenroll")) = args.peek().map(String::as_str) {
                let remove = word == "unenroll";
                args.next();
                return crate::participants::parse_args(remove, args).map(Command::Enroll);
            }
            if args.peek().map(String::as_str) == Some("canonical-file-iris") {
                args.next();
                return crate::file_iris::parse_args(args).map(Command::CanonicalFileIris);
            }
            return crate::keys::parse_args(args).map(Command::BackfillKeys);
        }
        Some("findings") => {
            args.next();
            return crate::findings::parse_args(args).map(Command::FindingsFile);
        }
        Some("grants") => {
            args.next();
            let subject = args.next().ok_or(
                "grants: expected <ledger> [read|audit|worker|write|delete|purge], --browse-graph, or \
                 --browse <read|derive>",
            )?;
            if subject == "--browse" {
                return parse_grants_browse(args);
            }
            if subject == "--ledger-graph" {
                let ledger = args
                    .next()
                    .filter(|ledger| !ledger.starts_with('-'))
                    .ok_or("grants --ledger-graph: expected <ledger>")?;
                let mut flags = Flags::default();
                while let Some(arg) = args.next() {
                    match arg.as_str() {
                        flag @ ("--config" | "--config-home" | "--data-home") => {
                            home_flag(flag, &mut args, &mut flags)?;
                        }
                        other => return Err(format!("grants: unexpected argument `{other}`")),
                    }
                }
                return Ok(Command::GrantsLedgerGraph { ledger });
            }
            // ★ A FLAG, not a reserved ledger name. `grants browse …` would have read
            // better and would have been a trap: `browse` is a name `Ledger::parse`
            // accepts, so a server with a ledger called that could never print its tokens.
            let ledger = match subject.as_str() {
                "--browse-graph" => None,
                other if other.starts_with('-') => {
                    return Err(format!("grants: unknown argument `{other}`"))
                }
                other => Some(other.to_string()),
            };
            // These grants depend only on the subject and authority. Accept the same
            // home overrides as provisioning commands without opening any config files.
            let mut flags = Flags::default();
            let mut authority = None;
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    flag @ ("--config" | "--config-home" | "--data-home") => {
                        home_flag(flag, &mut args, &mut flags)?;
                    }
                    other if authority.is_none() && !other.starts_with('-') => {
                        authority = Some(match &ledger {
                            None => browse_graph_authority(other)?,
                            Some(_) => other.parse()?,
                        });
                    }
                    other => return Err(format!("grants: unexpected argument `{other}`")),
                }
            }
            let authority = authority.unwrap_or(Authority::Write);
            return Ok(Command::Grants { ledger, authority });
        }
        Some("serve") => {
            args.next();
        }
        _ => {}
    }
    let mut flags = Flags::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" | "help" => return Ok(Command::Help),
            "--bind" => flags.bind = Some(value(&mut args, "--bind")?),
            "--port" => {
                let port = value(&mut args, "--port")?;
                flags.port = Some(
                    port.parse()
                        .map_err(|_| format!("--port: `{port}` is not a port number"))?,
                );
            }
            flag @ ("--config" | "--config-home" | "--data-home") => {
                home_flag(flag, &mut args, &mut flags)?
            }
            "--socket" => flags.socket = Some(value(&mut args, "--socket")?),
            "--quic-bind" => flags.quic_bind = Some(value(&mut args, "--quic-bind")?),
            "--no-quic" => flags.no_quic = true,
            "--http-ledger" => flags.http_ledgers.push(value(&mut args, "--http-ledger")?),
            "--browse-root" => flags.browse_roots.push(value(&mut args, "--browse-root")?),
            "--mount" => flags.mounts.push(value(&mut args, "--mount")?),
            "--no-backup" => flags.no_backup = true,
            "--store" => flags.store = Some(PathBuf::from(value(&mut args, "--store")?)),
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(Command::Serve(flags))
}

/// `ikigai-gonk review request <repo> <path> [--config PATH]` — drop one tuple.
///
/// ★ Deliberately tiny, because a `post-commit` hook calls it once per changed file. It
/// opens no store, binds no door and dials nothing: it writes one file into the configured
/// queue and exits. It therefore works while gonk is DOWN, which is the property a hook
/// needs — a commit must never wait on this server being up, let alone on a model.
fn parse_review(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    match args.next().as_deref() {
        Some("request") => {}
        Some(other) => {
            return Err(format!(
                "review: `{other}` is not a subcommand (request <repo> <path>)"
            ))
        }
        None => return Err("review: expected `request <repo> <path>`".to_string()),
    }
    let repo = args.next().ok_or(
        "review request: expected <repo> <path> — the `gonk.browse.root` NAME, then \
                the file's path within it",
    )?;
    let path = args
        .next()
        .ok_or("review request: expected <path> after the repository name")?;
    let mut flags = Flags::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            flag @ ("--config" | "--config-home" | "--data-home") => {
                home_flag(flag, &mut args, &mut flags)?
            }
            other => return Err(format!("review request: unknown argument `{other}`")),
        }
    }
    if repo.is_empty() || path.is_empty() {
        return Err("review request: neither the repository nor the path may be empty".to_string());
    }
    Ok(Command::ReviewRequest { repo, path, flags })
}

/// `layer take <offer IRI> [--socket <path>] [--config|--config-home|--data-home <path>]`.
///
/// ```
/// use ikigai_gonk::config::{parse_args, Command};
/// let args = ["layer", "take", "urn:layer:tasks:offer:01m4", "--socket", "/tmp/g.sock"];
/// match parse_args(args.iter().map(|s| s.to_string())).unwrap() {
///     Command::LayerTake { offer, flags } => {
///         assert_eq!(offer, "urn:layer:tasks:offer:01m4");
///         assert_eq!(flags.socket.as_deref(), Some("/tmp/g.sock"));
///     }
///     _ => unreachable!(),
/// }
/// assert!(parse_args(["layer", "take"].iter().map(|s| s.to_string())).is_err());
/// assert!(parse_args(["layer", "drop", "x"].iter().map(|s| s.to_string())).is_err());
/// ```
fn parse_layer(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    match args.next().as_deref() {
        Some("take") => {}
        Some(other) => {
            return Err(format!(
                "layer: `{other}` is not a subcommand (take <offer IRI>)"
            ))
        }
        None => return Err("layer: expected `take <offer IRI>`".to_string()),
    }
    let offer = args
        .next()
        .filter(|o| o.starts_with("urn:layer:"))
        .ok_or("layer take: expected the offer's IRI, `urn:layer:{layer}:…`")?;
    let mut flags = Flags::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            flag @ ("--config" | "--config-home" | "--data-home") => {
                home_flag(flag, &mut args, &mut flags)?
            }
            "--socket" => flags.socket = Some(value(&mut args, "--socket")?),
            other => return Err(format!("layer take: unknown argument `{other}`")),
        }
    }
    Ok(Command::LayerTake { offer, flags })
}

/// What `ikigai-gonk feeds` does (ledger #3291).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedsOp {
    /// `feeds join`.
    Join,
    /// `feeds leave`.
    Leave,
}

fn parse_feeds(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let op = match args.next().as_deref() {
        Some("join") => FeedsOp::Join,
        Some("leave") => FeedsOp::Leave,
        Some(other) => return Err(format!("feeds: `{other}` is not join or leave")),
        None => return Err("feeds: expected `join` or `leave`".to_string()),
    };
    let mut flags = Flags::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            flag @ ("--config" | "--config-home" | "--data-home") => {
                home_flag(flag, &mut args, &mut flags)?
            }
            other => return Err(format!("feeds: unknown argument `{other}`")),
        }
    }
    Ok(Command::Feeds { op, flags })
}

/// What `ikigai-gonk browse` does (ledger #2154).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowseOp {
    /// `add <name>=<path>`.
    Add {
        /// The root's name.
        name: String,
        /// Its directory, as typed (`~/` allowed).
        path: String,
    },
    /// `remove <name>`.
    Remove {
        /// The root's name.
        name: String,
    },
    /// `list`.
    List,
}

/// `browse add <name>=<path> | remove <name> | list [--socket <path>]
/// [--config|--config-home|--data-home <path>]`.
///
/// ```
/// use ikigai_gonk::config::{parse_args, BrowseOp, Command};
/// let args = ["browse", "add", "ui=~/git-personal/ikigai-ui", "--socket", "/tmp/g.sock"];
/// match parse_args(args.iter().map(|s| s.to_string())).unwrap() {
///     Command::Browse { op, flags } => {
///         assert_eq!(op, BrowseOp::Add { name: "ui".into(), path: "~/git-personal/ikigai-ui".into() });
///         assert_eq!(flags.socket.as_deref(), Some("/tmp/g.sock"));
///     }
///     _ => unreachable!(),
/// }
/// assert!(parse_args(["browse", "add", "ui"].iter().map(|s| s.to_string())).is_err());
/// assert!(parse_args(["browse", "move", "x"].iter().map(|s| s.to_string())).is_err());
/// ```
fn parse_browse(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let op = match args.next().as_deref() {
        Some("add") => {
            let spec = args.next().ok_or("browse add: expected <name>=<path>")?;
            let (name, path) = spec
                .split_once('=')
                .filter(|(n, p)| !n.trim().is_empty() && !p.trim().is_empty())
                .ok_or("browse add: expected <name>=<path>, e.g. ui=~/git-personal/ikigai-ui")?;
            BrowseOp::Add {
                name: name.trim().to_string(),
                path: path.trim().to_string(),
            }
        }
        Some("remove") => BrowseOp::Remove {
            name: args.next().ok_or("browse remove: expected <name>")?,
        },
        Some("list") => BrowseOp::List,
        Some(other) => {
            return Err(format!(
                "browse: `{other}` is not a subcommand (add <name>=<path> | remove <name> | list)"
            ))
        }
        None => return Err("browse: expected add <name>=<path> | remove <name> | list".to_string()),
    };
    let mut flags = Flags::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            flag @ ("--config" | "--config-home" | "--data-home") => {
                home_flag(flag, &mut args, &mut flags)?
            }
            "--socket" => flags.socket = Some(value(&mut args, "--socket")?),
            other => return Err(format!("browse: unknown argument `{other}`")),
        }
    }
    Ok(Command::Browse { op, flags })
}

fn parse_client(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    match args.next().as_deref() {
        Some("add") => {}
        Some("list") => {
            let mut flags = Flags::default();
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    flag @ ("--config" | "--config-home" | "--data-home") => {
                        home_flag(flag, &mut args, &mut flags)?
                    }
                    other => return Err(format!("client list: unknown argument `{other}`")),
                }
            }
            return Ok(Command::ClientList { flags });
        }
        Some("remove") => {
            let mut flags = Flags::default();
            let (mut name, mut fingerprint) = (None, None);
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--fingerprint" => fingerprint = Some(value(&mut args, "--fingerprint")?),
                    flag @ ("--config" | "--config-home" | "--data-home") => {
                        home_flag(flag, &mut args, &mut flags)?
                    }
                    other if other.starts_with('-') => {
                        return Err(format!("client remove: unknown argument `{other}`"))
                    }
                    other if name.is_none() => name = Some(other.to_string()),
                    other => return Err(format!("client remove: unexpected argument `{other}`")),
                }
            }
            let (key, by_name) = match (name, fingerprint) {
                (Some(name), None) => (name, true),
                (None, Some(fingerprint)) => (fingerprint, false),
                _ => {
                    return Err(
                        "client remove: expected <name> (a bundle) or --fingerprint <fp> (an \
                         enrollment with no bundle), not both"
                            .to_string(),
                    )
                }
            };
            return Ok(Command::ClientRemove {
                key,
                by_name,
                flags,
            });
        }
        Some("refresh") => {
            let mut flags = Flags::default();
            let mut write = false;
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--write" => write = true,
                    flag @ ("--config" | "--config-home" | "--data-home") => {
                        home_flag(flag, &mut args, &mut flags)?
                    }
                    other => return Err(format!("client refresh: unknown argument `{other}`")),
                }
            }
            return Ok(Command::ClientRefresh { write, flags });
        }
        Some(other) => {
            return Err(format!(
                "client: unknown subcommand `{other}` (expected `add`, `list`, `remove` or \
                 `refresh`)"
            ))
        }
        None => {
            return Err(
                "client: expected `add <name>`, `list`, `remove <name>` or `refresh`".to_string(),
            )
        }
    }
    let name = args
        .next()
        .filter(|name| !name.starts_with('-'))
        .ok_or("client add: expected <name>")?;
    let (mut cert, mut grant, mut force, mut flags) =
        (None, GrantFlags::default(), false, Flags::default());
    let (mut rotate, mut print) = (false, false);
    while let Some(arg) = args.next() {
        if grant.take(&name, &arg, &mut args)? {
            continue;
        }
        match arg.as_str() {
            "--cert" => cert = Some(PathBuf::from(value(&mut args, "--cert")?)),
            "--print" => print = true,
            flag @ ("--config" | "--config-home" | "--data-home") => {
                home_flag(flag, &mut args, &mut flags)?
            }
            "--port" => {
                let port = value(&mut args, "--port")?;
                flags.port = Some(
                    port.parse()
                        .map_err(|_| format!("--port: `{port}` is not a port number"))?,
                );
            }
            "--quic-bind" => flags.quic_bind = Some(value(&mut args, "--quic-bind")?),
            "--force" => force = true,
            "--rotate" => rotate = true,
            other => return Err(format!("client add: unknown argument `{other}`")),
        }
    }
    let GrantFlags {
        ledgers,
        browse_graph,
        ledger_graphs,
        across,
        role,
        roots,
        scripts,
        nl_draft,
        scopes,
    } = grant;
    Ok(Command::ClientAdd {
        name,
        cert,
        ledgers,
        browse_graph,
        ledger_graphs,
        across,
        browse: browse_grant(role, roots)?,
        scripts,
        nl_draft,
        scopes,
        print,
        force,
        rotate,
        flags,
    })
}

/// The grant flags `client add`, `passkey invite` and `grant set` share (ledger #3852): one
/// parser for all three, so a flag means the same scope whichever verb writes it. What they
/// resolve to is computed by one function too (`scopes_for` in the binary).
#[derive(Debug, Default)]
struct GrantFlags {
    ledgers: Vec<(String, Authority)>,
    browse_graph: Option<Authority>,
    ledger_graphs: Vec<String>,
    across: Vec<crate::grants::Across>,
    role: Option<BrowseRole>,
    roots: Vec<String>,
    scripts: Vec<(String, ScriptAuthority)>,
    nl_draft: bool,
    scopes: Vec<String>,
}

impl GrantFlags {
    /// Take `arg` (and its value) when it is a grant flag; `Ok(false)` leaves it to the verb.
    fn take(
        &mut self,
        name: &str,
        arg: &str,
        args: &mut impl Iterator<Item = String>,
    ) -> Result<bool, String> {
        match arg {
            "--scope" => {
                let scope = scope_spec(name, &value(args, "--scope")?)?;
                if !self.scopes.contains(&scope) {
                    self.scopes.push(scope);
                }
            }
            "--nl" => self.nl_draft = nl_role(&value(args, "--nl")?)?,
            "--script" => self.scripts.push(script_spec(&value(args, "--script")?)?),
            "--browse" => self.role = Some(value(args, "--browse")?.parse()?),
            "--root" => self.roots.push(value(args, "--root")?),
            "--ledger" => {
                let spec = value(args, "--ledger")?;
                let (ledger, authority) = spec.split_once('=').ok_or_else(|| {
                    format!(
                        "--ledger: expected <ledger>=<read|audit|worker|write|delete|purge>, got \
                         `{spec}`"
                    )
                })?;
                self.ledgers.push((ledger.to_string(), authority.parse()?));
            }
            "--browse-graph" => {
                self.browse_graph = Some(browse_graph_authority(&value(args, "--browse-graph")?)?);
            }
            // ★ The worker grant (ledger #1143): `--worker L` is `--ledger L=worker`.
            "--worker" => self
                .ledgers
                .push((value(args, "--worker")?, Authority::Worker)),
            "--ledger-graph" => self.ledger_graphs.push(value(args, "--ledger-graph")?),
            flag @ ("--alias" | "--link-in" | "--mirror-to") => {
                self.across.push(across_spec(flag, &value(args, flag)?)?);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// `grant set <name> [grant flags]... [--force] [--print] [--config PATH]` (ledger #3852):
/// one grant's scopes into `grants.json`, and nothing else.
fn parse_grant_set(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    match args.next().as_deref() {
        Some("set") => {}
        Some(other) => {
            return Err(format!(
                "grant: unknown subcommand `{other}` (expected `set <name>`)"
            ))
        }
        None => return Err("grant: expected `set <name>`".to_string()),
    }
    let name = args
        .next()
        .filter(|name| !name.starts_with('-'))
        .ok_or("grant set: expected <name>")?;
    let (mut grant, mut force, mut print, mut flags) =
        (GrantFlags::default(), false, false, Flags::default());
    while let Some(arg) = args.next() {
        if grant.take(&name, &arg, &mut args)? {
            continue;
        }
        match arg.as_str() {
            "--force" => force = true,
            "--print" => print = true,
            flag @ ("--config" | "--config-home" | "--data-home") => {
                home_flag(flag, &mut args, &mut flags)?
            }
            other => return Err(format!("grant set: unknown argument `{other}`")),
        }
    }
    let GrantFlags {
        ledgers,
        browse_graph,
        ledger_graphs,
        across,
        role,
        roots,
        scripts,
        nl_draft,
        scopes,
    } = grant;
    Ok(Command::GrantSet {
        name,
        ledgers,
        browse_graph,
        ledger_graphs,
        across,
        browse: browse_grant(role, roots)?,
        scripts,
        nl_draft,
        scopes,
        print,
        force,
        flags,
    })
}

/// `--browse-graph <authority>`: any ledger authority but `worker`, which names claims and
/// comments the browse graph does not have ([`crate::grants::WORKER_IS_A_LEDGER_AUTHORITY`]),
/// and `audit`, which names a graveyard it does not have either
/// ([`crate::grants::AUDIT_IS_A_LEDGER_AUTHORITY`]).
fn browse_graph_authority(spelled: &str) -> Result<Authority, String> {
    match spelled.parse()? {
        Authority::Worker => Err(format!(
            "--browse-graph: {}",
            crate::grants::WORKER_IS_A_LEDGER_AUTHORITY
        )),
        Authority::Audit => Err(format!(
            "--browse-graph: {}",
            crate::grants::AUDIT_IS_A_LEDGER_AUTHORITY
        )),
        authority => Ok(authority),
    }
}

/// `--nl <role>`: `draft` is the one role (ledger #1138).
/// One `--alias <ledger>=<scheme>`, `--link-in <ledger>` or `--mirror-to <ledger>`, its names
/// checked here so a typo refused at parse time is a grant that never exists.
fn across_spec(flag: &str, spec: &str) -> Result<crate::grants::Across, String> {
    use crate::grants::Across;
    let across = match flag {
        "--alias" => {
            let (ledger, scheme) = spec
                .split_once('=')
                .ok_or_else(|| format!("--alias: expected <ledger>=<scheme>, got `{spec}`"))?;
            Across::Alias {
                ledger: ledger.to_string(),
                scheme: scheme.to_string(),
            }
        }
        "--link-in" => Across::LinkIn(spec.to_string()),
        _ => Across::MirrorTo(spec.to_string()),
    };
    across.tokens().map_err(|e| format!("{flag}: {e}"))?;
    Ok(across)
}

fn nl_role(spelled: &str) -> Result<bool, String> {
    match spelled {
        "draft" => Ok(true),
        other => Err(format!(
            "--nl: `{other}` is not a natural-language role (draft)"
        )),
    }
}

/// `--script <name>=<read|run|publish>`, checked as it is parsed.
fn script_spec(spec: &str) -> Result<(String, ScriptAuthority), String> {
    let (name, authority) = spec
        .split_once('=')
        .ok_or_else(|| format!("--script: expected <name>=<read|run|publish>, got `{spec}`"))?;
    let authority: ScriptAuthority = authority.parse()?;
    // The name is checked here, by the function that mints its tokens, so a typo is refused
    // before anything is written.
    crate::grants::script_grants(name, authority)?;
    Ok((name.to_string(), authority))
}

/// `passkey grant add|remove (<label> | --credential <id>) <grant>` (ledger #3400). `grant
/// remove` is `remove-grant` spelled as the pair; the grant may also be given as `--grant`.
fn parse_passkey_grant(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let add = match args.next().as_deref() {
        Some("add") => true,
        Some("remove") => false,
        Some(other) => {
            return Err(format!(
                "passkey grant: unknown subcommand `{other}` (expected `add` or `remove`)"
            ))
        }
        None => {
            return Err(
                "passkey grant: expected `add <label> <grant>` or `remove <label> \
                        <grant>`"
                    .to_string(),
            )
        }
    };
    let sub = if add { "grant add" } else { "grant remove" };
    let mut flags = Flags::default();
    let (mut positional, mut credential, mut grant) = (Vec::new(), None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--credential" => credential = Some(value(&mut args, "--credential")?),
            "--grant" => grant = Some(value(&mut args, "--grant")?),
            flag @ ("--config" | "--config-home" | "--data-home") => {
                home_flag(flag, &mut args, &mut flags)?
            }
            other if other.starts_with('-') => {
                return Err(format!("passkey {sub}: unknown argument `{other}`"))
            }
            other => positional.push(other.to_string()),
        }
    }
    let mut positional = positional.into_iter();
    let (key, by_label) = match credential {
        Some(credential) => (credential, false),
        None => (
            positional.next().ok_or_else(|| {
                format!(
                    "passkey {sub}: expected <label> or --credential <id> (as `passkey list` \
                     prints them)"
                )
            })?,
            true,
        ),
    };
    let grant = match (grant, positional.next()) {
        (Some(grant), None) | (None, Some(grant)) => grant,
        (None, None) => return Err(format!("passkey {sub}: expected the grant's name")),
        (Some(_), Some(other)) => {
            return Err(format!("passkey {sub}: unexpected argument `{other}`"))
        }
    };
    if let Some(other) = positional.next() {
        return Err(format!("passkey {sub}: unexpected argument `{other}`"));
    }
    Ok(if add {
        Command::PasskeyAddGrant {
            key,
            by_label,
            grant,
            flags,
        }
    } else {
        Command::PasskeyRemoveGrant {
            key,
            by_label,
            grant,
            flags,
        }
    })
}

fn parse_passkey(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    match args.next().as_deref() {
        Some("invite") => {}
        Some("list") => {
            let mut flags = Flags::default();
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    flag @ ("--config" | "--config-home" | "--data-home") => {
                        home_flag(flag, &mut args, &mut flags)?
                    }
                    other => return Err(format!("passkey list: unknown argument `{other}`")),
                }
            }
            return Ok(Command::PasskeyList { flags });
        }
        Some("grant") => return parse_passkey_grant(args),
        Some(sub @ ("revoke" | "logout" | "remove-grant" | "attach")) => {
            let mut flags = Flags::default();
            let (mut label, mut credential, mut all, mut grant) = (None, None, false, None);
            let mut person = None;
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--credential" => credential = Some(value(&mut args, "--credential")?),
                    "--person" if sub == "attach" => person = Some(value(&mut args, "--person")?),
                    "--grant" if sub == "remove-grant" => {
                        grant = Some(value(&mut args, "--grant")?)
                    }
                    "--all" if sub == "logout" => all = true,
                    flag @ ("--config" | "--config-home" | "--data-home") => {
                        home_flag(flag, &mut args, &mut flags)?
                    }
                    other if other.starts_with('-') => {
                        return Err(format!("passkey {sub}: unknown argument `{other}`"))
                    }
                    other if label.is_none() => label = Some(other.to_string()),
                    other => return Err(format!("passkey {sub}: unexpected argument `{other}`")),
                }
            }
            // ★ `--all` is required, not implied: this command cannot name one session (it
            // never sees a token), and a bare `logout` reading as "this one" would end them all.
            if sub == "logout" && !all {
                return Err(
                    "passkey logout: expected --all (every session of the passkey; a \
                            single session is signed out from its own page)"
                        .to_string(),
                );
            }
            let (key, by_label) = match (label, credential) {
                (Some(label), None) => (label, true),
                (None, Some(credential)) => (credential, false),
                _ => {
                    return Err(format!(
                        "passkey {sub}: expected <label> or --credential <id> (as `passkey \
                         list` prints them), not both"
                    ))
                }
            };
            if sub == "attach" {
                let person = person.ok_or(
                    "passkey attach: expected --person <person IRI | label> (as `passkey list` \
                     prints it)",
                )?;
                return Ok(Command::PasskeyAttach {
                    key,
                    by_label,
                    person,
                    flags,
                });
            }
            if sub == "remove-grant" {
                let grant = grant.ok_or(
                    "passkey remove-grant: expected --grant <name> (as `passkey list` prints it)",
                )?;
                return Ok(Command::PasskeyRemoveGrant {
                    key,
                    by_label,
                    grant,
                    flags,
                });
            }
            return Ok(if sub == "logout" {
                Command::PasskeyLogoutAll {
                    key,
                    by_label,
                    flags,
                }
            } else {
                Command::PasskeyRevoke {
                    key,
                    by_label,
                    flags,
                }
            });
        }
        Some(other) => {
            return Err(format!(
                "passkey: unknown subcommand `{other}` (expected `invite`, `list`, `revoke`, \
                 `grant add`, `grant remove`, `attach` or `logout --all`)"
            ))
        }
        None => {
            return Err(
                "passkey: expected `invite <name>`, `list`, `revoke <label>`, \
                        `grant add <label> <grant>`, `grant remove <label> <grant>`, \
                        `attach <label> --person <person>` or `logout --all <label>`"
                    .to_string(),
            )
        }
    }
    let mut args = args.peekable();
    match args.peek().map(String::as_str) {
        Some("--person") => return parse_invite_person(args),
        Some("--list" | "--cancel") => return parse_invite_outstanding(args),
        _ => {}
    }
    let name = args.next().filter(|name| !name.starts_with('-')).ok_or(
        "passkey invite: expected <name>, --person <person IRI | label>, --list or \
             --cancel <id>",
    )?;
    let (mut grant, mut force, mut minutes, mut flags) = (
        GrantFlags::default(),
        false,
        crate::identity::INVITE_MINUTES,
        Flags::default(),
    );
    while let Some(arg) = args.next() {
        if grant.take(&name, &arg, &mut args)? {
            continue;
        }
        match arg.as_str() {
            "--force" => force = true,
            "--minutes" => {
                let spelled = value(&mut args, "--minutes")?;
                minutes = spelled
                    .parse()
                    .ok()
                    .filter(|m| (1..=24 * 60).contains(m))
                    .ok_or_else(|| format!("--minutes: `{spelled}` is not 1 to 1440"))?;
            }
            "--port" => {
                let port = value(&mut args, "--port")?;
                flags.port = Some(
                    port.parse()
                        .map_err(|_| format!("--port: `{port}` is not a port number"))?,
                );
            }
            flag @ ("--config" | "--config-home" | "--data-home") => {
                home_flag(flag, &mut args, &mut flags)?
            }
            other => return Err(format!("passkey invite: unknown argument `{other}`")),
        }
    }
    let GrantFlags {
        ledgers,
        browse_graph,
        ledger_graphs,
        across,
        role,
        roots,
        scripts,
        nl_draft,
        scopes,
    } = grant;
    Ok(Command::PasskeyInvite {
        name,
        ledgers,
        browse_graph,
        ledger_graphs,
        across,
        browse: browse_grant(role, roots)?,
        scripts,
        nl_draft,
        scopes,
        force,
        minutes,
        flags,
    })
}

/// `passkey invite --person <person IRI | label> [--minutes N] [--port N] [--config PATH]`
/// (ledger #4305): an invite for a new passkey of an existing person. It writes no grant, so
/// the grant flags are refused rather than ignored.
fn parse_invite_person(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let (mut person, mut minutes, mut flags) =
        (None, crate::identity::INVITE_MINUTES, Flags::default());
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--person" => person = Some(value(&mut args, "--person")?),
            "--minutes" => {
                let spelled = value(&mut args, "--minutes")?;
                minutes = spelled
                    .parse()
                    .ok()
                    .filter(|m| (1..=24 * 60).contains(m))
                    .ok_or_else(|| format!("--minutes: `{spelled}` is not 1 to 1440"))?;
            }
            "--port" => {
                let port = value(&mut args, "--port")?;
                flags.port = Some(
                    port.parse()
                        .map_err(|_| format!("--port: `{port}` is not a port number"))?,
                );
            }
            flag @ ("--config" | "--config-home" | "--data-home") => {
                home_flag(flag, &mut args, &mut flags)?
            }
            other => {
                return Err(format!(
                    "passkey invite --person: unexpected argument `{other}` — the new passkey \
                     holds the person's grants, so this invite takes no name and no grant flags"
                ))
            }
        }
    }
    Ok(Command::PasskeyInvitePerson {
        person: person.ok_or("passkey invite --person: expected <person IRI | label>")?,
        minutes,
        flags,
    })
}

/// `passkey invite --list` and `passkey invite --cancel <id>`. Flags and not words, as
/// `--person` is, so a grant may still be named `list` or `cancel`.
fn parse_invite_outstanding(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let id = match args.next().as_deref() {
        Some("--cancel") => Some(value(&mut args, "--cancel")?),
        _ => None,
    };
    let mut flags = Flags::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            flag @ ("--config" | "--config-home" | "--data-home") => {
                home_flag(flag, &mut args, &mut flags)?
            }
            other => {
                return Err(format!(
                    "passkey invite {}: unexpected argument `{other}`",
                    if id.is_some() {
                        "--cancel <id>"
                    } else {
                        "--list"
                    }
                ))
            }
        }
    }
    Ok(match id {
        Some(id) => Command::PasskeyInviteCancel { id, flags },
        None => Command::PasskeyInviteList { flags },
    })
}

/// One `passkey invite --scope <urn>` (ledger #3401) or `client add --scope <urn>` (ledger
/// #3652): a scope no other flag names, such as `urn:cap:exec:read:git` for ikigai-repo's code
/// links.
///
/// It must be a `urn:cap:` scope with no empty segment and nothing but visible ASCII, and
/// it must pass [`crate::quic::grant_refusal`], the rule every grant in `grants.json` is
/// held to at startup and per use, so a scope the doors would refuse (a whole-dataset
/// token, an offering wildcard, a door's marker, an identity's name, the owner's tokens)
/// is refused here, before anything is written. The refusal names the value.
///
/// A value that repeats another `--scope`, or one another flag already grants, is kept once,
/// silently: the grant is a set, so a duplicate changes nothing and confuses nothing.
///
/// ```
/// use ikigai_gonk::config::scope_spec;
/// assert_eq!(scope_spec("chris", "urn:cap:exec:read:git").unwrap(), "urn:cap:exec:read:git");
/// assert!(scope_spec("chris", "exec:git").unwrap_err().contains("`exec:git`"));
/// assert!(scope_spec("chris", "urn:cap:exec:*").unwrap_err().contains("`urn:cap:exec:*`"));
/// assert!(scope_spec("chris", "urn:cap:exec:git").unwrap_err().contains("`urn:cap:exec:read:git`"));
/// ```
///
/// # Errors
///
/// A sentence naming the value and what is wrong with it.
pub fn scope_spec(grant: &str, spec: &str) -> Result<String, String> {
    const PREFIX: &str = "urn:cap:";
    let malformed = |why: &str| format!("--scope `{spec}`: {why}; nothing was written");
    let Some(rest) = spec.strip_prefix(PREFIX) else {
        return Err(malformed(
            "a grant's scopes are capability URNs, so this must start with `urn:cap:` \
             (for example `urn:cap:exec:read:git`)",
        ));
    };
    if !spec.chars().all(|c| c.is_ascii_graphic()) {
        return Err(malformed(
            "a scope is visible ASCII only, with no whitespace or control characters",
        ));
    }
    if rest.is_empty() || rest.split(':').any(str::is_empty) {
        return Err(malformed(
            "a scope has no empty segment: nothing may follow `urn:cap:` empty, and no `::` \
             or trailing `:`",
        ));
    }
    if let Some(refusal) = crate::quic::grant_refusal(grant, &[spec.to_string()]) {
        return Err(format!(
            "--scope `{spec}` is refused, as grants.json would refuse it: {refusal}; nothing \
             was written"
        ));
    }
    Ok(spec.to_string())
}

/// `ikigai-gonk grants --browse <read|derive> [--root R]... [--config PATH]`.
///
/// ★ It reads the config, unlike `grants <ledger>`, because a browse role's tokens depend on
/// this server: `--root` must name a configured root, and `derive`'s net grant names the host
/// of this server's own `gonk.mount`. Printing what a mint WOULD write is the point, so it
/// has to be computed the way the mint computes it.
fn parse_grants_browse(mut args: impl Iterator<Item = String>) -> Result<Command, String> {
    let role: BrowseRole = args
        .next()
        .ok_or("grants --browse: expected a role (read | derive)")?
        .parse()?;
    let (mut roots, mut flags) = (Vec::new(), Flags::default());
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--root" => roots.push(value(&mut args, "--root")?),
            flag @ ("--config" | "--config-home" | "--data-home") => {
                home_flag(flag, &mut args, &mut flags)?
            }
            other => return Err(format!("grants --browse: unknown argument `{other}`")),
        }
    }
    Ok(Command::GrantsBrowse {
        browse: BrowseGrant { role, roots },
        flags,
    })
}

/// `--config`, `--config-home` and `--data-home`: the three flags every command that reads
/// this server's files takes, so a scratch gonk and the commands that provision it can name
/// the same homes (ledger #799).
fn home_flag(
    flag: &str,
    args: &mut impl Iterator<Item = String>,
    flags: &mut Flags,
) -> Result<(), String> {
    let path = PathBuf::from(value(args, flag)?);
    match flag {
        "--config" => flags.config = Some(path),
        "--config-home" => flags.config_home = Some(path),
        _ => flags.data_home = Some(path),
    }
    Ok(())
}

fn value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next().ok_or_else(|| format!("{flag} needs a value"))
}

/// The config file's path and text. An explicit `--config` that cannot be read is an
/// error; the default file is optional, and absent means unconfigured.
pub fn read_config(flags: &Flags, homes: &Homes) -> Result<(PathBuf, String), String> {
    match &flags.config {
        Some(path) => std::fs::read_to_string(path)
            .map(|text| (path.clone(), text))
            .map_err(|e| format!("--config {}: {e}", path.display())),
        None => {
            let path = homes.config.join("config.toml");
            match std::fs::read_to_string(&path) {
                Ok(text) => Ok((path, text)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((path, String::new())),
                Err(e) => Err(format!("reading {}: {e}", path.display())),
            }
        }
    }
}

/// Load each `gonk.ledger.lifecycle = "ledger path"` assignment before serving.
/// Unassigned ledgers retain the built-in lifecycle. Relative paths use the process's
/// working directory, like the other configured file paths; `~/` uses the home directory.
fn ledger_lifecycles(
    text: &str,
    homes: &Homes,
) -> Result<ikigai_ledger::lifecycle::Lifecycles, String> {
    use ikigai_ledger::lifecycle::{Lifecycle, Lifecycles};
    let key = "gonk.ledger.lifecycle";
    let mut all = vec![Lifecycle::kata_flight()];
    let mut definitions = std::collections::BTreeMap::from([(
        all[0].name().to_string(),
        ikigai_ledger::lifecycle::KATA_FLIGHT_TTL.to_string(),
    )]);
    let mut assignments = std::collections::BTreeMap::new();
    for line in values_for(text, key) {
        let (ledger, path) = line
            .split_once(char::is_whitespace)
            .filter(|(_, path)| !path.trim().is_empty())
            .ok_or_else(|| format!("{key}: expected `ledger path`, got `{line}`"))?;
        ikigai_ledger::Ledger::parse(ledger).map_err(|e| format!("{key}: {e}"))?;
        if assignments.contains_key(ledger) {
            return Err(format!(
                "{key}: ledger `{ledger}` is assigned more than once"
            ));
        }
        let path = expand_home(path.trim(), &homes.home);
        let turtle = std::fs::read_to_string(&path)
            .map_err(|e| format!("{key}: reading {}: {e}", path.display()))?;
        let lifecycle =
            Lifecycle::parse(&turtle).map_err(|e| format!("{key}: {}: {e}", path.display()))?;
        let name = lifecycle.name().to_string();
        if let Some(existing) = definitions.get(&name) {
            // One vocabulary may be shared by several ledgers, but a name must never
            // silently select a different definition (including the built-in one).
            if existing != &turtle {
                return Err(format!(
                    "{key}: lifecycle `{name}` has conflicting definitions"
                ));
            }
        } else {
            definitions.insert(name.clone(), turtle);
            all.push(lifecycle);
        }
        assignments.insert(ledger.to_string(), name);
    }
    let mut lifecycles = Lifecycles::new(all);
    for (ledger, name) in assignments {
        lifecycles = lifecycles.assign(&ledger, &name);
    }
    Ok(lifecycles)
}

/// Refuse a socket path the kernel cannot bind: `sun_path` bounds it — 104 bytes on macOS,
/// 108 on Linux, the terminator included. `serve` calls this before the store is opened,
/// rather than finding out from a door that dies a moment after the banner says it is
/// serving. A command that only reads [`Settings`] does not: a path it never opens is no
/// reason to refuse it (ledger #1093).
pub fn check_socket_path(socket: &Path) -> Result<(), String> {
    let socket_bytes = socket.as_os_str().len();
    if socket_bytes >= SOCKET_PATH_LIMIT {
        return Err(format!(
            "socket path {} is {socket_bytes} bytes; a Unix socket path must be shorter than \
             {SOCKET_PATH_LIMIT} — set `gonk.socket` (or --socket) to a shorter path",
            socket.display()
        ));
    }
    Ok(())
}

/// The owner-only socket: `--socket`, else `gonk.socket`, else the data home's. Read alone by
/// a command that must work while some OTHER setting is refused (`browse remove` of a root
/// whose directory is gone would otherwise be stopped by that very root).
pub fn socket_for(flags: &Flags, text: &str, homes: &Homes) -> PathBuf {
    flags
        .socket
        .clone()
        .or_else(|| value_for(text, "gonk.socket"))
        .map(|spelled| expand_home(&spelled, &homes.home))
        .unwrap_or_else(|| homes.data.join(SOCKET_NAME))
}

/// Merge flags over the config text into validated [`Settings`].
pub fn settings(flags: &Flags, text: &str, homes: &Homes) -> Result<Settings, String> {
    check_keys(text)?;
    let http = resolve_bind(flags.bind.as_deref(), flags.port, text)?;
    refuse_non_loopback(http)?;
    let public_http = public_http(text, http)?;
    let socket = socket_for(flags, text, homes);
    let quic = quic_bind(flags, text, http)?;
    // ⚠ The socket's LENGTH is not checked here (ledger #1093): every subcommand reads these
    // settings, and one that never opens the socket (`passkey invite`, which has no --socket
    // flag at all) was refused over a long --data-home. `serve` checks it with
    // [`check_socket_path`] before the store is opened.
    let http_ledgers = if !flags.http_ledgers.is_empty() {
        flags.http_ledgers.clone()
    } else {
        let lines = values_for(text, "gonk.http.ledger");
        if lines.is_empty() {
            vec![DEFAULT_LEDGER.to_string()]
        } else {
            lines
        }
    };
    let browse_roots = browse_roots(flags, text, homes)?;
    let browse_github = browse_github(text, &browse_roots)?;
    let harness = crate::packs::Config::parse(
        &values_for(text, crate::packs::DESCRIPTION_KEY),
        &values_for(text, crate::packs::PACK_KEY),
        &values_for(text, crate::packs::FIRINGS_KEY),
        &browse_roots,
        &browse_github,
        &homes.home,
    )?;
    let repositories = crate::git_object::configured(text, &homes.home, &browse_roots)?;
    let mounts = mounts(flags, text, homes)?;
    let mut layers = crate::layer::parse_all(&values_for(text, "gonk.layer"), &homes.home)?;
    if let Some(deny) = layer_deny(text, homes)? {
        let deny = std::sync::Arc::new(deny);
        for binding in &mut layers {
            if binding.role == crate::layer::Role::Offer {
                binding.deny = Some(std::sync::Arc::clone(&deny));
            }
        }
    }
    let view_lines = values_for(text, crate::layers_view::KEY);
    if view_lines.len() > 1 {
        return Err(format!(
            "{} is given {} times: the Layers page reads and posts as ONE identity",
            crate::layers_view::KEY,
            view_lines.len()
        ));
    }
    let local = match values_for(text, crate::layers_view::LOCAL_KEY).as_slice() {
        [] => Vec::new(),
        [line] => crate::layers_view::parse_local(line)?,
        lines => {
            return Err(format!(
                "{} is given {} times: one line, the participants separated by commas",
                crate::layers_view::LOCAL_KEY,
                lines.len()
            ))
        }
    };
    let layers_view = match view_lines.into_iter().next() {
        None if !local.is_empty() => {
            return Err(format!(
                "{} is set and no {} line is: it says whose layer entries are this host's own \
                 side on the Layers page, and there is no Layers page",
                crate::layers_view::LOCAL_KEY,
                crate::layers_view::KEY
            ))
        }
        None => None,
        Some(line) => {
            let mut view = crate::layers_view::parse(&line, &homes.home)?;
            crate::layers_view::check_not_a_binding(&view, &layers)?;
            view.local = local;
            Some(view)
        }
    };
    let inquiry = crate::inquiry::parse_config(
        &values_for(text, crate::inquiry::KEY),
        layers_view.is_some(),
    )?;
    let inquiry_layers = crate::inquiry::parse_layers(
        &values_for(text, crate::inquiry::LAYERS_KEY),
        inquiry.is_some(),
    )?;
    let inquiry_embedding = crate::inquiry::EmbedConfig::parse(
        &values_for(text, crate::inquiry::EMBED_ENDPOINT_KEY),
        &values_for(text, crate::inquiry::EMBED_MODEL_KEY),
        inquiry.is_some(),
    )?;
    let feeds_door = match values_for(text, crate::feeds_join::DOOR_KEY).as_slice() {
        [] => crate::feeds_join::DEFAULT_DOOR.to_string(),
        [line] => crate::feeds_join::parse_door(line)?,
        lines => {
            return Err(format!(
                "{} is given {} times: a server joins one host's public feeds",
                crate::feeds_join::DOOR_KEY,
                lines.len()
            ))
        }
    };
    let onboard = match values_for(text, crate::onboard::KEY).as_slice() {
        [] => None,
        [line] => Some(crate::onboard::parse(
            line,
            &homes.home,
            &homes.config.join("gonk"),
        )?),
        lines => {
            return Err(format!(
                "{} is given {} times: one controller per gonk",
                crate::onboard::KEY,
                lines.len()
            ))
        }
    };
    let onboard = match (
        onboard,
        values_for(text, crate::onboard::DOOR_KEY).as_slice(),
    ) {
        (None, []) => None,
        (None, [_, ..]) => {
            return Err(format!(
                "{} is set and no {} line is: it is the door an onboarding entitlement \
                 advertises, and there is no onboarding controller",
                crate::onboard::DOOR_KEY,
                crate::onboard::KEY
            ))
        }
        (Some(mut config), []) => {
            config.door = crate::onboard::GonkDoor::Default {
                port: quic.addr().map(|a| a.port()),
            };
            Some(config)
        }
        (Some(mut config), [line]) => {
            config.door = crate::onboard::parse_door(line)?;
            Some(config)
        }
        (Some(_), lines) => {
            return Err(format!(
                "{} is given {} times: gonk is reachable at one door",
                crate::onboard::DOOR_KEY,
                lines.len()
            ))
        }
    };
    let explain = explain_tiers(text)?;
    let backup = backup_policy(flags, text, homes)?;
    let review = review_trigger(text, homes)?;
    let anonymous_sparql_budget_ms = crate::budget::anonymous_budget(
        value_for(text, "gonk.http.anonymous_sparql_budget_ms").as_deref(),
    )?;
    let session_max_seconds =
        session_max_seconds(value_for(text, "gonk.http.session_max_hours").as_deref())?;
    let (sessions_max, sessions_per_person) = session_limits(
        value_for(text, "gonk.http.sessions.max").as_deref(),
        value_for(text, "gonk.http.sessions.per_person").as_deref(),
    )?;
    Ok(Settings {
        cache_policy: cache_policy(text)?,
        max_scoped_copy_quads: max_scoped_copy_quads(text)?,
        store_time_budget: store_time_budget(text)?,
        text_index: text_index(text)?,
        prefix_shadow: prefix_shadow(text)?,
        http,
        public_http,
        socket,
        quic,
        http_ledgers,
        lifecycles: ledger_lifecycles(text, homes)?,
        anonymous_sparql_budget_ms,
        session_idle_seconds: session_idle_seconds(
            value_for(text, "gonk.http.session_idle_minutes").as_deref(),
            session_max_seconds,
        )?,
        session_max_seconds,
        sessions_max,
        sessions_per_person,
        browse_roots,
        browse_github,
        harness,
        repositories,
        mounts,
        layers,
        layers_view,
        inquiry,
        inquiry_layers,
        inquiry_embedding,
        feeds_door,
        explain,
        backup,
        review,
        queue: queue_policy(text)?,
        projects: crate::projects::Projects::parse(&values_for(text, crate::projects::KEY))?,
        holder_aliases: crate::holders::HolderAliases::parse(&values_for(
            text,
            crate::holders::KEY,
        ))?,
        access_log: access_log(text)?,
        script_dir: value_for(text, "gonk.script.dir")
            .map(|spelled| expand_home(&spelled, &homes.home))
            .unwrap_or_else(|| homes.data.join(crate::script::DIR_NAME)),
        anonymous_runs_per_minute: crate::budget::anonymous_runs_per_minute(
            value_for(text, "gonk.script.anonymous_runs_per_minute").as_deref(),
        )?,
        sensor_every: crate::sensor::every(value_for(text, crate::sensor::EVERY_KEY).as_deref())?,
        sensor_ledger: crate::sensor::ledger(
            value_for(text, crate::sensor::LEDGER_KEY).as_deref(),
        )?,
        schedules: crate::schedule::parse_config(text)?,
        lapse_every: crate::lapse::every(value_for(text, crate::lapse::EVERY_KEY).as_deref())?,
        constraint: crate::constraint::settings(
            value_for(text, crate::constraint::SAMPLE_KEY).as_deref(),
            value_for(text, crate::constraint::EVERY_KEY).as_deref(),
            value_for(text, crate::constraint::HOST_KEY).as_deref(),
            &values_for(text, crate::constraint::DENY_KEY),
        )?,
        lapse_labels: crate::lapse::labels(&values_for(text, crate::lapse::LABEL_KEY))?,
        decision: crate::decision::Settings::parse(
            value_for(text, crate::decision::LABEL_KEY).as_deref(),
        )?,
        nl_ask: nl_ask(text)?,
        model_calls_per_hour: crate::budget::model_calls_per_hour(
            value_for(text, "gonk.mount.calls_per_hour").as_deref(),
        )?,
        toolbox: toolbox(text, homes)?,
        faces: crate::face::parse_all(&values_for(text, crate::face::KEY), &homes.home)?,
        page_assets: crate::page_assets::PageAssets::parse(
            &values_for(text, crate::page_assets::STYLE_KEY),
            &values_for(text, crate::page_assets::SCRIPT_KEY),
        )?,
        ui_retry: crate::ui_retry::Settings::parse(
            value_for(text, crate::ui_retry::LIMIT_KEY).as_deref(),
            value_for(text, crate::ui_retry::BASE_KEY).as_deref(),
        )?,
        onboard,
    })
}

const CACHE_POLICY_KEY: &str = "gonk.cache.policy";
const CACHE_ENTRIES_KEY: &str = "gonk.cache.max_entries";
const CACHE_BYTES_KEY: &str = "gonk.cache.max_bytes";
const CACHE_PROTECTED_KEY: &str = "gonk.cache.protected_percent";
const CACHE_PARTITION_KEY: &str = "gonk.cache.partition";

/// A cache policy already built and validated by core, ready to install on the hub.
pub struct HubCachePolicy(pub std::sync::Arc<dyn ikigai_core::cache::CachePolicy>);

impl std::fmt::Debug for HubCachePolicy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0.describe())
    }
}

/// Cache keys use strict, single-line TOML values, not the legacy bare-value fallback.
/// A partition is a repeatable inline table, in the config home's line-oriented format.
fn cache_policy(text: &str) -> Result<Option<HubCachePolicy>, String> {
    let mut config = ikigai_core::CacheConfig::default();
    let mut globals = std::collections::BTreeMap::new();
    let mut partitions = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let Some((key, raw)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if !matches!(
            key,
            CACHE_POLICY_KEY
                | CACHE_ENTRIES_KEY
                | CACHE_BYTES_KEY
                | CACHE_PROTECTED_KEY
                | CACHE_PARTITION_KEY
        ) {
            continue;
        }
        let source = format!("{key} on line {}", index + 1);
        if key == CACHE_PARTITION_KEY {
            partitions.push(source.clone());
        } else if let Some(previous) = globals.insert(key, source.clone()) {
            return Err(format!("{source}: already set by {previous}"));
        }
        let mut table = format!("value = {raw}")
            .parse::<toml::Table>()
            .map_err(|error| format!("{source}: {error}"))?;
        let value = table
            .remove("value")
            .ok_or_else(|| format!("{source}: missing value"))?;
        match key {
            CACHE_POLICY_KEY => {
                config.policy = Some(
                    value
                        .try_into()
                        .map_err(|error| format!("{source}: {error}"))?,
                );
            }
            CACHE_PARTITION_KEY => {
                let partition: ikigai_core::PartitionConfig = value
                    .try_into()
                    .map_err(|error| format!("{source}: {error}"))?;
                // Core prints prefixes on the same line as its cache policy. Don't let
                // control characters in a prefix masquerade as additional readout rows.
                if partition.prefix.chars().any(char::is_control) {
                    return Err(format!(
                        "{source}: prefix must not contain control characters"
                    ));
                }
                config.partitions.push(partition);
            }
            _ => {
                let number: u64 = value
                    .try_into()
                    .map_err(|error| format!("{source}: {error}"))?;
                match key {
                    CACHE_ENTRIES_KEY => config.max_entries = Some(number),
                    CACHE_BYTES_KEY => config.max_bytes = Some(number),
                    CACHE_PROTECTED_KEY => config.protected_percent = Some(number),
                    _ => unreachable!("the cache keys were matched above"),
                }
            }
        }
    }
    if globals.is_empty() && partitions.is_empty() {
        return Ok(None);
    }
    config
        .to_policy()
        .map(|policy| Some(HubCachePolicy(policy)))
        .map_err(|error| {
            let message = error.to_string();
            // Core names a partition by index, or a global by field. An aggregate
            // budget refusal names no single partition, so include every contributing line.
            let reason = message.strip_prefix("cache config: ").unwrap_or(&message);
            let policy_location = reason
                .strip_prefix("unknown cache policy ")
                .and_then(|reason| reason.rsplit_once(" (known:"))
                .and_then(|(reason, _)| reason.rsplit_once(" at "))
                .map(|(_, location)| location);
            let partition = reason
                .strip_prefix("partition[")
                .or_else(|| policy_location?.strip_prefix("partition["));
            let partition_line = partition.and_then(|tail| {
                let (index, _) = tail.split_once("].")?;
                partitions.get(index.parse::<usize>().ok()?)
            });
            let global_key = match (policy_location, reason.split_whitespace().next()) {
                (Some("policy"), _) => Some(CACHE_POLICY_KEY),
                (_, Some("max_entries")) => Some(CACHE_ENTRIES_KEY),
                (_, Some("max_bytes")) => Some(CACHE_BYTES_KEY),
                (_, Some("protected_percent")) => Some(CACHE_PROTECTED_KEY),
                _ => None,
            };
            let global_line = global_key.and_then(|key| globals.get(key));
            if let Some(line) = partition_line.or(global_line) {
                format!("{line}: {message}")
            } else {
                let sources = globals
                    .values()
                    .chain(&partitions)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{sources}: {message}")
            }
        })
}

/// `gonk.kernel.prefix_shadow`: `false` (also no line) or `true`, once (ledger #4986). Anything
/// else stops the start, as `gonk.store.text_index` does: a misspelled `true` that left the shadow
/// off would read as a measurement of zero.
fn prefix_shadow(text: &str) -> Result<bool, String> {
    let key = crate::shadow::KEY;
    match values_for(text, key).as_slice() {
        [] => Ok(false),
        [value] if value == "false" => Ok(false),
        [value] if value == "true" => Ok(true),
        [value] => Err(format!(
            "{key} = `{value}` is neither `true` nor `false`; leave it out to keep the \
             consulted-prefix shadow off."
        )),
        lines => Err(format!(
            "{key} is given {} times; say once whether the hub runs the consulted-prefix shadow.",
            lines.len()
        )),
    }
}

/// The key that turns the store's word index of the ledgers off (ledger #4130).
pub const TEXT_INDEX_KEY: &str = "gonk.store.text_index";

/// `gonk.store.text_index`: `true` (also no line) or `false`, once. Anything else stops the
/// start: a misspelled `false` that left the index on, or a misspelled `true` that left it
/// off, would look exactly like the setting in effect.
fn text_index(text: &str) -> Result<bool, String> {
    match values_for(text, TEXT_INDEX_KEY).as_slice() {
        [] => Ok(true),
        [value] if value == "true" => Ok(true),
        [value] if value == "false" => Ok(false),
        [value] => Err(format!(
            "{TEXT_INDEX_KEY} = `{value}` is neither `true` nor `false`; leave it out to keep \
             the ledgers' word index on."
        )),
        lines => Err(format!(
            "{TEXT_INDEX_KEY} is given {} times; say once whether the ledgers are indexed.",
            lines.len()
        )),
    }
}

/// One positive, platform-sized quad count; no line preserves the store's own default.
fn max_scoped_copy_quads(text: &str) -> Result<Option<usize>, String> {
    const KEY: &str = "gonk.store.max_scoped_copy_quads";
    match values_for(text, KEY).as_slice() {
        [] => Ok(None),
        [value] => match value.parse::<usize>() {
            Ok(quads) if quads > 0 => Ok(Some(quads)),
            _ => Err(format!(
                "{KEY} = `{value}` must be a positive whole number of quads no greater than {}.",
                usize::MAX
            )),
        },
        lines => Err(format!(
            "{KEY} is given {} times; set one copy bound for this store.",
            lines.len()
        )),
    }
}

const MAX_OVERDUE_KEY: &str = "gonk.store.max_overdue";
const RESERVE_KEY: &str = "gonk.store.reserve";
const CALLER_SHARE_KEY: &str = "gonk.store.caller_share";
/// The agent lane's slots (ledger #5079, `docs/design/working-reserve.md`); absent is 0, no lane.
pub const AGENT_LANE_KEY: &str = "gonk.store.agent_lane";

fn slot_count(text: &str, key: &str) -> Result<Option<usize>, String> {
    match values_for(text, key).as_slice() {
        [] => Ok(None),
        [value] => value.parse::<usize>().map(Some).map_err(|_| {
            format!(
                "{key} = `{value}` must be a whole number of slots from 0 to {}.",
                usize::MAX
            )
        }),
        lines => Err(format!(
            "{key} is given {} times; set it once.",
            lines.len()
        )),
    }
}

/// Reject clamps of explicit settings. Omitted settings stay the store's defaults, including
/// how they adapt to a changed cap or reserve and how the store labels them in refusals.
fn store_time_budget(text: &str) -> Result<TimeBudget, String> {
    let mut budget = TimeBudget::default();
    if let Some(cap) = slot_count(text, MAX_OVERDUE_KEY)? {
        budget = budget.with_max_overdue(cap);
        if budget.max_overdue() != cap {
            return Err(format!(
                "{MAX_OVERDUE_KEY} = `{cap}` is too small; the store needs at least one evaluation slot."
            ));
        }
    }
    let cap = budget.max_overdue();
    if let Some(reserve) = slot_count(text, RESERVE_KEY)? {
        budget = budget.with_reserve(reserve);
        if budget.reserve() != reserve {
            return Err(format!(
                "{RESERVE_KEY} = `{reserve}` is too large for a cap of {cap}; leave at least one slot for callers."
            ));
        }
    }
    if let Some(lane) = slot_count(text, AGENT_LANE_KEY)? {
        // Refused, never clamped: the store would make every read fail under a lane that
        // leaves the callers' pool nothing, so say so here, naming the key.
        let most = cap.saturating_sub(budget.reserve()).saturating_sub(1);
        if lane > most {
            return Err(format!(
                "{AGENT_LANE_KEY} = `{lane}` is too large for a cap of {cap} with a reserve of {}; \
                 the lane may be at most {most} (the cap less the reserve less 1), so callers \
                 without the agent lane keep a slot. Lower it, or raise {MAX_OVERDUE_KEY}.",
                budget.reserve()
            ));
        }
        budget = budget.with_lane(lane).map_err(|e| {
            format!(
                "{AGENT_LANE_KEY} = `{lane}`: {}",
                crate::budget::in_gonk_keys(&e.to_string())
            )
        })?;
    }
    // The lane before the share (ledger #5079 review): the store clamps a share to the cap less
    // the reserve less the lane, so a share checked before the lane would be cut afterwards
    // with no refusal.
    if let Some(share) = slot_count(text, CALLER_SHARE_KEY)? {
        budget = budget.with_caller_share(share);
        if budget.caller_share() != share {
            let lane = budget.lane();
            let pool = cap - budget.reserve() - lane;
            let reason = if share == 0 {
                "a caller's share must allow at least one slot".to_string()
            } else if lane > 0 {
                format!(
                    "callers have {pool} slots in total after the host reserve and the \
                     {lane} of {AGENT_LANE_KEY}. Lower {CALLER_SHARE_KEY}, lower \
                     {AGENT_LANE_KEY}, or raise {MAX_OVERDUE_KEY}"
                )
            } else {
                format!("callers have {pool} slots in total after the host reserve")
            };
            return Err(format!(
                "{CALLER_SHARE_KEY} = `{share}` is out of range; {reason}."
            ));
        }
    }
    budget.validate().map_err(|e| {
        format!(
            "the store's evaluation limits are not usable: {}",
            crate::budget::in_gonk_keys(&e.to_string())
        )
    })?;
    Ok(budget)
}

/// `gonk.toolbox.dist`: the RDF Toolbox's build directory, `~/`-expanded and checked
/// ([`crate::toolbox::Toolbox::at`]). No line is `None`, and a line naming something that is
/// not a directory is a refusal at start: a toolbox that silently 404s would look exactly like
/// one that was never configured.
fn toolbox(text: &str, homes: &Homes) -> Result<Option<crate::toolbox::Toolbox>, String> {
    match values_for(text, crate::toolbox::KEY).as_slice() {
        [] => Ok(None),
        [line] => crate::toolbox::Toolbox::at(expand_home(line, &homes.home)).map(Some),
        lines => Err(format!(
            "{} is given {} times: the toolbox is one build directory",
            crate::toolbox::KEY,
            lines.len()
        )),
    }
}

/// `gonk.http.session_max_hours`, checked and in seconds: a whole number of hours from 1 to
/// 720 (30 days), absent meaning [`crate::identity::SESSION_SECONDS`] (12 h). Ledger
/// [#3229](http://localhost:1062/l/default/item/3229).
///
/// Two bounds follow from it, both counted from the sign-in and never moved by use (ledger
/// [#3815](http://localhost:1062/l/default/item/3815)):
///
/// - **The session's end**: this long after the sign-in (or the idle bound, whichever comes
///   first), for a session whose grant holds any read scope.
/// - **The write bound**: `min(12 h, this)` after the sign-in. Past it the session keeps only
///   its reads ([`crate::identity::read_only`]) and any store time budget, so it can no longer
///   write, claim or comment, and a fresh sign-in restores the rest. A grant with no read
///   scope ends there.
///
/// Never unbounded: a stolen cookie still reads everything its grant covers for this long, so
/// past 720 is refused, and so is `0`.
///
/// ```
/// use ikigai_gonk::config::session_max_seconds;
/// assert_eq!(session_max_seconds(None), Ok(43_200));
/// assert_eq!(session_max_seconds(Some("240")), Ok(864_000));
/// assert_eq!(session_max_seconds(Some("720")), Ok(2_592_000));
/// for bad in ["0", "721", "-5", "12h", ""] {
///     let refusal = session_max_seconds(Some(bad)).unwrap_err();
///     assert!(refusal.contains("gonk.http.session_max_hours"), "{refusal}");
///     assert!(refusal.contains(&format!("`{bad}`")), "{refusal}");
///     assert!(refusal.contains("from 1 to 720"), "{refusal}");
/// }
/// ```
///
/// # Errors
///
/// When the value is not a whole number of hours from 1 to 720.
pub fn session_max_seconds(value: Option<&str>) -> Result<u64, String> {
    let Some(value) = value else {
        return Ok(crate::identity::SESSION_SECONDS);
    };
    let most = crate::identity::READ_ONLY_SESSION_SECONDS / 3600;
    let write = crate::identity::SESSION_SECONDS / 3600;
    match value.trim().parse::<u64>() {
        Ok(hours) if (1..=most).contains(&hours) => Ok(hours * 3600),
        _ => Err(format!(
            "gonk.http.session_max_hours = `{value}` is not a whole number of hours from 1 to \
             {most} (a passkey session ends that long after its sign-in; its write lapses \
             {write} hours after the sign-in whatever this says)"
        )),
    }
}

/// `gonk.http.session_idle_minutes`, checked and in seconds: a whole number of minutes from 1
/// to the absolute lifetime `max_seconds` ([`session_max_seconds`]) in minutes, absent meaning
/// [`crate::identity::DEFAULT_IDLE_SECONDS`] (an hour). Ledger
/// [#1824](http://localhost:1062/l/default/item/1824).
///
/// The bound is beside the absolute one, never instead of it: past it, it could never be
/// reached, and `0` would end every session at its first request, so both are refused rather
/// than read as "off".
///
/// ```
/// use ikigai_gonk::config::session_idle_seconds;
/// let twelve_hours = 43_200;
/// assert_eq!(session_idle_seconds(None, twelve_hours), Ok(3600));
/// assert_eq!(session_idle_seconds(Some("15"), twelve_hours), Ok(900));
/// assert_eq!(session_idle_seconds(Some("720"), twelve_hours), Ok(43_200));
/// assert_eq!(session_idle_seconds(Some("1440"), 2 * twelve_hours), Ok(86_400));
/// for bad in ["0", "721", "-5", "1h", ""] {
///     let refusal = session_idle_seconds(Some(bad), twelve_hours).unwrap_err();
///     assert!(refusal.contains("gonk.http.session_idle_minutes"), "{refusal}");
///     assert!(refusal.contains("from 1 to 720"), "{refusal}");
/// }
/// ```
///
/// # Errors
///
/// When the value is not a whole number of minutes from 1 to the absolute lifetime.
pub fn session_idle_seconds(value: Option<&str>, max_seconds: u64) -> Result<u64, String> {
    let most = (max_seconds / 60).max(1);
    let Some(value) = value else {
        return Ok(crate::identity::DEFAULT_IDLE_SECONDS.min(most * 60));
    };
    match value.trim().parse::<u64>() {
        Ok(minutes) if (1..=most).contains(&minutes) => Ok(minutes * 60),
        _ => Err(format!(
            "gonk.http.session_idle_minutes = `{value}` is not a whole number of minutes from 1 \
             to {most} (a passkey session with no request for that long ends; it always ends \
             {most} minutes after its sign-in, `gonk.http.session_max_hours`)"
        )),
    }
}

/// `gonk.http.sessions.max` and `gonk.http.sessions.per_person`, checked (ledger #5357): the
/// most passkey sessions the server holds, a whole number from 1 to
/// [`crate::identity::MOST_MAX_SESSIONS`], absent meaning
/// [`crate::identity::DEFAULT_MAX_SESSIONS`]; and the most one person holds, from 1 to the
/// first, absent meaning [`crate::identity::DEFAULT_SESSIONS_PER_PERSON`] (or the first, if
/// that is smaller).
///
/// ```
/// use ikigai_gonk::config::session_limits;
/// assert_eq!(session_limits(None, None), Ok((1024, 8)));
/// assert_eq!(session_limits(Some("4096"), Some("3")), Ok((4096, 3)));
/// assert_eq!(session_limits(Some("4"), None), Ok((4, 4)));
/// for bad in ["0", "65537", "-5", "many", ""] {
///     let refusal = session_limits(Some(bad), None).unwrap_err();
///     assert!(refusal.contains("gonk.http.sessions.max"), "{refusal}");
/// }
/// for bad in ["0", "1025", "x"] {
///     let refusal = session_limits(None, Some(bad)).unwrap_err();
///     assert!(refusal.contains("gonk.http.sessions.per_person"), "{refusal}");
///     assert!(refusal.contains("from 1 to 1024"), "{refusal}");
/// }
/// ```
///
/// # Errors
///
/// When either is not a whole number in its range.
pub fn session_limits(
    max: Option<&str>,
    per_person: Option<&str>,
) -> Result<(usize, usize), String> {
    use crate::identity::{DEFAULT_MAX_SESSIONS, DEFAULT_SESSIONS_PER_PERSON, MOST_MAX_SESSIONS};
    let max = match max {
        None => DEFAULT_MAX_SESSIONS,
        Some(value) => match value.trim().parse::<usize>() {
            Ok(n) if (1..=MOST_MAX_SESSIONS).contains(&n) => n,
            _ => {
                return Err(format!(
                    "gonk.http.sessions.max = `{value}` is not a whole number from 1 to \
                     {MOST_MAX_SESSIONS} (the most passkey sessions the server holds at once)"
                ));
            }
        },
    };
    let per_person = match per_person {
        None => DEFAULT_SESSIONS_PER_PERSON.min(max),
        Some(value) => match value.trim().parse::<usize>() {
            Ok(n) if (1..=max).contains(&n) => n,
            _ => {
                return Err(format!(
                    "gonk.http.sessions.per_person = `{value}` is not a whole number from 1 to \
                     {max} (the most passkey sessions one person holds at once, at most \
                     `gonk.http.sessions.max`)"
                ));
            }
        },
    };
    Ok((max, per_person))
}

/// `gonk.nl.ask`: the model door a draft is asked through. Refused unless it is a provider's
/// door under `urn:llm:`, for the reason the explain providers are: nothing else could resolve.
///
/// ```
/// use ikigai_gonk::config::nl_ask;
/// assert_eq!(nl_ask("").unwrap(), "urn:llm:ask");
/// assert_eq!(nl_ask("gonk.nl.ask = \"urn:llm:coder:ask\"\n").unwrap(), "urn:llm:coder:ask");
/// assert!(nl_ask("gonk.nl.ask = \"urn:llm:\"\n").is_err());
/// assert!(nl_ask("gonk.nl.ask = \"urn:http:x\"\n").is_err());
/// ```
///
/// # Errors
///
/// When the door is not under `urn:llm:` or names no provider.
pub fn nl_ask(text: &str) -> Result<String, String> {
    let Some(spelled) = value_for(text, "gonk.nl.ask") else {
        return Ok(crate::nl::DEFAULT_ASK.to_string());
    };
    let spelled = spelled.trim();
    if !spelled.starts_with(mount::LLM_PREFIX) || spelled.len() == mount::LLM_PREFIX.len() {
        return Err(format!(
            "gonk.nl.ask: `{spelled}` is not a model door under `{}` — the prefix the \
             model's gonk.mount line claims, so nothing else in this process resolves it",
            mount::LLM_PREFIX
        ));
    }
    Ok(spelled.to_string())
}

/// The QUIC door's bind: off with `--no-quic`; `--quic-bind` or `gonk.quic.bind` when either
/// names one; otherwise UDP on every interface at **the HTTP door's port**.
///
/// ★ The port FOLLOWS the HTTP door (ledger #816). It used to be `0.0.0.0:1060` whatever
/// `--port` said, so a scratch gonk on `--port 1070` with an enrolled client tried to bind
/// UDP 1060 beside a live gonk and exited; the gonk Book taught `--quic-bind
/// 127.0.0.1:1070` to dodge it. One port, two protocols, is what 1060 always meant.
///
/// ```
/// use ikigai_gonk::config::{quic_bind, Flags, QuicBind};
/// let http = "127.0.0.1:1070".parse().unwrap();
/// assert_eq!(
///     quic_bind(&Flags::default(), "", http).unwrap(),
///     QuicBind::Default("0.0.0.0:1070".parse().unwrap())
/// );
/// ```
pub fn quic_bind(flags: &Flags, text: &str, http: SocketAddr) -> Result<QuicBind, String> {
    if flags.no_quic {
        return Ok(QuicBind::Off);
    }
    Ok(
        match flags
            .quic_bind
            .clone()
            .or_else(|| value_for(text, "gonk.quic.bind"))
        {
            Some(spelled) => {
                QuicBind::Explicit(parse_bind(&spelled).map_err(|e| format!("quic {e}"))?)
            }
            None => QuicBind::Default(SocketAddr::from(([0, 0, 0, 0], http.port()))),
        },
    )
}

/// The QUIC door's address as `serve` would resolve it from `flags` and the config text —
/// for a command that prints a `quic://host:<port>` line and must name the port the server
/// listens on (`client add`). `None` with `--no-quic`.
pub fn quic_addr(flags: &Flags, text: &str) -> Result<Option<SocketAddr>, String> {
    let http = resolve_bind(flags.bind.as_deref(), flags.port, text)?;
    Ok(quic_bind(flags, text, http)?.addr())
}

/// `gonk.log.access`: the access log is ON unless a line turns it off (ledger #739).
///
/// On by default because the case it exists for is the one nobody planned: a demo that
/// slowed down, diagnosed afterwards from a log that had to be running already. A value that
/// is neither word is refused rather than read as either — the same rule as
/// `gonk.review.arm`, for a setting whose silent misreading is exactly the missing log.
fn access_log(text: &str) -> Result<bool, String> {
    match value_for(text, "gonk.log.access").as_deref() {
        None | Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(other) => Err(format!(
            "gonk.log.access = `{other}` is neither `true` nor `false`"
        )),
    }
}

/// The review queue, from `gonk.review.*` — `None` unless `gonk.review.space` names one.
///
/// ★ **One line is the whole switch**, the shape `gonk.mount` established: with no
/// `gonk.review.space` this server binds no space, offers no `urn:iki:gonk:review:pass`,
/// and serves exactly the catalog it served before. A queue nothing can fill would be an
/// over-offer, which the module recipe calls the worse direction.
///
/// ⚠ `gonk.review.grant` is READ whether or not anything runs under it. It is printed by
/// the banner so an operator can see the authority they wrote down, and it is refused early
/// if `grants.json` cannot honor it — a grant that is a typo should not first be noticed
/// on the day the drainer is armed.
///
/// ★★ **`gonk.review.arm` is the second of two facts, and neither is implicit.** Naming a
/// grant is deliberately NOT arming: this server spent a release inviting operators to write
/// one down *so they could see it* (this doc said so, and so did the README), and a line
/// written under that invitation must not silently start spending inference on every commit.
/// So arming takes its own word — and `arm` without a usable grant is a startup refusal
/// rather than a server that quietly reviews nothing (`main`, [`crate::trigger::arm`]).
fn review_trigger(text: &str, homes: &Homes) -> Result<Option<crate::trigger::Trigger>, String> {
    let Some(space) = value_for(text, "gonk.review.space") else {
        if value_for(text, "gonk.review.arm").is_some() {
            return Err(
                "gonk.review.arm is set and gonk.review.space is not: there is no \
                        queue to arm. Name the space first"
                    .to_string(),
            );
        }
        return Ok(None);
    };
    crate::trigger::check_space_name(&space)?;
    let root = value_for(text, "gonk.review.root")
        .map(|spelled| expand_home(&spelled, &homes.home))
        .unwrap_or_else(|| homes.data.join(crate::trigger::SPACES_DIR));
    let grant = value_for(text, "gonk.review.grant");
    let arm = match value_for(text, "gonk.review.arm").as_deref() {
        None => false,
        Some("true") => true,
        Some("false") => false,
        Some(other) => {
            return Err(format!(
                "gonk.review.arm = `{other}` is neither `true` nor `false`. It decides \
                 whether this server runs review passes unattended, so it is not a setting \
                 to guess at"
            ))
        }
    };
    let trigger = crate::trigger::Trigger {
        space,
        grant,
        root,
        arm,
    };
    crate::trigger::refuse_cap_file(&trigger)?;
    Ok(Some(trigger))
}

/// The backup rotation, from flags then config then the defaults Brian's requirement
/// states: every 24 hours, keep the last five, under the data home beside the store.
///
/// ★ **The default is ON.** A backup feature that has to be switched on is a backup feature
/// that is off on the machine that needed it, and this dataset is the system of record for
/// the whole workflow. `--no-backup` and `gonk.backup.every = "off"` are how an operator
/// says otherwise, and the banner and `urn:iki:gonk:backup:status` both say which it is.
fn backup_policy(flags: &Flags, text: &str, homes: &Homes) -> Result<BackupPolicy, String> {
    let dir = value_for(text, "gonk.backup.dir")
        .map(|spelled| expand_home(&spelled, &homes.home))
        .unwrap_or_else(|| homes.data.join(BACKUP_DIR_NAME));
    let keep = match value_for(text, "gonk.backup.keep") {
        None => DEFAULT_BACKUP_KEEP,
        Some(spelled) => spelled
            .parse()
            .ok()
            .filter(|keep| *keep > 0)
            .ok_or_else(|| {
                format!(
                    "gonk.backup.keep: `{spelled}` is not a count of archives to keep (1 or \
                     more). To stop taking backups set `gonk.backup.every = \"off\"`; a \
                     rotation that keeps zero would delete the backup it just took"
                )
            })?,
    };
    let every = if flags.no_backup {
        None
    } else {
        match value_for(text, "gonk.backup.every") {
            None => Some(DEFAULT_BACKUP_EVERY),
            Some(spelled) if spelled.trim().eq_ignore_ascii_case("off") => None,
            Some(spelled) => Some(parse_every(&spelled)?),
        }
    };
    let rehearse = match value_for(text, crate::backup::rehearse::KEY) {
        None => None,
        Some(spelled) => {
            let cadence = crate::backup::rehearse::Cadence::parse(&spelled)?;
            // Only a scheduled backup is rehearsed: a key that would never act is refused,
            // rather than read as a promise.
            if cadence.is_some() && every.is_none() {
                return Err(format!(
                    "{}: `{spelled}` rehearses scheduled backups, and no backup is scheduled \
                     (gonk.backup.every = \"off\" or --no-backup). Schedule backups, or remove \
                     the key (or set it to \"off\")",
                    crate::backup::rehearse::KEY
                ));
            }
            cadence
        }
    };
    Ok(BackupPolicy {
        dir,
        keep,
        every,
        rehearse,
    })
}

/// A cadence in `ikigai-time`'s own compact grammar (`30m`, `6h`, `24h`), checked HERE so a
/// spelling this server cannot obey stops it rather than producing a job that never fires.
///
/// ⚠ Not `xsd:duration`: `ikigai-time` parses `1m`/`2h`, not `PT1M`, and the error says so
/// rather than leaving an operator to discover which grammar this is.
fn parse_every(spelled: &str) -> Result<Duration, String> {
    let schedule = ikigai_time::parse_schedule(spelled).map_err(|e| {
        format!(
            "gonk.backup.every: {e} — a duration like `24h`, `6h` or `30m`, or `off` to take \
             no scheduled backups"
        )
    })?;
    let interval = schedule.interval();
    // A cadence under a minute is a typo with a filesystem cost: every tick writes an
    // archive and prunes the rotation, so `24s` for `24h` would churn the disk and roll
    // the whole keep-five window past in two minutes.
    if interval < Duration::from_secs(60) {
        return Err(format!(
            "gonk.backup.every: `{spelled}` is under a minute. Every tick writes an archive \
             and prunes the rotation, so a cadence that short destroys the history it is \
             meant to keep — did you mean `{spelled}` with `h` rather than `s`?"
        ));
    }
    Ok(interval)
}

/// The mounted peers, from flags then config — one [`crate::mount::parse`] per line, at most
/// one mount per prefix, LONGEST prefix first, as the cli orders its mounts: a mount nested
/// under another (`urn:dash:panel:` under `urn:dash:`) is composed in front of it, so it
/// answers for its own names.
fn mounts(flags: &Flags, text: &str, homes: &Homes) -> Result<Vec<Mount>, String> {
    let lines = if flags.mounts.is_empty() {
        values_for(text, "gonk.mount")
    } else {
        flags.mounts.clone()
    };
    let mut mounts: Vec<Mount> = Vec::new();
    for line in lines {
        let mount = mount::parse(&line, &homes.home)?;
        if mounts.iter().any(|seen| seen.prefix == mount.prefix) {
            return Err(format!(
                "gonk.mount `{}`: `{}` is mounted twice — one prefix, one peer",
                line, mount.prefix
            ));
        }
        mounts.push(mount);
    }
    // Stable, so lines of equal length keep the order they were written in.
    mounts.sort_by_key(|mount| std::cmp::Reverse(mount.prefix.len()));
    Ok(mounts)
}

/// The explanation tiers, from the config over [`ExplainTiers::default`].
///
/// A provider outside `urn:llm:` is refused here rather than at the first derivation: the
/// explanation families derive through the model's `gonk.mount` line, under `urn:llm:`, so
/// such a provider would not reach the model — and the symptom, an `Unresolved` in the middle of an
/// explain, would read as a peer problem rather than as the typo it is.
fn explain_tiers(text: &str) -> Result<ExplainTiers, String> {
    let mut tiers = ExplainTiers::default();
    for (kind, tier) in [
        ("file", &mut tiers.file),
        ("dir", &mut tiers.dir),
        ("review", &mut tiers.review),
        ("pr", &mut tiers.pr),
    ] {
        if let Some(provider) = value_for(text, &format!("gonk.explain.{kind}.provider")) {
            // A bare `urn:llm:` names no provider: refused here as `gonk.review.judge` refuses
            // it, rather than becoming an `Unresolved` in the middle of an explain.
            if !provider.starts_with(mount::LLM_PREFIX) || provider.len() == mount::LLM_PREFIX.len()
            {
                return Err(format!(
                    "gonk.explain.{kind}.provider: `{provider}` is not a provider under \
                     `{}` — the prefix the model's gonk.mount line claims, so nothing else \
                     in this process resolves it",
                    mount::LLM_PREFIX
                ));
            }
            tier.provider = provider;
        }
        if let Some(spelled) = value_for(text, &format!("gonk.explain.{kind}.max_tokens")) {
            tier.max_tokens = spelled.parse().ok().filter(|t| *t > 0).ok_or_else(|| {
                format!("gonk.explain.{kind}.max_tokens: `{spelled}` is not a token count")
            })?;
        }
    }
    if let Some(spelled) = value_for(text, "gonk.explain.max_prompt_bytes") {
        tiers.max_prompt_bytes = spelled.parse().ok().filter(|b| *b > 0).ok_or_else(|| {
            format!("gonk.explain.max_prompt_bytes: `{spelled}` is not a byte count")
        })?;
    }
    if let Some(spelled) = value_for(text, "gonk.review.judge") {
        tiers.judge = judge_provider(&spelled)?;
    }
    if let Some(spelled) = value_for(text, "gonk.review.judge_max_tokens") {
        tiers.judge_max_tokens =
            spelled
                .trim()
                .parse()
                .ok()
                .filter(|t| *t > 0)
                .ok_or_else(|| {
                    format!(
                    "gonk.review.judge_max_tokens: `{spelled}` is not a token count — a positive \
                     whole number, the judge's ceiling for one call"
                )
                })?;
    }
    Ok(tiers)
}

/// `gonk.review.judge`: a provider under `urn:llm:`, or `off` for no judge.
///
/// ⚠ An empty value is refused rather than read as `off`: switching off a check that confirms
/// or refutes every serious finding is a word an operator writes, not a blank they leave.
fn judge_provider(spelled: &str) -> Result<Option<String>, String> {
    let spelled = spelled.trim();
    if spelled.eq_ignore_ascii_case("off") {
        return Ok(None);
    }
    if !spelled.starts_with(mount::LLM_PREFIX) || spelled.len() == mount::LLM_PREFIX.len() {
        return Err(format!(
            "gonk.review.judge: `{spelled}` is neither a provider under `{}` — the prefix \
             the model's gonk.mount line claims, so nothing else in this process resolves it — nor \
             `off`, which runs review passes with no judge",
            mount::LLM_PREFIX
        ));
    }
    Ok(Some(spelled.to_string()))
}

/// The browsable roots, from flags then config — `name=path` per line, `~/`-expanded, the
/// name checked the way `ikigai-browse` checks it (which it does by panicking) and the
/// directory required to exist.
///
/// ★ **A root that is not there is refused, not skipped.** A missing directory is the shape
/// of a typo or a moved checkout, and the symptom of skipping it is a resolution MISS on
/// `urn:repo:<name>:tree` — which is what an unconfigured root looks like too, so the operator
/// would be told nothing at all.
fn browse_roots(
    flags: &Flags,
    text: &str,
    homes: &Homes,
) -> Result<Vec<(String, PathBuf)>, String> {
    let lines = if flags.browse_roots.is_empty() {
        values_for(text, "gonk.browse.root")
    } else {
        flags.browse_roots.clone()
    };
    let mut roots: Vec<(String, PathBuf)> = Vec::new();
    for line in lines {
        let (name, path) = line.split_once('=').ok_or_else(|| {
            format!("browse root `{line}`: expected <name>=<path>, e.g. core=~/git/ikigai-core")
        })?;
        let (name, path) = (name.trim(), path.trim());
        crate::browse::check_root_name(name)?;
        if roots.iter().any(|(seen, _)| seen == name) {
            return Err(format!(
                "browse root `{name}` is named twice — one name, one directory"
            ));
        }
        let dir = expand_home(path, &homes.home);
        if !dir.is_dir() {
            return Err(format!(
                "browse root `{name}`: {} is not a directory",
                dir.display()
            ));
        }
        roots.push((name.to_string(), dir));
    }
    Ok(roots)
}

/// The `gonk.browse.github` lines: `<root>=<repository>`, the repository in any form
/// [`crate::github::override_repository`] reads.
///
/// ★ Refused, not skipped, when the root is not one this server serves, when the repository is
/// not one on GitHub, or when a root is named twice: an override that silently did nothing
/// would look exactly like one that is in effect.
fn browse_github(text: &str, roots: &[(String, PathBuf)]) -> Result<Vec<(String, String)>, String> {
    let key = crate::github::OVERRIDE_KEY;
    let mut overrides: Vec<(String, String)> = Vec::new();
    for line in values_for(text, key) {
        let (root, value) = line.split_once('=').ok_or_else(|| {
            format!("{key} `{line}`: expected <root>=<repository>, e.g. core=ikigai-rs/ikigai-core")
        })?;
        let (root, value) = (root.trim(), value.trim());
        if !roots.iter().any(|(name, _)| name == root) {
            return Err(format!(
                "{key} `{line}`: `{root}` is not a browse root this server serves                  (gonk.browse.root)"
            ));
        }
        if overrides.iter().any(|(seen, _)| seen == root) {
            return Err(format!(
                "{key}: browse root `{root}` is named twice — one root, one repository"
            ));
        }
        let repository = crate::github::override_repository(value).ok_or_else(|| {
            format!(
                "{key} `{line}`: `{value}` is not a repository on GitHub (owner/repo,                  https://github.com/owner/repo, or git@github.com:owner/repo.git)"
            )
        })?;
        overrides.push((root.to_string(), repository));
    }
    Ok(overrides)
}

/// Parse an `IP:PORT` socket address — an IP, not a hostname: a bind is a listening
/// posture, and a posture should not depend on what a resolver says today.
pub fn parse_bind(spelled: &str) -> Result<SocketAddr, String> {
    spelled.parse().map_err(|_| {
        format!("bind `{spelled}`: expected IP:PORT (e.g. 127.0.0.1:1062, [::1]:1062)")
    })
}

/// The HTTP door's address, from flags then config then the default — standalone
/// `ikigai-web`'s rule with `gonk.` keys. `bind` and `port` are one setting spelled two ways,
/// so both at one level is an error; a port alone always means loopback.
pub fn resolve_bind(
    bind_flag: Option<&str>,
    port_flag: Option<u16>,
    text: &str,
) -> Result<SocketAddr, String> {
    if bind_flag.is_some() && port_flag.is_some() {
        return Err("--bind and --port conflict — --bind names the full IP:PORT".to_string());
    }
    let bind_key = value_for(text, "gonk.bind");
    let port_key = value_for(text, "gonk.port");
    if bind_key.is_some() && port_key.is_some() {
        return Err(
            "config sets both `gonk.bind` and `gonk.port` — they are one setting spelled two \
             ways; keep `gonk.bind` and drop `gonk.port`"
                .to_string(),
        );
    }
    if let Some(spelled) = bind_flag {
        return parse_bind(spelled);
    }
    if let Some(port) = port_flag {
        return Ok(SocketAddr::from(([127, 0, 0, 1], port)));
    }
    if let Some(spelled) = bind_key {
        return parse_bind(&spelled).map_err(|e| format!("gonk.{e}"));
    }
    if let Some(port) = port_key {
        let port: u16 = port
            .parse()
            .map_err(|_| format!("gonk.port: `{port}` is not a port number"))?;
        return Ok(SocketAddr::from(([127, 0, 0, 1], port)));
    }
    Ok(SocketAddr::from(([127, 0, 0, 1], DEFAULT_PORT)))
}

/// The public HTTP listener (ledger #4367): a SECOND loopback listener only a TLS proxy points
/// at (`tailscale serve`), answering as `origin`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicHttp {
    /// The `https://` origin a browser reaches through the proxy, normalized: lowercase, no
    /// trailing `/`, no path (`https://box.tail1.ts.net`).
    pub origin: String,
    /// The loopback address the proxy forwards to.
    pub bind: SocketAddr,
}

/// `gonk.http.public_origin` and `gonk.http.public_bind`, both or neither: an `https://` origin
/// with a host and nothing else, and a loopback address that is not the local door's.
///
/// ```
/// use ikigai_gonk::config::public_http;
/// let local = "127.0.0.1:1062".parse().unwrap();
/// assert_eq!(public_http("", local), Ok(None));
/// let both = "gonk.http.public_origin = \"https://Box.tail1.ts.net/\"\n\
///             gonk.http.public_bind = \"127.0.0.1:1063\"\n";
/// let public = public_http(both, local).unwrap().unwrap();
/// assert_eq!(public.origin, "https://box.tail1.ts.net");
/// assert!(public_http("gonk.http.public_bind = \"127.0.0.1:1063\"\n", local).is_err());
/// ```
pub fn public_http(text: &str, local: SocketAddr) -> Result<Option<PublicHttp>, String> {
    let origin = value_for(text, "gonk.http.public_origin");
    let bind = value_for(text, "gonk.http.public_bind");
    let (origin, bind) = match (origin, bind) {
        (None, None) => return Ok(None),
        (Some(_), None) => {
            return Err(
                "gonk.http.public_origin is set without gonk.http.public_bind: the \
                 public origin is served on its own loopback port, the one the TLS proxy \
                 forwards to — add `gonk.http.public_bind = \"127.0.0.1:<port>\"`"
                    .to_string(),
            )
        }
        (None, Some(_)) => {
            return Err(
                "gonk.http.public_bind is set without gonk.http.public_origin: the \
                 public listener needs the `https://` origin browsers reach it at — add \
                 `gonk.http.public_origin = \"https://<host>\"`"
                    .to_string(),
            )
        }
        (Some(origin), Some(bind)) => (origin, bind),
    };
    let origin = public_origin(&origin)?;
    let bind: SocketAddr = bind.trim().parse().map_err(|_| {
        format!(
            "gonk.http.public_bind: `{bind}` is not an address and port such as \
             `127.0.0.1:1063`"
        )
    })?;
    if !crate::doors::is_loopback(bind.ip()) {
        return Err(format!(
            "gonk.http.public_bind: refusing {bind}, which is not loopback — the public \
             listener is reached only through a TLS proxy on this machine (`tailscale serve`), \
             so it binds 127.0.0.1 or [::1] like the HTTP door"
        ));
    }
    if bind.port() == 0 || bind == local {
        return Err(format!(
            "gonk.http.public_bind: `{bind}` must be a port of its own, not 0 and not the HTTP \
             door's {local}: the listener a request arrives on is what tells a proxied request \
             from a local process"
        ));
    }
    Ok(Some(PublicHttp { origin, bind }))
}

/// `spelled` as an `https://<host>[:port]` origin, or why it is not one.
fn public_origin(spelled: &str) -> Result<String, String> {
    let lower = spelled.trim().to_ascii_lowercase();
    let Some(authority) = lower.strip_prefix("https://") else {
        return Err(format!(
            "gonk.http.public_origin: `{spelled}` is not an `https://` origin — a passkey and \
             the `Secure` session cookie need TLS, which the proxy in front of gonk provides"
        ));
    };
    let authority = authority.strip_suffix('/').unwrap_or(authority);
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let host_ok = !host.is_empty()
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
        && host.parse::<std::net::IpAddr>().is_err()
        && host != "localhost";
    let port_ok = port.is_none_or(|p| p.parse::<u16>().is_ok_and(|p| p != 0));
    if !host_ok || !port_ok {
        return Err(format!(
            "gonk.http.public_origin: `{spelled}` is not an origin such as \
             `https://box.tail1.ts.net` — a scheme and a DNS host name (not an IP address, \
             not `localhost`), an optional port, and no path, query or user"
        ));
    }
    Ok(format!("https://{authority}"))
}

/// ★ **The HTTP door binds loopback, or the server does not start.**
///
/// It is unauthenticated: it grants READ on its ledgers to whatever reaches it (and write to
/// nothing, ledger #1687), and on loopback that is this machine's own processes. On a LAN it would be everyone on
/// the LAN, with the same grant — and HTTP to a LAN cannot do WebAuthn either (no secure
/// context), so nothing could be layered on it to tell callers apart. A warning would scroll
/// past in a launchd log while the door stayed open; a refusal is legible and has a fix, the
/// QUIC door, which authenticates every connection.
pub fn refuse_non_loopback(addr: SocketAddr) -> Result<(), String> {
    if crate::doors::is_loopback(addr.ip()) {
        return Ok(());
    }
    Err(format!(
        "refusing to serve HTTP on {addr}: the HTTP door is unauthenticated — it grants read \
         on its ledgers to whoever reaches it — so it binds loopback only \
         (127.0.0.1 or [::1]). To reach gonk from another machine, use the QUIC door, which \
         admits a connection only by a client certificate enrolled with `ikigai-gonk client \
         add`."
    ))
}

/// Refuse any `gonk.*` key this server does not read, and any `gonk.` line that is not a
/// `key = value` line at all.
///
/// ⚠ The second half matters because [`lines`] skips a line with no `=` — so
/// `gonk.backup.every "off"`, a TOML typo, would otherwise be dropped before the key check
/// saw it, and the default schedule would run while the operator believes it is off.
fn check_keys(text: &str) -> Result<(), String> {
    if let Some(line) = text
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("gonk.") && !line.contains('='))
    {
        return Err(format!(
            "config line `{line}` is not a `key = value` line — this server reads \
             `gonk.<key> = \"<value>\"`, so as written it would be silently ignored"
        ));
    }
    let unknown: Vec<&str> = lines(text)
        .map(|(name, _)| name)
        .filter(|name| name.starts_with("gonk.") && !known_key(name))
        .collect();
    if unknown.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "unknown config key(s): {} — this server reads {}",
            unknown.join(", "),
            KEYS.join(", ")
        ))
    }
}

fn known_key(name: &str) -> bool {
    KEYS.contains(&name) || name.starts_with(crate::schedule::CONFIG_PREFIX)
}

/// `~/`-expansion against `home`.
pub(crate) fn expand_home(spelled: &str, home: &Path) -> PathBuf {
    match spelled.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(spelled),
    }
}

/// The first `key = value` line for `key`, unquoted.
fn value_for(text: &str, key: &str) -> Option<String> {
    lines(text).find(|(name, _)| *name == key).map(|(_, v)| v)
}

/// Every `key = value` line for `key`, in file order.
/// `gonk.layer.deny = "<path>"`: the operator's deny file for offers ([`crate::egress::DenyList`],
/// ledger #1745), read at start. Given once at most; a file that is named and cannot be read
/// stops the server.
fn layer_deny(text: &str, homes: &Homes) -> Result<Option<crate::egress::DenyList>, String> {
    let lines = values_for(text, "gonk.layer.deny");
    match lines.as_slice() {
        [] => Ok(None),
        [path] => crate::egress::DenyList::load(&expand_home(path, &homes.home)).map(Some),
        _ => Err(format!(
            "gonk.layer.deny is given {} times: one deny file, one pattern per line",
            lines.len()
        )),
    }
}

pub(crate) fn values_for(text: &str, key: &str) -> Vec<String> {
    lines(text)
        .filter(|(name, _)| *name == key)
        .map(|(_, v)| v)
        .collect()
}

/// Every `key = value` line, in file order, the value read by TOML's own rules (ledger #2129):
/// a quoted string is the string, so a `#` after it starts a comment and one inside it is
/// text; an integer or a boolean is its spelling. A value TOML refuses (a bare token such as
/// `core=~/x`) keeps what it always had: the text up to a `#`, quotes trimmed.
fn lines(text: &str) -> impl Iterator<Item = (&str, String)> + '_ {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.trim(), toml_value(value)))
}

/// One line's value, parsed as the value of a one-key TOML document.
fn toml_value(value: &str) -> String {
    match format!("v = {value}").parse::<toml::Table>() {
        Ok(mut table) => match table.remove("v") {
            Some(toml::Value::String(text)) => text,
            Some(other) => other.to_string(),
            None => String::new(),
        },
        Err(_) => value
            .split('#')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches(['"', '\''])
            .trim()
            .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn homes() -> Homes {
        Homes {
            home: PathBuf::from("/home/u"),
            config: PathBuf::from("/home/u/.config/ikigai"),
            data: PathBuf::from("/home/u/.ikigai"),
        }
    }

    fn addr(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    #[test]
    fn named_schedule_is_accepted_at_startup() {
        let config = r#"gonk.schedule.upkeep = "every=1h ledger=crew labels=upkeep,maintenance""#;
        settings(&Flags::default(), config, &homes()).unwrap();
    }

    #[test]
    fn malformed_named_schedule_refuses_startup_and_names_the_line() {
        for (line, reason) in [
            (
                r#"gonk.schedule.n = "every=59s ledger=crew labels=work""#,
                "at least one minute",
            ),
            (
                r#"gonk.schedule.n = "every=1h ledger=crew labels=work,""#,
                "not a valid label",
            ),
            (
                r#"gonk.schedule.n = "every=1h ledger=crew labels=work when=script""#,
                "harness-*",
            ),
            (
                r#"gonk.schedule.n = "every=1h ledger=crew labels=work execute=command""#,
                "unknown field",
            ),
            (
                r#"gonk.schedule.n = "every=1h ledger=crew labels=work"#,
                "quoted",
            ),
            (
                r#"gonk.schedule.n = "every=1h labels=work""#,
                "missing ledger",
            ),
        ] {
            let error = settings(&Flags::default(), line, &homes()).unwrap_err();
            assert!(error.contains(line) && error.contains(reason), "{error}");
        }
        let line = r#"gonk.schedule.n = "every=1h ledger=crew labels=work""#;
        let twice = format!("{line}\n{line}");
        let error = settings(&Flags::default(), &twice, &homes()).unwrap_err();
        assert!(
            error.contains(line) && error.contains("already declared"),
            "{error}"
        );
    }

    /// Ledger #1907: a `gonk.browse.github` line names a SERVED root's repository on GitHub,
    /// normalized, and every shape that would silently do nothing is refused at start.
    #[test]
    fn a_browse_github_line_names_a_served_roots_repository_or_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = format!("gonk.browse.root = \"core={}\"\n", dir.path().display());
        let with = |line: &str| settings(&Flags::default(), &format!("{root}{line}\n"), &homes());
        assert!(with("").unwrap().browse_github.is_empty());
        for value in [
            "ikigai-rs/ikigai-core",
            "git@github.com:ikigai-rs/ikigai-core.git",
            "https://token@github.com/ikigai-rs/ikigai-core",
        ] {
            assert_eq!(
                with(&format!("gonk.browse.github = \"core={value}\""))
                    .unwrap()
                    .browse_github,
                vec![(
                    "core".to_string(),
                    "https://github.com/ikigai-rs/ikigai-core".to_string()
                )],
                "{value}"
            );
        }
        for (line, says) in [
            ("gonk.browse.github = \"other=o/r\"", "not a browse root"),
            (
                "gonk.browse.github = \"core=https://gitlab.com/o/r\"",
                "not a repository on GitHub",
            ),
            (
                "gonk.browse.github = \"core\"",
                "expected <root>=<repository>",
            ),
            (
                "gonk.browse.github = \"core=o/r\"\ngonk.browse.github = \"core=o/s\"",
                "named twice",
            ),
        ] {
            let refused = with(line).map(|_| ()).unwrap_err();
            assert!(refused.contains(says), "{line}: {refused}");
        }
    }

    /// Ledger #3232: the README's "Linking Git evidence to code" example, exactly as written,
    /// starts the server through `settings` (the path taken at start, where `check_keys` runs
    /// before the repository map is read) and reaches `repositories`.
    #[test]
    fn the_documented_repository_map_is_accepted_at_start() {
        let readme = include_str!("../README.md");
        let section = readme
            .split("Configure local clones and optional web URL templates in `config.toml`:")
            .nth(1)
            .expect("the README's repository-map section");
        let block = section
            .split("```toml\n")
            .nth(1)
            .and_then(|rest| rest.split("```").next())
            .expect("the section's toml block");
        for key in [
            "gonk.repository =",
            "gonk.repository.commit =",
            "gonk.repository.blob =",
            "gonk.repository.file =",
        ] {
            assert!(block.contains(key), "the example sets {key}");
        }
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("git/ikigai-core")).unwrap();
        let homes = Homes {
            home: home.path().to_path_buf(),
            ..homes()
        };
        let settings = settings(&Flags::default(), block, &homes).unwrap();
        let [repository] = settings.repositories.as_slice() else {
            panic!("one repository, got {:?}", settings.repositories.len());
        };
        assert_eq!(repository.name, "core");
        assert_eq!(
            repository.dir,
            home.path().join("git/ikigai-core").canonicalize().unwrap()
        );
        assert_eq!(
            repository.commit.as_deref(),
            Some("https://github.com/ikigai-rs/ikigai-core/commit/{sha}")
        );
        assert_eq!(
            repository.blob.as_deref(),
            Some("https://github.com/ikigai-rs/ikigai-core/blob/{commit}/{path}")
        );
        // Ledger #3238: the working-tree file template, read through `settings` the same way.
        assert_eq!(
            repository.file.as_deref(),
            Some("https://github.com/ikigai-rs/ikigai-core/blob/HEAD/{path}")
        );
    }

    #[test]
    fn project_lines_declare_membership_and_refuse_bad_names() {
        let text = "gonk.project = \"work default,crew\"\ngonk.project = \"work review\"\n";
        let read = settings(&Flags::default(), text, &homes()).unwrap();
        assert_eq!(
            read.projects
                .resolve(Some("work"), None)
                .unwrap()
                .as_deref(),
            Some("default,crew,review")
        );
        assert!(
            settings(&Flags::default(), "gonk.project = \"Bad crew\"", &homes())
                .unwrap_err()
                .contains("gonk.project")
        );
    }

    /// Ledger #3034: a bad rule stops the server at start, naming the line.
    #[test]
    fn a_holder_alias_line_is_read_or_stops_the_start_naming_it() {
        let with = |text: &str| settings(&Flags::default(), text, &homes());
        assert!(with("").unwrap().holder_aliases.is_empty());
        let read = with(
            "gonk.holder.alias = \"a -> b before 2026-10-21\"\ngonk.holder.alias = \"a -> c\"\n",
        )
        .unwrap();
        assert_eq!(read.holder_aliases.signers("c"), ["c", "a"]);
        let refused = with("gonk.holder.alias = \"a b\"\n")
            .map(|_| ())
            .unwrap_err();
        assert!(refused.contains("gonk.holder.alias = \"a b\""), "{refused}");
    }

    /// Ledger #496: absent, the line means exactly `DEFAULT_QUEUE_SERIOUS`; present, it is
    /// the words as written; and the two shapes that are wrong on their face are refused
    /// here, before there is a contract to check the words against.
    #[test]
    fn the_serious_set_defaults_and_is_parsed_and_the_face_wrong_shapes_are_refused() {
        let absent = settings(&Flags::default(), "", &homes()).unwrap();
        assert_eq!(absent.queue, QueuePolicy::default());
        assert!(!absent.queue.configured);
        assert_eq!(
            absent.queue.serious.join(","),
            DEFAULT_QUEUE_SERIOUS,
            "the default is the documented line, verbatim"
        );
        // ★ Unrated is queued under every policy; a word is queued only when it is serious.
        assert!(absent.queue.queues(None));
        let first = absent.queue.serious[0].clone();
        assert!(absent.queue.queues(Some(&first)));
        assert!(absent.queue.is_serious(&first));
        assert!(!absent.queue.queues(Some("whatever")));
        assert!(!absent.queue.is_serious("whatever"));

        let one = settings(
            &Flags::default(),
            "gonk.queue.serious = \" alpha , beta \"",
            &homes(),
        )
        .unwrap();
        assert_eq!(one.queue.serious, ["alpha", "beta"]);
        assert!(one.queue.configured);

        let empty =
            settings(&Flags::default(), "gonk.queue.serious = \",\"", &homes()).unwrap_err();
        assert!(empty.contains("names no severity"), "{empty}");
        assert!(empty.contains(DEFAULT_QUEUE_SERIOUS), "{empty}");

        let twice = settings(
            &Flags::default(),
            "gonk.queue.serious = \"alpha,alpha\"",
            &homes(),
        )
        .unwrap_err();
        assert!(twice.contains("names `alpha` twice"), "{twice}");
    }

    /// Ledger #739: the access log is on unless a line says `false`, and a value that is
    /// neither word is refused rather than read as either.
    #[test]
    fn the_anonymous_sparql_budget_defaults_to_one_second_and_is_bounded() {
        let budget = |text: &str| {
            settings(&Flags::default(), text, &homes()).map(|s| s.anonymous_sparql_budget_ms)
        };
        assert_eq!(budget(""), Ok(1000));
        assert_eq!(
            budget("gonk.http.anonymous_sparql_budget_ms = 250"),
            Ok(250)
        );
        assert_eq!(
            budget("gonk.http.anonymous_sparql_budget_ms = \"5000\""),
            Ok(5000)
        );
        for bad in ["0", "5001", "1s", "-1"] {
            let refused =
                budget(&format!("gonk.http.anonymous_sparql_budget_ms = {bad}")).unwrap_err();
            assert!(refused.contains("from 1 to 5000"), "{bad}: {refused}");
        }
    }

    /// Ledger #1210: the anonymous run rate defaults to 30 a minute, takes any whole number
    /// (0 for none), and refuses anything else rather than reading it as the default.
    #[test]
    fn the_anonymous_run_rate_defaults_to_thirty_and_is_a_whole_number() {
        let rate = |text: &str| {
            settings(&Flags::default(), text, &homes()).map(|s| s.anonymous_runs_per_minute)
        };
        assert_eq!(rate(""), Ok(30));
        assert_eq!(rate("gonk.script.anonymous_runs_per_minute = 5"), Ok(5));
        assert_eq!(rate("gonk.script.anonymous_runs_per_minute = \"0\""), Ok(0));
        for bad in ["-1", "1.5", "30/min", "\"many\""] {
            let refused =
                rate(&format!("gonk.script.anonymous_runs_per_minute = {bad}")).unwrap_err();
            assert!(
                refused.contains("whole number of runs a minute"),
                "{bad}: {refused}"
            );
        }
    }

    /// Ledger #308: the model-call rate defaults to 2,000 an hour, takes any whole number (0 for
    /// none), and refuses anything else rather than reading it as the default. Its key is not
    /// read as a `gonk.mount` line.
    #[test]
    fn the_model_call_rate_defaults_to_two_thousand_an_hour() {
        let rate = |text: &str| {
            settings(&Flags::default(), text, &homes()).map(|s| s.model_calls_per_hour)
        };
        assert_eq!(rate(""), Ok(2000));
        assert_eq!(rate("gonk.mount.calls_per_hour = 120"), Ok(120));
        assert_eq!(rate("gonk.mount.calls_per_hour = \"0\""), Ok(0));
        for bad in ["-1", "1.5", "2000/h", "\"many\""] {
            let refused = rate(&format!("gonk.mount.calls_per_hour = {bad}")).unwrap_err();
            assert!(
                refused.contains("whole number of calls an hour"),
                "{bad}: {refused}"
            );
        }
        let mounts = settings(&Flags::default(), "gonk.mount.calls_per_hour = 5", &homes())
            .map(|s| s.mounts.len());
        assert_eq!(mounts, Ok(0));
    }

    #[test]
    fn relative_homes_are_made_absolute() {
        let flags = Flags {
            config_home: Some("scratch/cfg".into()),
            data_home: Some("./scratch/data".into()),
            ..Flags::default()
        };
        let homes = Homes::resolve(&flags).unwrap();
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(homes.config, cwd.join("scratch/cfg"));
        assert!(homes.data.is_absolute(), "{}", homes.data.display());
        assert!(
            homes.data.ends_with("scratch/data"),
            "{}",
            homes.data.display()
        );
    }

    #[test]
    fn the_access_log_is_on_unless_turned_off() {
        let on = |text: &str| settings(&Flags::default(), text, &homes()).map(|s| s.access_log);
        assert_eq!(on(""), Ok(true));
        assert_eq!(on("gonk.log.access = true"), Ok(true));
        assert_eq!(on("gonk.log.access = \"false\""), Ok(false));
        let refused = on("gonk.log.access = off").unwrap_err();
        assert!(refused.contains("neither `true` nor `false`"), "{refused}");
    }

    /// ★ The requirement as Brian stated it, as a test: every 24 hours, keep the last five,
    /// and ON unless someone says otherwise — a backup feature that has to be switched on is
    /// a backup feature that is off on the machine that needed it.
    #[test]
    fn a_backup_is_daily_keeps_five_and_is_on_by_default() {
        let settings = settings(&Flags::default(), "", &homes()).unwrap();
        assert_eq!(settings.backup.every, Some(DEFAULT_BACKUP_EVERY));
        assert_eq!(settings.backup.every, Some(Duration::from_secs(86_400)));
        assert_eq!(settings.backup.keep, 5);
        assert_eq!(
            settings.backup.dir,
            PathBuf::from("/home/u/.ikigai/backups")
        );
    }

    #[test]
    fn the_backup_schedule_can_be_turned_off_without_unbinding_the_family() {
        for text in [
            "gonk.backup.every = \"off\"\n",
            "gonk.backup.every = \"OFF\"\n",
        ] {
            let settings = settings(&Flags::default(), text, &homes()).unwrap();
            assert_eq!(settings.backup.every, None);
            // And the rotation is still configured: `urn:iki:gonk:backup` is still bound,
            // so an operator with no schedule can still take one by hand.
            assert_eq!(settings.backup.keep, 5);
        }
        let flagged = Flags {
            no_backup: true,
            ..Flags::default()
        };
        assert_eq!(
            settings(&flagged, "gonk.backup.every = \"6h\"\n", &homes())
                .unwrap()
                .backup
                .every,
            None,
            "the flag overrides the key, like every other flag here"
        );
    }

    /// ⚠ A cadence this server cannot obey stops it. The sub-minute refusal is not
    /// pedantry: every tick writes an archive and prunes, so `24s` for `24h` would roll the
    /// whole keep-five window past in two minutes — destroying the history it exists to keep,
    /// in the shape of a setting that looks like it is working.
    #[test]
    fn a_cadence_this_server_cannot_obey_stops_it() {
        let six_hourly = settings(&Flags::default(), "gonk.backup.every = \"6h\"\n", &homes());
        assert_eq!(
            six_hourly.unwrap().backup.every,
            Some(Duration::from_secs(21_600))
        );
        let hourly = settings(&Flags::default(), "gonk.backup.every = \"90m\"\n", &homes());
        assert_eq!(
            hourly.unwrap().backup.every,
            Some(Duration::from_secs(5_400))
        );

        let iso = settings(
            &Flags::default(),
            "gonk.backup.every = \"PT24H\"\n",
            &homes(),
        )
        .expect_err("ISO 8601 is not this grammar");
        assert!(iso.contains("gonk.backup.every"), "{iso}");
        let churn = settings(&Flags::default(), "gonk.backup.every = \"24s\"\n", &homes())
            .expect_err("a sub-minute cadence");
        assert!(churn.contains("under a minute"), "{churn}");
        let zero = settings(&Flags::default(), "gonk.backup.keep = \"0\"\n", &homes())
            .expect_err("a rotation that keeps nothing");
        assert!(zero.contains("delete the backup it just took"), "{zero}");
    }

    /// `gonk.backup.rehearse` through `backup_policy` (ledger #4837): absent is off, each
    /// spelling reads, a bad one and a key with no backup scheduled stop the start.
    #[test]
    fn the_rehearsal_key_reads_each_spelling_and_refuses_what_cannot_act() {
        use crate::backup::rehearse::Cadence;
        let read = |flags: &Flags, text: &str| backup_policy(flags, text, &homes());
        let plain = Flags::default();
        assert_eq!(read(&plain, "").unwrap().rehearse, None);
        for (spelled, cadence) in [
            ("off", None),
            ("every", Some(Cadence::Every)),
            ("Every 1", Some(Cadence::Every)),
            ("every 7", Some(Cadence::EveryNth(7))),
            (
                "once per 7d",
                Some(Cadence::OncePer(Duration::from_secs(7 * 86_400))),
            ),
            (
                "once per 12h",
                Some(Cadence::OncePer(Duration::from_secs(12 * 3_600))),
            ),
        ] {
            let text = format!("gonk.backup.rehearse = \"{spelled}\"\n");
            assert_eq!(read(&plain, &text).unwrap().rehearse, cadence, "{spelled}");
        }
        let bad = read(&plain, "gonk.backup.rehearse = \"weekly\"\n").unwrap_err();
        assert_eq!(
            bad,
            "gonk.backup.rehearse: `weekly` is not a rehearsal cadence. Say `off` (the default), \
             `every` (every scheduled backup), `every 7` (every 7th) or `once per 7d` (at most \
             once a week, a duration like `24h` or `7d`)"
        );
        let refusal = "gonk.backup.rehearse: `every` rehearses scheduled backups, and no backup \
                       is scheduled (gonk.backup.every = \"off\" or --no-backup). Schedule \
                       backups, or remove the key (or set it to \"off\")";
        assert_eq!(
            read(
                &plain,
                "gonk.backup.every = \"off\"\ngonk.backup.rehearse = \"every\"\n"
            )
            .unwrap_err(),
            refusal
        );
        let no_backup = Flags {
            no_backup: true,
            ..Flags::default()
        };
        assert_eq!(
            read(&no_backup, "gonk.backup.rehearse = \"every\"\n").unwrap_err(),
            refusal
        );
        // "off" with nothing scheduled is fine: it asks for nothing.
        assert_eq!(
            read(&no_backup, "gonk.backup.rehearse = \"off\"\n")
                .unwrap()
                .rehearse,
            None
        );
        // Through the whole config, as the start reads it.
        let whole = settings(&plain, "gonk.backup.rehearse = \"every 3\"\n", &homes()).unwrap();
        assert_eq!(whole.backup.rehearse, Some(Cadence::EveryNth(3)));
    }

    #[test]
    fn text_index_is_on_by_default_and_a_malformed_line_fails_the_start() {
        let read = |text: &str| settings(&Flags::default(), text, &homes());
        assert!(read("").unwrap().text_index);
        assert!(read("gonk.store.text_index = true\n").unwrap().text_index);
        assert!(
            read("gonk.store.text_index = \"true\"\n")
                .unwrap()
                .text_index
        );
        assert!(!read("gonk.store.text_index = false\n").unwrap().text_index);
        for value in ["no", "0", "\"\"", "False", "off"] {
            let error = read(&format!("gonk.store.text_index = {value}\n")).unwrap_err();
            assert!(error.contains("is neither `true` nor `false`"), "{error}");
        }
        let error =
            read("gonk.store.text_index = true\ngonk.store.text_index = false\n").unwrap_err();
        assert!(error.contains("given 2 times"), "{error}");
    }

    #[test]
    fn prefix_shadow_is_off_by_default_and_a_malformed_line_fails_the_start() {
        let read = |text: &str| settings(&Flags::default(), text, &homes());
        assert!(!read("").unwrap().prefix_shadow);
        assert!(
            !read("gonk.kernel.prefix_shadow = false\n")
                .unwrap()
                .prefix_shadow
        );
        assert!(
            read("gonk.kernel.prefix_shadow = true\n")
                .unwrap()
                .prefix_shadow
        );
        assert!(
            read("gonk.kernel.prefix_shadow = \"true\"\n")
                .unwrap()
                .prefix_shadow
        );
        for value in ["yes", "1", "\"\"", "True", "on"] {
            let error = read(&format!("gonk.kernel.prefix_shadow = {value}\n")).unwrap_err();
            assert!(error.contains("is neither `true` nor `false`"), "{error}");
        }
        let error = read("gonk.kernel.prefix_shadow = true\ngonk.kernel.prefix_shadow = true\n")
            .unwrap_err();
        assert!(error.contains("given 2 times"), "{error}");
    }

    #[test]
    fn scoped_copy_bound_is_optional_positive_and_singular() {
        let read = |text: &str| settings(&Flags::default(), text, &homes());
        assert_eq!(read("").unwrap().max_scoped_copy_quads, None);
        for value in ["1", "1000000", "\"1000000\"", "1_000_000"] {
            let config = format!("gonk.store.max_scoped_copy_quads = {value}\n");
            let expected = if value == "1" { 1 } else { 1_000_000 };
            assert_eq!(read(&config).unwrap().max_scoped_copy_quads, Some(expected));
        }
        for value in [
            "0",
            "-1",
            "1.5",
            "true",
            "\"\"",
            "many",
            "18446744073709551616",
        ] {
            let config = format!("gonk.store.max_scoped_copy_quads = {value}\n");
            let error = read(&config).unwrap_err();
            assert!(
                error.contains("must be a positive whole number of quads"),
                "{error}"
            );
        }
        let error =
            read("gonk.store.max_scoped_copy_quads = 1\ngonk.store.max_scoped_copy_quads = 2\n")
                .unwrap_err();
        assert!(error.contains("given 2 times"), "{error}");
    }

    #[test]
    fn no_config_is_loopback_1062_with_the_default_ledger() {
        let settings = settings(&Flags::default(), "", &homes()).unwrap();
        assert_eq!(settings.http, addr("127.0.0.1:1062"));
        assert_eq!(super::DEFAULT_PORT, 1062);
        // The help states the default it serves on, both doors.
        assert!(super::USAGE.contains("loopback only — default 127.0.0.1:1062"));
        assert!(super::USAGE.contains("door's port (UDP) — 1062,"));
        assert_eq!(settings.socket, PathBuf::from("/home/u/.ikigai/gonk.sock"));
        assert_eq!(settings.quic, QuicBind::Default(addr("0.0.0.0:1062")));
        // Naming the bind — even to the default address — is a decision.
        let named = super::settings(
            &Flags::default(),
            "gonk.quic.bind = \"0.0.0.0:1062\"\n",
            &homes(),
        )
        .unwrap();
        assert_eq!(named.quic, QuicBind::Explicit(addr("0.0.0.0:1062")));
        let flagged = Flags {
            quic_bind: Some("127.0.0.1:4000".into()),
            ..Flags::default()
        };
        assert_eq!(
            super::settings(&flagged, "", &homes()).unwrap().quic,
            QuicBind::Explicit(addr("127.0.0.1:4000"))
        );
        // ★ Ledger #816: the default QUIC port FOLLOWS the HTTP port, flag or key — a scratch
        // gonk on --port 1070 no longer reaches for UDP 1060 beside a live one.
        let moved = Flags {
            port: Some(1070),
            ..Flags::default()
        };
        assert_eq!(
            super::settings(&moved, "", &homes()).unwrap().quic,
            QuicBind::Default(addr("0.0.0.0:1070"))
        );
        assert_eq!(
            super::settings(&Flags::default(), "gonk.port = 1080\n", &homes())
                .unwrap()
                .quic,
            QuicBind::Default(addr("0.0.0.0:1080"))
        );
        assert_eq!(settings.http_ledgers, ["default"]);
    }

    #[test]
    fn bind_resolution_walks_flags_then_config_then_default() {
        assert_eq!(
            resolve_bind(Some("[::1]:9001"), None, "gonk.port = 7\n"),
            Ok(addr("[::1]:9001"))
        );
        // A port flag means loopback even against a config bind.
        assert_eq!(
            resolve_bind(None, Some(9002), "gonk.bind = \"127.0.0.2:1\"\n"),
            Ok(addr("127.0.0.1:9002"))
        );
        assert_eq!(
            resolve_bind(None, None, "gonk.port = '9999'\n"),
            Ok(addr("127.0.0.1:9999"))
        );
        assert!(resolve_bind(Some("127.0.0.1:1"), Some(2), "").is_err());
        assert!(resolve_bind(None, None, "gonk.bind = \"127.0.0.1:1\"\ngonk.port = 2\n").is_err());
        assert!(resolve_bind(None, None, "gonk.bind = \"localhost:1060\"\n").is_err());
    }

    /// ★ The decision: an unauthenticated door never faces a network.
    #[test]
    fn a_non_loopback_http_bind_is_refused() {
        for spelled in ["0.0.0.0:1060", "192.168.1.10:1060", "[::]:1060"] {
            let flags = Flags {
                bind: Some(spelled.to_string()),
                ..Flags::default()
            };
            let refused = settings(&flags, "", &homes()).unwrap_err();
            assert!(refused.contains("loopback only"), "{spelled}: {refused}");
            assert!(
                refused.contains("QUIC"),
                "the refusal names the door that works"
            );
        }
        let refused = settings(
            &Flags::default(),
            "gonk.bind = \"0.0.0.0:1060\"\n",
            &homes(),
        );
        assert!(refused.is_err(), "the config spelling is refused too");
        assert!(settings(
            &Flags {
                bind: Some("[::1]:1060".into()),
                ..Flags::default()
            },
            "",
            &homes()
        )
        .is_ok());
    }

    fn configured_cache(text: &str) -> std::sync::Arc<dyn ikigai_core::cache::CachePolicy> {
        settings(&Flags::default(), text, &homes())
            .unwrap()
            .cache_policy
            .expect("a cache override")
            .0
    }

    #[test]
    fn a_cache_policy_can_be_configured() {
        for name in ikigai_core::CACHE_POLICIES {
            let policy = configured_cache(&format!("gonk.cache.policy = \"{name}\"\n"));
            assert!(policy.describe().starts_with(name), "{}", policy.describe());
        }
    }

    #[test]
    fn cache_entry_bound_overrides_only_the_entry_default() {
        let expected =
            ikigai_core::CacheBound::new(1234, ikigai_core::CacheBound::default().max_bytes);
        assert_eq!(
            configured_cache("gonk.cache.max_entries = 1_234 # entries\n").capacity(),
            expected
        );
    }

    #[test]
    fn cache_byte_bound_overrides_only_the_byte_default() {
        let expected =
            ikigai_core::CacheBound::new(ikigai_core::CacheBound::default().max_entries, 1_048_576);
        assert_eq!(
            configured_cache("gonk.cache.max_bytes = 1_048_576\n").capacity(),
            expected
        );
    }

    #[test]
    fn cache_protected_share_is_passed_to_core() {
        let policy = configured_cache(
            "gonk.cache.policy = \"scan-resistant\"\ngonk.cache.protected_percent = 83\n",
        );
        let mut expected = ikigai_core::CacheConfig::default();
        expected.policy = Some("scan-resistant".into());
        expected.protected_percent = Some(83);
        assert_eq!(policy.describe(), expected.to_policy().unwrap().describe());
    }

    #[test]
    fn repeatable_cache_partitions_are_passed_to_core() {
        let policy = configured_cache(
            r#"
gonk.cache.max_entries = 100
gonk.cache.max_bytes = 10000
gonk.cache.partition = { prefix = "urn:feed:", max_bytes = 3000 }
gonk.cache.partition = { prefix = "urn:feed:large:", max_bytes = 2000, max_entries = 10, policy = "scan-resistant", protected_percent = 83 }
"#,
        );
        assert!(policy.partitioned());
        assert_eq!(
            policy.capacity(),
            ikigai_core::cache::CacheBound::new(100, 10000)
        );
        let description = policy.describe();
        assert!(
            description.contains("urn:feed:* lru (30 entries, 3000 bytes)"),
            "{description}"
        );
        assert!(
            description.contains("urn:feed:large:* scan-resistant"),
            "{description}"
        );
        assert!(
            description.contains("rest lru (60 entries, 5000 bytes)"),
            "{description}"
        );
    }

    #[test]
    fn no_cache_key_leaves_the_core_default_unmodified() {
        let settings = settings(
            &Flags::default(),
            "# gonk.cache.policy = \"fifo\"\n",
            &homes(),
        )
        .unwrap();
        assert!(settings.cache_policy.is_none());
    }

    #[test]
    fn invalid_cache_globals_are_refused_on_their_own_lines() {
        for (key, value, why) in [
            ("policy", r#""unknown""#, "unknown cache policy"),
            ("policy", "lru", "invalid"),
            ("policy", "true", "string"),
            ("max_entries", "0", "at least 1"),
            ("max_entries", r#""x""#, "u64"),
            ("max_entries", "-1", "u64"),
            ("max_bytes", "0", "at least 1"),
            ("max_bytes", "not-a-number", "invalid"),
            ("max_bytes", "3.5", "u64"),
            ("protected_percent", "80", "scan-resistant setting"),
        ] {
            let text = format!("# test cache config\ngonk.cache.{key} = {value}\n");
            let error = settings(&Flags::default(), &text, &homes()).unwrap_err();
            assert!(
                error.contains(&format!("gonk.cache.{key} on line 2")),
                "{error}"
            );
            assert!(error.contains(why), "{error}");
        }
        let error = settings(
            &Flags::default(),
            "gonk.cache.policy = \"lru\"\ngonk.cache.policy = \"fifo\"\n",
            &homes(),
        )
        .unwrap_err();
        assert!(
            error.contains("line 2") && error.contains("line 1"),
            "{error}"
        );
    }

    #[test]
    fn a_policy_name_cannot_change_which_line_the_refusal_points_to() {
        let error = settings(
            &Flags::default(),
            r#"gonk.cache.policy = "unknown at partition[0].policy"
gonk.cache.partition = { prefix = "urn:feed:", max_bytes = 2 }
"#,
            &homes(),
        )
        .unwrap_err();
        assert!(error.starts_with("gonk.cache.policy on line 1:"), "{error}");
    }

    #[test]
    fn invalid_cache_partitions_are_refused_with_their_source_lines() {
        for (table, why) in [
            (r#"{ prefix = "urn:large:" }"#, "max_bytes"),
            (
                r#"{ prefix = "urn:large:", max_bytes = 2, typo = true }"#,
                "typo",
            ),
            (r#"{ prefix = "", max_bytes = 2 }"#, "prefix is empty"),
            (
                r#"{ prefix = "urn:large:", max_bytes = 0 }"#,
                "max_bytes must be at least 1",
            ),
            (
                r#"{ prefix = "urn:large:", max_bytes = 2, max_entries = 0 }"#,
                "max_entries must be at least 1",
            ),
            (
                r#"{ prefix = "urn:large:", max_bytes = 2, policy = "unknown" }"#,
                "unknown cache policy",
            ),
            (
                r#"{ prefix = "urn:large:", max_bytes = 2, policy = "scan-resistant", protected_percent = 100 }"#,
                "not between 1 and 99",
            ),
            (
                r#"{ prefix = "urn:large:\n", max_bytes = 2 }"#,
                "control characters",
            ),
            (r#"{ prefix = "urn:other:", max_bytes = 2 }"#, "given twice"),
            (
                r#"{ prefix = "urn:large:", max_bytes = 67108864 }"#,
                "partitions take the whole cache",
            ),
        ] {
            let text = format!(
                "gonk.cache.partition = {{ prefix = \"urn:other:\", max_bytes = 2 }}\n\ngonk.cache.partition = {table}\n"
            );
            let error = settings(&Flags::default(), &text, &homes()).unwrap_err();
            assert!(error.contains("gonk.cache.partition on line 3"), "{error}");
            assert!(error.contains(why), "{error}");
        }
    }

    #[test]
    fn an_unknown_gonk_key_is_an_error_and_other_keys_are_not_ours() {
        let refused = settings(&Flags::default(), "gonk.prot = 1060\n", &homes()).unwrap_err();
        assert!(refused.contains("gonk.prot"), "{refused}");
        // The shared config.toml carries everyone's keys; only gonk.* is checked.
        assert!(settings(
            &Flags::default(),
            "mount = \"prefer urn:x:=y\"\nweb.port = 8642\n",
            &homes()
        )
        .is_ok());
    }

    /// A socket path the kernel cannot bind is refused before the store is opened.
    #[test]
    fn an_unbindable_socket_path_is_refused_up_front() {
        let long = format!("/{}/gonk.sock", "d".repeat(SOCKET_PATH_LIMIT));
        let flags = Flags {
            socket: Some(long),
            ..Flags::default()
        };
        let read = settings(&flags, "", &homes()).expect(
            "reading the settings does not refuse a socket the caller may never open (ledger #1093)",
        );
        let refused = check_socket_path(&read.socket).unwrap_err();
        assert!(refused.contains("shorter than 104"), "{refused}");
        assert!(check_socket_path(Path::new("/tmp/g.sock")).is_ok());
    }

    #[test]
    fn repeatable_flags_replace_the_config_lines() {
        let text = "gonk.http.ledger = \"acme\"\ngonk.http.ledger = \"bosatsu\"\ngonk.socket = \"~/s/g.sock\"\n";
        let from_file = settings(&Flags::default(), text, &homes()).unwrap();
        assert_eq!(from_file.http_ledgers, ["acme", "bosatsu"]);
        assert_eq!(from_file.socket, PathBuf::from("/home/u/s/g.sock"));
        let flags = Flags {
            http_ledgers: vec!["default".into()],
            no_quic: true,
            ..Flags::default()
        };
        let overridden = settings(&flags, text, &homes()).unwrap();
        assert_eq!(overridden.http_ledgers, ["default"]);
        assert_eq!(overridden.quic, QuicBind::Off);
    }

    /// The mount key, end to end: the cli's spelling, at most one per prefix, and a flag
    /// that replaces the config lines wholesale like every other repeatable one.
    #[test]
    fn the_mount_key_reads_the_clis_spelling() {
        let text = "gonk.mount = \"prefer urn:llm:=~/.ikigai/host.sock\"\n";
        let settings = settings(&Flags::default(), text, &homes()).unwrap();
        assert_eq!(
            settings.mounts,
            [Mount {
                prefix: "urn:llm:".to_string(),
                target: crate::mount::Target::Socket(PathBuf::from("/home/u/.ikigai/host.sock")),
                // No `sector=` word: the default, from the peer's configured name (ledger #4555).
                sector: "urn:iki:gonk:sector:name:host".to_string(),
            }]
        );
        assert!(!settings.explains(), "no browse root, nothing to explain");

        let twice = format!("{text}{text}");
        let refused = super::settings(&Flags::default(), &twice, &homes()).unwrap_err();
        assert!(refused.contains("mounted twice"), "{refused}");

        let flagged = Flags {
            mounts: vec!["prefer urn:llm:=/tmp/other.sock".into()],
            ..Flags::default()
        };
        assert_eq!(
            super::settings(&flagged, text, &homes()).unwrap().mounts[0].target,
            crate::mount::Target::Socket(PathBuf::from("/tmp/other.sock"))
        );
        assert!(super::settings(&Flags::default(), "", &homes())
            .unwrap()
            .mounts
            .is_empty());
    }

    /// Ledger #3553: mounts under other prefixes sit beside the model's, longest prefix first,
    /// and the model's host is the `urn:llm:` line's whichever line comes first.
    #[test]
    fn any_prefix_mounts_beside_the_model_and_longest_first() {
        let text = "gonk.mount = \"prefer urn:dash:=quic://far.example:1 /tmp\"\n\
                    gonk.mount = \"prefer urn:llm:=/tmp/llm.sock\"\n\
                    gonk.mount = \"prefer urn:dash:panel:=/tmp/panel.sock\"\n";
        let settings = settings(&Flags::default(), text, &homes()).unwrap();
        let prefixes: Vec<&str> = settings.mounts.iter().map(|m| m.prefix.as_str()).collect();
        assert_eq!(prefixes, ["urn:dash:panel:", "urn:dash:", "urn:llm:"]);
        assert_eq!(settings.mount_host().as_deref(), Some("localhost"));

        let no_model = "gonk.mount = \"prefer urn:dash:=/tmp/dash.sock\"\n";
        let settings = super::settings(&Flags::default(), no_model, &homes()).unwrap();
        assert_eq!(settings.mounts.len(), 1);
        assert_eq!(settings.mount_host(), None, "no model mount, no model host");
        assert!(settings.llm_mount().is_none());
    }

    /// ★ The ceilings are the per-call half of the spend gate, so a typo in one must stop the
    /// server rather than silently leave the default in place.
    #[test]
    fn the_explain_tiers_default_to_browses_own_and_are_checked_when_set() {
        let defaults = settings(&Flags::default(), "", &homes()).unwrap().explain;
        assert_eq!(defaults, ExplainTiers::default());
        assert_eq!(defaults.file.provider, "urn:llm:coder:ask");
        assert_eq!(defaults.review.max_tokens, 800);

        let text = "gonk.explain.file.provider = \"urn:llm:qwen:ask\"\n\
                    gonk.explain.file.max_tokens = 250\n\
                    gonk.explain.max_prompt_bytes = 8192\n";
        let tiers = super::settings(&Flags::default(), text, &homes())
            .unwrap()
            .explain;
        assert_eq!(tiers.file.provider, "urn:llm:qwen:ask");
        assert_eq!(tiers.file.max_tokens, 250);
        assert_eq!(tiers.max_prompt_bytes, 8192);
        // …and the untouched tiers keep browse's defaults.
        assert_eq!(tiers.dir, ExplainTiers::default().dir);

        for (spelling, expected) in [
            (
                "gonk.explain.file.provider = \"urn:mistral:ask\"\n",
                "urn:llm:",
            ),
            (
                "gonk.explain.dir.max_tokens = \"lots\"\n",
                "is not a token count",
            ),
            ("gonk.explain.pr.max_tokens = 0\n", "is not a token count"),
            (
                "gonk.explain.max_prompt_bytes = -1\n",
                "is not a byte count",
            ),
        ] {
            let refused = super::settings(&Flags::default(), spelling, &homes()).unwrap_err();
            assert!(refused.contains(expected), "{spelling}: {refused}");
        }
    }

    /// `gonk.review.judge` (ledger #696): browse's own default when no line is written, a
    /// provider under `urn:llm:` when one is, no judge at all for `off` — and anything else,
    /// a blank included, stops the server naming the line.
    #[test]
    fn the_judge_key_names_a_provider_or_off_and_nothing_else() {
        let judge = |text: &str| {
            super::settings(&Flags::default(), text, &homes()).map(|s| s.explain.judge)
        };
        assert_eq!(judge("").unwrap().as_deref(), Some("urn:llm:coder:ask"));
        assert_eq!(
            judge("gonk.review.judge = \"urn:llm:coder-next:ask\"\n")
                .unwrap()
                .as_deref(),
            Some("urn:llm:coder-next:ask")
        );
        assert_eq!(judge("gonk.review.judge = \"off\"\n").unwrap(), None);
        // The judge is set independently of the review queue: no space line is needed.
        assert!(judge("gonk.review.judge = \"off\"\n").is_ok());
        for spelling in [
            "gonk.review.judge = \"urn:mistral:ask\"\n",
            "gonk.review.judge = \"\"\n",
            "gonk.review.judge = \"urn:llm:\"\n",
        ] {
            let refused = judge(spelling).unwrap_err();
            assert!(
                refused.contains("gonk.review.judge") && refused.contains("off"),
                "{spelling}: {refused}"
            );
        }
    }

    /// `gonk.review.judge_max_tokens` (ledger #702 item 6): browse's 400 when no line is
    /// written, the number when one is, and anything but a positive whole number stops the
    /// server naming the line.
    #[test]
    fn the_judge_token_ceiling_is_a_positive_count_and_nothing_else() {
        let ceiling = |text: &str| {
            super::settings(&Flags::default(), text, &homes()).map(|s| s.explain.judge_max_tokens)
        };
        assert_eq!(ceiling("").unwrap(), 400);
        assert_eq!(
            ceiling("gonk.review.judge_max_tokens = 4000\n").unwrap(),
            4000
        );
        assert_eq!(
            ceiling("gonk.review.judge_max_tokens = \"4000\"\n").unwrap(),
            4000,
            "quoted like every other value"
        );
        for spelling in [
            "gonk.review.judge_max_tokens = 0\n",
            "gonk.review.judge_max_tokens = -1\n",
            "gonk.review.judge_max_tokens = \"\"\n",
            "gonk.review.judge_max_tokens = \"lots\"\n",
            "gonk.review.judge_max_tokens = 4000.5\n",
        ] {
            let refused = ceiling(spelling).unwrap_err();
            assert!(
                refused.contains("gonk.review.judge_max_tokens")
                    && refused.contains("is not a token count"),
                "{spelling}: {refused}"
            );
        }
    }

    #[test]
    fn grants_past_one_ledger_and_an_enrollment_parse() {
        use crate::grants::Across;
        use crate::participants::Role;
        let args = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        match parse_args(args(
            "client add sync --alias acme=gh --link-in acme --mirror-to cli",
        ))
        .unwrap()
        {
            Command::ClientAdd { across, .. } => assert_eq!(
                across,
                [
                    Across::Alias {
                        ledger: "acme".to_string(),
                        scheme: "gh".to_string()
                    },
                    Across::LinkIn("acme".to_string()),
                    Across::MirrorTo("cli".to_string()),
                ]
            ),
            other => panic!("{other:?}"),
        }
        for refused in [
            "client add sync --alias acme",
            "client add sync --alias acme=key",
            "client add sync --link-in not/a/ledger",
            "ledger enroll w1",
            "ledger enroll w1 --importer --acts-for urn:x",
        ] {
            assert!(parse_args(args(refused)).is_err(), "{refused}");
        }
        match parse_args(args(
            "ledger unenroll w1 --acts-for urn:collab:participant:m",
        ))
        .unwrap()
        {
            Command::Enroll(enroll) => {
                assert!(enroll.remove);
                assert_eq!(enroll.principal, "w1");
                assert_eq!(
                    enroll.role,
                    Role::ActsFor("urn:collab:participant:m".to_string())
                );
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn subcommands_parse() {
        let args = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        match parse_args(args(
            "client add laptop --ledger default=write --ledger acme=read",
        ))
        .unwrap()
        {
            Command::ClientAdd {
                name,
                ledgers,
                browse_graph,
                ledger_graphs,
                across,
                browse,
                scripts,
                nl_draft,
                scopes,
                print,
                cert,
                force,
                rotate,
                flags,
            } => {
                assert_eq!(name, "laptop");
                assert!(
                    scopes.is_empty() && !print,
                    "no --scope, no --print unless named"
                );
                assert!(scripts.is_empty(), "no script grant unless named");
                assert!(!nl_draft, "no drafting unless named");
                assert!(ledger_graphs.is_empty(), "no raw grant unless named");
                assert!(across.is_empty(), "nothing past one ledger unless named");
                assert!(!rotate);
                assert!(browse.is_none() && flags.config.is_none());
                assert_eq!(
                    ledgers,
                    [
                        ("default".to_string(), Authority::Write),
                        ("acme".to_string(), Authority::Read)
                    ]
                );
                assert!(cert.is_none() && !force && browse_graph.is_none());
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            parse_args(args("grants acme delete")).unwrap(),
            Command::Grants {
                authority: Authority::Delete,
                ..
            }
        ));
        assert!(matches!(
            parse_args(args("serve --port 1070")).unwrap(),
            Command::Serve(_)
        ));
        assert!(parse_args(args("client add laptop --ledger default=admin")).is_err());
        assert!(parse_args(args("--bogus")).is_err());
        // Ledger #816: the QUIC client's lifecycle, and the port its hint names.
        assert!(matches!(
            parse_args(args("client add laptop --rotate --port 1070")).unwrap(),
            Command::ClientAdd { rotate: true, flags, .. } if flags.port == Some(1070)
        ));
        assert!(matches!(
            parse_args(args("client list")).unwrap(),
            Command::ClientList { .. }
        ));
        assert!(matches!(
            parse_args(args("client remove laptop")).unwrap(),
            Command::ClientRemove { key, by_name: true, .. } if key == "laptop"
        ));
        assert!(matches!(
            parse_args(args("client remove --fingerprint ab12")).unwrap(),
            Command::ClientRemove { key, by_name: false, .. } if key == "ab12"
        ));
        assert!(parse_args(args("client remove")).is_err());
        assert!(parse_args(args("client remove a --fingerprint b")).is_err());
        // Ledger #3776: refresh is a dry run unless --write.
        assert!(matches!(
            parse_args(args("client refresh")).unwrap(),
            Command::ClientRefresh { write: false, .. }
        ));
        assert!(matches!(
            parse_args(args("client refresh --write --config-home /c")).unwrap(),
            Command::ClientRefresh { write: true, flags } if flags.config_home == Some(PathBuf::from("/c"))
        ));
        assert!(parse_args(args("client refresh --force")).is_err());
        // Ledger #799: the homes and the store are flags, on serve and on the provisioning
        // commands alike.
        match parse_args(args("--config-home /c --data-home /d --store /s")).unwrap() {
            Command::Serve(flags) => {
                assert_eq!(flags.config_home, Some(PathBuf::from("/c")));
                assert_eq!(flags.data_home, Some(PathBuf::from("/d")));
                assert_eq!(flags.store, Some(PathBuf::from("/s")));
            }
            other => panic!("{other:?}"),
        }
        for line in [
            "client add x --config-home /c",
            "client list --config-home /c",
            "client remove x --data-home /d",
            "passkey invite x --config-home /c",
            "review request r p --config-home /c",
            "grants --browse read --data-home /d",
        ] {
            assert!(parse_args(args(line)).is_ok(), "{line}");
        }
    }

    /// Ledger #4305: `passkey invite --person` and `passkey attach … --person`.
    #[test]
    fn a_person_is_named_to_invite_for_and_attach_to() {
        let args = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        match parse_args(args(
            "passkey invite --person brian --minutes 5 --port 1070",
        ))
        .unwrap()
        {
            Command::PasskeyInvitePerson {
                person,
                minutes,
                flags,
            } => {
                assert_eq!(person, "brian");
                assert_eq!(minutes, 5);
                assert_eq!(flags.port, Some(1070));
            }
            other => panic!("{other:?}"),
        }
        let refused =
            parse_args(args("passkey invite --person brian --ledger default=write")).unwrap_err();
        assert!(
            refused.contains("takes no name and no grant flags"),
            "{refused}"
        );
        match parse_args(args(
            "passkey attach --credential cGhvbmU --person urn:iki:gonk:person:id:x",
        ))
        .unwrap()
        {
            Command::PasskeyAttach {
                key,
                by_label,
                person,
                ..
            } => {
                assert_eq!((key.as_str(), by_label), ("cGhvbmU", false));
                assert_eq!(person, "urn:iki:gonk:person:id:x");
            }
            other => panic!("{other:?}"),
        }
        match parse_args(args("passkey attach phone --person brian")).unwrap() {
            Command::PasskeyAttach { key, by_label, .. } => {
                assert_eq!((key.as_str(), by_label), ("phone", true))
            }
            other => panic!("{other:?}"),
        }
        let refused = parse_args(args("passkey attach phone")).unwrap_err();
        assert!(refused.contains("expected --person"), "{refused}");
        assert!(parse_args(args("passkey revoke phone --person brian")).is_err());
    }

    /// ★ The browse graph is a SUBJECT of a grant, not a ledger — every spelling, because
    /// the tokens it mints are the point of the graph decision and an operator who cannot
    /// spell the command holds none of them.
    #[test]
    fn the_browse_graph_is_grantable_on_every_minting_path() {
        let args = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        match parse_args(args("grants --browse-graph read")).unwrap() {
            Command::Grants { ledger, authority } => {
                assert_eq!(ledger, None, "its subject is not a ledger name");
                assert_eq!(authority, Authority::Read);
            }
            other => panic!("{other:?}"),
        }
        // The authority is optional here exactly as it is for a ledger.
        assert!(matches!(
            parse_args(args("grants --browse-graph")).unwrap(),
            Command::Grants {
                ledger: None,
                authority: Authority::Write
            }
        ));
        // `--nl draft` on both minting commands, and nothing else spelled there (ledger #1138).
        for line in ["client add bot --nl draft", "passkey invite p --nl draft"] {
            match parse_args(args(line)).unwrap() {
                Command::ClientAdd { nl_draft, .. } | Command::PasskeyInvite { nl_draft, .. } => {
                    assert!(nl_draft, "{line}")
                }
                other => panic!("{other:?}"),
            }
        }
        let refused = parse_args(args("passkey invite p --nl publish")).unwrap_err();
        assert!(refused.contains("not a natural-language role"), "{refused}");
        match parse_args(args("client add laptop --browse-graph read")).unwrap() {
            Command::ClientAdd {
                ledgers,
                browse_graph,
                ..
            } => {
                assert!(ledgers.is_empty());
                assert_eq!(browse_graph, Some(Authority::Read));
            }
            other => panic!("{other:?}"),
        }
        match parse_args(args(
            "passkey invite reader --ledger default=read --browse-graph read",
        ))
        .unwrap()
        {
            Command::PasskeyInvite {
                ledgers,
                browse_graph,
                ..
            } => {
                assert_eq!(ledgers, [("default".to_string(), Authority::Read)]);
                assert_eq!(browse_graph, Some(Authority::Read));
            }
            other => panic!("{other:?}"),
        }
        // ⚠ `browse` is a name `Ledger::parse` accepts, so the subject had to be a flag: this
        // asserts the ledger spelling still means a LEDGER called browse.
        assert!(matches!(
            parse_args(args("grants browse read")).unwrap(),
            Command::Grants { ledger: Some(name), .. } if name == "browse"
        ));
        assert!(parse_args(args("client add x --browse-graph nonsense")).is_err());
    }

    /// ★ A ledger's graph as a STORE grant (ledger #878), on all three paths: printed, put on
    /// a certificate, put on a passkey — repeatable, and refused without its ledger.
    #[test]
    fn a_ledger_graph_is_grantable_on_every_minting_path() {
        let args = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        assert!(matches!(
            parse_args(args("grants --ledger-graph acme")).unwrap(),
            Command::GrantsLedgerGraph { ledger } if ledger == "acme"
        ));
        assert!(parse_args(args("grants --ledger-graph")).is_err());
        assert!(parse_args(args("grants --ledger-graph acme write")).is_err());
        match parse_args(args(
            "client add ops --ledger default=write --ledger-graph default --ledger-graph acme",
        ))
        .unwrap()
        {
            Command::ClientAdd {
                ledgers,
                ledger_graphs,
                ..
            } => {
                assert_eq!(ledgers, [("default".to_string(), Authority::Write)]);
                assert_eq!(ledger_graphs, ["default", "acme"]);
            }
            other => panic!("{other:?}"),
        }
        match parse_args(args("passkey invite ops --ledger-graph default")).unwrap() {
            Command::PasskeyInvite { ledger_graphs, .. } => {
                assert_eq!(ledger_graphs, ["default"]);
            }
            other => panic!("{other:?}"),
        }
        assert!(parse_args(args("client add x --ledger-graph")).is_err());
    }

    /// ★ The browse family as a ROLE (ledger #435), on all three paths that mint or print it,
    /// and the two spellings that are wrong on their face refused at parse time.
    ///
    /// ⚠ `grants --browse read` used to be pinned here as a TYPO of `--browse-graph`. It is a
    /// command now, and deliberately: the role and the graph are different subjects, and the
    /// flag that names the repositories is the shorter one.
    #[test]
    fn the_browse_role_parses_on_every_minting_path() {
        let args = |s: &str| s.split_whitespace().map(String::from).collect::<Vec<_>>();
        match parse_args(args(
            "grants --browse derive --root core --config /tmp/c.toml",
        ))
        .unwrap()
        {
            Command::GrantsBrowse { browse, flags } => {
                assert_eq!(browse.role, BrowseRole::Derive);
                assert_eq!(browse.roots, ["core"]);
                assert_eq!(flags.config, Some(PathBuf::from("/tmp/c.toml")));
            }
            other => panic!("{other:?}"),
        }
        match parse_args(args("client add box --browse read --root a --root b")).unwrap() {
            Command::ClientAdd {
                browse, ledgers, ..
            } => {
                assert!(ledgers.is_empty());
                assert_eq!(
                    browse,
                    Some(BrowseGrant {
                        role: BrowseRole::Read,
                        roots: vec!["a".to_string(), "b".to_string()],
                    })
                );
            }
            other => panic!("{other:?}"),
        }
        match parse_args(args(
            "passkey invite brian --ledger default=delete --browse derive",
        ))
        .unwrap()
        {
            Command::PasskeyInvite { browse, .. } => assert_eq!(
                browse,
                Some(BrowseGrant {
                    role: BrowseRole::Derive,
                    roots: Vec::new(),
                })
            ),
            other => panic!("{other:?}"),
        }
        for refused in [
            "grants --browse",
            "grants --browse write",
            "client add box --browse admin",
            "client add box --root core",
            "passkey invite x --ledger default=read --root core",
            "grants --browse read --ledger default=read",
        ] {
            assert!(parse_args(args(refused)).is_err(), "{refused}");
        }
    }

    // ------------------------------------------------ ledger #737 minor items (ledger #723)

    /// A `gonk.` line with no `=` is refused, not silently skipped with the default in effect.
    #[test]
    fn a_gonk_line_that_is_not_key_equals_value_is_refused() {
        let refused = settings(&Flags::default(), "gonk.backup.every \"off\"\n", &homes())
            .expect_err("a typo that would leave the default schedule running");
        assert!(refused.contains("gonk.backup.every \"off\""), "{refused}");
        assert!(refused.contains("not a `key = value` line"), "{refused}");
        // A comment and another process's key are not this server's to judge.
        assert!(settings(
            &Flags::default(),
            "# gonk.backup.every\nother thing\n",
            &homes()
        )
        .is_ok());
    }

    /// A bare `urn:llm:` names no provider, for the tiers as for the judge.
    #[test]
    fn a_bare_llm_prefix_is_not_a_provider() {
        for key in ["gonk.review.judge", "gonk.explain.review.provider"] {
            let text = format!("{key} = \"urn:llm:\"\n");
            assert!(
                settings(&Flags::default(), &text, &homes()).is_err(),
                "{key} accepted `urn:llm:`"
            );
        }
    }

    /// Refusals are sentences an operator reads: no run of indentation inside one, which is
    /// what a string literal split across lines without its `\\` produces.
    #[test]
    fn refusal_messages_have_no_embedded_indentation() {
        let twice = "gonk.mount = \"prefer urn:llm:=~/.ikigai/host.sock\"\n\
                     gonk.mount = \"prefer urn:llm:=~/.ikigai/host.sock\"\n";
        let mounted = settings(&Flags::default(), twice, &homes()).expect_err("mounted twice");
        assert!(mounted.contains("mounted twice"), "{mounted}");
        let outside = settings(
            &Flags::default(),
            "gonk.explain.file.provider = \"urn:x:ask\"\n",
            &homes(),
        )
        .expect_err("not under urn:llm:");
        for message in [mounted, outside] {
            assert!(!message.contains("   "), "{message}");
        }
    }

    /// ★ **Every config line this server's documentation shows reads back as it means.**
    ///
    /// A documented `gonk.bind = "127.0.0.1:1060"   # …` once became a value with the comment
    /// in it and stopped the server (ledger #737, from ledger #723); the reader now follows
    /// TOML's comment rule (ledger #2129), and this still reads every uncommented line in the README's
    /// fenced config blocks and in this module's own doc, and requires the value the reader
    /// takes to be exactly the quoted value (or the bare token) the line shows. The cache
    /// example uses strict TOML and shared bounds, so validate its lines together.
    #[test]
    fn every_documented_config_line_reads_back_as_it_means() {
        let readme = include_str!("../README.md");
        let this = include_str!("config.rs");
        let mut documented: Vec<String> = Vec::new();
        let mut fenced = false;
        for line in readme.lines() {
            if line.starts_with("```") {
                fenced = line.starts_with("```toml");
                continue;
            }
            if fenced {
                documented.push(line.to_string());
            }
        }
        documented.extend(
            this.lines()
                .filter_map(|line| line.strip_prefix("//! "))
                .filter(|line| line.starts_with("gonk."))
                .map(str::to_string),
        );
        let mut wrong = Vec::new();
        let mut checked = 0;
        let mut cache_example = Vec::new();
        for line in &documented {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || !trimmed.contains('=') {
                continue;
            }
            let Some((name, read)) = lines(trimmed).next() else {
                continue;
            };
            checked += 1;
            if name.starts_with("gonk.") && !known_key(name) {
                wrong.push(format!(
                    "{name}: documented, but not in KEYS, so it stops the start"
                ));
            }
            if name.starts_with("gonk.cache.") {
                cache_example.push(trimmed);
                continue;
            }
            let spelled = trimmed.split_once('=').map(|(_, v)| v.trim()).unwrap_or("");
            let meant = match spelled.strip_prefix('"') {
                Some(rest) => rest.split('"').next().unwrap_or(""),
                None => spelled.split_whitespace().next().unwrap_or(""),
            };
            if read != meant {
                wrong.push(format!(
                    "{name}: the reader takes `{read}`, the line means `{meant}`"
                ));
            }
        }
        assert!(
            checked >= 10,
            "the scan found only {checked} documented lines"
        );
        assert!(configured_cache(&cache_example.join("\n")).partitioned());
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Ledger #2129: a trailing comment is not part of the value. TOML's rule: a `#` outside a
    /// quoted string starts a comment, and one inside a string is the string's.
    #[test]
    fn a_trailing_comment_is_not_part_of_the_value() {
        for (line, value) in [
            ("key = \"v\"   # note", "v"),
            ("key = 'v' # note", "v"),
            ("key = \"a # b\"  # note", "a # b"),
            ("key = \"a # b\"", "a # b"),
            ("key = 1070 # the port", "1070"),
            ("key = true# armed", "true"),
            ("key = v # a bare token", "v"),
            ("key = \"v\"", "v"),
        ] {
            assert_eq!(
                lines(line).next(),
                Some(("key", value.to_string())),
                "{line}"
            );
        }
        assert_eq!(
            value_for("# gonk.port = 1\ngonk.port = 1070   # mine\n", "gonk.port"),
            Some("1070".to_string())
        );
    }

    /// Ledger #1745: `gonk.layer.deny` names the operator's deny file, which reaches every OFFER
    /// binding (never a take binding), and a deny file that is named and missing stops the
    /// server rather than denying nothing.
    #[test]
    fn the_deny_file_reaches_the_offer_bindings_and_a_missing_one_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let certs = dir.path().join("certs");
        std::fs::create_dir(&certs).unwrap();
        let deny = dir.path().join("deny.txt");
        std::fs::write(&deny, "# kept home\nlantern\n").unwrap();
        let text = format!(
            "gonk.layer = \"tasks offer quic://h:1 {c} ledger=crew collab=crew\"\n\
             gonk.layer = \"other take quic://h:1 {c} ledger=mine\"\n\
             gonk.layer.deny = \"{d}\"\n",
            c = certs.display(),
            d = deny.display()
        );
        let got = settings(&Flags::default(), &text, &homes()).unwrap();
        let offer = got.layers[0]
            .deny
            .as_ref()
            .expect("the offer binding has the deny file");
        assert_eq!(offer.matches("The Lantern demo"), Some(2));
        assert!(
            got.layers[1].deny.is_none(),
            "a take binding offers nothing"
        );

        std::fs::remove_file(&deny).unwrap();
        let refused = settings(&Flags::default(), &text, &homes()).unwrap_err();
        assert!(refused.contains("gonk.layer.deny"), "{refused}");
        let twice = format!("{text}gonk.layer.deny = \"/x\"\n");
        assert!(settings(&Flags::default(), &twice, &homes())
            .unwrap_err()
            .contains("given 2 times"));
    }

    /// Ledger #1856: `gonk.layers.local` names who else writes on this host's side of a layer.
    /// It reaches the Layers page's config, is refused without a Layers page, given twice, or
    /// naming nobody, and its absence means only the page's own identity.
    #[test]
    fn feeds_join_and_leave_parse_and_nothing_else_does() {
        let parse = |words: &[&str]| parse_feeds(words.iter().map(|w| w.to_string()));
        assert!(matches!(
            parse(&["join", "--data-home", "/d"]),
            Ok(Command::Feeds { op: FeedsOp::Join, flags }) if flags.data_home.is_some()
        ));
        assert!(matches!(
            parse(&["leave"]),
            Ok(Command::Feeds {
                op: FeedsOp::Leave,
                ..
            })
        ));
        assert!(parse(&["subscribe"]).is_err());
        assert!(parse(&[]).is_err());
        assert!(parse(&["join", "--force"]).is_err());
    }

    /// Ledger #3695: `gonk.inquiry.owner` reaches the settings beside a Layers page, and a bad
    /// line stops gonk at start: an owner the crate refuses, no Layers page to reach it through,
    /// a missing certificate directory, or the key twice. Without it, gonk starts unconfigured.
    #[test]
    fn the_inquiry_owner_needs_the_layers_view_and_a_good_name() {
        let dir = tempfile::tempdir().unwrap();
        for file in ["client.crt", "client.key", "server.crt"] {
            std::fs::write(dir.path().join(file), "pem").unwrap();
        }
        let view = format!(
            "gonk.layers.view = \"quic://h:1 {}\"\n",
            dir.path().display()
        );
        let owner = "gonk.inquiry.owner = \"brian\"\n";
        let got = settings(&Flags::default(), &format!("{view}{owner}"), &homes()).unwrap();
        assert_eq!(got.inquiry.as_deref(), Some("brian"));
        assert_eq!(
            settings(&Flags::default(), &view, &homes())
                .unwrap()
                .inquiry,
            None
        );
        assert_eq!(
            settings(&Flags::default(), "", &homes()).unwrap().inquiry,
            None
        );

        let refused = |text: String, says: &str| {
            let e = settings(&Flags::default(), &text, &homes()).unwrap_err();
            assert!(e.contains(says), "{text}: {e}");
        };
        refused(owner.to_string(), "gonk.layers.view");
        refused(
            format!("{view}gonk.inquiry.owner = \"Brian\"\n"),
            "lowercase",
        );
        refused(
            format!("{view}gonk.inquiry.owner = \"\"\n"),
            "gonk.inquiry.owner",
        );
        refused(format!("{view}{owner}{owner}"), "2 times");
        refused(
            format!("gonk.layers.view = \"quic://h:1 /nowhere/at/all\"\n{owner}"),
            "not a directory",
        );
    }

    /// Ledger #3980: `gonk.inquiry.layers` names the owner's five layers explicitly, as a host
    /// that named them so (the edge's `inquiry`, `inquiry-spam`, …) needs; each bad line stops
    /// gonk at start with a sentence naming the key. Without it the names are the owner's.
    #[test]
    fn the_inquiry_layers_line_names_all_five_or_stops_gonk() {
        let dir = tempfile::tempdir().unwrap();
        for file in ["client.crt", "client.key", "server.crt"] {
            std::fs::write(dir.path().join(file), "pem").unwrap();
        }
        let view = format!(
            "gonk.layers.view = \"quic://h:1 {}\"\n",
            dir.path().display()
        );
        let owner = "gonk.inquiry.owner = \"brian\"\n";
        let edge = "inquiry=inquiry spam=inquiry-spam holding=inquiry-hold \
                    examples=inquiry-example intents=inquiry-intent";
        let line = |names: &str| format!("gonk.inquiry.layers = \"{names}\"\n");
        let got = settings(
            &Flags::default(),
            &format!("{view}{owner}{}", line(edge)),
            &homes(),
        )
        .unwrap();
        assert_eq!(
            got.inquiry_layers,
            Some(ikigai_inquiry::Layers {
                inquiry: "inquiry".into(),
                spam: "inquiry-spam".into(),
                holding: "inquiry-hold".into(),
                examples: "inquiry-example".into(),
                intents: "inquiry-intent".into(),
            })
        );
        assert_eq!(
            settings(&Flags::default(), &format!("{view}{owner}"), &homes())
                .unwrap()
                .inquiry_layers,
            None
        );

        let refused = |names: &str, says: &[&str]| {
            let text = format!("{view}{owner}{}", line(names));
            let e = settings(&Flags::default(), &text, &homes()).unwrap_err();
            for word in says {
                assert!(e.contains(word), "{names}: {e}");
            }
            assert!(e.contains("gonk.inquiry.layers"), "{names}: {e}");
        };
        refused(&format!("{edge} extra=x"), &["`extra`", "not a key"]);
        refused(
            "inquiry=inquiry spam=inquiry-spam holding=inquiry-hold examples=inquiry-example",
            &["`intents`", "missing"],
        );
        refused(&format!("{edge} spam=again"), &["`spam`", "twice"]);
        refused(
            &edge.replace("holding=inquiry-hold", "holding=Inquiry-Hold"),
            &["`holding`", "lowercase"],
        );
        refused(
            &edge.replace(
                "examples=inquiry-example",
                "examples=a-name-longer-than-24-chars",
            ),
            &["`examples`", "24"],
        );
        refused(
            &edge.replace("intents=inquiry-intent", "intents="),
            &["`intents`"],
        );
        refused(
            &edge.replace("spam=inquiry-spam", "inquiry-spam"),
            &["`inquiry-spam`", "key=name"],
        );
        // The line without the owner it belongs to, and the line twice.
        let e = settings(
            &Flags::default(),
            &format!("{view}{}", line(edge)),
            &homes(),
        )
        .unwrap_err();
        assert!(
            e.contains("gonk.inquiry.layers") && e.contains("gonk.inquiry.owner"),
            "{e}"
        );
        let e = settings(
            &Flags::default(),
            &format!("{view}{owner}{}{}", line(edge), line(edge)),
            &homes(),
        )
        .unwrap_err();
        assert!(
            e.contains("gonk.inquiry.layers") && e.contains("2 times"),
            "{e}"
        );
    }

    #[test]
    fn the_local_participants_reach_the_layers_view() {
        let dir = tempfile::tempdir().unwrap();
        for file in ["client.crt", "client.key", "server.crt"] {
            std::fs::write(dir.path().join(file), "pem").unwrap();
        }
        let view = format!(
            "gonk.layers.view = \"quic://h:1 {}\"\n",
            dir.path().display()
        );
        let local = "gonk.layers.local = \"hub, plasma-gonk\"\n";

        let got = settings(&Flags::default(), &format!("{view}{local}"), &homes()).unwrap();
        assert_eq!(
            got.layers_view.unwrap().local,
            vec![
                "urn:collab:participant:hub".to_string(),
                "urn:collab:participant:plasma-gonk".to_string()
            ]
        );
        let none = settings(&Flags::default(), &view, &homes()).unwrap();
        assert!(none.layers_view.unwrap().local.is_empty());

        let alone = settings(&Flags::default(), local, &homes()).unwrap_err();
        assert!(alone.contains("no gonk.layers.view"), "{alone}");
        let twice = format!("{view}{local}{local}");
        assert!(settings(&Flags::default(), &twice, &homes())
            .unwrap_err()
            .contains("given 2 times"));
        let nobody = format!("{view}gonk.layers.local = \" , \"\n");
        assert!(settings(&Flags::default(), &nobody, &homes())
            .unwrap_err()
            .contains("names nobody"));
    }
}
