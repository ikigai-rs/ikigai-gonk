//! Passkey identity on the HTTP door — the same thing a client certificate is on the QUIC
//! door, arriving by a different route.
//!
//! # ★ One grant table for both doors
//!
//! A QUIC certificate fingerprint and a passkey credential are both **identities**, and
//! both map to a grant NAME in `gonk/clients.json`; the grant name maps to scopes in
//! `gonk/grants.json`, which is the only place a scope list lives:
//!
//! ```text
//! gonk/clients.json   { "clients":  { "<cert sha256>":     { "grant": "brian" } },
//!                       "passkeys": { "<credential id>":   { "grants": ["brian"], "label": "brian",
//!                                                             "public_key": "<SPKI, base64url>",
//!                                                             "sign_count": 0 } } }
//! gonk/grants.json    { "brian": ["urn:cap:ledger:read:default", …] }
//! gonk/invites.json   { "<sha256 of an invite code>": { "grant": "brian", "expires": 1757… } }
//!                     (a person's also has "person": "<IRI>" and "had_passkey": true|false)
//! ```
//!
//! ★ **People** (ledger [#4305](http://localhost:1062/l/default/item/4305)): `clients.json`
//! also holds `"people": { "<id>": { "label": "brian", "grants": ["brian"] } }`, and each
//! passkey entry names `"person": "urn:iki:gonk:person:id:<id>"` and `"rp_id": "localhost"`
//! in place of its own grants (its `grants`, and `grant` for a person with one, stay as a
//! copy of its person's that only an older gonk reads, so a downgrade still starts, ledger
//! #4368). People live in `clients.json`, not a file of their own, so a
//! passkey and the person it names are written together, under the one clients lock, in one
//! rename: no reader ever sees a passkey naming a person who is not there yet. An entry from
//! before people is read as a person of its own (`parse_passkeys`) and written so at the
//! next start, or before the next write ([`migrate_people`]). What follows says "a passkey's grants": they are its
//! person's.
//!
//! A passkey holds a LIST of grant names (ledger [#3388](http://localhost:1062/l/default/item/3388);
//! the single-name `"grant": "brian"` earlier servers wrote is still read) and its scopes are
//! their union. A grant is shared, so one person is widened by adding a grant to their passkey
//! ([`Passkeys::add_grant`], an invite redeemed while signed in), never by editing a grant.
//!
//! So a person with a laptop certificate and a passkey who are enrolled under one grant
//! cannot hold read over QUIC and write over HTTP by accident: there is one list to be
//! wrong in. Both files are re-read on every use — every QUIC connection, every HTTP request
//! carrying a session — so editing a grant or deleting an enrollment takes effect on the next
//! request, with no restart.
//!
//! # Registration: the INVITE is the trust anchor
//!
//! `ikigai-gonk passkey invite <name> --ledger …` writes the grant and a single-use,
//! expiring invite, and prints `http://localhost:<port>/#invite=<code>`. The browser that
//! opens it creates a credential and posts its public key with the code. Nothing here parses
//! an attestation — `ikigai-passkey` is an assertion verifier and holds no CBOR decoder —
//! because attestation answers "what kind of authenticator is this", and the question this
//! server needs answered is "was this person invited", which the code answers. Whoever holds
//! the invite IS the enrollee; that is what makes an invite a secret worth expiring.
//!
//! # Login: `ikigai_passkey::verify`, then a session
//!
//! A login answers a single-use challenge; the assertion is verified against the stored
//! key for the exact origin `http://localhost:<port>` and RP ID `localhost`, with user
//! verification REQUIRED (an identity that grants authority is a biometric or a PIN, not a
//! tap). Success mints a 256-bit session token, kept only as its SHA-256, for the session's
//! absolute lifetime at most (`gonk.http.session_max_hours`, see [`Passkeys::lifetime`]), and for
//! [`DEFAULT_IDLE_SECONDS`] (`gonk.http.session_idle_minutes`) after the last request that
//! carried it. It may write for 12 h of that at most (see the two bounds below).
//!
//! # Sessions survive a restart (ledger [#3229](http://localhost:1062/l/default/item/3229))
//!
//! Every live session is written to `gonk/sessions.json` beside the enrolled passkeys: the
//! SHA-256 of its token (never the token), its principal, its grant, when it was issued, when
//! it was last used and when it ends, and how far this server has read `gonk/passkeys.log`.
//! The file is written whole, to a temporary file renamed over it, readable by this user only.
//! A server starting over the same directory loads the sessions that have not expired and
//! drops the rest, and reads the log from where the last one stopped, so a `passkey logout
//! --all` or `passkey revoke` run while it was down still ends their sessions. An ending
//! (sign-out, sign out everywhere, a revoke, an expired lifetime) is written before the
//! request that caused it answers, so nothing ended comes back after a restart.
//!
//! # Two bounds: write lapses, reads run on (ledger [#3815](http://localhost:1062/l/default/item/3815))
//!
//! Every session has two absolute bounds, both counted from its sign-in and never moved by
//! use ([`Passkeys::write_seconds`], [`Passkeys::max_seconds`]):
//!
//! - **The write bound**, `issued + min(SESSION_SECONDS, session_max_hours)`: 12 h at most.
//!   Past it the session's scopes are filtered one by one to those [`read_only`] passes, plus
//!   any store time budget (`urn:cap:store:budget:<ms>`, ledger #4810, [`split_past_write`]),
//!   so it can still read but no longer write, claim or comment. A fresh sign-in by the same
//!   passkey restores the rest ([`Identity::restore`]).
//! - **The session's end**, `issued + session_max_hours` (up to
//!   [`READ_ONLY_SESSION_SECONDS`], 30 days), or the idle bound, whichever comes first. A
//!   grant with no read scope has nothing left past the write bound, so its session ends there.
//!
//! ⚠ The write bound is absolute, never sliding: an open page polls, so a bound that moved
//! with use would keep write alive in any open tab, or for a stolen cookie that polls. The
//! grant is re-read on every request, so a read-only grant widened to write writes until the
//! write bound of the session it is read in, and only reads after it.
//!
//! `sessions.json` holds no field for the write bound: each sign-in opens a new session, so
//! `issued` is the last sign-in. A gonk from before #3815 still ends a session at
//! `issued + lifetime(scopes)` as it reckons it (12 h for a grant that can write), so a
//! rollback can only end sessions sooner.
//!
//! # Ending a session (ledger [#1824](http://localhost:1062/l/default/item/1824))
//!
//! A session caches AUTHENTICATION only: every request re-reads `clients.json` and
//! `grants.json`, so a narrowed grant takes effect at the next request. A REVOKED credential
//! goes further: its sessions are DELETED, never just refused, so nothing done to the files
//! afterwards (enrolling the same credential again, restoring `clients.json` from a backup)
//! brings one back. A fresh sign-in is the only way to a new session.
//!
//! `passkey revoke` runs in another process and cannot reach this table, so the cross-process
//! channel is the file it already writes: `gonk/passkeys.log`. The server tails it
//! ([`Passkeys::identity`] and [`Passkeys::login`] read what was appended since they last
//! looked), and a `gonk:PasskeyRevoked` or `gonk:PasskeySessionsEnded` line ends every session
//! of the credential it names. `passkey logout --all` writes the second; `/auth/logout-all`
//! does the same for the signed-in caller's own credential. And a request whose credential is
//! no longer enrolled deletes its session there and then, so a revoke whose log line could not
//! be written still ends it at the next request.
//!
//! Every sign-in, sign-out and session ending writes one entry into the log segment the door
//! lines go to ([`crate::access::Record`], ledger #383): [`LOGIN_CLASS`] or [`LOGOUT_CLASS`],
//! the passkey resource, then `door`, `outcome`, `principal`, `credential` (`log:passkey`),
//! `passkey` (the credential id), `sessions` and (on a logout) `why`. Never a token.
//!
//! ★ **What each of these records is, and why there is one of each** (ledger #383):
//!
//! - **The segment's sign-in entries** are HISTORY: who held a session, from when. They were
//!   stderr lines until ledger #383, which made them segment entries, hash-chained with the
//!   door lines.
//! - **`gonk/passkeys.log` stays**, because it is a COMMAND CHANNEL, not history: `passkey
//!   revoke` and `passkey logout --all` run in another process and tell this server, through it,
//!   to end sessions, and `sessions.json` holds how far it was read. The server's entry for
//!   acting on one (`door=cli`, `why=revoked`) records what the SERVER did, sessions ended, and
//!   the file line records what the operator asked, so neither repeats the other. Moving the
//!   channel onto the segment would put a second process's writes into this process's chain,
//!   which `ikigai-log` keeps to one writer per segment.
//! - **`gonk/sessions.json` stays**: it is STATE, the live session table a restart reloads,
//!   rewritten whole; a session that ended is gone from it, and its ending is in the segment.
//!
//! ★ **The server sets the session cookie, `HttpOnly`** ([#1591](http://localhost:1062/l/default/item/1591)):
//! `login`, `add-grant` and `reassert` answer through `ikigai_web::with_headers` with a
//! `Set-Cookie` ([`session_cookie`]), and the HTTP door accepts that header from an endpoint
//! (`EndpointHeader::SetCookie`, `crate::doors::edge_config_with`). ★ **The cookie is the only
//! place the token travels** ([#4542](http://localhost:1062/l/default/item/4542)): those
//! answers' JSON bodies carry `sessionId` (the token's SHA-256, [`session_id`], which names a
//! session and authorizes nothing) but never the token, so the script that made the request,
//! any other script on the page, and anything that logs response bodies see no bearer
//! credential. No script on any `http://localhost:*` page (cookies are scoped by host, not
//! port) can read the token. The page names no token: `session`, `logout`, `logout-all`,
//! `add-grant-options`, `add-grant` and `reassert` read the session from the capability's
//! principal and session key, which the door derives from the cookie. ★ Over HTTP no body
//! names a token at all (ledger #4543): the passkey resource refuses one there
//! (`crate::doors::HTTP_DOOR_MARKER`), whatever route the request took, since a body token
//! would skip the cookie's binding to the browser that signed in. Only the owner's Unix socket
//! may still name a token in the body of those requests.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hmac::{Hmac, Mac};
use ikigai_passkey::{Assertion, Policy, RegisteredCredential};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::quic::{self, Layout};

/// The relying-party ID. ⚠ An IP address is not a valid RP ID, so the page must be opened
/// as `http://localhost:<port>` — never `http://127.0.0.1:<port>` — or the browser refuses
/// to create or use a credential at all.
pub const RP_ID: &str = "localhost";

/// The cookie the session token rides in. The SERVER sets it (`HttpOnly`, so no script on
/// any `localhost` page can read it), with [`session_cookie`], and clears it with
/// [`CLEAR_SESSION_COOKIE`].
pub const SESSION_COOKIE: &str = "gonk_session";

/// The `Set-Cookie` value that opens a session: `HttpOnly`, `SameSite=Strict`, for the whole
/// origin, for `seconds`. ⚠ No `Secure`: the local listener serves plain `http://localhost`;
/// the public listener's cookie is [`Site::session_cookie`], which carries it.
pub fn session_cookie(token: &str, seconds: u64) -> String {
    format!("{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={seconds}")
}

/// The site a passkey ceremony runs at: one per HTTP listener (ledger #4367). The local
/// listener's is `localhost` at `http://localhost:<port>`; the public listener's (behind a TLS
/// proxy, `gonk.http.public_origin`) is the origin's full host at that `https://` origin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    /// The WebAuthn relying-party id: `localhost`, or the public origin's whole host (never a
    /// parent domain: `ts.net` is a public suffix).
    pub rp_id: String,
    /// The only origin a ceremony at this site is accepted from.
    pub origin: String,
    /// Whether the session cookie carries `Secure` (the public listener, served over TLS).
    pub secure: bool,
}

impl Site {
    /// The local listener's site: `localhost` at `http://localhost:{port}`, no `Secure`.
    pub fn local(port: u16) -> Site {
        Site {
            rp_id: RP_ID.to_string(),
            origin: format!("http://localhost:{port}"),
            secure: false,
        }
    }

    /// The public listener's site at `origin` (`https://<host>`, already validated by
    /// [`crate::config`]): its host is the relying party, and its cookie carries `Secure`.
    ///
    /// ```
    /// use ikigai_gonk::identity::Site;
    /// let site = Site::public("https://box.tail1.ts.net");
    /// assert_eq!(site.rp_id, "box.tail1.ts.net");
    /// assert!(site.session_cookie("t", 5).contains("; Secure"));
    /// ```
    pub fn public(origin: &str) -> Site {
        let origin = origin.trim().trim_end_matches('/').to_ascii_lowercase();
        let host = origin
            .strip_prefix("https://")
            .unwrap_or(&origin)
            .split(':')
            .next()
            .unwrap_or_default()
            .to_string();
        Site {
            rp_id: host,
            origin,
            secure: true,
        }
    }

    /// The `Set-Cookie` value that opens a session at this site ([`session_cookie`], plus
    /// `Secure` at the public listener).
    pub fn session_cookie(&self, token: &str, seconds: u64) -> String {
        let cookie = session_cookie(token, seconds);
        if self.secure {
            format!("{cookie}; Secure")
        } else {
            cookie
        }
    }

    /// The `Set-Cookie` value that ends the session at this site.
    pub fn clear_session_cookie(&self) -> String {
        if self.secure {
            format!("{CLEAR_SESSION_COOKIE}; Secure")
        } else {
            CLEAR_SESSION_COOKIE.to_string()
        }
    }
}

/// The `Set-Cookie` value that ends the session in this browser.
pub const CLEAR_SESSION_COOKIE: &str =
    "gonk_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0";

/// Who a passkey request says is signed in: a session token a caller holds (the socket, a
/// test, an older page), or what the HTTP door derives from the HttpOnly cookie a page cannot
/// read — the request's own session, by its key, beside the principal.
#[derive(Clone, Copy, Debug)]
pub enum SignedIn<'a> {
    /// A session token.
    Token(&'a str),
    /// The capability's principal ([`passkey_iri`] or [`person_iri`]), if any, and no session
    /// key. ★ A principal says WHO, never WHICH session, so [`Passkeys::signed_in`] answers it
    /// with no session at all. It used to answer, and restart the idle clock of, the newest
    /// live session of any passkey the principal stands for, which kept another device's
    /// session alive and told this request that session's bounds. A caller that has the
    /// request's session key passes [`SignedIn::Session`]; a re-assertion may still name its
    /// session by `sessionId` beside a principal ([`Passkeys::reassert_options`]).
    Principal(Option<&'a str>),
    /// The HTTP door's request (ledger #4363): the key of the session its cookie names (the
    /// [`session_id`] of the token, which the door puts in the capability) and the principal
    /// the door stamped. It answers THAT session only, never another device's session of the
    /// same person; a key whose session's passkey the principal does not stand for answers
    /// nobody.
    Session {
        /// The session's key in the session table: the SHA-256 of its token, hex.
        key: &'a str,
        /// The capability's principal, if any.
        principal: Option<&'a str>,
    },
}

impl SignedIn<'_> {
    /// The principal this names, if it names one: the door's ([`SignedIn::Principal`],
    /// [`SignedIn::Session`]), never a token's.
    pub fn principal(&self) -> Option<&str> {
        match self {
            SignedIn::Token(_) => None,
            SignedIn::Principal(principal) | SignedIn::Session { principal, .. } => *principal,
        }
    }
}

/// What [`Passkeys::logout_session`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionSignOut {
    /// How many sessions ended, of every passkey it reached.
    pub sessions: usize,
    /// `gonk/clients.json` could not be read, so the person's other passkeys could not be
    /// listed: only the sessions of the session's own passkey ended, and the others may still
    /// be signed in. The HTTP answer says so as `"otherPasskeysUnchecked": true`.
    pub others_unchecked: bool,
}

/// How long a session may WRITE (anything beyond read) at most, however busy it is and
/// whatever `gonk.http.session_max_hours` says; also that setting's default. Past it the
/// session keeps only its read scopes and its store budget ([`split_past_write`],
/// [`Passkeys::write_seconds`]).
pub const SESSION_SECONDS: u64 = 12 * 60 * 60;

/// The longest `gonk.http.session_max_hours` may make a session, which past
/// [`SESSION_SECONDS`] only READS: 30 days. Never unbounded: a stolen cookie still reads
/// everything its grant covers.
pub const READ_ONLY_SESSION_SECONDS: u64 = 720 * 60 * 60;

/// How long after its sign-in a session ends at the latest, for `gonk.http.session_max_hours`
/// at `max_seconds`: the setting, clamped to [`READ_ONLY_SESSION_SECONDS`]. What
/// [`Passkeys::with_max_seconds`] keeps and what [`crate::practices`] states, so the two
/// cannot drift.
pub fn session_end_seconds(max_seconds: u64) -> u64 {
    max_seconds.clamp(1, READ_ONLY_SESSION_SECONDS)
}

/// How long after its sign-in a session may write, for `gonk.http.session_max_hours` at
/// `max_seconds`: [`SESSION_SECONDS`], or the setting if that is shorter. What
/// [`Passkeys::write_seconds`] answers and what [`crate::practices`] states.
pub fn write_end_seconds(max_seconds: u64) -> u64 {
    session_end_seconds(max_seconds).min(SESSION_SECONDS)
}

/// How often ended sessions are removed when nobody presents them (ledger #4569): the
/// period of [`start_session_sweep`]'s timer. A session is refused the moment it ends
/// ([`Passkeys::identity`]); its record, in memory and in `gonk/sessions.json`, is deleted
/// within this long after that, by [`Passkeys::sweep_ended`], even on a server nobody uses.
pub const SESSION_SWEEP_SECONDS: u64 = 5 * 60;

/// Remove ended sessions from `passkeys` every [`SESSION_SWEEP_SECONDS`], on the timer this
/// server's other repeated work runs on ([`crate::backup::BackupTimer`], as the lapse sweep
/// uses it), on its own thread. A run that fails says so once on stderr and the next run
/// goes on. The sweep stops when the returned handle is dropped, so `main` keeps it for as
/// long as the door serves.
pub fn start_session_sweep(passkeys: std::sync::Arc<Passkeys>) -> ikigai_time::TimerHandle {
    use ikigai_time::TimerBackend;
    let every = std::time::Duration::from_secs(SESSION_SWEEP_SECONDS);
    let timer = crate::backup::BackupTimer::new(every, crate::backup::NextRun::default());
    timer.start(
        every,
        true,
        std::sync::Arc::new(move || {
            if let Err(e) = passkeys.sweep_ended(now_seconds()) {
                eprintln!("ikigai-gonk: ended sessions not removed this run: {e}");
            }
        }),
    )
}

/// Whether every scope in `scopes` only reads (`urn:cap:<family>:read:…`). Anything else —
/// write, claim, comment, an alias scheme, a token this rule does not know — is not a read,
/// so a grant holding it is not read-only. A store budget (`urn:cap:store:budget:<ms>`) is
/// not a read here either: it changes no state and outlives the write bound
/// ([`split_past_write`]), but never makes a session last longer by itself. An empty list is
/// not read-only: it grants nothing, and gains nothing from a longer session.
///
/// ```
/// use ikigai_gonk::identity::read_only;
/// let read = ["urn:cap:ledger:read:acme".to_string(),
///             "urn:cap:store:read:graph:urn:iki:ledger:graph:acme".to_string()];
/// assert!(read_only(&read));
/// let mut write = read.to_vec();
/// write.push("urn:cap:ledger:comment:acme".to_string());
/// assert!(!read_only(&write));
/// assert!(!read_only(&[]));
/// ```
pub fn read_only(scopes: &[String]) -> bool {
    !scopes.is_empty()
        && scopes.iter().all(|s| {
            let mut parts = s.split(':');
            parts.next() == Some("urn")
                && parts.next() == Some("cap")
                && parts.next().is_some()
                && parts.next() == Some("read")
        })
}

/// `scopes` split into those that only read ([`read_only`], one by one) and the rest. What a
/// session keeps past its write bound is [`split_past_write`]: these reads and a store budget.
///
/// ```
/// use ikigai_gonk::identity::split_reads;
/// let scopes = ["urn:cap:ledger:read:acme".to_string(),
///               "urn:cap:ledger:write:acme".to_string()];
/// let (reads, rest) = split_reads(&scopes);
/// assert_eq!(reads, ["urn:cap:ledger:read:acme"]);
/// assert_eq!(rest, ["urn:cap:ledger:write:acme"]);
/// ```
pub fn split_reads(scopes: &[String]) -> (Vec<String>, Vec<String>) {
    scopes
        .iter()
        .cloned()
        .partition(|scope| read_only(std::slice::from_ref(scope)))
}

/// The families an unproven request keeps beside its reads ([`split_unproven`], ledger #4543):
/// scopes that change no state by themselves. A derivation (`urn:cap:net:`) spends but writes
/// only through a store or ledger write scope; a script run (`urn:cap:script:run:`) runs under
/// the caller's capability, so a Sink it composes needs a write scope too; `urn:cap:store:answer:`
/// sizes an answer. An allowlist: a family added later is held back until someone decides.
///
/// ★ **`urn:cap:kernel:inspect` stays out, on purpose** (ledger
/// [#4731](http://localhost:1062/l/default/item/4731)). It changes nothing, but the Dashboard's
/// Cache tab it opens shows the NAMES of what other callers have read (`crate::operator` shows
/// names, never arguments), so a copied session cookie must not see them. Kept out, the tab is
/// proof-bound: a navigation to it draws its page with a note and no readout, and `web/gonk.js`
/// asks for its panel and parts with the same proof of possession it signs writes with
/// (`crate::dashboard::Tab::proof_bound`). A request without the proof is refused it, as before.
/// A page whose READ needs a scope this list drops is treated the same way, or says why not.
///
/// ★ **`urn:cap:store:budget:` is kept** (ledger #4810): `<ms>` lengthens the store time a read
/// may take. Safe because it changes no state, and only lengthens a read the grant already
/// allows, inside the caller's share and the store's ceiling. Whatever follows the prefix is
/// kept, an empty value or `*` or a word (`urn:cap:store:budget:forever`) too, and is inert:
/// the store gives the base. Without it every
/// page GET ran at the store's 5 s base and was refused over-budget. Past the write bound it
/// is kept too ([`split_past_write`]).
pub const UNPROVEN_KEEPS: [&str; 4] = [
    "urn:cap:net:",
    "urn:cap:script:run:",
    "urn:cap:store:answer:",
    BUDGET_PREFIX,
];

/// The scope prefix of a store time budget grant (`urn:cap:store:budget:<ms>`).
pub const BUDGET_PREFIX: &str = "urn:cap:store:budget:";

/// What a session keeps past its write bound, and what lapses: the reads ([`split_reads`])
/// and a store budget grant, which changes no state and only lengthens a read. It is NOT a
/// read for [`read_only`] or [`split_reads`], so it never lengthens a session by itself.
/// Only the prefix `urn:cap:store:budget:` is kept: `urn:cap:store:budget` and
/// `urn:cap:store:budgetary:…` lapse. What follows the colon is not looked at, so an empty
/// value (`urn:cap:store:budget:`), `urn:cap:store:budget:*` and a word
/// (`urn:cap:store:budget:forever`) are kept too and are inert: the store gives the base.
///
/// ```
/// use ikigai_gonk::identity::split_past_write;
/// let scopes = ["urn:cap:ledger:read:acme".to_string(),
///               "urn:cap:store:budget:15000".to_string(),
///               "urn:cap:ledger:write:acme".to_string()];
/// let (kept, lapsed) = split_past_write(&scopes);
/// assert_eq!(kept, ["urn:cap:ledger:read:acme", "urn:cap:store:budget:15000"]);
/// assert_eq!(lapsed, ["urn:cap:ledger:write:acme"]);
/// ```
pub fn split_past_write(scopes: &[String]) -> (Vec<String>, Vec<String>) {
    scopes.iter().cloned().partition(|scope| {
        scope.starts_with(BUDGET_PREFIX) || read_only(std::slice::from_ref(scope))
    })
}

/// `scopes` split into what a request with no proof of possession keeps — the reads
/// ([`read_only`]) and [`UNPROVEN_KEEPS`] — and the rest, which can change state.
///
/// ```
/// use ikigai_gonk::identity::split_unproven;
/// let scopes = ["urn:cap:ledger:read:acme".to_string(),
///               "urn:cap:net:localhost".to_string(),
///               "urn:cap:ledger:write:acme".to_string(),
///               "urn:cap:annotate".to_string()];
/// let (kept, rest) = split_unproven(&scopes);
/// assert_eq!(kept, ["urn:cap:ledger:read:acme", "urn:cap:net:localhost"]);
/// assert_eq!(rest, ["urn:cap:ledger:write:acme", "urn:cap:annotate"]);
/// ```
pub fn split_unproven(scopes: &[String]) -> (Vec<String>, Vec<String>) {
    scopes.iter().cloned().partition(|scope| {
        read_only(std::slice::from_ref(scope))
            // gonk's own fixed reads are spelled with `read` LAST (`urn:cap:gonk:layers:read`).
            || (scope.starts_with("urn:cap:gonk:") && scope.ends_with(":read"))
            || UNPROVEN_KEEPS
                .iter()
                .any(|family| scope.starts_with(family))
    })
}

/// How long a session lasts with no request carrying it (the idle bound), when no
/// `gonk.http.session_idle_minutes` line says otherwise: one hour.
///
/// ⚠ An open gonk page polls (the Queue badge, the Layers count), and a poll carries the
/// cookie, so a tab left open keeps its session alive to the absolute bound. The idle bound
/// ends the session of a closed tab or a sleeping machine.
pub const DEFAULT_IDLE_SECONDS: u64 = 60 * 60;

/// How long a challenge may wait for its answer.
pub const CHALLENGE_SECONDS: u64 = 5 * 60;

/// How long an invite is valid by default.
pub const INVITE_MINUTES: u64 = 30;

/// The most challenges a flood could once hold, and the server's session bound before ledger
/// #5357 (now [`DEFAULT_MAX_SESSIONS`], `gonk.http.sessions.max`).
///
/// ★ Challenges are NOT bounded by it, because they are not held (ledger
/// [#2804](http://localhost:1062/l/default/item/2804)). Any process on this machine may mint
/// one, and through 44c1d03 each was kept until it expired and the 257th was refused: 256
/// header-less posts locked sign-in out for five minutes, renewably. Evicting instead would
/// only move the lockout (a flood evicts the real ceremony before the person touches the
/// key). So a challenge is SEALED ([`Passkeys::challenge`]): what it is for and when it
/// expires, under an HMAC keyed by this server. Only an ANSWERED challenge is remembered —
/// after a passkey signed it or an invite enrolled it — so only what a credential holder does
/// can grow memory.
pub const MAX_PENDING: usize = 256;

/// Where the room for a session [`Passkeys::open_session_in`] opens comes from (ledger #5357).
enum Room {
    /// A new session: it adds one to the table, so a full server makes room or refuses.
    New,
    /// It replaces this session (its key in the table), ended in the same step: "Reopen
    /// writes". It adds nothing, so a full or over-full server always has room.
    Replaces(String),
    /// The caller already ended this person's sessions for it ("Add grant", which ends them
    /// before the wider grant is written, and checked for room before the invite was spent).
    Reserved,
}

/// The most sessions the server holds at once when no `gonk.http.sessions.max` line says
/// otherwise (ledger #5357; 256 before it).
///
/// ★ Sized from the measured cost of one session (measured 2027-01-01): 547 bytes held in
/// memory, measured by `tests/session_memory_5357.rs` with a counting allocator (the bytes a
/// restarted relying party still holds after loading 1025 sessions, less what it holds after
/// loading one, over 1024; the table's slots and growth included, allocator rounding not), and
/// 449 bytes in `gonk/sessions.json` (`one_sessions_memory_and_file_cost_fit_the_default_bound`),
/// which is rewritten WHOLE on every sign-in, sign-out and `last_seen` refresh. At 1024
/// sessions that is about 0.56 MB held and a file of about 0.45 MB per write: memory would
/// allow far more, the whole-file rewrite is what bounds it ([`MOST_MAX_SESSIONS`]). 1024 is
/// 128 people at [`DEFAULT_SESSIONS_PER_PERSON`].
///
/// Only a passkey can open a session, so no anonymous caller can fill it, and since
/// [`DEFAULT_SESSIONS_PER_PERSON`] no single person can either. When it is full, a sign-in
/// first drops expired and idle-bound sessions, then as many sessions of anybody's unused for
/// [`FULL_IDLE_SECONDS`] as it needs; it never ends a session used more recently than that.
/// When that is not enough it REFUSES, ending nothing, and says what is full and when enough
/// sessions can have gone to try again.
pub const DEFAULT_MAX_SESSIONS: usize = 1024;

/// The most `gonk.http.sessions.max` may say (ledger #5357): 16,384. ★ Measured, not
/// computed: a sign-in into a full table, and the whole-file rewrite of `gonk/sessions.json`
/// that a request refreshing `last_seen` does under the session lock, each grow with the table
/// (`sign_in_time_at_each_bound`, a RELEASE build, 2027-01-01, on an Apple-silicon Mac):
///
/// | sessions | sign-in | rewrite under the lock |
/// |---:|---:|---:|
/// | 1,024 | 4.9 ms | 4.7 ms |
/// | 8,192 | 14.3 ms | 13.3 ms |
/// | 16,384 | 23.6 ms | 23.7 ms |
/// | 32,768 | 46.7 ms | 45.1 ms |
/// | 65,536 | 107.2 ms | 97.9 ms |
///
/// Neither may take more than 50 ms: every other request waits on that lock meanwhile.
/// 32,768 is just under it on this machine and would not be on a slower host, so the bound
/// is 16,384, about half of it. 65,536 (the first round's bound) took 0.78 s in a debug build.
pub const MOST_MAX_SESSIONS: usize = 16_384;

/// The most sessions one PERSON holds at once (over every passkey that names them, ledger
/// #5357; a passkey naming no person counts as its own), when no
/// `gonk.http.sessions.per_person` line says otherwise. ★ Past it, a sign-in by any of that
/// person's passkeys ENDS their own least recently used session (the oldest `last_seen`, then
/// the oldest sign-in; in `Passkeys::open_session`), so the person signing in again is the only
/// one signed out, on a device they used least recently, and the page says so. Before #5357
/// the bound was 16 per passkey, so a person with several passkeys could hold 16 each.
pub const DEFAULT_SESSIONS_PER_PERSON: usize = 8;

/// How long a session must have gone unused before a sign-in into a FULL server may end it
/// to make room (ledger #5357): 15 minutes. A gonk page in a VISIBLE tab polls every few
/// seconds, so its session is never this idle; one used more recently is active and is never
/// ended for someone else. ★ A HIDDEN tab sends nothing (`pagePoll` in `web/gonk.js` skips
/// its fetch while `document.hidden`), so a page left open in a background tab for 15 minutes
/// CAN be signed out by a sign-in into a full server, and reads as signed out when shown.
pub const FULL_IDLE_SECONDS: u64 = 15 * 60;

/// The IRI prefix a signed-in passkey is NAMED by when the door stamps a write — the
/// `principal` the HTTP transport attaches (see [`crate::doors::http_principal`]), and the
/// `author` the form adapter forwards to the ledger.
///
/// ★ The tail is the CREDENTIAL ID, not the label. A label is a display name an operator
/// may change (`"Touch ID"`), and two passkeys can share one; the credential id is what the
/// authenticator minted and what `clients.json` is keyed by, so a relabeled passkey keeps
/// its history and two passkeys named alike stay distinct. The IRI is what the store holds;
/// only the face translates it back to a label ([`Passkeys::labels`]).
pub const PASSKEY_IRI_PREFIX: &str = "urn:iki:gonk:passkey:";

/// The stable IRI of the passkey enrolled under `credential_id` (base64url, so the tail
/// needs no escaping).
pub fn passkey_iri(credential_id: &str) -> String {
    format!("{PASSKEY_IRI_PREFIX}{credential_id}")
}

/// Why a passkey with the credential id `id` cannot be enrolled because no door could name
/// it, or `None` when one can.
///
/// The HTTP door mints [`passkey_iri`] into each signed-in request's capability, and the log
/// writes it as the `principal=` of every line (ledger #383). Core refuses a principal past
/// [`ikigai_core::MAX_PRINCIPAL_LEN`] bytes, and WebAuthn lets an authenticator choose an id of
/// up to 1023 bytes, so through ledger #3414 a long one enrolled and every request it signed
/// was attributed to `anon`. A credential id of up to 368 bytes fits.
pub fn principal_refusal(id: &str) -> Option<String> {
    let iri = passkey_iri(id);
    ikigai_core::Capability::scoped(Vec::<String>::new())
        .with_principal(&iri)
        .err()
        .map(|e| {
            format!(
                "this passkey's credential id ({} characters) is too long to name its holder \
                 ({e}); use another authenticator",
                id.len()
            )
        })
}

/// The prefix of a person's IRI (ledger [#4305](http://localhost:1062/l/default/item/4305)):
/// `urn:iki:gonk:person:id:<id>`. A person is what several passkeys name — a laptop's, a
/// phone's, one registered at another origin — and holds the label and the grant list they
/// share. The `<id>` is short, generated and base64url, so it needs no escaping and leaves the
/// IRI far under core's principal length limit.
pub const PERSON_IRI_PREFIX: &str = "urn:iki:gonk:person:id:";

/// The IRI of the person `id` names.
pub fn person_iri(id: &str) -> String {
    format!("{PERSON_IRI_PREFIX}{id}")
}

/// The id a [`person_iri`] names, or `None` for any other text.
pub fn person_id(iri: &str) -> Option<&str> {
    iri.strip_prefix(PERSON_IRI_PREFIX)
        .filter(|id| !id.is_empty())
}

/// The person id an enrollment from before people existed is migrated to: the first 9 bytes
/// of the SHA-256 of its credential id, base64url (12 characters). Derived, not random, so a
/// file read before its migration is written names the same person the migration writes, and
/// a second migration has nothing to decide.
fn migrated_person_id(credential_id: &str) -> String {
    let digest = Sha256::digest(credential_id.as_bytes());
    URL_SAFE_NO_PAD.encode(&digest[..9])
}

/// A fresh person id: 9 random bytes from `random`, base64url (12 characters).
fn new_person_id(random: &Random) -> Result<String, String> {
    random_b64_from(random, 9)
}

/// The credential id a [`passkey_iri`] names, or `None` for any other text — a plain-name
/// author written by hand, or by the cli.
pub fn passkey_credential(author: &str) -> Option<&str> {
    author.strip_prefix(PASSKEY_IRI_PREFIX)
}

/// One enrolled passkey, as `clients.json` holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enrolled {
    /// base64url of the credential id.
    pub credential_id: String,
    /// The person this passkey names ([`person_iri`]). Several passkeys may name one person.
    pub person: String,
    /// The WebAuthn relying-party id this passkey was registered at ([`RP_ID`] for every
    /// passkey so far). A passkey signs in only at that relying party.
    pub rp_id: String,
    /// ★ Its PERSON's grant names (ledger #4305): grants live on the person, so every passkey
    /// of one person holds the same list. The grant names — keys of `grants.json` — this passkey holds, in the order they were
    /// added, never empty. Its scopes are the union of theirs ([`scopes_of_all`]). A grant is
    /// shared by every passkey that holds it, so a passkey is WIDENED by adding a grant to its
    /// own list ([`Passkeys::add_grant`]), never by editing a shared grant (ledger
    /// [#3388](http://localhost:1062/l/default/item/3388)).
    pub grants: Vec<String>,
    /// A human label.
    pub label: String,
    /// base64url of the SPKI DER public key.
    pub public_key: String,
    /// The highest signature counter seen.
    pub sign_count: u32,
}

impl Enrolled {
    /// The grant names as one line for a person: `brian`, or `brian, reviewer`.
    pub fn grant_names(&self) -> String {
        self.grants.join(", ")
    }
}

/// Every enrolled passkey, by credential id. Absent file or key: none.
pub fn read_passkeys(layout: &Layout) -> Result<BTreeMap<String, Enrolled>, String> {
    let doc = quic::read_object(&layout.clients_json())?;
    parse_passkeys(&doc)
}

pub(crate) fn parse_passkeys(
    doc: &Map<String, Value>,
) -> Result<BTreeMap<String, Enrolled>, String> {
    let mut out = BTreeMap::new();
    let Some(map) = doc.get("passkeys") else {
        return Ok(out);
    };
    let map = map
        .as_object()
        .ok_or("`passkeys` in clients.json must be an object of credential id → entry")?;
    let people = parse_people(doc)?;
    for (id, entry) in map {
        let field = |name: &str| {
            entry
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("passkey `{id}` has no `{name}`"))
        };
        let (person, grants, label) = match entry.get("person") {
            None | Some(Value::Null) => {
                // An enrollment from before people (ledger #4305): its own person, carrying
                // its grants, exactly as [`migrate_people`] writes it.
                let grants = entry_grants(id, entry)?;
                let label = field("label").unwrap_or_else(|_| grants[0].clone());
                let pid = migrated_person_id(id);
                // ★ Unless that person already exists (ledger #4368): an old-form entry put
                // back by hand, or rewritten by an older gonk, holds its PERSON's grants, as
                // the migration will make it, never a list of its own beside the person's.
                let grants = people.get(&pid).map_or(grants, |p| p.grants.clone());
                (person_iri(&pid), grants, label)
            }
            Some(Value::String(iri)) => {
                let who = person_id(iri)
                    .and_then(|pid| people.get(pid))
                    .ok_or_else(|| {
                        format!("passkey `{id}` names person `{iri}`, who is not in `people`")
                    })?;
                let label = field("label").unwrap_or_else(|_| who.label.clone());
                (iri.clone(), who.grants.clone(), label)
            }
            Some(_) => return Err(format!("passkey `{id}`'s `person` must be a person IRI")),
        };
        out.insert(
            id.clone(),
            Enrolled {
                credential_id: id.clone(),
                person,
                rp_id: field("rp_id").unwrap_or_else(|_| RP_ID.to_string()),
                label,
                grants,
                public_key: field("public_key")?,
                sign_count: entry
                    .get("sign_count")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(0),
            },
        );
    }
    Ok(out)
}

/// One person, as the `people` section of `clients.json` holds it (ledger #4305).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// The person's label: what an author naming the person, or any of its passkeys, reads as.
    pub label: String,
    /// The grant names every passkey of this person holds, never empty.
    pub grants: Vec<String>,
}

/// The `people` section of `clients.json`, by person id. Absent: none.
pub(crate) fn parse_people(doc: &Map<String, Value>) -> Result<BTreeMap<String, Person>, String> {
    let mut out = BTreeMap::new();
    let Some(map) = doc.get("people") else {
        return Ok(out);
    };
    let map = map
        .as_object()
        .ok_or("`people` in clients.json must be an object of person id → entry")?;
    for (id, entry) in map {
        let grants = entry_grants(id, entry).map_err(|e| e.replacen("passkey", "person", 1))?;
        let label = entry
            .get("label")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| grants[0].clone());
        out.insert(id.clone(), Person { label, grants });
    }
    Ok(out)
}

/// The file [`migrate_people`] keeps the pre-migration `clients.json` in.
pub fn people_backup(layout: &Layout) -> std::path::PathBuf {
    layout
        .clients_json()
        .with_file_name("clients.json.before-people")
}

/// What one [`migrate`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Migration {
    /// How many passkey entries from before people now name a person.
    pub migrated: usize,
    /// The file holding `clients.json` as it was before them: [`people_backup`], or a
    /// stamped `clients.json.before-people-<UTC>` beside it when that one already held an
    /// older file (a re-upgrade after a rollback, ledger #4368). `None` when none migrated.
    pub backup: Option<std::path::PathBuf>,
    /// How many migrated entries' compatibility `grants` were rewritten to their person's.
    pub mirrored: usize,
}

/// Give every enrollment from before people its person (ledger #4305), under the clients
/// lock (`migrate_locked`). Returns how many passkeys were migrated.
pub fn migrate_people(layout: &Layout) -> Result<usize, String> {
    migrate(layout).map(|m| m.migrated)
}

/// [`migrate_people`], saying what it did and which backup holds the file before.
pub fn migrate(layout: &Layout) -> Result<Migration, String> {
    match std::fs::metadata(layout.clients_json()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Migration::default()),
        _ => {}
    }
    let lock = layout.lock_clients()?;
    migrate_locked(layout, &lock)
}

/// The sentence a start (or a cli write) prints after a migration that did something.
pub fn migration_line(layout: &Layout, done: &Migration) -> Option<String> {
    let backup = done.backup.as_ref()?;
    Some(format!(
        "gonk: gave {} passkey(s) a person each in {} (the file before is {})",
        done.migrated,
        layout.clients_json().display(),
        backup.display()
    ))
}

/// Set a passkey entry's compatibility grants to its person's (ledger #4368): `grants`, and
/// `grant` too when the person holds exactly one. This server ignores both on an entry that
/// names a person; every gonk from before people reads them (ledger-v0.18.0 through v0.24.x
/// read `grant`, v0.25.0 `grants`, refusing the two when they disagree), so a downgrade
/// starts and signs each passkey in with its person's grants. Returns whether it changed.
fn mirror_grants(object: &mut Map<String, Value>, grants: &[String]) -> bool {
    let before = (object.get("grants").cloned(), object.get("grant").cloned());
    object.insert("grants".to_string(), json!(grants));
    match grants {
        [one] => object.insert("grant".to_string(), Value::String(one.clone())),
        _ => object.remove("grant"),
    };
    before != (object.get("grants").cloned(), object.get("grant").cloned())
}

/// Give every enrollment from before people its own person (ledger #4305): a new `people`
/// entry carrying that passkey's label and grants, and `person` and `rp_id = "localhost"` on
/// the passkey. Nothing is merged: two passkeys become two people, and `passkey attach` is how
/// an operator makes them one. The new file is written whole and renamed into place. A file
/// with nothing to change is not written, so a second run changes nothing.
///
/// ★ **The backup is always a file from before people** (ledger #4368). Every writer of
/// `clients.json` runs this first, under the lock it holds, so no new-form entry is written
/// before the first backup. The first is [`people_backup`], never overwritten; when it is
/// there and differs from the file being migrated now (a rollback restored it, an older gonk
/// changed it, and this is the re-upgrade), the file is kept as a stamped one beside it and
/// that is the one [`Migration::backup`] names.
///
/// ★ **An old-form entry whose person already exists** (put back by hand from a backup, or
/// written by `passkey attach` or an older gonk) is pointed at that person: its own grants are
/// dropped, never copied over the person's, and a difference is reported.
///
/// ★ **Every migrated entry keeps its person's grants as `grants`** ([`mirror_grants`]), so
/// an older gonk still starts on the file. A mirror that differs from its person's list is
/// rewritten here, with a warning.
pub(crate) fn migrate_locked(layout: &Layout, lock: &quic::FileLock) -> Result<Migration, String> {
    let staged = Staged::read(layout, lock)?;
    if !staged.due() {
        return Ok(staged.done);
    }
    let doc = staged.doc.clone();
    staged.commit(layout, doc)
}

/// `clients.json` read under the clients lock and migrated IN MEMORY ([`migrate_doc`]), not
/// yet written (ledger #4432). A command validates itself against [`Staged::doc`], the file
/// as the migration leaves it, and only a command that will succeed calls [`Staged::commit`]:
/// ONE write of the file, the migration and the change together, with the pre-people backup
/// taken just before it. A refusal returns before any write, so it leaves the file
/// byte-identical and takes no backup.
struct Staged {
    /// The file as it is on disk; `None` when there is none.
    before: Option<String>,
    /// The file as the migration leaves it (unchanged when none is due).
    doc: Map<String, Value>,
    /// What the migration will have done once committed (no backup yet).
    done: Migration,
}

impl Staged {
    fn read(layout: &Layout, _lock: &quic::FileLock) -> Result<Staged, String> {
        let path = layout.clients_json();
        let before = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Staged {
                    before: None,
                    doc: Map::new(),
                    done: Migration::default(),
                })
            }
            Err(e) => return Err(format!("reading {}: {e}", path.display())),
        };
        let doc = quic::read_object(&path)?;
        let (doc, done) = migrate_doc(&path, doc)?;
        Ok(Staged {
            before: Some(before),
            doc,
            done,
        })
    }

    /// Whether the migration has anything to write.
    fn due(&self) -> bool {
        self.done.migrated > 0 || self.done.mirrored > 0
    }

    /// The enrolled passkeys of the migrated file, checked as [`checked_passkeys`] checks
    /// the file on disk: the file as it is must parse as the QUIC door reads it.
    fn checked_passkeys(&self, layout: &Layout) -> Result<BTreeMap<String, Enrolled>, String> {
        let path = layout.clients_json();
        if let Some(text) = &self.before {
            quic::parse_enrolment(text).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        parse_passkeys(&self.doc).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Write `doc` (the migrated file with the command's change) as the new `clients.json`:
    /// checked first, then the pre-people backup when this write migrates, then the file.
    fn commit(self, layout: &Layout, doc: Map<String, Value>) -> Result<Migration, String> {
        let text = quic::pretty(&Value::Object(doc))?;
        // What is written must still be what the QUIC door reads.
        quic::parse_enrolment(&text)?;
        let mut done = self.done;
        if done.migrated > 0 {
            if let Some(before) = &self.before {
                done.backup = Some(people_backup_of(layout, before)?);
            }
        }
        quic::write_private(&layout.clients_json(), &text)?;
        Ok(done)
    }
}

/// Keep `before` (the file from before people) as [`people_backup`], or as a stamped file
/// beside it when that one already holds a different file. Returns the file it is in.
fn people_backup_of(layout: &Layout, before: &str) -> Result<std::path::PathBuf, String> {
    let first = people_backup(layout);
    match std::fs::read_to_string(&first) {
        Ok(kept) if kept == before => Ok(first),
        Ok(_) => {
            let stamp = crate::backup::stamp_compact(now_seconds() * 1000);
            let mut fresh = first.with_file_name(format!("clients.json.before-people-{stamp}"));
            let mut n = 1;
            while fresh.exists() {
                n += 1;
                fresh = first.with_file_name(format!("clients.json.before-people-{stamp}-{n}"));
            }
            quic::write_private(&fresh, before)?;
            Ok(fresh)
        }
        Err(_) => {
            quic::write_private(&first, before)?;
            Ok(first)
        }
    }
}

/// The migration [`migrate_locked`] describes, on `doc` in memory: returns the file as it
/// leaves it and what it did. Writes nothing.
fn migrate_doc(
    path: &std::path::Path,
    mut doc: Map<String, Value>,
) -> Result<(Map<String, Value>, Migration), String> {
    let enrolled = parse_passkeys(&doc)?;
    let mut passkeys = match doc.remove("passkeys") {
        Some(Value::Object(map)) => map,
        other => {
            if let Some(value) = other {
                doc.insert("passkeys".to_string(), value);
            }
            return Ok((doc, Migration::default()));
        }
    };
    let had_people = doc.contains_key("people");
    let mut people = match doc.remove("people") {
        None => Map::new(),
        Some(Value::Object(map)) => map,
        Some(_) => return Err("`people` in clients.json must be an object".to_string()),
    };
    let mut done = Migration::default();
    let had_person: std::collections::BTreeSet<String> = passkeys
        .iter()
        .filter(|(_, entry)| entry.get("person").is_some_and(|p| !p.is_null()))
        .map(|(id, _)| id.clone())
        .collect();
    for (id, entry) in passkeys.iter_mut() {
        let Some(object) = entry.as_object_mut() else {
            continue;
        };
        if object.get("person").is_some_and(|p| !p.is_null()) {
            continue;
        }
        let e = &enrolled[id];
        let pid = person_id(&e.person).unwrap_or_default().to_string();
        if people.contains_key(&pid) {
            // `e.grants` are already the person's (`parse_passkeys`); the entry's own are
            // reported when they differ, then dropped.
            let own = entry_grants(id, &Value::Object(object.clone())).unwrap_or_default();
            if own != e.grants {
                eprintln!(
                    "ikigai-gonk: passkey `{id}` in {} was an entry from before people (put back \
                     by hand, or written by an older gonk) whose person `{}` already exists: it \
                     now names that person and holds its grants ({}); its own ({}) were dropped",
                    path.display(),
                    e.person,
                    e.grant_names(),
                    own.join(", ")
                );
            }
        } else {
            people.insert(pid, json!({ "label": e.label, "grants": e.grants }));
        }
        object.insert("person".to_string(), Value::String(e.person.clone()));
        object.insert("rp_id".to_string(), Value::String(e.rp_id.clone()));
        done.migrated += 1;
    }
    // The mirror on every entry naming a person, the just-migrated ones included.
    let lists = parse_people(&Map::from_iter([(
        "people".to_string(),
        Value::Object(people.clone()),
    )]))?;
    for (id, entry) in passkeys.iter_mut() {
        let Some(object) = entry.as_object_mut() else {
            continue;
        };
        let Some(person) = object
            .get("person")
            .and_then(Value::as_str)
            .and_then(person_id)
            .and_then(|pid| lists.get(pid))
        else {
            continue;
        };
        let had = object.get("grants").cloned();
        if mirror_grants(object, &person.grants) {
            if had.is_some() && had_person.contains(id) {
                eprintln!(
                    "ikigai-gonk: passkey `{id}`'s `grants` in {} differed from its person's; \
                     rewrote them to {} (only an older gonk reads them)",
                    path.display(),
                    person.grants.join(", ")
                );
            }
            done.mirrored += 1;
        }
    }
    if done.migrated > 0 || done.mirrored > 0 || had_people {
        doc.insert("people".to_string(), Value::Object(people));
    }
    doc.insert("passkeys".to_string(), Value::Object(passkeys));
    Ok((doc, done))
}

/// A passkey entry's grant names: the list form `"grants": ["a", "b"]` this server writes, or
/// the single-name form `"grant": "a"` every earlier one wrote (still read; written only as the
/// mirror an older gonk reads, [`mirror_grants`]).
/// Refused when it names none, when a name is not a string, or when both forms disagree.
fn entry_grants(id: &str, entry: &Value) -> Result<Vec<String>, String> {
    let single = match entry.get("grant") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(name.clone()),
        Some(_) => return Err(format!("passkey `{id}`'s `grant` must be a name")),
    };
    let listed = match entry.get("grants") {
        None | Some(Value::Null) => None,
        Some(Value::Array(names)) => Some(
            names
                .iter()
                .map(|name| name.as_str().map(str::to_string))
                .collect::<Option<Vec<String>>>()
                .ok_or_else(|| format!("passkey `{id}`'s `grants` must be a list of names"))?,
        ),
        Some(_) => return Err(format!("passkey `{id}`'s `grants` must be a list of names")),
    };
    let grants = match (listed, single) {
        (Some(listed), Some(single)) if listed != [single.clone()] => {
            return Err(format!(
                "passkey `{id}` has both `grant` and `grants`, and they disagree"
            ))
        }
        (Some(listed), _) => listed,
        (None, Some(single)) => vec![single],
        (None, None) => return Err(format!("passkey `{id}` has no `grants`")),
    };
    if grants.is_empty() || grants.iter().any(String::is_empty) {
        return Err(format!("passkey `{id}` names no grant"));
    }
    let mut seen = std::collections::BTreeSet::new();
    if let Some(twice) = grants.iter().find(|name| !seen.insert(name.as_str())) {
        return Err(format!("passkey `{id}` names grant `{twice}` twice"));
    }
    Ok(grants)
}

/// Write one passkey entry into `clients.json`, keeping every other key (the QUIC clients,
/// the default) exactly as it was. The caller holds `_lock` from the read it decided on to
/// here, so no other change to the file lands in between and is undone (ledger #2776).
fn write_passkey(layout: &Layout, lock: &quic::FileLock, entry: &Enrolled) -> Result<(), String> {
    // ★ The migration first, under this lock (ledger #4368), so the backup it keeps is the
    // file from before people, never one this write already changed; and in the same write
    // as the change (ledger #4432).
    let staged = Staged::read(layout, lock)?;
    write_staged(layout, staged, entry)
}

/// [`write_passkey`] on a file already [`Staged`]: the migration and this entry, one write.
fn write_staged(layout: &Layout, staged: Staged, entry: &Enrolled) -> Result<(), String> {
    let mut doc = staged.doc.clone();
    put_passkey(&mut doc, entry)?;
    committed_by_cli(layout, staged, doc)
}

/// Put one passkey entry, and its person's grants, into a `clients.json` document.
fn put_passkey(doc: &mut Map<String, Value>, entry: &Enrolled) -> Result<(), String> {
    let mut passkeys = match doc.remove("passkeys") {
        None => Map::new(),
        Some(Value::Object(map)) => map,
        Some(_) => return Err("`passkeys` in clients.json must be an object".to_string()),
    };
    let mut people = match doc.remove("people") {
        None => Map::new(),
        Some(Value::Object(map)) => map,
        Some(_) => return Err("`people` in clients.json must be an object".to_string()),
    };
    let pid = person_id(&entry.person)
        .ok_or_else(|| format!("passkey `{}` names no person", shown(&entry.label)))?;
    // ★ Grants are the person's (ledger #4305): writing this passkey's list writes its
    // person's, which every other passkey of that person reads. The person's label stays.
    let label = people
        .get(pid)
        .and_then(|p| p.get("label"))
        .and_then(Value::as_str)
        .unwrap_or(&entry.label)
        .to_string();
    people.insert(
        pid.to_string(),
        json!({ "label": label, "grants": entry.grants }),
    );
    passkeys.insert(
        entry.credential_id.clone(),
        json!({
            "person": entry.person,
            "rp_id": entry.rp_id,
            "label": entry.label,
            "public_key": entry.public_key,
            "sign_count": entry.sign_count,
        }),
    );
    // Every passkey of the person keeps its grants as an older gonk reads them.
    for other in passkeys.values_mut() {
        if let Some(object) = other.as_object_mut() {
            if object.get("person").and_then(Value::as_str) == Some(entry.person.as_str()) {
                mirror_grants(object, &entry.grants);
            }
        }
    }
    doc.insert("people".to_string(), Value::Object(people));
    doc.insert("passkeys".to_string(), Value::Object(passkeys));
    Ok(())
}

/// [`Staged::commit`] from a writer, printing what the migration did as a start does.
fn committed_by_cli(
    layout: &Layout,
    staged: Staged,
    doc: Map<String, Value>,
) -> Result<(), String> {
    let done = staged.commit(layout, doc)?;
    if let Some(line) = migration_line(layout, &done) {
        eprintln!("{line}");
    }
    Ok(())
}

/// Which passkey `passkey revoke` names: its label (a display name, so possibly shared) or its
/// credential id (exact).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which<'a> {
    /// Every passkey whose label is this; refused unless exactly one.
    Label(&'a str),
    /// The passkey with this credential id (base64url, as `passkey list` prints it).
    Credential(&'a str),
}

/// The file `passkey revoke` appends one line to per revocation: `gonk/passkeys.log`.
pub fn audit_log(layout: &Layout) -> std::path::PathBuf {
    layout.clients_json().with_file_name("passkeys.log")
}

/// Every enrolled passkey, checked the way a change to the file is checked: `clients.json`
/// must parse as the QUIC door reads it AND every passkey entry must be whole. A file that is
/// not is reported, never repaired: `Err` names what is wrong.
pub fn checked_passkeys(layout: &Layout) -> Result<BTreeMap<String, Enrolled>, String> {
    let path = layout.clients_json();
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            quic::parse_enrolment(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(format!("reading {}: {e}", path.display())),
    }
    read_passkeys(layout).map_err(|e| format!("{}: {e}", path.display()))
}

/// Remove ONE passkey from `clients.json` and append a `gonk:PasskeyRevoked` line to
/// [`audit_log`] — what `ikigai-gonk passkey revoke` runs (ledger
/// [#313](http://localhost:1062/l/default/item/313)). Returns the passkey removed.
///
/// ★ **Checked before and after, or nothing is written.** The file as it is must be whole
/// ([`checked_passkeys`]); a label must name exactly one passkey (two can share one, and
/// guessing between them would remove the wrong person); and the file as it WILL be must still
/// parse as both doors read it. A malformed file is refused rather than rewritten, so this
/// command can never be the edit that leaves the doors reading garbage.
///
/// Takes effect at the passkey's next request: the HTTP door re-reads `clients.json` for every
/// request that carries a session ([`Passkeys::identity`]), and the server, reading this
/// command's [`REVOKED`] line, DELETES every session of the passkey, so enrolling the same
/// credential again or restoring the file cannot revive one (ledger #1824).
/// `grants.json` is left alone, as `client remove` leaves it: a grant name may be shared.
///
/// The audit line is written AFTER the change, so it never claims a revocation that did not
/// happen; if it cannot be written the change stands and the error says so.
///
/// ★ **A person's outstanding invites end with that person's last passkey.** Under the clients
/// lock, then the invites lock (the order [`quic::Layout`] takes them in), and BEFORE
/// `clients.json` is written, so a stop between the two writes leaves an invite canceled and
/// never one that outlives the passkey. Each canceled one gets an [`INVITE_CANCELED`] line.
/// While the person has another passkey nothing is canceled, and [`Revoked::outstanding`] says
/// what still could enroll. Taking the passkey away never waits on `invites.json`: if that
/// cannot be read or written the passkey is revoked all the same, and the error says so.
pub fn revoke(layout: &Layout, which: Which<'_>, now_ms: u64) -> Result<Revoked, String> {
    let lock = layout.lock_clients()?;
    // ★ Migrated in memory, checked, and written only if it will succeed (ledger #4432).
    let staged = Staged::read(layout, &lock)?;
    let target = pick_from(&staged.checked_passkeys(layout)?, which)?;
    let mut doc = staged.doc.clone();
    let Some(Value::Object(mut passkeys)) = doc.remove("passkeys") else {
        return Err("`passkeys` in clients.json must be an object".to_string());
    };
    passkeys.remove(&target.credential_id);
    doc.insert("passkeys".to_string(), Value::Object(passkeys));
    let last = !parse_passkeys(&doc)?
        .values()
        .any(|e| e.person == target.person);
    let now = now_ms / 1000;
    let theirs = |invite: &Invite| invite.person.as_deref() == Some(target.person.as_str());
    let invites = if last {
        cancel_invites(layout, now, theirs)
    } else {
        outstanding_invites(layout, now).map(|all| all.into_iter().filter(theirs).collect())
    };
    let committed = committed_by_cli(layout, staged, doc);
    drop(lock);
    let label = shown(&target.label);
    let log = audit_log(layout);
    let recorded = match &committed {
        Ok(()) => record(layout, REVOKED, &target, now_ms),
        Err(_) => Ok(()),
    };
    let canceled: &[Invite] = match &invites {
        Ok(canceled) if last => canceled,
        _ => &[],
    };
    let recorded = recorded.and_then(|()| {
        canceled
            .iter()
            .try_for_each(|invite| record_canceled(layout, invite, Some(&target), now_ms))
    });
    if let Err(e) = committed {
        return Err(match canceled.len() {
            0 => e,
            n => format!(
                "passkey `{label}` was NOT revoked: {e}. {n} outstanding invite(s) for its \
                 person WERE canceled"
            ),
        });
    }
    recorded.map_err(|e| {
        format!(
            "passkey `{label}` WAS revoked, but its audit line could not be written to {}: {e}",
            log.display()
        )
    })?;
    let invites = invites.map_err(|e| {
        format!(
            "passkey `{label}` WAS revoked, but the outstanding invites could not be {}: {e}. \
             `ikigai-gonk passkey invite --list` shows what is outstanding once {} can be read",
            if last { "canceled" } else { "checked" },
            layout.invites_json().display()
        )
    })?;
    let (canceled, outstanding) = if last {
        (invites, Vec::new())
    } else {
        (Vec::new(), invites)
    };
    Ok(Revoked {
        passkey: target,
        last,
        canceled,
        outstanding,
    })
}

/// What [`revoke`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revoked {
    /// The passkey removed.
    pub passkey: Enrolled,
    /// Whether it was its person's last one.
    pub last: bool,
    /// The person's outstanding invites, canceled with the last passkey.
    pub canceled: Vec<Invite>,
    /// The person's outstanding invites, left as they are because another passkey remains.
    pub outstanding: Vec<Invite>,
}

/// The class of a sign-in's entry in the log segment ([`Passkeys::auditing`]).
pub const LOGIN_CLASS: &str = "urn:iki:gonk:class:Login";

/// The class of a sign-out's, or a session ending's, entry in the log segment.
pub const LOGOUT_CLASS: &str = "urn:iki:gonk:class:Logout";

/// The class of the [`audit_log`] line [`revoke`] writes.
pub const REVOKED: &str = "gonk:PasskeyRevoked";

/// The class of the [`audit_log`] line [`end_sessions`] writes.
pub const SESSIONS_ENDED: &str = "gonk:PasskeySessionsEnded";

/// End every session of ONE passkey without revoking it — what `ikigai-gonk passkey logout
/// --all` runs (ledger [#1824](http://localhost:1062/l/default/item/1824)). Returns the passkey.
///
/// The sessions live in the server's memory and this runs in another process, so it appends a
/// [`SESSIONS_ENDED`] line to [`audit_log`] and the server ends them when it next reads the
/// log: at its next request that carries any session, or its next sign-in, whichever comes
/// first (see the module docs). `clients.json` is not written, so the passkey can sign in again
/// at once. A passkey is named exactly as [`revoke`] names one, and refused the same way.
pub fn end_sessions(layout: &Layout, which: Which<'_>, now_ms: u64) -> Result<Enrolled, String> {
    let target = pick(layout, which)?;
    record(layout, SESSIONS_ENDED, &target, now_ms).map_err(|e| {
        format!(
            "nothing was ended: the line for passkey `{}` could not be written to {}: {e}",
            shown(&target.label),
            audit_log(layout).display()
        )
    })?;
    Ok(target)
}

/// Append one `class` line naming `target` to [`audit_log`].
fn record(layout: &Layout, class: &str, target: &Enrolled, now_ms: u64) -> std::io::Result<()> {
    record_with(layout, class, target, now_ms, "")
}

/// [`record`], with `extra` (` name=value` fields, each already [`encoded`]) at the end.
/// `grant=` lists every grant the passkey holds, each encoded, joined by `,` (which
/// [`encoded`] never leaves bare, so the list splits back unambiguously). A [`GRANT_ADDED`] or
/// [`GRANT_REMOVED`] line ends with `person=<person IRI>` (ledger #4363): the grant list is
/// the person's, so the change is every passkey of that person's.
fn record_with(
    layout: &Layout,
    class: &str,
    target: &Enrolled,
    now_ms: u64,
    extra: &str,
) -> std::io::Result<()> {
    let grants: Vec<String> = target.grants.iter().map(|g| encoded(g)).collect();
    let person = if matches!(class, GRANT_ADDED | GRANT_REMOVED) {
        format!(" person={}", encoded(&target.person))
    } else {
        String::new()
    };
    let line = format!(
        "{} {class} {} label={} grant={}{extra}{person}\n",
        crate::backup::stamp_iso_ms(now_ms),
        passkey_iri(&target.credential_id),
        encoded(&target.label),
        grants.join(","),
    );
    append_line(&audit_log(layout), &line)
}

/// The class of the [`audit_log`] line [`Passkeys::add_grant`] and [`add_grant`] write: a
/// PERSON was widened by a grant, and with it every passkey of that person. It names the
/// passkey the change was made through (the one that answered, or the one the owner named),
/// then its fields: `label`, `grant` (every grant the person holds now), `added` (the one
/// added), `invite` (`sha256:<hex>` of the code, as `invites.json` keys it — never the code;
/// absent for the owner's), `by` (the owner's) and `person` (the person's IRI, ledger #4363).
pub const GRANT_ADDED: &str = "gonk:PasskeyGrantAdded";

/// The class of the [`audit_log`] line [`remove_grant`] writes: `removed` names the grant,
/// taken off the PERSON `person` names, and so off every passkey of that person.
pub const GRANT_REMOVED: &str = "gonk:PasskeyGrantRemoved";

/// One grant change [`audit_log`] holds for a passkey: what `passkey list` prints under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantChange {
    /// The line's timestamp, as written.
    pub at: String,
    /// The passkey's credential id.
    pub credential_id: String,
    /// `true` for a [`GRANT_ADDED`] line, `false` for a [`GRANT_REMOVED`] one.
    pub added: bool,
    /// The grant added or removed, decoded.
    pub grant: String,
    /// The invite an addition redeemed (`sha256:<hex>`); `None` for a removal, or for an
    /// addition the owner made at the command line ([`add_grant`]).
    pub invite: Option<String>,
    /// Who made the change, when the line says (`by=`): [`BY_OWNER`] for [`add_grant`].
    pub by: Option<String>,
    /// The person whose grants changed (`person=`, ledger #4363); `None` for a line written
    /// before people, which changed the passkey alone.
    pub person: Option<String>,
}

/// Every [`GRANT_ADDED`] and [`GRANT_REMOVED`] line in [`audit_log`], in the order written. No
/// log: none. A line that does not parse is skipped: the log is a record, not a source of
/// authority (that is `clients.json`).
pub fn grant_changes(layout: &Layout) -> Result<Vec<GrantChange>, String> {
    let path = audit_log(layout);
    let text = match std::fs::read(&path) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("reading {}: {e}", path.display())),
    };
    let mut out = Vec::new();
    for line in text.lines() {
        let mut fields = line.split(' ');
        let (Some(at), Some(class), Some(iri)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let (added, key) = match class {
            GRANT_ADDED => (true, "added="),
            GRANT_REMOVED => (false, "removed="),
            _ => continue,
        };
        let Some(credential) = passkey_credential(iri) else {
            continue;
        };
        let rest: Vec<&str> = fields.collect();
        let field = |prefix: &str| rest.iter().find_map(|f| f.strip_prefix(prefix));
        let Some(grant) = field(key).map(decoded) else {
            continue;
        };
        out.push(GrantChange {
            at: at.to_string(),
            credential_id: credential.to_string(),
            added,
            grant,
            invite: field("invite=").map(str::to_string),
            by: field("by=").map(decoded),
            person: field("person=").map(decoded),
        });
    }
    Ok(out)
}

/// Take ONE grant off the PERSON a passkey names in `clients.json` and append a
/// [`GRANT_REMOVED`] line to [`audit_log`] — what `ikigai-gonk passkey remove-grant` runs
/// (ledger [#3388](http://localhost:1062/l/default/item/3388)). The person is named through
/// one of its passkeys. Returns that passkey as it is now.
///
/// ★ Grants are the person's (ledger #4305), so the person's list changes, and with it what
/// EVERY passkey of that person holds. Other people, the grant itself in `grants.json` (which
/// others may hold) and the person's other grants are left exactly as they were. The LAST
/// grant is refused — a person with none could never sign in; `passkey revoke` is the command
/// for a passkey. Checked before and after, as [`revoke`] is. Takes effect at each passkey's
/// next request, which re-reads `clients.json`.
pub fn remove_grant(
    layout: &Layout,
    which: Which<'_>,
    grant: &str,
    now_ms: u64,
) -> Result<Enrolled, String> {
    let lock = layout.lock_clients()?;
    let staged = Staged::read(layout, &lock)?;
    let mut target = pick_from(&staged.checked_passkeys(layout)?, which)?;
    if !target.grants.iter().any(|g| g == grant) {
        return Err(format!(
            "passkey `{}` does not hold grant `{grant}` (it holds {}); nothing was written",
            shown(&target.label),
            target.grant_names()
        ));
    }
    if target.grants.len() == 1 {
        return Err(format!(
            "`{grant}` is the only grant passkey `{}` holds, and a passkey with none cannot sign \
             in: `ikigai-gonk passkey revoke` removes the passkey. Nothing was written",
            shown(&target.label)
        ));
    }
    target.grants.retain(|g| g != grant);
    write_staged(layout, staged, &target)?;
    drop(lock);
    record_with(
        layout,
        GRANT_REMOVED,
        &target,
        now_ms,
        &format!(" removed={}", encoded(grant)),
    )
    .map_err(|e| {
        format!(
            "grant `{grant}` WAS removed from passkey `{}`, but its audit line could not be \
             written to {}: {e}",
            shown(&target.label),
            audit_log(layout).display()
        )
    })?;
    Ok(target)
}

/// The `by=` value of a [`GRANT_ADDED`] line [`add_grant`] writes: the box's owner, at the
/// command line, widened the passkey; no invite was redeemed.
pub const BY_OWNER: &str = "owner";

/// Add ONE grant to the PERSON a passkey names in `clients.json` and append a [`GRANT_ADDED`]
/// line to [`audit_log`] — what `ikigai-gonk passkey grant add` runs (ledger
/// [#3400](http://localhost:1062/l/default/item/3400)). Returns the passkey as it is now.
///
/// The owner's half of [`Passkeys::add_grant`]: the person is named through one of its
/// passkeys, as [`revoke`] and [`remove_grant`] name one, and only the person's list grows —
/// which every passkey of that person reads (ledger #4305). A grant `grants.json` does not
/// define (or that resolves to no scopes, or to a refused token) is refused, and so is one the
/// person already holds; nothing is written then. `grants.json` and every other person are
/// unchanged.
///
/// The line is the one an invite's widening writes, with `by=owner` where that one has
/// `invite=sha256:…`, so a person's grant history stays in one place. As there, it is written
/// under the clients lock with the change, and if it cannot be written the change is undone.
///
/// ★ **No session is ended.** Takes effect at each of the person's passkeys' next request,
/// which re-reads `clients.json` ([`Passkeys::identity`]), so a live session simply holds the
/// wider grant.
/// The invite path ends and re-establishes sessions because the one asking for the wider grant
/// is whoever holds a session cookie and an invite link, so it demands a fresh assertion; here
/// the one deciding is the owner of the box, who could as well have widened the grant itself,
/// and signing the person out would prove nothing more. `passkey logout --all` is there for an
/// owner who wants it.
pub fn add_grant(
    layout: &Layout,
    which: Which<'_>,
    grant: &str,
    now_ms: u64,
) -> Result<Enrolled, String> {
    let lock = layout.lock_clients()?;
    let staged = Staged::read(layout, &lock)?;
    let mut target = pick_from(&staged.checked_passkeys(layout)?, which)?;
    if target.grants.iter().any(|g| g == grant) {
        return Err(format!(
            "passkey `{}` already holds grant `{grant}` (it holds {}); nothing was written",
            shown(&target.label),
            target.grant_names()
        ));
    }
    let grants = quic::read_grants(&layout.grants_json())?;
    quic::scopes_for_grant(&grants, grant).map_err(|e| {
        format!(
            "{e} — `ikigai-gonk passkey invite {grant} …` defines a grant in {}; nothing was \
             written",
            layout.grants_json().display()
        )
    })?;
    let before = target.clone();
    target.grants.push(grant.to_string());
    write_staged(layout, staged, &target)?;
    let extra = format!(" added={} by={BY_OWNER}", encoded(grant));
    if let Err(e) = record_with(layout, GRANT_ADDED, &target, now_ms, &extra) {
        // ★ No widening goes unrecorded: undone, under the same lock.
        write_passkey(layout, &lock, &before)?;
        return Err(format!(
            "grant `{grant}` was NOT added to passkey `{}`: its line could not be written to \
             {}: {e}",
            shown(&target.label),
            audit_log(layout).display()
        ));
    }
    drop(lock);
    Ok(target)
}

/// The person `key` names (ledger #4305): a person IRI (`urn:iki:gonk:person:id:…`, as
/// `passkey list` prints it), or the label of exactly one person. Returns the IRI and the
/// person.
pub fn resolve_person(layout: &Layout, key: &str) -> Result<(String, Person), String> {
    resolve_person_in(&quic::read_object(&layout.clients_json())?, key)
}

/// [`resolve_person`] in a `clients.json` document.
fn resolve_person_in(doc: &Map<String, Value>, key: &str) -> Result<(String, Person), String> {
    // Read through the passkeys too, so a person is found even in a file not yet migrated.
    let mut people: BTreeMap<String, Person> = parse_people(doc)?
        .into_iter()
        .map(|(id, p)| (person_iri(&id), p))
        .collect();
    for e in parse_passkeys(doc)?.into_values() {
        people.entry(e.person.clone()).or_insert(Person {
            label: e.label.clone(),
            grants: e.grants.clone(),
        });
    }
    let key = key.trim();
    if person_id(key).is_some() {
        return people.remove_entry(key).ok_or_else(|| {
            format!(
                "no person is `{}` — `ikigai-gonk passkey list` shows who there is",
                shown(key)
            )
        });
    }
    let mut named: Vec<(String, Person)> =
        people.into_iter().filter(|(_, p)| p.label == key).collect();
    match named.len() {
        1 => Ok(named.remove(0)),
        0 => Err(format!(
            "no person is labeled `{}` — `ikigai-gonk passkey list` shows who there is",
            shown(key)
        )),
        n => Err(format!(
            "{n} people are labeled `{}` ({}): name one by its IRI, and nothing was written",
            shown(key),
            named
                .iter()
                .map(|(iri, _)| iri.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// The class of the [`audit_log`] line [`attach`] writes.
pub const ATTACHED: &str = "gonk:PasskeyAttached";

/// Attach the enrolled passkey `which` names to the person `person` names ([`resolve_person`]),
/// in place of the person it named — what `ikigai-gonk passkey attach` runs (ledger
/// [#4305](http://localhost:1062/l/default/item/4305)), and how two passkeys enrolled as two
/// people become one. The passkey then holds that person's grants, and its writes from now on
/// are that person's. The person it named before is kept, with its label and grants, even when
/// no passkey names it any more: the record still names it, and nothing can sign in as it.
/// Takes effect at the passkey's next request, as [`add_grant`] does.
pub fn attach(
    layout: &Layout,
    which: Which<'_>,
    person: &str,
    now_ms: u64,
) -> Result<(Enrolled, String), String> {
    let lock = layout.lock_clients()?;
    let staged = Staged::read(layout, &lock)?;
    let mut target = pick_from(&staged.checked_passkeys(layout)?, which)?;
    let (iri, to) = resolve_person_in(&staged.doc, person)?;
    if target.person == iri {
        return Err(format!(
            "passkey `{}` already names person `{}` ({iri}); nothing was written",
            shown(&target.label),
            shown(&to.label)
        ));
    }
    let before = target.clone();
    target.person = iri;
    target.grants = to.grants;
    write_staged(layout, staged, &target)?;
    let extra = format!(
        " person={} before={} by={BY_OWNER}",
        encoded(&target.person),
        encoded(&before.person)
    );
    if let Err(e) = record_with(layout, ATTACHED, &target, now_ms, &extra) {
        write_passkey(layout, &lock, &before)?;
        return Err(format!(
            "passkey `{}` was NOT attached: its line could not be written to {}: {e}",
            shown(&target.label),
            audit_log(layout).display()
        ));
    }
    drop(lock);
    Ok((target, before.person))
}

/// The ONE enrolled passkey `which` names, from a file that is whole ([`checked_passkeys`]).
fn pick(layout: &Layout, which: Which<'_>) -> Result<Enrolled, String> {
    pick_from(&checked_passkeys(layout)?, which)
}

/// The ONE passkey of `enrolled` that `which` names.
fn pick_from(enrolled: &BTreeMap<String, Enrolled>, which: Which<'_>) -> Result<Enrolled, String> {
    let matches: Vec<&Enrolled> = enrolled
        .values()
        .filter(|entry| match which {
            Which::Label(label) => entry.label == label,
            Which::Credential(id) => entry.credential_id == id,
        })
        .collect();
    let target = match (matches.as_slice(), which) {
        ([one], _) => (*one).clone(),
        ([], Which::Label(label)) => {
            return Err(format!(
                "no passkey is labeled `{}` — `ikigai-gonk passkey list` shows what there is",
                shown(label)
            ))
        }
        ([], Which::Credential(id)) => {
            return Err(format!(
                "no passkey has credential id `{id}` — `ikigai-gonk passkey list` shows what \
                 there is"
            ))
        }
        (many, _) => {
            let ids: Vec<&str> = many.iter().map(|e| e.credential_id.as_str()).collect();
            return Err(format!(
                "{} passkeys are labeled that way ({}): name one with --credential <id>, and \
                 nothing was written",
                many.len(),
                ids.join(", ")
            ));
        }
    };
    Ok(target)
}

/// A value as one audit-line token: everything but unreserved IRI characters percent-encoded,
/// so a label with a space (`Touch ID`) cannot split the line.
///
/// ⚠ **Deliberately NOT `ikigai_fn::html::url_segment`**: like `access.rs`'s `q` column this
/// is a LOG-LINE rule, not a URL rule. It keeps `:` and `@` so a grant IRI or a principal
/// reads plainly in the audit line, and spells an empty value `-`, the log's own "none". The
/// shared rule would encode both characters and leave an empty field.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b':' | b'@') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    if out.is_empty() {
        "-".to_string()
    } else {
        out
    }
}

/// The inverse of [`encoded`]: `%XX` back to its byte, `-` back to empty.
fn decoded(text: &str) -> String {
    if text == "-" {
        return String::new();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(b)) => {
                out.push(b);
                i += 3;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether a label may not hold `c`: a control character (C0, DEL and C1) or one of the twelve
/// bidirectional controls (Unicode's `Bidi_Control`), which move a terminal's cursor or reorder
/// the words around the label. The letters of a right-to-left script are not controls.
fn label_control(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// `label` as a terminal line or a sentence shows it: each control character a new label is
/// refused for spelled `\u{…}`, everything else as it is. A label stored before that rule is
/// kept and signs in; it is only never PRINTED raw.
///
/// ```
/// use ikigai_gonk::identity::shown;
/// assert_eq!(shown("lap\u{1b}[2Jtop\u{202e}"), r"lap\u{1b}[2Jtop\u{202e}");
/// assert_eq!(shown("Ada's café"), "Ada's café");
/// ```
pub fn shown(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    for c in label.chars() {
        if label_control(c) {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

/// Refuse a new `label` that holds a control character ([`label_control`]), naming the label as
/// [`shown`] spells it. Asked with a live invite only, as every check of a label is.
fn refuse_control_label(label: &str) -> Result<(), String> {
    if label.chars().any(label_control) {
        return Err(format!(
            "the label `{}` holds a control character (one that moves the cursor or changes the \
             direction of the text) — choose a different label; the invite is still good",
            shown(label)
        ));
    }
    Ok(())
}

/// Append `line` to `path`, creating it readable by this user only.
fn append_line(path: &std::path::Path, line: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(line.as_bytes())
}

/// Create an invite for `grant`, writing the grant's scopes into `grants.json` first. Returns
/// the one-time code — the only copy; the file keeps its SHA-256.
///
/// An existing grant with DIFFERENT scopes is refused unless `force`, exactly as
/// `ikigai-gonk client add` refuses — the same grant name may be shared by a certificate and
/// a passkey, and that sharing is the point, so silently replacing it would change the other
/// identity's authority too.
pub fn invite(
    layout: &Layout,
    grant: &str,
    scopes: &[String],
    force: bool,
    minutes: u64,
    now: u64,
) -> Result<String, String> {
    invite_with_random(layout, grant, scopes, force, minutes, now, &os_random())
}

/// [`invite`], with the code's bytes drawn from `random` instead of the operating system: a
/// seam for snapshot tests (ledger #5011), not an interface.
#[doc(hidden)]
pub fn invite_with_random(
    layout: &Layout,
    grant: &str,
    scopes: &[String],
    force: bool,
    minutes: u64,
    now: u64,
    random: &Random,
) -> Result<String, String> {
    quic::put_grant(layout, grant, scopes, force)?;
    let code = random_b64_from(random, 24)?;
    // Held from the read to the rename, so a redeem landing in between is not undone (#2777).
    let _lock = layout.lock_invites()?;
    let mut doc = quic::read_object(&layout.invites_json())?;
    // Expired invites are dropped whenever the file is written, so it does not grow.
    doc.retain(|_, entry| entry.get("expires").and_then(Value::as_u64).unwrap_or(0) > now);
    doc.insert(
        sha256_hex(code.as_bytes()),
        json!({ "grant": grant, "expires": now + minutes * 60 }),
    );
    quic::write_private(&layout.invites_json(), &quic::pretty(&Value::Object(doc))?)?;
    Ok(code)
}

/// An invite that enrolls a new passkey of an EXISTING person (`passkey invite --person`,
/// ledger #4305) instead of a person of its own: the enrollment names that person and holds
/// its grants, at once. Returns the code, the person's IRI and the person. No grant is
/// written; the invite records the person's first grant beside it, which is what an unlabeled
/// enrollment is labeled and what the sign-in page shows.
pub fn invite_person(
    layout: &Layout,
    person: &str,
    minutes: u64,
    now: u64,
) -> Result<(String, String, Person), String> {
    invite_person_with_random(layout, person, minutes, now, &os_random())
}

/// [`invite_person`], with the code's bytes drawn from `random` instead of the operating
/// system: a seam for snapshot tests (ledger #5011), not an interface.
#[doc(hidden)]
pub fn invite_person_with_random(
    layout: &Layout,
    person: &str,
    minutes: u64,
    now: u64,
    random: &Random,
) -> Result<(String, String, Person), String> {
    // ★ The clients lock from the person read to the invite written, so a revocation of that
    // person's last passkey lands wholly before (and the invite is a new one) or wholly after
    // (and cancels it).
    let _clients = layout.lock_clients()?;
    let (iri, who) = resolve_person(layout, person)?;
    let had_passkey = has_passkey(layout, &iri)?;
    let code = random_b64_from(random, 24)?;
    let _lock = layout.lock_invites()?;
    let mut doc = quic::read_object(&layout.invites_json())?;
    doc.retain(|_, entry| entry.get("expires").and_then(Value::as_u64).unwrap_or(0) > now);
    doc.insert(
        sha256_hex(code.as_bytes()),
        json!({
            "grant": who.grants[0],
            "person": iri,
            "had_passkey": had_passkey,
            "expires": now + minutes * 60,
        }),
    );
    quic::write_private(&layout.invites_json(), &quic::pretty(&Value::Object(doc))?)?;
    Ok((code, iri, who))
}

/// Whether any enrolled passkey names the person `iri`.
fn has_passkey(layout: &Layout, iri: &str) -> Result<bool, String> {
    Ok(read_passkeys(layout)?.values().any(|e| e.person == iri))
}

/// One outstanding invite, as `invites.json` holds it. It has no code: the file keeps only the
/// code's SHA-256.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    /// The SHA-256 of the code, in hex: the file's key.
    pub hash: String,
    /// The grant it enrolls under or adds; for a person's invite, that person's first grant.
    pub grant: String,
    /// The person it enrolls a new passkey of ([`invite_person`]); `None` for an invite that
    /// makes a person of its own.
    pub person: Option<String>,
    /// When it stops being good, in seconds.
    pub expires: u64,
    /// Whether the person had a passkey when it was made. `None`: a release from before this
    /// was recorded made it, or it is no person's.
    pub had_passkey: Option<bool>,
}

/// How many hex digits of its hash [`Invite::id`] is.
const INVITE_ID: usize = 12;

/// The fewest hex digits of a hash `passkey invite --cancel` takes for one invite.
const INVITE_ID_MIN: usize = 8;

impl Invite {
    /// The short id `passkey invite --list` prints and `--cancel` takes: the start of
    /// [`Invite::hash`]. It redeems nothing.
    pub fn id(&self) -> String {
        self.hash.chars().take(INVITE_ID).collect()
    }

    fn read(hash: &str, entry: &Value) -> Invite {
        let text = |name: &str| entry.get(name).and_then(Value::as_str).map(str::to_string);
        Invite {
            hash: hash.to_string(),
            grant: text("grant").unwrap_or_default(),
            person: text("person"),
            expires: entry.get("expires").and_then(Value::as_u64).unwrap_or(0),
            had_passkey: entry.get("had_passkey").and_then(Value::as_bool),
        }
    }

    /// Whether this invite's person can still get a passkey by it. An invite made while the
    /// person had one ends with the last of them: [`revoke`] takes it out of the file, and this
    /// is the same rule for a `clients.json` changed any other way (by hand, by `passkey
    /// attach` to someone else) and for a person who is no longer there. An invite made for a
    /// person who had none is how that person gets one back, and stands.
    pub fn stands(&self, layout: &Layout) -> Result<bool, String> {
        let Some(iri) = &self.person else {
            return Ok(true);
        };
        let doc = quic::read_object(&layout.clients_json())?;
        let enrolled = parse_passkeys(&doc)?.values().any(|e| e.person == *iri);
        let there = person_id(iri)
            .is_some_and(|id| parse_people(&doc).is_ok_and(|people| people.contains_key(id)));
        Ok(enrolled || (there && self.had_passkey != Some(true)))
    }
}

/// What every step of an enrollment, and of adding a grant, says of an invite that is not good:
/// never issued, used, canceled or expired, in ONE sentence, so the answer never tells which.
/// Read by the person who opened the link, who may never have seen gonk: it says who to ask,
/// not the command the box's owner runs (ledger #5369).
const INVITE_NOT_VALID: &str = "this invite is not valid — it was never issued, it has been \
                                used or canceled, or it has expired; ask the person who sent it \
                                to you for a new one";

/// The invite `code` names, if it is good at `now`, read WITHOUT redeeming it. Every step asks
/// this before it looks at anything else the caller named, a label or a passkey.
fn live_invite(layout: &Layout, code: &str, now: u64) -> Result<Invite, String> {
    let hash = sha256_hex(code.as_bytes());
    let doc = {
        let _lock = layout.lock_invites()?;
        quic::read_object(&layout.invites_json())?
    };
    let invite = doc
        .get(&hash)
        .map(|entry| Invite::read(&hash, entry))
        .filter(|invite| invite.expires > now)
        .ok_or(INVITE_NOT_VALID)?;
    if !invite.stands(layout)? {
        return Err(INVITE_NOT_VALID.to_string());
    }
    if invite.grant.is_empty() {
        return Err("the invite names no grant".to_string());
    }
    Ok(invite)
}

/// Consume an invite: its grant, if the code is live. Single use — removed on success, under
/// the invites lock from the read to the rename, so no concurrent [`invite`] writes it back
/// (ledger #2777). [`Passkeys::register`] calls this holding the clients lock, which is the
/// order [`quic::Layout`] takes them in. A refusal writes nothing: an expired entry goes when
/// the file is next written.
fn redeem(layout: &Layout, code: &str, now: u64) -> Result<String, String> {
    let _lock = layout.lock_invites()?;
    let mut doc = quic::read_object(&layout.invites_json())?;
    let hash = sha256_hex(code.as_bytes());
    let invite = doc
        .remove(&hash)
        .map(|entry| Invite::read(&hash, &entry))
        .filter(|invite| invite.expires > now)
        .ok_or(INVITE_NOT_VALID)?;
    if invite.grant.is_empty() {
        return Err("the invite names no grant".to_string());
    }
    quic::write_private(&layout.invites_json(), &quic::pretty(&Value::Object(doc))?)?;
    Ok(invite.grant)
}

/// Every invite in a file's document that has not expired at `now`, soonest first.
fn unexpired(doc: &Map<String, Value>, now: u64) -> Vec<Invite> {
    let mut out: Vec<Invite> = doc
        .iter()
        .map(|(hash, entry)| Invite::read(hash, entry))
        .filter(|invite| invite.expires > now)
        .collect();
    out.sort_by(|a, b| (a.expires, &a.hash).cmp(&(b.expires, &b.hash)));
    out
}

/// Every outstanding invite, soonest to expire first — what `ikigai-gonk passkey invite --list`
/// prints. Expired ones are not listed: they enroll nobody.
pub fn outstanding_invites(layout: &Layout, now: u64) -> Result<Vec<Invite>, String> {
    Ok(unexpired(&quic::read_object(&layout.invites_json())?, now))
}

/// Take every outstanding invite `which` picks out of `invites.json`, under the invites lock.
/// The file is written only when there is one. The caller records them ([`record_canceled`]).
fn cancel_invites(
    layout: &Layout,
    now: u64,
    which: impl Fn(&Invite) -> bool,
) -> Result<Vec<Invite>, String> {
    let _lock = layout.lock_invites()?;
    let mut doc = quic::read_object(&layout.invites_json())?;
    let canceled: Vec<Invite> = unexpired(&doc, now).into_iter().filter(which).collect();
    if !canceled.is_empty() {
        doc.retain(|hash, entry| {
            Invite::read(hash, entry).expires > now && !canceled.iter().any(|i| i.hash == *hash)
        });
        quic::write_private(&layout.invites_json(), &quic::pretty(&Value::Object(doc))?)?;
    }
    Ok(canceled)
}

/// Cancel the ONE outstanding invite `id` names — what `ikigai-gonk passkey invite --cancel`
/// runs — and append an [`INVITE_CANCELED`] line to [`audit_log`]. `id` is the start of the
/// invite's hash, as `--list` prints it, or more of it. The link enrolls nobody from the next
/// request on. Refused, with nothing written, unless exactly one invite has it.
pub fn cancel_invite(layout: &Layout, id: &str, now_ms: u64) -> Result<Invite, String> {
    let now = now_ms / 1000;
    let key = id.trim().to_ascii_lowercase();
    let key = key.strip_prefix("sha256:").unwrap_or(&key);
    if key.len() < INVITE_ID_MIN || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "`{}` is not an invite's id — `ikigai-gonk passkey invite --list` prints each one's",
            shown(id)
        ));
    }
    let mut named = outstanding_invites(layout, now)?
        .into_iter()
        .filter(|invite| invite.hash.starts_with(key));
    let hash = match (named.next(), named.next()) {
        (Some(one), None) => one.hash,
        (None, _) => {
            return Err(format!(
                "no outstanding invite has id `{key}` — `ikigai-gonk passkey invite --list` \
                 shows what there is"
            ))
        }
        _ => {
            return Err(format!(
                "more than one invite's id begins `{key}`: give more of it, and nothing was \
                 canceled — `ikigai-gonk passkey invite --list` shows what there is"
            ))
        }
    };
    let canceled = cancel_invites(layout, now, |invite| invite.hash == hash)?
        .pop()
        .ok_or("that invite was used, or canceled, just now: nothing was canceled")?;
    record_canceled(layout, &canceled, None, now_ms).map_err(|e| {
        format!(
            "invite {} WAS canceled, but its line could not be written to {}: {e}",
            canceled.id(),
            audit_log(layout).display()
        )
    })?;
    Ok(canceled)
}

/// The class of the [`audit_log`] line a canceled invite gets: the passkey whose revocation
/// canceled it (or `-`, for one the owner canceled by its id), then `label` (the person's, or
/// `-`), `grant` (what it would have given), `invite` (`sha256:<hex>` of the code, as
/// `invites.json` keys it, never the code), `by` (the owner's) and, for a person's invite,
/// `person`. A gonk that does not know the class skips the line.
pub const INVITE_CANCELED: &str = "gonk:PasskeyInviteCanceled";

/// Append the [`INVITE_CANCELED`] line for `invite`, canceled with the passkey `with` or alone.
fn record_canceled(
    layout: &Layout,
    invite: &Invite,
    with: Option<&Enrolled>,
    now_ms: u64,
) -> std::io::Result<()> {
    let label = invite
        .person
        .as_ref()
        .and_then(|iri| author_labels(layout).remove(iri))
        .unwrap_or_default();
    let person = invite
        .person
        .as_ref()
        .map(|iri| format!(" person={}", encoded(iri)))
        .unwrap_or_default();
    let line = format!(
        "{} {INVITE_CANCELED} {} label={} grant={} invite=sha256:{} by={BY_OWNER}{person}\n",
        crate::backup::stamp_iso_ms(now_ms),
        with.map_or("-".to_string(), |e| passkey_iri(&e.credential_id)),
        encoded(&label),
        encoded(&invite.grant),
        encoded(&invite.hash),
    );
    append_line(&audit_log(layout), &line)
}

/// Refuse redeeming a person's invite ([`invite_person`]) to widen a signed-in passkey: it
/// enrolls a new passkey of that person, and widens nobody.
fn refuse_person_invite(invite: &Invite) -> Result<(), String> {
    match &invite.person {
        Some(iri) => Err(format!(
            "this invite enrolls a new passkey of person {iri}, and adds no grant to one already \
             enrolled — sign out and create the passkey with it; the invite is still good"
        )),
        None => Ok(()),
    }
}

/// Refuse a passkey registered at a relying party other than the listener's own `site`
/// (ledger #4305, #4367): a passkey is bound to the site it was made for, so the local listener
/// takes only `localhost` passkeys and the public one only those registered at its host,
/// whatever the signature says.
fn refuse_other_rp(enrolled: &Enrolled, site: &Site) -> Result<(), String> {
    if enrolled.rp_id != site.rp_id {
        return Err(format!(
            "passkey `{}` was registered for the site `{}`, and this page is `{}`: a \
             passkey signs in only at the site it was registered for",
            shown(&enrolled.label),
            enrolled.rp_id,
            site.rp_id
        ));
    }
    Ok(())
}

/// Refuse adding `grant` to a passkey that already holds it: nothing would change, and the
/// invite is better kept for someone it would widen.
fn refuse_held(enrolled: &Enrolled, grant: &str) -> Result<(), String> {
    if enrolled.grants.iter().any(|g| g == grant) {
        return Err(format!(
            "the passkey you are signed in with (`{}`) already holds grant `{grant}`; the invite \
             is still good",
            shown(&enrolled.label)
        ));
    }
    Ok(())
}

/// Refuse `label` for a new passkey of `person` (`None`: a person of its own) if an enrolled
/// passkey already has it (ledger [#3384](http://localhost:1062/l/default/item/3384)):
/// `passkey revoke <label>` refuses a label two passkeys share, and the system's passkey picker
/// cannot tell them apart, so enrollment must not create the ambiguity. Labels compare exactly,
/// as [`revoke`] compares them.
///
/// And if it is ANOTHER person's label, whether or not a passkey has it now: what that person
/// wrote reads as it. The person's own label is free for its next passkey once no passkey has it.
fn refuse_taken_label(
    layout: &Layout,
    enrolled: &BTreeMap<String, Enrolled>,
    label: &str,
    person: Option<&str>,
) -> Result<(), String> {
    if enrolled.values().any(|e| e.label == label) {
        return Err(format!(
            "another passkey is already labeled `{}` — choose a different label; \
             the invite is still good",
            shown(label)
        ));
    }
    let people = parse_people(&quic::read_object(&layout.clients_json())?)?;
    let others = |id: &str| person != Some(person_iri(id).as_str());
    if people.iter().any(|(id, p)| p.label == label && others(id)) {
        return Err(format!(
            "another person here is already labeled `{}` — choose a different label; \
             the invite is still good",
            shown(label)
        ));
    }
    Ok(())
}

/// The scopes a grant name holds, fail-closed: unknown, empty, or naming any token
/// [`quic::grant_refusal`] refuses is an error. The same rule the QUIC door applies.
pub fn scopes_of(layout: &Layout, grant: &str) -> Result<Vec<String>, String> {
    let grants = layout.current_grants()?;
    quic::scopes_for_grant(&grants, grant)
}

/// The scopes a passkey holding `names` holds: the union of each grant's [`scopes_of`], in
/// first-seen order, through the same resolution, read once. Fail-closed as each is: one grant
/// that does not resolve refuses the whole identity, never serves it the rest, so a grant
/// deleted from `grants.json` is noticed rather than silently narrowed around.
pub fn scopes_of_all(layout: &Layout, names: &[String]) -> Result<Vec<String>, String> {
    if names.is_empty() {
        return Err("this passkey holds no grant".to_string());
    }
    let grants = layout.current_grants()?;
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for name in names {
        for scope in quic::scopes_for_grant(&grants, name)? {
            if seen.insert(scope.clone()) {
                out.push(scope);
            }
        }
    }
    Ok(out)
}

/// What a challenge is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// `navigator.credentials.create`.
    Register,
    /// `navigator.credentials.get`.
    Login,
    /// `navigator.credentials.get`, answered to add an invite's grant to the signed-in
    /// passkey ([`Passkeys::add_grant`]): a sign-in challenge cannot be spent on it, nor it on
    /// a sign-in.
    AddGrant,
    /// `navigator.credentials.get`, answered to reopen a session's write with the SAME passkey
    /// ([`Passkeys::reassert`], ledger #3816): no other ceremony's challenge can be spent on it,
    /// nor it on another.
    Reassert,
    /// A proof-of-possession nonce ([`Passkeys::proof_nonce`], ledger #4543): spent by one
    /// signed write, never by a ceremony.
    Proof,
}

impl Purpose {
    /// The byte a sealed challenge carries for it.
    fn tag(self) -> u8 {
        match self {
            Purpose::Register => b'r',
            Purpose::Login => b'l',
            Purpose::AddGrant => b'g',
            Purpose::Reassert => b'a',
            Purpose::Proof => b'p',
        }
    }
}

/// A sealed challenge's random part, in bytes.
const NONCE_BYTES: usize = 16;
/// A sealed challenge's bytes: nonce, purpose tag, expiry (big-endian seconds), HMAC-SHA256.
const SEALED_BYTES: usize = NONCE_BYTES + 1 + 8 + 32;

struct Session {
    credential_id: String,
    /// The grants the passkey held at the sign-in (what the file records; the passkey's grants
    /// and their scopes are re-read on every request).
    grants: Vec<String>,
    /// When the sign-in opened it.
    issued: u64,
    /// The absolute end: [`Passkeys::lifetime`] after the sign-in. The write bound is not
    /// stored: it is [`Passkeys::write_seconds`] after `issued`.
    expires: u64,
    /// The last request that carried this session, for the idle bound.
    last_seen: u64,
    /// The `last_seen` the file holds: a request writes the file only once this is
    /// [`SEEN_WRITE_SECONDS`] behind, so a polling page does not write it every few seconds.
    stored_seen: u64,
    /// The public half of the browser's NON-extractable WebCrypto ECDSA P-256 key the page made
    /// at the sign-in (ledger #4543), as its SEC1 point, base64url. Every write this session
    /// makes is signed by it ([`Passkeys::proven`]). `None` for a session an older gonk wrote:
    /// it reads, and writes nothing until the passkey re-asserts and binds a key.
    proof_key: Option<String>,
}

/// How stale the file's `last_seen` may be before a request writes it again. A restart can
/// only make the idle bound end a session this much SOONER, never later.
const SEEN_WRITE_SECONDS: u64 = 60;

/// The `gonk/sessions.json` format version this server writes and reads. Format 2 (ledger
/// #4543) adds `proof_key` to a session; a format-1 file is read, backed up to
/// [`sessions_backup`] once, and rewritten as format 2, its sessions keyless.
const SESSIONS_FORMAT: u64 = 2;

/// The format-1 `gonk/sessions.json` shape older gonks wrote (and, before #3388, with `grant`).
const OLDER_SESSIONS_FORMAT: u64 = 1;

/// Where the migration keeps the format-1 `gonk/sessions.json` it replaced.
pub fn sessions_backup(layout: &Layout) -> std::path::PathBuf {
    let path = layout.sessions_json();
    path.with_file_name("sessions.json.format-1.bak")
}

/// How far a proof's timestamp may be from the server's clock, either way, in seconds.
pub const PROOF_SKEW_SECONDS: u64 = 120;

/// The request header a page's signed write carries: `<unix seconds>.<nonce>.<signature>`,
/// the signature base64url of the 64-byte IEEE P1363 `r‖s` WebCrypto makes, over
/// [`proof_message`].
pub const PROOF_HEADER: &str = "gonk-proof";

/// What a proof signs: the method, the request path (as sent, up to any `?`), the
/// timestamp and the door-issued nonce, one per line after a fixed tag.
///
/// ```
/// use ikigai_gonk::identity::proof_message;
/// assert_eq!(proof_message("POST", "/k", 7, "n"), "gonk-proof-1\nPOST\n/k\n7\nn");
/// ```
pub fn proof_message(method: &str, target: &str, timestamp: u64, nonce: &str) -> String {
    format!("gonk-proof-1\n{method}\n{target}\n{timestamp}\n{nonce}")
}

/// The `proofKey` a sign-in body carries, checked to be a P-256 SEC1 point (base64url), or
/// `None` when the body has none (an older page, a socket caller).
fn proof_key_of(v: &Value) -> Result<Option<String>, String> {
    match v.get("proofKey") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let bytes = URL_SAFE_NO_PAD
                .decode(text.trim())
                .map_err(|_| "`proofKey` is not base64url".to_string())?;
            p256::ecdsa::VerifyingKey::from_sec1_bytes(&bytes)
                .map_err(|_| "`proofKey` is not a P-256 public key".to_string())?;
            Ok(Some(URL_SAFE_NO_PAD.encode(&bytes)))
        }
        Some(_) => Err("`proofKey` is not a string".to_string()),
    }
}

/// Whether `signature` (base64url P1363) by the SEC1 key `key` (base64url) signs `message`.
fn proof_verifies(key: &str, message: &str, signature: &str) -> bool {
    use p256::ecdsa::signature::Verifier;
    let (Ok(key), Ok(sig)) = (
        URL_SAFE_NO_PAD.decode(key),
        URL_SAFE_NO_PAD.decode(signature),
    ) else {
        return false;
    };
    let (Ok(key), Ok(sig)) = (
        p256::ecdsa::VerifyingKey::from_sec1_bytes(&key),
        p256::ecdsa::Signature::from_slice(&sig),
    ) else {
        return false;
    };
    key.verify(message.as_bytes(), &sig).is_ok()
}

impl Session {
    /// Why this session is over at `now`, or `None` while it is live.
    fn over(&self, now: u64, idle_seconds: u64) -> Option<&'static str> {
        if self.expires <= now {
            Some("expired")
        } else if self.last_seen.saturating_add(idle_seconds) <= now {
            Some("idle")
        } else {
            None
        }
    }
}

#[derive(Default)]
struct State {
    /// The key challenges are sealed under: drawn on the first challenge, never written down,
    /// so a restart voids every challenge outstanding (as the table it replaced did).
    seal_key: Option<[u8; 32]>,
    /// Every challenge already answered, until it expires: what makes one single-use.
    answered: HashMap<String, u64>,
    /// Keyed by the SHA-256 of the token — the token itself is never held.
    sessions: HashMap<String, Session>,
    /// How many bytes of [`audit_log`] this server has read: the lines past it are news.
    log_seen: u64,
    /// The sessions or `log_seen` changed since `gonk/sessions.json` was last written.
    dirty: bool,
    /// The last write of `gonk/sessions.json` failed, or the file was there at start and could
    /// not be read and nothing has been written since (ledger #5514): what ended in memory, or
    /// was never restored, comes back if the server restarts before a write succeeds.
    unsaved: bool,
}

impl State {
    /// Delete every session of `credential_id`; how many there were.
    fn end_sessions(&mut self, credential_id: &str) -> usize {
        let before = self.sessions.len();
        self.sessions
            .retain(|_, s| s.credential_id != credential_id);
        let ended = before - self.sessions.len();
        self.dirty |= ended > 0;
        ended
    }

    /// The file's contents: every session, keyed by its token's hash, and the log offset.
    fn stored(&self) -> Value {
        let sessions: Map<String, Value> = self
            .sessions
            .iter()
            .map(|(hash, s)| {
                (
                    hash.clone(),
                    json!({
                        "principal": passkey_iri(&s.credential_id),
                        "grants": s.grants,
                        "issued": s.issued,
                        "last_seen": s.last_seen,
                        "expires": s.expires,
                        "proof_key": s.proof_key,
                    }),
                )
            })
            .collect();
        json!({
            "format": SESSIONS_FORMAT,
            "log_seen": self.log_seen,
            "sessions": sessions,
        })
    }
}

/// Read `gonk/sessions.json`: its sessions not yet expired at `now`, and how far the server
/// that wrote it had read the log. `None` when there is no file (a first start) or it cannot
/// be read as one this server wrote — then no session is restored, the safe direction.
fn load_sessions(layout: &Layout, now: u64) -> Option<(HashMap<String, Session>, u64, bool)> {
    let path = layout.sessions_json();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!(
                "ikigai-gonk: reading {}: {e}; no session restored",
                path.display()
            );
            return None;
        }
    };
    let doc: Value = match serde_json::from_str(&text) {
        Ok(doc) => doc,
        Err(e) => {
            eprintln!(
                "ikigai-gonk: {} is not JSON ({e}); no session restored",
                path.display()
            );
            return None;
        }
    };
    let format = doc.get("format").and_then(Value::as_u64);
    if format != Some(SESSIONS_FORMAT) && format != Some(OLDER_SESSIONS_FORMAT) {
        eprintln!(
            "ikigai-gonk: {} is not format {SESSIONS_FORMAT}; no session restored",
            path.display()
        );
        return None;
    }
    // ★ Ledger #4543: a file an older gonk wrote has no `proof_key`. It is kept as it was
    // (once: a backup already there is an earlier run's and stays), and the caller rewrites it
    // as format 2, atomically ([`quic::write_private`]); its sessions read and write nothing
    // until their passkey re-asserts. A format-2 file is never backed up again: idempotent.
    let older = format == Some(OLDER_SESSIONS_FORMAT);
    if older {
        let backup = sessions_backup(layout);
        let kept = backup.exists() || quic::write_private(&backup, &text).is_ok();
        if !kept {
            eprintln!(
                "ikigai-gonk: {} could not be backed up to {}; no session restored",
                path.display(),
                backup.display()
            );
            return None;
        }
        eprintln!(
            "ikigai-gonk: {} migrated to format {SESSIONS_FORMAT} (backup {}): its sessions \
             read, and write again once their passkey re-asserts",
            path.display(),
            backup.display()
        );
    }
    let log_seen = doc.get("log_seen").and_then(Value::as_u64).unwrap_or(0);
    let mut sessions = HashMap::new();
    let mut dropped = older;
    for (hash, entry) in doc
        .get("sessions")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let field = |name: &str| entry.get(name).and_then(Value::as_u64);
        let credential = entry
            .get("principal")
            .and_then(Value::as_str)
            .and_then(passkey_credential);
        // `grants` as this server writes it; `grant`, one name, as servers before #3388 did.
        let grants = match (entry.get("grants"), entry.get("grant")) {
            (Some(Value::Array(names)), _) => names
                .iter()
                .map(|n| n.as_str().map(str::to_string))
                .collect::<Option<Vec<String>>>()
                .filter(|names| !names.is_empty()),
            (None, Some(Value::String(name))) => Some(vec![name.clone()]),
            _ => None,
        };
        let well_formed = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
        match (
            well_formed,
            credential,
            grants,
            field("issued"),
            field("last_seen"),
            field("expires"),
        ) {
            (
                true,
                Some(credential),
                Some(grants),
                Some(issued),
                Some(last_seen),
                Some(expires),
            ) if expires > now && expires.saturating_sub(issued) <= READ_ONLY_SESSION_SECONDS => {
                sessions.insert(
                    hash.clone(),
                    Session {
                        credential_id: credential.to_string(),
                        grants,
                        issued,
                        expires,
                        last_seen,
                        stored_seen: last_seen,
                        // A key that is not a P-256 point binds nothing: the session reads.
                        proof_key: entry
                            .get("proof_key")
                            .and_then(Value::as_str)
                            .filter(|key| {
                                URL_SAFE_NO_PAD.decode(key).ok().is_some_and(|bytes| {
                                    p256::ecdsa::VerifyingKey::from_sec1_bytes(&bytes).is_ok()
                                })
                            })
                            .map(str::to_string),
                    },
                );
            }
            _ => dropped = true,
        }
    }
    Some((sessions, log_seen, dropped))
}

/// The most of [`audit_log`] one read takes, in bytes. A larger backlog is read over the next
/// requests, a whole line at a time, so a huge file costs a bounded read per request.
const LOG_READ_MAX: u64 = 1 << 20;

/// One sign-in or sign-out line's fields ([`Passkeys::audit`]).
struct AuditLine<'a> {
    /// The passkey resource's last segment: `login`, `logout`, `logout-all`, `session`.
    op: &'a str,
    /// `http`, or `cli` for a line read from [`audit_log`].
    door: &'a str,
    /// `ok`, or the refusal's kind.
    outcome: &'a str,
    /// The credential id, as enrolled or as a caller sent it.
    credential: Option<&'a str>,
    /// Whether `credential` was authenticated, so its IRI is the line's principal.
    authenticated: bool,
    /// How many sessions the event opened or ended.
    sessions: usize,
    /// Why a session ended.
    why: Option<&'a str>,
}

/// A `navigator.credentials.get` answer that verified ([`Passkeys::verify_assertion`]).
struct Verified {
    /// The passkey that signed, as the file held it when it was checked.
    enrolled: Enrolled,
    /// The authenticator's signature counter.
    count: u32,
    /// The challenge it answered, not yet marked answered.
    challenge: String,
    /// When that challenge expires.
    expires: u64,
}

/// The HTTP door's passkey relying party and session table.
pub struct Passkeys {
    layout: Layout,
    /// The local listener's site (`localhost`).
    local: Site,
    /// The public listener's site, when `gonk.http.public_origin` is set (ledger #4367).
    public: Option<Site>,
    idle_seconds: u64,
    /// `gonk.http.session_max_hours`, in seconds: see [`Passkeys::lifetime`] and
    /// [`Passkeys::write_seconds`].
    max_seconds: u64,
    /// `gonk.http.sessions.max`: the most sessions held at once ([`DEFAULT_MAX_SESSIONS`]).
    max_sessions: usize,
    /// `gonk.http.sessions.per_person`: the most one person holds
    /// ([`DEFAULT_SESSIONS_PER_PERSON`]).
    sessions_per_person: usize,
    audit: Option<std::sync::Arc<crate::access::Record>>,
    /// Where the seal key, a challenge's nonce, a session token and a new person's id come
    /// from: the operating system, except in a snapshot test ([`Passkeys::with_random`]).
    random: Random,
    state: Mutex<State>,
}

/// A signed-in identity, as a page or the capability function sees it.
#[derive(Debug, Clone)]
pub struct Identity {
    /// The enrollment.
    pub enrolled: Enrolled,
    /// The grant's scopes, resolved now: once the write bound has passed, only those that read
    /// and a store budget ([`split_past_write`]).
    pub scopes: Vec<String>,
    /// When the session ends at the latest (the absolute bound), in seconds since the epoch.
    /// It ends sooner if no request carries it for the idle bound.
    pub expires: u64,
    /// When the session's write lapses (the write bound), in seconds since the epoch: never
    /// later than `expires`.
    pub write_expires: u64,
    /// The grant's scopes the write bound took from `scopes`, which a fresh sign-in by the same
    /// passkey restores; empty before the write bound, and for a grant of reads and a store budget only.
    pub restore: Vec<String>,
    /// How many of this person's own sessions the sign-in that opened this one ended to stay
    /// within `gonk.http.sessions.per_person` (ledger #5357): the page says so. 0 for an
    /// identity read from a request.
    pub signed_out: usize,
}

impl Identity {
    /// The seconds of write this session has left at `now`: 0 once the write bound has passed,
    /// and for a session whose scopes change no state ([`split_past_write`] leaves nothing
    /// behind: a read-only grant, reads plus a store budget, or write lapsed).
    pub fn write_seconds(&self, now: u64) -> u64 {
        if split_past_write(&self.scopes).1.is_empty() {
            0
        } else {
            self.write_expires.saturating_sub(now)
        }
    }
}

/// The sentence a page says after an action ended `ended` of the person's own sessions to
/// stay within `per_person` (`gonk.http.sessions.per_person`, ledger #5357), or `None` when it
/// ended none: "You are signed in on 8 devices. The oldest was signed out." or "… The 5 oldest
/// were signed out." Sign-in, "Reopen writes" and "Add grant" all answer it as `signedOutNotice`.
pub fn signed_out_notice(per_person: usize, ended: usize) -> Option<String> {
    if ended == 0 {
        return None;
    }
    let devices = if per_person == 1 {
        "1 device".to_string()
    } else {
        format!("{per_person} devices")
    };
    let gone = if ended == 1 {
        "The oldest was signed out.".to_string()
    } else {
        format!("The {ended} oldest were signed out.")
    };
    Some(format!("You are signed in on {devices}. {gone}"))
}

/// [`Passkeys::labels`], for a caller with a layout and no server: the CURRENT label of every
/// person IRI and passkey IRI this config home names, each as its PERSON's label.
pub fn author_labels(layout: &Layout) -> BTreeMap<String, String> {
    let Ok(doc) = quic::read_object(&layout.clients_json()) else {
        return BTreeMap::new();
    };
    let mut out: BTreeMap<String, String> = parse_people(&doc)
        .unwrap_or_default()
        .into_iter()
        .map(|(id, p)| (person_iri(&id), p.label))
        .collect();
    for e in parse_passkeys(&doc).unwrap_or_default().into_values() {
        let label = out.get(&e.person).cloned().unwrap_or(e.label);
        out.entry(e.person.clone()).or_insert_with(|| label.clone());
        out.insert(passkey_iri(&e.credential_id), label);
    }
    out
}

/// Every enrolled passkey's IRI and the person IRI it names now (ledger #4305): what a
/// principal recorded before people ([`passkey_iri`]) is read as since. Read through the old
/// form too, which names the person the migration writes ([`migrate_people`]).
pub fn passkey_people(layout: &Layout) -> Result<BTreeMap<String, String>, String> {
    Ok(read_passkeys(layout)?
        .into_values()
        .map(|e| (passkey_iri(&e.credential_id), e.person))
        .collect())
}

/// The principals `principal` was known by before people (ledger #4305): for a person IRI,
/// the [`passkey_iri`] of each passkey that names it; nothing for any other principal. What a
/// dispatcher cursor kept under a passkey IRI is adopted through
/// ([`crate::dispatch::space_with_former`]).
pub fn former_principals(layout: &Layout, principal: &str) -> Vec<String> {
    if person_id(principal).is_none() {
        return Vec::new();
    }
    layout
        .current_passkeys()
        .map(|enrolled| {
            enrolled
                .values()
                .filter(|e| e.person == principal)
                .map(|e| passkey_iri(&e.credential_id))
                .collect()
        })
        .unwrap_or_default()
}

impl Passkeys {
    /// A relying party for the page served at `http://localhost:{port}`, with the
    /// [`DEFAULT_IDLE_SECONDS`] idle bound, a [`SESSION_SECONDS`] lifetime and no audit lines,
    /// holding the sessions `gonk/sessions.json` keeps that have not expired by the wall clock.
    pub fn new(layout: Layout, port: u16) -> Passkeys {
        Passkeys::new_at(layout, port, now_seconds())
    }

    /// [`Passkeys::new`], with the clock reading `now`.
    ///
    /// With no `gonk/sessions.json`, lines already in [`audit_log`] are history: no session
    /// existed when they were written, so this server reads only what is appended after it
    /// starts. With one, it reads from where the server that wrote it stopped, so a sign-out
    /// written while no server ran still ends what it names. (A log now shorter than that was
    /// replaced, and is read from its start, which can only end sessions.)
    pub fn new_at(layout: Layout, port: u16, now: u64) -> Passkeys {
        Passkeys::with_random(layout, port, now, os_random())
    }

    /// [`Passkeys::new_at`], drawing every random byte its methods use from `random` instead
    /// of the operating system: a seam for snapshot tests (ledger #5011), not an interface.
    #[doc(hidden)]
    pub fn with_random(layout: Layout, port: u16, now: u64, random: Random) -> Passkeys {
        // ★ Enrollments from before people get theirs now (ledger #4305). A file this cannot
        // migrate is read as it is (`parse_passkeys` reads the old form) and reported here.
        match migrate(&layout) {
            Ok(done) => {
                if let Some(line) = migration_line(&layout, &done) {
                    eprintln!("{line}");
                }
            }
            Err(e) => eprintln!("gonk: passkeys were not given people: {e}"),
        }
        let log_len = std::fs::metadata(audit_log(&layout))
            .map(|m| m.len())
            .unwrap_or(0);
        let state = match load_sessions(&layout, now) {
            Some((sessions, log_seen, dropped)) => State {
                sessions,
                log_seen: if log_seen > log_len { 0 } else { log_seen },
                dirty: dropped,
                ..State::default()
            },
            None => State {
                log_seen: log_len,
                unsaved: layout.sessions_json().try_exists().unwrap_or(true),
                ..State::default()
            },
        };
        let passkeys = Passkeys {
            layout,
            local: Site::local(port),
            public: None,
            idle_seconds: DEFAULT_IDLE_SECONDS,
            max_seconds: SESSION_SECONDS,
            max_sessions: DEFAULT_MAX_SESSIONS,
            sessions_per_person: DEFAULT_SESSIONS_PER_PERSON,
            audit: None,
            random,
            state: Mutex::new(state),
        };
        if let Ok(mut state) = passkeys.state.lock() {
            passkeys.read_log(&mut state);
            passkeys.save(&mut state);
        }
        passkeys
    }

    /// The same relying party with `gonk.http.session_max_hours` at `seconds`: the absolute
    /// lifetime of a session whose grant holds a read scope; its write lapses sooner
    /// ([`Passkeys::write_seconds`]). Clamped to [`READ_ONLY_SESSION_SECONDS`]; the setting
    /// refuses more at load.
    pub fn with_max_seconds(mut self, seconds: u64) -> Passkeys {
        self.max_seconds = session_end_seconds(seconds);
        self
    }

    /// `gonk.http.session_max_hours`, in seconds.
    pub fn max_seconds(&self) -> u64 {
        self.max_seconds
    }

    /// How long after its sign-in a session may write: [`SESSION_SECONDS`], or the setting if
    /// that is shorter. Absolute, never moved by use; past it the session keeps only its read
    /// scopes and its store budget ([`split_past_write`]).
    pub fn write_seconds(&self) -> u64 {
        write_end_seconds(self.max_seconds)
    }

    /// How long a session whose grant holds `scopes` lasts at most: the setting if any scope
    /// only reads ([`read_only`]), since that scope outlives the write bound; otherwise
    /// [`Passkeys::write_seconds`], where nothing would be left to read with. A store budget
    /// outlives the write bound too, but does not count here: alone it reads nothing.
    pub fn lifetime(&self, scopes: &[String]) -> u64 {
        if split_reads(scopes).0.is_empty() {
            self.write_seconds()
        } else {
            self.max_seconds
        }
    }

    /// Write `gonk/sessions.json` if anything in it changed. A failure is said on stderr and
    /// the session table in memory stands: refusing a sign-out because the disk is full would
    /// keep the session open, the wrong direction.
    /// [`Passkeys::sessions_unsaved`] tells a sign-out's answer (ledger #5514).
    fn save(&self, state: &mut State) {
        if !state.dirty {
            return;
        }
        let path = self.layout.sessions_json();
        let written =
            quic::pretty(&state.stored()).and_then(|text| quic::write_private(&path, &text));
        state.unsaved = false;
        match written {
            Ok(()) => {
                state.dirty = false;
                for session in state.sessions.values_mut() {
                    session.stored_seen = session.last_seen;
                }
            }
            // No `gonk/` directory: nothing is enrolled, so no session can be open to keep.
            Err(_) if state.sessions.is_empty() && !path.parent().is_some_and(|d| d.is_dir()) => {}
            Err(e) => {
                eprintln!("ikigai-gonk: sessions not saved: {e}");
                state.unsaved = true;
            }
        }
    }

    /// Whether the last write of `gonk/sessions.json` failed, or it could not be read at start
    /// and has not been written since (ledger #5514): a sign-out just
    /// made ended its sessions in memory only, and they come back if the server restarts
    /// before the file can be written. Read right after a sign-out, so its answer can say so.
    pub fn sessions_unsaved(&self) -> bool {
        self.state.lock().is_ok_and(|state| state.unsaved)
    }

    /// The same relying party with an idle bound of `seconds` (`gonk.http.session_idle_minutes`).
    pub fn with_idle_seconds(mut self, seconds: u64) -> Passkeys {
        self.idle_seconds = seconds;
        self
    }

    /// The same relying party, writing its sign-in and sign-out entries into `record`'s segment,
    /// beside the door lines: what `main` gives it.
    pub fn auditing(mut self, record: std::sync::Arc<crate::access::Record>) -> Passkeys {
        self.audit = Some(record);
        self
    }

    /// The same relying party holding at most `sessions` sessions at once
    /// (`gonk.http.sessions.max`, ledger #5357), at least 1.
    pub fn with_max_sessions(mut self, sessions: usize) -> Passkeys {
        self.max_sessions = sessions.max(1);
        self
    }

    /// The same relying party letting one person hold at most `sessions` sessions at once
    /// (`gonk.http.sessions.per_person`, ledger #5357), at least 1.
    pub fn with_sessions_per_person(mut self, sessions: usize) -> Passkeys {
        self.sessions_per_person = sessions.max(1);
        self
    }

    /// `gonk.http.sessions.max`.
    pub fn max_sessions(&self) -> usize {
        self.max_sessions
    }

    /// `gonk.http.sessions.per_person`.
    pub fn sessions_per_person(&self) -> usize {
        self.sessions_per_person
    }

    /// The idle bound, in seconds.
    pub fn idle_seconds(&self) -> u64 {
        self.idle_seconds
    }

    /// Write one [`LOGIN_CLASS`] / [`LOGOUT_CLASS`] entry: the passkey resource `op` names,
    /// then `door`, `outcome`, `principal`, `credential` (`log:passkey`, the KIND), `passkey`
    /// (the credential id), `sessions`, and for a logout `why`. `passkey` is base64url when it
    /// came from an enrollment and is encoded and cut when a caller sent it. Never a token.
    fn audit(&self, class: &str, line: AuditLine<'_>) {
        let Some(record) = &self.audit else {
            return;
        };
        let passkey: String = match line.credential {
            Some(id) => encoded(id).chars().take(crate::access::MAX_FIELD).collect(),
            None => "-".to_string(),
        };
        // The principal is named only once the credential is authenticated: a refused sign-in
        // names the credential it CLAIMED, and nobody. It is built from the whole id, never
        // the cut `passkey` column, so it is the IRI the door lines of the same session carry
        // (ledger #3414); an enrolled id always fits one ([`principal_refusal`]).
        // ★ The PERSON the passkey names (ledger #4305), as the door stamps it; a passkey
        // no longer enrolled is named by its own IRI.
        let principal = match line.credential {
            Some(id) if line.authenticated => self
                .layout
                .current_passkeys()
                .ok()
                .and_then(|enrolled| enrolled.get(id).map(|e| e.person.clone()))
                .unwrap_or_else(|| passkey_iri(id)),
            _ => ikigai_log::ANONYMOUS_PRINCIPAL.to_string(),
        };
        let mut entry = ikigai_log::Entry::new(
            crate::access::now(),
            class,
            format!("urn:iki:gonk:passkey:{}", line.op),
        )
        .with("door", line.door)
        .with("outcome", line.outcome)
        .with(ikigai_log::PRINCIPAL_KEY, principal)
        .with("credential", ikigai_log::PASSKEY_CREDENTIAL)
        .with("passkey", passkey)
        .with("sessions", line.sessions.to_string());
        if let Some(why) = line.why {
            entry = entry.with("why", why);
        }
        record.entry(entry);
    }

    /// Read what was appended to [`audit_log`] since the last read, and end every session of a
    /// credential a [`REVOKED`] or [`SESSIONS_ENDED`] line names. A file shorter than what was
    /// read was replaced or cut: it is read again from the start, which can only end sessions.
    fn read_log(&self, state: &mut State) {
        use std::io::{Read, Seek, SeekFrom};
        let path = audit_log(&self.layout);
        let Ok(len) = std::fs::metadata(&path).map(|m| m.len()) else {
            state.log_seen = 0;
            return;
        };
        if len < state.log_seen {
            state.log_seen = 0;
            state.dirty = true;
        }
        if len == state.log_seen {
            return;
        }
        let Ok(mut file) = std::fs::File::open(&path) else {
            return;
        };
        let mut bytes = Vec::new();
        if file.seek(SeekFrom::Start(state.log_seen)).is_err()
            || file
                .take((len - state.log_seen).min(LOG_READ_MAX))
                .read_to_end(&mut bytes)
                .is_err()
        {
            return;
        }
        // Whole lines only: a line still being written is read next time. A read that is all
        // one unended line is no line this server writes, and is stepped over.
        let Some(end) = bytes.iter().rposition(|&b| b == b'\n') else {
            if bytes.len() as u64 == LOG_READ_MAX {
                state.log_seen += LOG_READ_MAX;
                state.dirty = true;
            }
            return;
        };
        let whole = &bytes[..=end];
        for line in String::from_utf8_lossy(whole).lines() {
            let mut fields = line.split(' ');
            let (Some(_at), Some(class), Some(iri)) = (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let why = match class {
                REVOKED => "revoked",
                SESSIONS_ENDED => "logout-all",
                _ => continue,
            };
            if let Some(credential) = passkey_credential(iri) {
                let ended = state.end_sessions(credential);
                self.audit(
                    LOGOUT_CLASS,
                    AuditLine {
                        op: "session",
                        door: "cli",
                        outcome: "ok",
                        credential: Some(credential),
                        authenticated: true,
                        sessions: ended,
                        why: Some(why),
                    },
                );
            }
        }
        state.log_seen += whole.len() as u64;
        state.dirty = true;
    }

    /// Refuse `label` if an enrolled passkey already has it — what `register-options` asks
    /// when the page names its label with a valid invite (ledger #5398: never without one, so
    /// the door is no test of who has a passkey), so a taken one is refused BEFORE the authenticator
    /// mints a credential that could then never be enrolled. [`Passkeys::register`] checks
    /// again under the clients lock; this early answer is only a courtesy. `invite` must be
    /// live at `now`, or it is refused as [`Passkeys::invite_grant`] refuses it and nothing is
    /// said of the label; it also says whose label the new passkey may share, its person's.
    pub fn check_label(&self, label: &str, invite: &str, now: u64) -> Result<(), String> {
        let invite = live_invite(&self.layout, invite, now)?;
        let label = label.trim();
        if label.is_empty() {
            return Ok(());
        }
        refuse_control_label(label)?;
        let enrolled = read_passkeys(&self.layout)?;
        refuse_taken_label(&self.layout, &enrolled, label, invite.person.as_deref())
    }

    /// The grant `invite` would enroll a passkey under, spending nothing — what
    /// `register-options` answers when the page names its invite, so the passkey's WebAuthn
    /// `user.displayName` can carry it (ledger [#3387](http://localhost:1062/l/default/item/3387)).
    /// An invite never issued, already used, canceled or expired at `now` is refused here,
    /// before the authenticator mints a credential [`Passkeys::register`] would refuse.
    pub fn invite_grant(&self, invite: &str, now: u64) -> Result<String, String> {
        live_invite(&self.layout, invite, now).map(|invite| invite.grant)
    }

    /// The only origin a ceremony at the LOCAL listener is accepted from.
    pub fn origin(&self) -> &str {
        &self.local.origin
    }

    /// The local listener's site.
    pub fn local_site(&self) -> &Site {
        &self.local
    }

    /// The public listener's site, if one is configured.
    pub fn public_site(&self) -> Option<&Site> {
        self.public.as_ref()
    }

    /// This relying party, also serving the public listener at `site` (ledger #4367).
    pub fn with_public_site(mut self, site: Site) -> Passkeys {
        self.public = Some(site);
        self
    }

    /// How many passkeys are enrolled (for the banner). An unreadable file counts as none
    /// here; every use that matters re-reads and fails loud.
    pub fn enrolled_count(&self) -> usize {
        read_passkeys(&self.layout).map(|m| m.len()).unwrap_or(0)
    }

    /// Whether this server has no passkey at all, so no sign-in can succeed yet: what a page says
    /// beside its sign-in button (ledger [#1847](http://localhost:1062/l/default/item/1847)). Read
    /// from `clients.json` on every call, so the sentence is gone on the page after an enrollment.
    /// ★ Unlike [`Passkeys::enrolled_count`], an unreadable file is NOT "none": a page must not
    /// tell a person with passkeys to go and make one because a read failed.
    pub fn none_enrolled(&self) -> bool {
        read_passkeys(&self.layout).is_ok_and(|enrolled| enrolled.is_empty())
    }

    /// The CURRENT label of every author IRI this server names, keyed by the IRI: each
    /// [`person_iri`] and each enrolled [`passkey_iri`], both as their PERSON's label (ledger
    /// #4305), so an author written before people existed (a passkey IRI) and one written
    /// since (a person IRI) read alike — what a page renders an author as. Re-read from `clients.json` on every call, like every
    /// other use of that file, so a relabel shows on the next request; an unreadable file
    /// is an empty map here, and a caller falls back to the IRI's tail.
    pub fn labels(&self) -> BTreeMap<String, String> {
        author_labels(&self.layout)
    }

    /// A fresh single-use challenge, base64url: a random nonce, `purpose` and the expiry,
    /// sealed by this server ([`MAX_PENDING`] says why it is not held). Minting one costs no
    /// memory, so however many are minted, the next is minted too.
    pub fn challenge(&self, purpose: Purpose, now: u64) -> Result<String, String> {
        let key = {
            let mut state = self.state.lock().map_err(|_| "passkey state poisoned")?;
            match state.seal_key {
                Some(key) => key,
                None => {
                    let mut key = [0u8; 32];
                    fill(&self.random, &mut key)?;
                    *state.seal_key.insert(key)
                }
            }
        };
        let mut sealed = vec![0u8; NONCE_BYTES];
        fill(&self.random, &mut sealed)?;
        sealed.push(purpose.tag());
        sealed.extend_from_slice(&(now + CHALLENGE_SECONDS).to_be_bytes());
        let mac = seal(&key, &sealed).finalize().into_bytes();
        sealed.extend_from_slice(&mac);
        Ok(URL_SAFE_NO_PAD.encode(&sealed))
    }

    /// `challenge` was sealed here for `purpose` and is neither expired nor answered: when it
    /// expires. Checked first, so a ceremony refuses a foreign challenge before any work;
    /// [`Passkeys::answer_challenge`] decides again, atomically, once the ceremony succeeds.
    fn check_challenge(&self, challenge: &str, purpose: Purpose, now: u64) -> Result<u64, String> {
        let not_ours =
            || "that challenge was not issued here, or has already been answered".to_string();
        let sealed = URL_SAFE_NO_PAD.decode(challenge).map_err(|_| not_ours())?;
        if sealed.len() != SEALED_BYTES {
            return Err(not_ours());
        }
        let (body, mac) = sealed.split_at(SEALED_BYTES - 32);
        let state = self.state.lock().map_err(|_| "passkey state poisoned")?;
        let key = state.seal_key.ok_or_else(not_ours)?;
        seal(&key, body).verify_slice(mac).map_err(|_| not_ours())?;
        if state.answered.contains_key(challenge) {
            return Err(not_ours());
        }
        let expires = u64::from_be_bytes(body[NONCE_BYTES + 1..].try_into().expect("8 bytes"));
        if body[NONCE_BYTES] != purpose.tag() || expires <= now {
            return Err(
                "that challenge has expired or was issued for another ceremony".to_string(),
            );
        }
        Ok(expires)
    }

    /// Mark `challenge` (checked, expiring at `expires`) answered, or refuse if it already
    /// is. Called only once a ceremony has SUCCEEDED — a passkey signed it, or an invite
    /// enrolled it — so a caller without either cannot grow [`State::answered`].
    fn answer_challenge(&self, challenge: &str, expires: u64, now: u64) -> Result<(), String> {
        let mut state = self.state.lock().map_err(|_| "passkey state poisoned")?;
        state.answered.retain(|_, until| *until > now);
        if state
            .answered
            .insert(challenge.to_string(), expires)
            .is_some()
        {
            return Err(
                "that challenge was not issued here, or has already been answered".to_string(),
            );
        }
        Ok(())
    }

    #[cfg(test)]
    fn take_challenge(&self, challenge: &str, purpose: Purpose, now: u64) -> Result<(), String> {
        let expires = self.check_challenge(challenge, purpose, now)?;
        self.answer_challenge(challenge, expires, now)
    }

    /// Finish a registration. The body is the page's JSON:
    /// `{challenge, invite, id, publicKey, clientDataJSON, label?}` (byte fields base64url).
    pub fn register(&self, body: &[u8], now: u64) -> Result<Enrolled, String> {
        self.register_at(&self.local.clone(), body, now)
    }

    /// [`Passkeys::register`] at `site`, the listener the ceremony ran at: its origin is the
    /// one accepted, and the passkey records its relying party (ledger #4367).
    pub fn register_at(&self, site: &Site, body: &[u8], now: u64) -> Result<Enrolled, String> {
        let v: Value = serde_json::from_slice(body).map_err(|e| format!("not JSON: {e}"))?;
        let text = |name: &str| {
            v.get(name)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("`{name}` is missing"))
        };
        let challenge = text("challenge")?;
        let expires = self.check_challenge(&challenge, Purpose::Register, now)?;
        let client_data = b64(&text("clientDataJSON")?, "clientDataJSON")?;
        self.check_client_data(site, &client_data, "webauthn.create", &challenge)?;
        let id = text("id")?;
        if let Some(why) = principal_refusal(&id) {
            return Err(why);
        }
        let key = b64(&text("publicKey")?, "publicKey")?;
        // Parsing is the check that this is an ES256 key this server can verify against.
        RegisteredCredential::from_spki_der(b64(&id, "id")?, &key, 0)
            .map_err(|e| format!("{e} — this server verifies ES256 (P-256) passkeys only"))?;
        let invite = text("invite")?;
        let lock = self.layout.lock_clients()?;
        // ★ The invite is checked BEFORE anything about the passkeys enrolled (ledger #5398):
        // checked after the label, a made-up invite told a taken label ("already labeled")
        // from a free one ("not valid"), so anyone could test whether a named person has a
        // passkey here. Reading the invite spends nothing.
        // ★ One that has expired is refused here too, as an unknown one is: it proves nothing.
        let invited = live_invite(&self.layout, &invite, now)?;
        let enrolled = read_passkeys(&self.layout)?;
        if enrolled.contains_key(&id) {
            return Err("this credential is already enrolled".to_string());
        }
        // No label falls back to the invite's grant, so that is the label checked.
        let label = match v
            .get("label")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|l| !l.is_empty())
        {
            Some(label) => label.to_string(),
            None => invited.grant.clone(),
        };
        refuse_control_label(&label)?;
        // Under the clients lock, so two enrollments racing for one label cannot both pass.
        refuse_taken_label(&self.layout, &enrolled, &label, invited.person.as_deref())?;
        // The invite is redeemed LAST, after everything that could refuse the credential:
        // a malformed key or a taken label must not burn a single-use code.
        // ★ An invite made for a person (ledger #4305) binds this passkey to that person, who
        // must still be there, and it holds that person's grants from its first request.
        let person = match invited.person {
            Some(iri) => Some(resolve_person(&self.layout, &iri)?),
            None => None,
        };
        let grant = redeem(&self.layout, &invite, now)?;
        scopes_of(&self.layout, &grant)?;
        // Answered only now that an invite was spent on it ([`MAX_PENDING`]).
        self.answer_challenge(&challenge, expires, now)?;
        let (person, grants) = match person {
            Some((iri, who)) => (iri, who.grants),
            None => (person_iri(&new_person_id(&self.random)?), vec![grant]),
        };
        let entry = Enrolled {
            credential_id: id,
            person,
            rp_id: site.rp_id.clone(),
            grants,
            label,
            public_key: URL_SAFE_NO_PAD.encode(&key),
            sign_count: 0,
        };
        write_passkey(&self.layout, &lock, &entry)?;
        Ok(entry)
    }

    /// Finish a login. The body: `{challenge, id, authenticatorData, clientDataJSON,
    /// signature}`. Returns the session token (the only copy) and the identity.
    ///
    /// Writes one `gonk:Login` line either way: `outcome=ok` naming the passkey, or
    /// `outcome=denied` naming the credential the body claimed and no principal.
    pub fn login(&self, body: &[u8], now: u64) -> Result<(String, Identity), String> {
        self.login_at(&self.local.clone(), body, now)
    }

    /// [`Passkeys::login`] at `site`: only a passkey registered at its relying party signs in.
    pub fn login_at(
        &self,
        site: &Site,
        body: &[u8],
        now: u64,
    ) -> Result<(String, Identity), String> {
        let answer = self.sign_in(site, body, now);
        let claimed = serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string));
        self.audit(
            LOGIN_CLASS,
            AuditLine {
                op: "login",
                door: "http",
                outcome: if answer.is_ok() { "ok" } else { "denied" },
                credential: claimed.as_deref(),
                authenticated: answer.is_ok(),
                sessions: usize::from(answer.is_ok()),
                why: None,
            },
        );
        answer
    }

    fn sign_in(&self, site: &Site, body: &[u8], now: u64) -> Result<(String, Identity), String> {
        let v: Value = serde_json::from_slice(body).map_err(|e| format!("not JSON: {e}"))?;
        let proof_key = proof_key_of(&v)?;
        let verified = self.verify_assertion(site, &v, Purpose::Login, now)?;
        // Answered only now that a passkey signed it ([`MAX_PENDING`]).
        self.answer_challenge(&verified.challenge, verified.expires, now)?;
        // ★ Decided again under the lock, against the file as it is NOW: a `passkey revoke`
        // (or a re-enrolment under another key) may have landed while this was verifying, and
        // writing the entry read before it back would undo it (ledger #2776). So the entry
        // written is the one read now, under the same key: a grant added or removed meanwhile
        // (#3388) stands, and this session opens with it.
        let lock = self.layout.lock_clients()?;
        let mut enrolled = read_passkeys(&self.layout)?
            .remove(&verified.enrolled.credential_id)
            .filter(|now| now.public_key == verified.enrolled.public_key)
            .ok_or("this passkey is not enrolled on this server")?;
        if verified.count > enrolled.sign_count {
            enrolled.sign_count = verified.count;
            write_passkey(&self.layout, &lock, &enrolled)?;
        }
        drop(lock);
        self.open_session(enrolled, "login", proof_key, now)
    }

    /// Check a `navigator.credentials.get` answer in `v` (`{challenge, id, authenticatorData,
    /// clientDataJSON, signature}`) against the enrolled key: the challenge sealed here for
    /// `purpose`, this origin and RP ID, user verification REQUIRED. Answers nothing and writes
    /// nothing: the caller marks the challenge answered once it acts on it.
    fn verify_assertion(
        &self,
        site: &Site,
        v: &Value,
        purpose: Purpose,
        now: u64,
    ) -> Result<Verified, String> {
        let text = |name: &str| {
            v.get(name)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("`{name}` is missing"))
        };
        let challenge = text("challenge")?;
        let expires = self.check_challenge(&challenge, purpose, now)?;
        let id = text("id")?;
        let enrolled = read_passkeys(&self.layout)?
            .remove(&id)
            .ok_or("this passkey is not enrolled on this server")?;
        refuse_other_rp(&enrolled, site)?;
        let credential = RegisteredCredential::from_spki_der(
            b64(&id, "id")?,
            &b64(&enrolled.public_key, "public_key")?,
            enrolled.sign_count,
        )
        .map_err(|e| e.to_string())?;
        let (auth, client, signature) = (
            b64(&text("authenticatorData")?, "authenticatorData")?,
            b64(&text("clientDataJSON")?, "clientDataJSON")?,
            b64(&text("signature")?, "signature")?,
        );
        let count = ikigai_passkey::verify(
            &credential,
            &Assertion {
                credential_id: &credential.id,
                authenticator_data: &auth,
                client_data_json: &client,
                signature: &signature,
            },
            &Policy {
                rp_id: &site.rp_id,
                origin: &site.origin,
                challenge_b64url: &challenge,
                require_user_verified: true,
            },
        )
        // One refusal on the wire; the precise reason is in the error the caller logs.
        .map_err(|e| format!("the passkey assertion was refused ({e})"))?;
        Ok(Verified {
            enrolled,
            count,
            challenge,
            expires,
        })
    }

    /// Open a session for `enrolled`, as its grants resolve now: the token (the only copy) and
    /// the identity. `op` is the passkey resource operation that opens it (`login`, `add-grant`,
    /// `reassert`), named in the log line for any session it ends to stay within
    /// `gonk.http.sessions.per_person` ([`DEFAULT_SESSIONS_PER_PERSON`]) or to make room in a
    /// full server ([`FULL_IDLE_SECONDS`]).
    fn open_session(
        &self,
        enrolled: Enrolled,
        op: &'static str,
        proof_key: Option<String>,
        now: u64,
    ) -> Result<(String, Identity), String> {
        self.open_session_in(enrolled, op, proof_key, now, Room::New)
    }

    /// [`Passkeys::open_session`], saying where its room comes from ([`Room`]).
    fn open_session_in(
        &self,
        enrolled: Enrolled,
        op: &'static str,
        proof_key: Option<String>,
        now: u64,
        room: Room,
    ) -> Result<(String, Identity), String> {
        let scopes = scopes_of_all(&self.layout, &enrolled.grants)?;
        let token = random_b64_from(&self.random, 32)?;
        let expires = now + self.lifetime(&scopes);
        let write_expires = expires.min(now + self.write_seconds());
        // Whom each session's passkey names now (ledger #5357). A passkey no longer enrolled, or
        // a `clients.json` that cannot be read, counts as a person of its own: its sessions are
        // then only ever counted with themselves, never with someone else's.
        let people: BTreeMap<String, String> = read_passkeys(&self.layout)
            .map(|enrolled| {
                enrolled
                    .into_values()
                    .map(|e| (e.credential_id, e.person))
                    .collect()
            })
            .unwrap_or_default();
        let person_of = |credential_id: &str| -> String {
            people
                .get(credential_id)
                .cloned()
                .unwrap_or_else(|| passkey_iri(credential_id))
        };
        let person = people
            .get(&enrolled.credential_id)
            .cloned()
            .unwrap_or_else(|| enrolled.person.clone());
        let mut state = self.state.lock().map_err(|_| "passkey state poisoned")?;
        // ★ Before the new session exists: a revocation already in the log ends the OLD
        // sessions of this credential, never the one this sign-in opens.
        self.read_log(&mut state);
        let idle = self.idle_seconds;
        // Expired sessions always go, whatever this action then finds: they are over already.
        let before = state.sessions.len();
        state.sessions.retain(|_, s| s.over(now, idle).is_none());
        state.dirty |= state.sessions.len() != before;
        // ★ Ledger #5357, second round: every session this action would end is worked out
        // FIRST, and only an action that then has room ends any. A refused action ends no
        // unexpired session, so a server holding more than `gonk.http.sessions.max` (an
        // operator lowered it) refuses without signing anybody out.
        let replaced = match &room {
            Room::Replaces(key) if !state.sessions.contains_key(key) => {
                self.save(&mut state);
                return Err("that session ended while the passkey was answering".to_string());
            }
            Room::Replaces(key) => Some(key.clone()),
            Room::New | Room::Reserved => None,
        };
        // ★ This PERSON's own least recently used sessions (oldest `last_seen`, then oldest
        // sign-in), over every passkey that names them, make room for this one
        // ([`DEFAULT_SESSIONS_PER_PERSON`]); every other person's are untouched. A table an
        // older release wrote with more than the bound shrinks here, at this person's next
        // sign-in. The signing passkey's own sessions always count, so with `clients.json`
        // unreadable the bound still holds over that passkey (its other passkeys' sessions
        // are then counted with nobody, until the file reads again).
        let mut own: Vec<(u64, u64, String)> = state
            .sessions
            .iter()
            .filter(|(key, _)| Some(*key) != replaced.as_ref())
            .filter(|(_, s)| {
                s.credential_id == enrolled.credential_id || person_of(&s.credential_id) == person
            })
            .map(|(key, s)| (s.last_seen, s.issued, key.clone()))
            .collect();
        own.sort_unstable();
        let surplus = (own.len() + 1).saturating_sub(self.sessions_per_person);
        let own_ending: Vec<String> = own.into_iter().take(surplus).map(|o| o.2).collect();
        // ★ A NEW session into a full server makes room from sessions nobody has used for
        // [`FULL_IDLE_SECONDS`], least recently used first, and only as many as it needs. A
        // session used more recently is never ended for someone else. An action that replaces
        // the person's own session (reopening writes, adding a grant) adds nothing to the table,
        // so it always has room.
        let mut full_ending: Vec<String> = Vec::new();
        if matches!(room, Room::New) {
            let after = state.sessions.len() - own_ending.len() + 1;
            let need = after.saturating_sub(self.max_sessions);
            if need > 0 {
                let mut stale: Vec<(u64, u64, &String)> = state
                    .sessions
                    .iter()
                    .filter(|(key, _)| !own_ending.contains(key))
                    .filter(|(_, s)| s.last_seen.saturating_add(FULL_IDLE_SECONDS) <= now)
                    .map(|(key, s)| (s.last_seen, s.issued, key))
                    .collect();
                if stale.len() < need {
                    let refusal = self.full_refusal(&state, &own_ending, need, now);
                    self.save(&mut state);
                    return Err(refusal);
                }
                stale.sort_unstable();
                full_ending = stale.into_iter().take(need).map(|s| s.2.clone()).collect();
            }
        }
        if let Some(key) = &replaced {
            state.sessions.remove(key);
            state.dirty = true;
        }
        let mut ended: Vec<(String, &'static str)> = Vec::new();
        for (keys, why) in [(own_ending, "session-bound"), (full_ending, "server-full")] {
            for key in keys {
                if let Some(s) = state.sessions.remove(&key) {
                    ended.push((s.credential_id, why));
                    state.dirty = true;
                }
            }
        }
        let signed_out = ended.iter().filter(|e| e.1 == "session-bound").count();
        state.sessions.insert(
            sha256_hex(token.as_bytes()),
            Session {
                credential_id: enrolled.credential_id.clone(),
                grants: enrolled.grants.clone(),
                issued: now,
                expires,
                last_seen: now,
                stored_seen: now,
                proof_key,
            },
        );
        state.dirty = true;
        self.save(&mut state);
        drop(state);
        self.log_ended(op, &ended);
        Ok((
            token,
            Identity {
                enrolled,
                scopes,
                expires,
                write_expires,
                restore: Vec::new(),
                signed_out,
            },
        ))
    }

    /// Whether an action that replaces the sessions of `credentials` (one person's passkeys)
    /// has room (ledger #5357): always when it replaces at least one, since it then adds
    /// nothing; else only when the table, past its expired sessions, has a free place. Ends
    /// nothing either way.
    fn room_replacing(&self, credentials: &[String], now: u64) -> Result<(), String> {
        let state = self.state.lock().map_err(|_| "passkey state poisoned")?;
        let idle = self.idle_seconds;
        let live: Vec<(&String, &Session)> = state
            .sessions
            .iter()
            .filter(|(_, s)| s.over(now, idle).is_none())
            .collect();
        if live
            .iter()
            .any(|(_, s)| credentials.contains(&s.credential_id))
            || live.len() < self.max_sessions
        {
            return Ok(());
        }
        let expired: Vec<String> = state
            .sessions
            .iter()
            .filter(|(_, s)| s.over(now, idle).is_some())
            .map(|(key, _)| key.clone())
            .collect();
        Err(self.full_refusal(&state, &expired, live.len() + 1 - self.max_sessions, now))
    }

    /// The refusal of a sign-in into a full server (ledger #5357): what is full, and when
    /// enough sessions can have gone for this one to fit. `need` sessions must go besides
    /// `going` (this person's own, which would end anyway); each other session can go when it
    /// has been unused for [`FULL_IDLE_SECONDS`] (or the idle bound, if shorter) or when it
    /// ends, whichever is sooner, so the time is the `need`-th earliest of those. Above the
    /// bound one session going is not enough, and the time says so.
    fn full_refusal(&self, state: &State, going: &[String], need: usize, now: u64) -> String {
        let idle = self.idle_seconds.min(FULL_IDLE_SECONDS);
        let mut free: Vec<u64> = state
            .sessions
            .iter()
            .filter(|(key, _)| !going.contains(key))
            .map(|(_, s)| s.expires.min(s.last_seen.saturating_add(idle)))
            .collect();
        free.sort_unstable();
        let at = free.get(need.max(1) - 1).copied().unwrap_or(now);
        let minutes = at.saturating_sub(now).div_ceil(60).max(1);
        format!(
            "this server is full: it already holds its most signed-in sessions ({}, \
             `gonk.http.sessions.max`), and too few of them have gone {} minutes unused to make \
             room. Try again in {minutes} minute{}",
            self.max_sessions,
            FULL_IDLE_SECONDS / 60,
            if minutes == 1 { "" } else { "s" },
        )
    }

    /// One `gonk:Logout` line for each passkey whose sessions `op` ended, each with its `why`:
    /// `session-bound` to stay within `gonk.http.sessions.per_person`, `server-full` to make
    /// room in a full server; none when it ended none.
    fn log_ended(&self, op: &'static str, ended: &[(String, &'static str)]) {
        let mut counts: BTreeMap<(&str, &'static str), usize> = BTreeMap::new();
        for (credential, why) in ended {
            *counts.entry((credential.as_str(), *why)).or_default() += 1;
        }
        for ((credential, why), sessions) in counts {
            self.audit(
                LOGOUT_CLASS,
                AuditLine {
                    op,
                    door: "http",
                    outcome: "ok",
                    credential: Some(credential),
                    authenticated: true,
                    sessions,
                    why: Some(why),
                },
            );
        }
    }

    /// What redeeming `invite` while signed in with the session `token` would add, spending
    /// nothing: the grant, and the credential id of the passkey that session signs in with
    /// (so the page can ask the authenticator for that passkey only). The grant would be added
    /// to that passkey's PERSON. Refused, before any ceremony, when `token` is no live session,
    /// the invite is not valid, or the person already holds the grant.
    pub fn add_grant_preview(
        &self,
        token: &str,
        invite: &str,
        now: u64,
    ) -> Result<(String, String), String> {
        self.add_grant_preview_as(SignedIn::Token(token), invite, now)
    }

    /// [`Passkeys::add_grant_preview`] for whoever [`SignedIn`] names.
    pub fn add_grant_preview_as(
        &self,
        signed_in: SignedIn<'_>,
        invite: &str,
        now: u64,
    ) -> Result<(String, String), String> {
        let who = self.signed_in(signed_in, now).ok_or(
            "you are not signed in — sign in first, or create a new passkey with the invite",
        )?;
        let invite = live_invite(&self.layout, invite, now)?;
        refuse_person_invite(&invite)?;
        let grant = invite.grant;
        refuse_held(&who.enrolled, &grant)?;
        Ok((grant, who.enrolled.credential_id))
    }

    /// Redeem an invite while signed in by ADDING its grant to the signed-in PERSON (ledger
    /// [#3388](http://localhost:1062/l/default/item/3388), #4305), instead of enrolling a new
    /// passkey. The body: `{session, invite, challenge, id, authenticatorData, clientDataJSON,
    /// signature}`, the last five a FRESH `navigator.credentials.get` answer to an
    /// [`Purpose::AddGrant`] challenge. Returns a new session token (the only copy), the
    /// identity as it is now, and the grant added.
    ///
    /// ★ **A session alone is not enough.** The assertion must be signed, with user
    /// verification, by a passkey of the same PERSON as the one `session` signs in with (that
    /// passkey or another of the person's devices), so a stolen cookie plus an invite link
    /// cannot raise its own access: it would need one of the person's authenticators and their
    /// biometric or PIN too. A passkey of another person is refused.
    ///
    /// ★ **The person widens, and only the person.** The grant is appended to the PERSON's
    /// list in `clients.json`, so every passkey of that person holds it; no grant in
    /// `grants.json` is edited, so every other person keeps exactly what they had, including
    /// one enrolled under a grant this person also holds.
    ///
    /// ★ **The sessions are ended and re-established**, not refreshed: every session of every
    /// passkey of the person (in this browser and any other device) is DELETED, and one new
    /// session is opened from the fresh assertion, for the passkey that answered, so the only
    /// session carrying the wider grant is the one whose holder just proved a passkey of the
    /// person. Its lifetime is decided anew by the wider scopes. They are deleted BEFORE the
    /// wider grant is written (ledger #3413), so none reads it in the meantime; a widening
    /// refused after that point leaves the person signed out everywhere.
    ///
    /// Every widening appends a [`GRANT_ADDED`] line to [`audit_log`] naming the passkey that
    /// answered, the person, the grant and the invite (by its hash), under the clients lock with
    /// the change: if the line cannot be written the change is undone and refused, so no
    /// widening is unrecorded.
    pub fn add_grant(&self, body: &[u8], now: u64) -> Result<(String, Identity, String), String> {
        self.add_grant_as(body, SignedIn::Principal(None), now)
    }

    /// [`Passkeys::add_grant`], where a body with no `session` is signed in as `door` says
    /// (the HTTP door's request: its session key and principal, from the HttpOnly cookie the
    /// page cannot read).
    pub fn add_grant_as(
        &self,
        body: &[u8],
        door: SignedIn<'_>,
        now: u64,
    ) -> Result<(String, Identity, String), String> {
        self.add_grant_at(&self.local.clone(), body, door, now)
    }

    /// [`Passkeys::add_grant_as`] at `site`, the listener the assertion ran at.
    pub fn add_grant_at(
        &self,
        site: &Site,
        body: &[u8],
        door: SignedIn<'_>,
        now: u64,
    ) -> Result<(String, Identity, String), String> {
        let answer = self.widen(site, body, door, now);
        let claimed = serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string));
        self.audit(
            LOGIN_CLASS,
            AuditLine {
                op: "add-grant",
                door: "http",
                outcome: if answer.is_ok() { "ok" } else { "denied" },
                credential: claimed.as_deref(),
                authenticated: answer.is_ok(),
                sessions: usize::from(answer.is_ok()),
                why: None,
            },
        );
        answer
    }

    fn widen(
        &self,
        site: &Site,
        body: &[u8],
        door: SignedIn<'_>,
        now: u64,
    ) -> Result<(String, Identity, String), String> {
        let v: Value = serde_json::from_slice(body).map_err(|e| format!("not JSON: {e}"))?;
        let text = |name: &str| {
            v.get(name)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("`{name}` is missing"))
        };
        let token = text("session").ok();
        let invite = text("invite")?;
        let signed_in = match token.as_deref() {
            Some(token) => SignedIn::Token(token.trim()),
            None => door,
        };
        let who = self.signed_in(signed_in, now).ok_or(
            "you are not signed in — sign in first, or create a new passkey with the invite",
        )?;
        let verified = self.verify_assertion(site, &v, Purpose::AddGrant, now)?;
        // ★ The same PERSON (ledger #4305): a grant is added to the person, so any of its
        // passkeys may answer for it, whichever of them the session was opened with.
        if verified.enrolled.person != who.enrolled.person {
            return Err(format!(
                "the passkey that answered is not a passkey of the person you are signed in as \
                 (`{}`); the invite is still good",
                shown(&who.enrolled.label)
            ));
        }
        let lock = self.layout.lock_clients()?;
        let mut current = read_passkeys(&self.layout)?
            .remove(&verified.enrolled.credential_id)
            .filter(|now| now.public_key == verified.enrolled.public_key)
            .ok_or("this passkey is not enrolled on this server")?;
        // Everything that could refuse comes before the invite is spent: a grant already held
        // or one that does not resolve must not burn a single-use code.
        let live = live_invite(&self.layout, &invite, now)?;
        refuse_person_invite(&live)?;
        let grant = live.grant;
        refuse_held(&current, &grant)?;
        scopes_of(&self.layout, &grant)?;
        let proof_key = proof_key_of(&v)?;
        // ★ Room is checked before the invite is spent or the grant written (ledger #5357):
        // the session this opens replaces the person's own, ended below.
        let mut credentials = self.credentials_of(&current.person);
        if !credentials.contains(&current.credential_id) {
            credentials.push(current.credential_id.clone());
        }
        self.room_replacing(&credentials, now)?;
        // Answered before the invite is spent, so a replayed answer cannot burn it; only the
        // signed-in passkey's own verified answer gets here ([`MAX_PENDING`]).
        self.answer_challenge(&verified.challenge, verified.expires, now)?;
        let redeemed = redeem(&self.layout, &invite, now)?;
        // ★ Every old session ends BEFORE the wider grant is written: a request re-reads
        // `clients.json` and then finds its session gone, so no session but the fresh one below
        // ever reads the wider grant, even while the line is written or the change undone
        // (ledger #3413).
        // ★ And every session of every OTHER passkey of this person (ledger #4305): the grant
        // is the person's, so each of them would read it.
        for credential in &credentials {
            let ended = {
                let mut state = self.state.lock().map_err(|_| "passkey state poisoned")?;
                let ended = state.end_sessions(credential);
                self.save(&mut state);
                ended
            };
            self.audit(
                LOGOUT_CLASS,
                AuditLine {
                    op: "session",
                    door: "http",
                    outcome: "ok",
                    credential: Some(credential),
                    authenticated: true,
                    sessions: ended,
                    why: Some("widened"),
                },
            );
        }
        let before = current.clone();
        current.grants.push(redeemed.clone());
        current.sign_count = current.sign_count.max(verified.count);
        write_passkey(&self.layout, &lock, &current)?;
        let now_ms = now.saturating_mul(1000);
        let extra = format!(
            " added={} invite=sha256:{}",
            encoded(&redeemed),
            sha256_hex(invite.as_bytes())
        );
        if let Err(e) = record_with(&self.layout, GRANT_ADDED, &current, now_ms, &extra) {
            // ★ No widening goes unrecorded: undone, under the same lock. The invite is spent.
            write_passkey(&self.layout, &lock, &before)?;
            return Err(format!(
                "grant `{redeemed}` was NOT added: its line could not be written to {}: {e}. \
                 The invite was spent; ask for a new one, and sign in again",
                audit_log(&self.layout).display()
            ));
        }
        drop(lock);
        let (token, identity) =
            self.open_session_in(current, "add-grant", proof_key, now, Room::Reserved)?;
        Ok((token, identity, redeemed))
    }

    /// The session a re-assertion replaces, as its key in [`State::sessions`] (the SHA-256 of
    /// its token): the token's when `token` is given; else, for the HTTP door (whose page cannot
    /// read its HttpOnly cookie), `session_id` — the non-secret [`session_id`] the sign-in
    /// answered — which must be a session of a passkey the door's principal stands for; with
    /// neither, the request's own session ([`SignedIn::Session`], ledger #4363), or for a
    /// caller with a principal only, that principal's only live session. Never a guess
    /// between two.
    fn reassert_target(
        &self,
        token: Option<&str>,
        session_id: Option<&str>,
        door: SignedIn<'_>,
    ) -> Result<String, String> {
        let not_signed_in = || "you are not signed in — sign in first".to_string();
        if let Some(token) = token {
            return Ok(sha256_hex(token.trim().as_bytes()));
        }
        if let SignedIn::Token(token) = door {
            return Ok(sha256_hex(token.trim().as_bytes()));
        }
        let credentials = door
            .principal()
            .map(|p| self.credentials_of(p))
            .filter(|c| !c.is_empty())
            .ok_or_else(not_signed_in)?;
        let mut state = self.state.lock().map_err(|_| "passkey state poisoned")?;
        self.read_log(&mut state);
        let mine: Vec<&String> = state
            .sessions
            .iter()
            .filter(|(_, s)| credentials.contains(&s.credential_id))
            .map(|(key, _)| key)
            .collect();
        match (session_id, door) {
            (Some(id), _) => mine
                .into_iter()
                .find(|key| key.as_str() == id.trim())
                .cloned()
                .ok_or_else(|| "that session is not one of your live sessions".into()),
            // ★ The request's own session, whatever other device of the person is signed in.
            (None, SignedIn::Session { key, .. }) => mine
                .into_iter()
                .find(|mine| mine.as_str() == key)
                .cloned()
                .ok_or_else(not_signed_in),
            (None, _) => match mine.as_slice() {
                [only] => Ok((*only).clone()),
                [] => Err(not_signed_in()),
                _ => Err(
                    "you have more than one session; name this one by its `sessionId`, or \
                     sign in again"
                        .to_string(),
                ),
            },
        }
    }

    /// The live session the re-assertion would replace and the credential id of its passkey,
    /// so the page can ask the authenticator for that passkey only (`allowCredentials`), and a
    /// fresh [`Purpose::Reassert`] challenge. Spends nothing.
    pub fn reassert_options(
        &self,
        token: Option<&str>,
        session_id: Option<&str>,
        door: SignedIn<'_>,
        now: u64,
    ) -> Result<(String, String), String> {
        let key = self.reassert_target(token, session_id, door)?;
        let who = self
            .identity_at(key, now)
            .ok_or("you are not signed in — sign in first")?;
        let challenge = self.challenge(Purpose::Reassert, now)?;
        Ok((who.enrolled.credential_id, challenge))
    }

    /// Reopen write with a fresh assertion by the SAME passkey (ledger #3816), once a session's
    /// write has lapsed (#3815). The body: `{session?, sessionId?, challenge, id,
    /// authenticatorData, clientDataJSON, signature}`, the last five a fresh
    /// `navigator.credentials.get` answer to a [`Purpose::Reassert`] challenge. It replaces the
    /// session `session` (a token) names; else the one `sessionId` ([`session_id`]) names, of
    /// a passkey the door's principal stands for; else the request's own session (`door`,
    /// [`SignedIn::Session`]). Returns the new token (the only copy) and the identity.
    ///
    /// ★ **The same passkey, verified as a sign-in is.** The assertion must be by the
    /// passkey the session signs in as, with user verification, and its signature counter is
    /// checked and stored as a sign-in's is: a free choice of passkey would let a re-assertion
    /// change whom later writes are attributed to.
    ///
    /// ★ **Only that session is replaced.** It is ended and a new one opened with fresh
    /// bounds; the passkey's other sessions (another device's) are untouched, unlike a
    /// sign-out or [`Passkeys::add_grant`].
    ///
    /// Writes one `gonk:Login` line with `op=reassert` either way.
    pub fn reassert(
        &self,
        body: &[u8],
        door: SignedIn<'_>,
        now: u64,
    ) -> Result<(String, Identity), String> {
        self.reassert_at(&self.local.clone(), body, door, now)
    }

    /// [`Passkeys::reassert`] at `site`, the listener the assertion ran at.
    pub fn reassert_at(
        &self,
        site: &Site,
        body: &[u8],
        door: SignedIn<'_>,
        now: u64,
    ) -> Result<(String, Identity), String> {
        let answer = self.reassert_session(site, body, door, now);
        let claimed = serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_string));
        self.audit(
            LOGIN_CLASS,
            AuditLine {
                op: "reassert",
                door: "http",
                outcome: if answer.is_ok() { "ok" } else { "denied" },
                credential: claimed.as_deref(),
                authenticated: answer.is_ok(),
                sessions: usize::from(answer.is_ok()),
                why: None,
            },
        );
        answer
    }

    fn reassert_session(
        &self,
        site: &Site,
        body: &[u8],
        door: SignedIn<'_>,
        now: u64,
    ) -> Result<(String, Identity), String> {
        let v: Value = serde_json::from_slice(body).map_err(|e| format!("not JSON: {e}"))?;
        let field = |name: &str| v.get(name).and_then(Value::as_str);
        let proof_key = proof_key_of(&v)?;
        let key = self.reassert_target(field("session"), field("sessionId"), door)?;
        let who = self
            .identity_at(key.clone(), now)
            .ok_or("you are not signed in — sign in first")?;
        let verified = self.verify_assertion(site, &v, Purpose::Reassert, now)?;
        if verified.enrolled.credential_id != who.enrolled.credential_id {
            return Err(format!(
                "the passkey that answered is not the one you are signed in with (`{}`)",
                shown(&who.enrolled.label)
            ));
        }
        // Answered only now that the session's own passkey signed it ([`MAX_PENDING`]).
        self.answer_challenge(&verified.challenge, verified.expires, now)?;
        // As [`Passkeys::sign_in`]: the entry is re-read under the lock, so a revocation or a
        // grant change meanwhile stands, and the counter is stored.
        let lock = self.layout.lock_clients()?;
        let mut enrolled = read_passkeys(&self.layout)?
            .remove(&verified.enrolled.credential_id)
            .filter(|now| now.public_key == verified.enrolled.public_key)
            .ok_or("this passkey is not enrolled on this server")?;
        if verified.count > enrolled.sign_count {
            enrolled.sign_count = verified.count;
            write_passkey(&self.layout, &lock, &enrolled)?;
        }
        drop(lock);
        // ★ The one session it replaces, and no other of this passkey: ended in the same step
        // that opens the new one, so the action needs no room and a refusal ends nothing.
        let credential = enrolled.credential_id.clone();
        let opened =
            self.open_session_in(enrolled, "reassert", proof_key, now, Room::Replaces(key))?;
        self.audit(
            LOGOUT_CLASS,
            AuditLine {
                op: "session",
                door: "http",
                outcome: "ok",
                credential: Some(&credential),
                authenticated: true,
                sessions: 1,
                why: Some("reasserted"),
            },
        );
        Ok(opened)
    }

    /// End a session. Unknown tokens are not an error: signing out twice is still signed out.
    /// Writes one `gonk:Logout` line, `sessions=0` for a token that named none.
    pub fn logout(&self, token: &str) {
        let ended = self.state.lock().ok().and_then(|mut state| {
            let ended = state.sessions.remove(&sha256_hex(token.as_bytes()));
            state.dirty |= ended.is_some();
            self.save(&mut state);
            ended
        });
        self.audit(
            LOGOUT_CLASS,
            AuditLine {
                op: "logout",
                door: "http",
                outcome: "ok",
                credential: ended.as_ref().map(|s| s.credential_id.as_str()),
                authenticated: true,
                sessions: usize::from(ended.is_some()),
                why: Some("logout"),
            },
        );
    }

    /// End every session of the passkey whose session is stored under `key` (the SHA-256 of
    /// its token, [`session_id`]), and of every other passkey of the same person when
    /// `gonk/clients.json` names them — the sign-out the HTTP door asks for when the cookie
    /// resolves to nobody (ledger #5426). `op` names the step in the `gonk:Logout` lines, one
    /// per passkey.
    ///
    /// `Ok(None)` when `key` names no session (it ended already, or never was): signing out
    /// twice is still signed out, and nothing is written. With `clients.json` unreadable the
    /// person's other passkeys cannot be listed, so only this passkey's sessions end and the
    /// answer says so ([`SessionSignOut::others_unchecked`]). `Err` only when the session table
    /// cannot be reached at all, and then nothing ended. A full disk is not one: the sessions
    /// end in memory, `save` says so on stderr, and [`Passkeys::sessions_unsaved`] says so to
    /// the caller (ledger #5514).
    pub fn logout_session(
        &self,
        key: &str,
        op: &'static str,
    ) -> Result<Option<SessionSignOut>, String> {
        let credential = {
            let mut state = self
                .state
                .lock()
                .map_err(|_| "the session table is poisoned".to_string())?;
            self.read_log(&mut state);
            match state.sessions.get(key) {
                Some(session) => session.credential_id.clone(),
                None => return Ok(None),
            }
        };
        let (credentials, others_unchecked) = match self.layout.current_passkeys() {
            Ok(enrolled) => match enrolled.get(&credential) {
                Some(this) => (
                    enrolled
                        .values()
                        .filter(|e| e.person == this.person)
                        .map(|e| e.credential_id.clone())
                        .collect(),
                    false,
                ),
                None => (vec![credential], false),
            },
            Err(_) => (vec![credential], true),
        };
        let ended: Vec<usize> = {
            let mut state = self
                .state
                .lock()
                .map_err(|_| "the session table is poisoned".to_string())?;
            let ended = credentials.iter().map(|c| state.end_sessions(c)).collect();
            self.save(&mut state);
            ended
        };
        for (credential, &sessions) in credentials.iter().zip(&ended) {
            self.audit(
                LOGOUT_CLASS,
                AuditLine {
                    op,
                    door: "http",
                    outcome: "ok",
                    credential: Some(credential),
                    authenticated: true,
                    sessions,
                    why: Some(op),
                },
            );
        }
        Ok(Some(SessionSignOut {
            sessions: ended.iter().sum(),
            others_unchecked,
        }))
    }

    /// End EVERY session of the passkey `token` signs in as, this one included — "sign out
    /// everywhere" (ledger #1824). Returns how many ended; `None` when `token` is no live
    /// session, which ends nothing (a stranger's token names nobody to sign out).
    pub fn logout_all(&self, token: &str, now: u64) -> Option<usize> {
        let who = self.identity(token, now)?;
        let credential = who.enrolled.credential_id;
        let ended = {
            let mut state = self.state.lock().ok()?;
            let ended = state.end_sessions(&credential);
            self.save(&mut state);
            ended
        };
        self.audit(
            LOGOUT_CLASS,
            AuditLine {
                op: "logout-all",
                door: "http",
                outcome: "ok",
                credential: Some(&credential),
                authenticated: true,
                sessions: ended,
                why: Some("logout-all"),
            },
        );
        Some(ended)
    }

    /// The identity [`SignedIn`] names, re-resolved now. Only the one session it names has
    /// its idle clock restarted.
    pub fn signed_in(&self, who: SignedIn<'_>, now: u64) -> Option<Identity> {
        match who {
            SignedIn::Token(token) => self.identity(token, now),
            // ★ A principal alone names no session ([`SignedIn::Principal`]).
            SignedIn::Principal(_) => None,
            SignedIn::Session { key, principal } => {
                let credentials = principal.map(|p| self.credentials_of(p));
                let credential = self.session_credential(key)?;
                // The door stamped the principal from the same cookie, so they agree; if they
                // ever did not, the request names nobody rather than a session it is not.
                if credentials.is_some_and(|c| !c.contains(&credential)) {
                    return None;
                }
                self.identity_at(key.to_string(), now)
            }
        }
    }

    /// The credential id of the live session stored under `key`, without touching it.
    fn session_credential(&self, key: &str) -> Option<String> {
        let mut state = self.state.lock().ok()?;
        self.read_log(&mut state);
        state.sessions.get(key).map(|s| s.credential_id.clone())
    }

    /// The credential ids a door's principal stands for (ledger #4305): the one passkey a
    /// [`passkey_iri`] names (a session restored from before people), or every enrolled
    /// passkey of the person a [`person_iri`] names, as the door now stamps. Empty for any
    /// other principal, or a person no passkey names any more.
    pub fn credentials_of(&self, principal: &str) -> Vec<String> {
        if let Some(credential) = passkey_credential(principal) {
            return vec![credential.to_string()];
        }
        if person_id(principal).is_none() {
            return Vec::new();
        }
        self.layout
            .current_passkeys()
            .map(|enrolled| {
                enrolled
                    .values()
                    .filter(|e| e.person == principal)
                    .map(|e| e.credential_id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The identity behind a session token, re-resolved NOW: a session whose passkey was
    /// removed from `clients.json`, or whose grant no longer resolves, is no identity.
    ///
    /// ★ A session past either bound, or whose credential is not enrolled, is DELETED here,
    /// not just refused, and so is every other session of a credential that is not enrolled:
    /// nothing done to the files afterwards can bring one back. (A grant that no longer
    /// resolves only refuses: a grant is authority, re-read on every request, and a session
    /// holds authentication only.) A live session's idle clock restarts.
    pub fn identity(&self, token: &str, now: u64) -> Option<Identity> {
        self.identity_at(sha256_hex(token.as_bytes()), now)
    }

    /// Delete every session past its idle bound or its end at `now`, with nobody presenting
    /// it: what [`start_session_sweep`]'s timer runs every [`SESSION_SWEEP_SECONDS`] (ledger
    /// #4569). The session lock is held only to find and remove them, and
    /// `gonk/sessions.json` is rewritten only when one was removed. Each removed session
    /// writes the [`LOGOUT_CLASS`] line a session that ends when it is presented writes
    /// (`op` `session`, `why` `idle` or `expired`). Returns how many were removed; a table
    /// with none ended, or no session at all, is left alone. `Err` only when the session
    /// table cannot be locked.
    pub fn sweep_ended(&self, now: u64) -> Result<usize, String> {
        let ended: Vec<(String, &'static str)> = {
            let mut state = self
                .state
                .lock()
                .map_err(|_| "passkey state poisoned".to_string())?;
            if state.sessions.is_empty() {
                return Ok(0);
            }
            let idle = self.idle_seconds;
            let over: Vec<(String, &'static str)> = state
                .sessions
                .iter()
                .filter_map(|(key, s)| s.over(now, idle).map(|why| (key.clone(), why)))
                .collect();
            if over.is_empty() {
                return Ok(0);
            }
            let ended = over
                .into_iter()
                .filter_map(|(key, why)| {
                    state.sessions.remove(&key).map(|s| (s.credential_id, why))
                })
                .collect();
            state.dirty = true;
            // A write that fails is said once on stderr by `save`, and tried again at the
            // next change: the sessions are gone from memory either way.
            self.save(&mut state);
            ended
        };
        for (credential, why) in &ended {
            self.audit(
                LOGOUT_CLASS,
                AuditLine {
                    op: "session",
                    door: "http",
                    outcome: "ok",
                    credential: Some(credential),
                    authenticated: true,
                    sessions: 1,
                    why: Some(why),
                },
            );
        }
        Ok(ended.len())
    }

    /// End EVERY session of the passkey `credential_id` — what signing out does now that the
    /// page cannot read its own token (the cookie is HttpOnly), so it cannot name the one
    /// session to end. Returns how many ended; writes one `gonk:Logout` line.
    pub fn logout_credential(&self, credential_id: &str, op: &'static str) -> usize {
        let ended = self
            .state
            .lock()
            .map(|mut state| {
                let ended = state.end_sessions(credential_id);
                self.save(&mut state);
                ended
            })
            .unwrap_or(0);
        self.audit(
            LOGOUT_CLASS,
            AuditLine {
                op,
                door: "http",
                outcome: "ok",
                credential: Some(credential_id),
                authenticated: true,
                sessions: ended,
                why: Some(op),
            },
        );
        ended
    }

    /// A fresh nonce for one signed write (ledger #4543): sealed here like a challenge, good
    /// for [`CHALLENGE_SECONDS`], spent by the first write it proves.
    pub fn proof_nonce(&self, now: u64) -> Result<String, String> {
        self.challenge(Purpose::Proof, now)
    }

    /// Whether `proof` (the [`PROOF_HEADER`] value) proves that the browser holding the session
    /// `token` made THIS request, `method` to `target`, at `now`: signed by the key the session
    /// bound at its sign-in, over a timestamp within [`PROOF_SKEW_SECONDS`] and a nonce issued
    /// here, not yet spent. A proof that verifies spends its nonce, so a replay is refused.
    /// `false` for a session with no key (an older gonk's), no proof, or any other key's.
    pub fn proven(
        &self,
        token: &str,
        method: &str,
        target: &str,
        proof: Option<&str>,
        now: u64,
    ) -> bool {
        let Some(proof) = proof else {
            return false;
        };
        let mut parts = proof.trim().splitn(3, '.');
        let (Some(timestamp), Some(nonce), Some(signature)) =
            (parts.next(), parts.next(), parts.next())
        else {
            return false;
        };
        let Ok(timestamp) = timestamp.parse::<u64>() else {
            return false;
        };
        if timestamp.abs_diff(now) > PROOF_SKEW_SECONDS {
            return false;
        }
        let Some(key) = self.state.lock().ok().and_then(|state| {
            state
                .sessions
                .get(&sha256_hex(token.as_bytes()))
                .and_then(|s| s.proof_key.clone())
        }) else {
            return false;
        };
        let Ok(expires) = self.check_challenge(nonce, Purpose::Proof, now) else {
            return false;
        };
        let message = proof_message(&method.to_ascii_uppercase(), target, timestamp, nonce);
        proof_verifies(&key, &message, signature)
            && self.answer_challenge(nonce, expires, now).is_ok()
    }

    /// Whether the session `token` names has bound a proof key (ledger #4543).
    pub fn bound(&self, token: &str) -> bool {
        self.state.lock().is_ok_and(|state| {
            state
                .sessions
                .get(&sha256_hex(token.as_bytes()))
                .is_some_and(|s| s.proof_key.is_some())
        })
    }

    fn identity_at(&self, key: String, now: u64) -> Option<Identity> {
        let (credential_id, issued, expires) = {
            let mut state = self.state.lock().ok()?;
            self.read_log(&mut state);
            let Some(session) = state.sessions.get(&key) else {
                self.save(&mut state);
                return None;
            };
            if let Some(why) = session.over(now, self.idle_seconds) {
                let ended = state.sessions.remove(&key);
                state.dirty = true;
                self.save(&mut state);
                drop(state);
                self.audit(
                    LOGOUT_CLASS,
                    AuditLine {
                        op: "session",
                        door: "http",
                        outcome: "ok",
                        credential: ended.as_ref().map(|s| s.credential_id.as_str()),
                        authenticated: true,
                        sessions: 1,
                        why: Some(why),
                    },
                );
                return None;
            }
            let found = (
                session.credential_id.clone(),
                session.issued,
                session.expires,
            );
            self.save(&mut state);
            found
        };
        let Some(enrolled) = self
            .layout
            .current_passkeys()
            .ok()?
            .get(&credential_id)
            .cloned()
        else {
            let ended = {
                let mut state = self.state.lock().ok()?;
                let ended = state.end_sessions(&credential_id);
                self.save(&mut state);
                ended
            };
            self.audit(
                LOGOUT_CLASS,
                AuditLine {
                    op: "session",
                    door: "http",
                    outcome: "ok",
                    credential: Some(&credential_id),
                    authenticated: true,
                    sessions: ended,
                    why: Some("unenrolled"),
                },
            );
            return None;
        };
        let scopes = scopes_of_all(&self.layout, &enrolled.grants).ok()?;
        // ★ The grant is re-read NOW, and so are both bounds: past the write bound only the
        // read scopes (ledger #3815) and a store budget (ledger #4810) are left, and a grant
        // with no read scope ends there.
        let expires = expires.min(issued.saturating_add(self.lifetime(&scopes)));
        let write_expires = expires.min(issued.saturating_add(self.write_seconds()));
        let (scopes, restore) = if write_expires <= now {
            split_past_write(&scopes)
        } else {
            (scopes, Vec::new())
        };
        {
            let mut state = self.state.lock().ok()?;
            if expires <= now {
                let ended = state.sessions.remove(&key);
                state.dirty |= ended.is_some();
                self.save(&mut state);
                drop(state);
                if ended.is_some() {
                    self.audit(
                        LOGOUT_CLASS,
                        AuditLine {
                            op: "session",
                            door: "http",
                            outcome: "ok",
                            credential: Some(&credential_id),
                            authenticated: true,
                            sessions: 1,
                            why: Some("expired"),
                        },
                    );
                }
                return None;
            }
            // Gone if it ended while this request was reading the files: no identity then.
            let session = state.sessions.get_mut(&key)?;
            session.last_seen = session.last_seen.max(now);
            if session.last_seen >= session.stored_seen.saturating_add(SEEN_WRITE_SECONDS) {
                state.dirty = true;
                self.save(&mut state);
            }
        }
        Some(Identity {
            enrolled,
            scopes,
            expires,
            write_expires,
            restore,
            signed_out: 0,
        })
    }

    fn check_client_data(
        &self,
        site: &Site,
        bytes: &[u8],
        kind: &str,
        challenge: &str,
    ) -> Result<(), String> {
        let v: Value =
            serde_json::from_slice(bytes).map_err(|_| "clientDataJSON is not JSON".to_string())?;
        let field = |name: &str| v.get(name).and_then(Value::as_str).unwrap_or_default();
        if field("type") != kind {
            return Err(format!("clientDataJSON is not a `{kind}` ceremony"));
        }
        if field("origin") != site.origin {
            return Err(format!(
                "the ceremony ran at `{}`, and this page accepts only `{}` — open the page \
                 through `localhost` (or the configured `gonk.http.public_origin`), not an IP \
                 address",
                field("origin"),
                site.origin
            ));
        }
        if field("challenge") != challenge {
            return Err("clientDataJSON answers a different challenge".to_string());
        }
        Ok(())
    }
}

/// A session's non-secret name: the SHA-256 of its token, the key [`Passkeys`] holds it under.
/// A page that cannot read its HttpOnly cookie keeps this to name its own session to
/// [`Passkeys::reassert`]; it signs in as nobody (the token is its preimage).
pub fn session_id(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

/// Refuse a scope list holding any token no identity may hold — [`quic::grant_refusal`],
/// the one decision, under its old name. Kept for callers of the library; nothing in this
/// crate needs a second spelling of the rule.
pub fn refuse_broad(grant: &str, scopes: &[String]) -> Result<(), String> {
    match quic::grant_refusal(grant, scopes) {
        None => Ok(()),
        Some(refusal) => Err(refusal),
    }
}

fn b64(text: &str, field: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_NO_PAD
        .decode(text.trim_end_matches('='))
        .map_err(|_| format!("`{field}` is not base64url"))
}

/// The HMAC a challenge is sealed with, over `body`, keyed by this server's `key`.
fn seal(key: &[u8; 32], body: &[u8]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(body);
    mac
}

/// A source of random bytes: it fills the buffer it is given. The operating system's
/// ([`os_random`]) everywhere but a snapshot test, which passes fixed bytes (ledger #5011).
#[doc(hidden)]
pub type Random = std::sync::Arc<dyn Fn(&mut [u8]) -> Result<(), String> + Send + Sync>;

/// The operating system's random source, failing with the sentence gonk has always given.
#[doc(hidden)]
pub fn os_random() -> Random {
    std::sync::Arc::new(|buf: &mut [u8]| {
        getrandom::fill(buf).map_err(|e| format!("the OS random source failed: {e}"))
    })
}

fn fill(random: &Random, buf: &mut [u8]) -> Result<(), String> {
    random(buf)
}

fn random_b64_from(random: &Random, bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    fill(random, &mut buf)?;
    Ok(URL_SAFE_NO_PAD.encode(&buf))
}

#[cfg(test)]
fn random_b64(bytes: usize) -> Result<String, String> {
    random_b64_from(&os_random(), bytes)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Seconds since the epoch, from the wall clock. The capability function has no kernel to
/// take an injected clock from; everything testable here takes `now` as an argument instead.
pub fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grants::{grants_for, Authority};

    /// An old `clients.json`: two passkeys, each with its own grants and no person.
    fn old_clients(layout: &Layout) -> String {
        let text = r#"{
  "passkeys": {
    "bGFwdG9w": { "grants": ["brian", "reviewer"], "label": "laptop", "public_key": "AAAA", "sign_count": 3 },
    "cGhvbmU": { "grant": "brian", "label": "phone", "public_key": "BBBB" }
  }
}
"#;
        std::fs::create_dir_all(layout.clients_json().parent().unwrap()).unwrap();
        std::fs::write(layout.clients_json(), text).unwrap();
        text.to_string()
    }

    /// ★ Ledger #4305: an old file migrates to one person per passkey, carrying its label and
    /// grants, at `rp_id = "localhost"`; the old file is kept beside it; a second run is a no-op.
    #[test]
    fn an_old_file_migrates_to_one_person_per_passkey_once() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::in_config_home(dir.path());
        let before = old_clients(&layout);
        let read_before = read_passkeys(&layout).unwrap();
        assert_eq!(migrate_people(&layout).unwrap(), 2);
        assert_eq!(
            std::fs::read_to_string(people_backup(&layout)).unwrap(),
            before
        );
        let doc = quic::read_object(&layout.clients_json()).unwrap();
        let people = parse_people(&doc).unwrap();
        assert_eq!(people.len(), 2, "nothing is merged");
        let passkeys = read_passkeys(&layout).unwrap();
        assert_eq!(
            passkeys, read_before,
            "the old form reads as the migrated one"
        );
        let laptop = &passkeys["bGFwdG9w"];
        let phone = &passkeys["cGhvbmU"];
        assert_ne!(laptop.person, phone.person);
        assert_eq!(laptop.rp_id, "localhost");
        assert_eq!(phone.rp_id, "localhost");
        assert_eq!(laptop.sign_count, 3);
        let mine = &people[person_id(&laptop.person).unwrap()];
        assert_eq!(mine.label, "laptop");
        assert_eq!(mine.grants, ["brian", "reviewer"]);
        assert_eq!(people[person_id(&phone.person).unwrap()].grants, ["brian"]);
        assert!(laptop.person.len() < 64, "short: {}", laptop.person);
        assert!(ikigai_core::Capability::scoped(Vec::<String>::new())
            .with_principal(&laptop.person)
            .is_ok());
        let migrated = std::fs::read_to_string(layout.clients_json()).unwrap();
        let doc = quic::read_object(&layout.clients_json()).unwrap();
        assert_eq!(
            doc["passkeys"]["bGFwdG9w"]["grants"],
            json!(["brian", "reviewer"]),
            "grants are the person's, mirrored for an older gonk (ledger #4368)"
        );
        assert!(
            doc["passkeys"]["bGFwdG9w"].get("grant").is_none(),
            "two: no `grant`"
        );
        assert_eq!(
            doc["passkeys"]["cGhvbmU"]["grant"], "brian",
            "one: `grant` too"
        );
        assert_eq!(
            migrate_people(&layout).unwrap(),
            0,
            "a second run changes nothing"
        );
        assert_eq!(
            std::fs::read_to_string(layout.clients_json()).unwrap(),
            migrated
        );
        assert_eq!(
            std::fs::read_to_string(people_backup(&layout)).unwrap(),
            before
        );
    }

    /// ★ Ledger #4363: an old-form entry put back by hand for a credential whose person is
    /// already in `people` leaves that person, and its grants, as they are. Ledger #4368: the
    /// entry is pointed at that person, and holds its grants, not its own.
    #[test]
    fn a_hand_edited_old_entry_never_overwrites_its_person() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::in_config_home(dir.path());
        old_clients(&layout);
        migrate_people(&layout).unwrap();
        let mut doc = quic::read_object(&layout.clients_json()).unwrap();
        let laptop = read_passkeys(&layout).unwrap()["bGFwdG9w"].clone();
        let pid = person_id(&laptop.person).unwrap().to_string();
        let passkeys = doc.get_mut("passkeys").unwrap().as_object_mut().unwrap();
        // The phone joins the laptop's person; then the laptop's old entry is put back.
        passkeys["cGhvbmU"]["person"] = Value::String(laptop.person.clone());
        passkeys["bGFwdG9w"] = json!({
            "grant": "root-ish", "label": "laptop", "public_key": "AAAA", "sign_count": 3
        });
        let edited = quic::pretty(&Value::Object(doc)).unwrap();
        std::fs::write(layout.clients_json(), &edited).unwrap();
        assert_eq!(
            read_passkeys(&layout).unwrap()["bGFwdG9w"].grants,
            ["brian", "reviewer"],
            "read before its migration, the entry already holds its person's grants"
        );
        assert_eq!(migrate_people(&layout).unwrap(), 1, "pointed at its person");
        let doc = quic::read_object(&layout.clients_json()).unwrap();
        assert_eq!(
            doc["passkeys"]["bGFwdG9w"]["person"],
            laptop.person.as_str()
        );
        assert_eq!(
            doc["passkeys"]["bGFwdG9w"]["grants"],
            json!(["brian", "reviewer"])
        );
        assert!(doc["passkeys"]["bGFwdG9w"].get("grant").is_none());
        let doc = quic::read_object(&layout.clients_json()).unwrap();
        assert_eq!(
            parse_people(&doc).unwrap()[&pid].grants,
            ["brian", "reviewer"],
            "the person's grants are kept"
        );
        assert_eq!(
            read_passkeys(&layout).unwrap()["cGhvbmU"].grants,
            ["brian", "reviewer"],
            "the person's other passkey keeps its authority"
        );
    }

    /// ★ Ledger #4305: a passkey's grants are its person's, so two passkeys naming one person
    /// hold one list, and an author naming either passkey or the person reads as the person's
    /// label — an author written before the upgrade (a passkey IRI) included.
    #[test]
    fn two_passkeys_of_one_person_share_its_grants_and_label() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::in_config_home(dir.path());
        old_clients(&layout);
        migrate_people(&layout).unwrap();
        let mut doc = quic::read_object(&layout.clients_json()).unwrap();
        let laptop = read_passkeys(&layout).unwrap()["bGFwdG9w"].clone();
        let passkeys = doc.get_mut("passkeys").unwrap().as_object_mut().unwrap();
        passkeys["cGhvbmU"]["person"] = Value::String(laptop.person.clone());
        std::fs::write(
            layout.clients_json(),
            quic::pretty(&Value::Object(doc)).unwrap(),
        )
        .unwrap();
        let phone = read_passkeys(&layout).unwrap()["cGhvbmU"].clone();
        assert_eq!(phone.person, laptop.person);
        assert_eq!(phone.grants, ["brian", "reviewer"], "the person's grants");
        let rp = Passkeys::new(layout.clone(), 1060);
        let labels = rp.labels();
        assert_eq!(labels[&laptop.person], "laptop");
        assert_eq!(labels[&passkey_iri("bGFwdG9w")], "laptop");
        assert_eq!(
            labels[&passkey_iri("cGhvbmU")],
            "laptop",
            "a pre-upgrade author"
        );
    }

    /// ★ Ledger #4305: a passkey registered at another relying party is refused at sign-in,
    /// before its signature is looked at, with a sentence that says why.
    #[test]
    fn a_passkey_from_another_relying_party_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::in_config_home(dir.path());
        std::fs::create_dir_all(layout.clients_json().parent().unwrap()).unwrap();
        let rp = Passkeys::new(layout.clone(), 1060);
        write_passkey(
            &layout,
            &layout.lock_clients().unwrap(),
            &Enrolled {
                credential_id: "ZWxzZXdoZXJl".to_string(),
                person: person_iri("cGVyc29u"),
                rp_id: "gonk.example.org".to_string(),
                grants: vec!["brian".to_string()],
                label: "elsewhere".to_string(),
                public_key: "AAAA".to_string(),
                sign_count: 0,
            },
        )
        .unwrap();
        let challenge = rp.challenge(Purpose::Login, 10).unwrap();
        let body = json!({
            "challenge": challenge,
            "id": "ZWxzZXdoZXJl",
            "authenticatorData": "AAAA",
            "clientDataJSON": "AAAA",
            "signature": "AAAA",
        });
        let refused = rp
            .login(body.to_string().as_bytes(), 11)
            .expect_err("refused");
        assert!(
            refused.contains("registered for the site `gonk.example.org`")
                && refused.contains("only at the site it was registered for"),
            "{refused}"
        );
    }

    #[test]
    fn an_invite_is_single_use_and_expires() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::in_config_home(dir.path());
        let scopes = grants_for("default", Authority::Delete).unwrap();
        let code = invite(&layout, "brian", &scopes, false, 30, 1_000).unwrap();
        assert!(
            !std::fs::read_to_string(layout.invites_json())
                .unwrap()
                .contains(&code),
            "the file keeps a hash, never the code"
        );
        assert_eq!(redeem(&layout, &code, 1_001).unwrap(), "brian");
        assert!(redeem(&layout, &code, 1_002).is_err(), "single use");
        let late = invite(&layout, "brian", &scopes, false, 1, 1_000).unwrap();
        assert_eq!(
            redeem(&layout, &late, 1_000 + 61).unwrap_err(),
            redeem(&layout, "never-issued", 1_000 + 61).unwrap_err(),
            "an expired invite is refused in an unknown one's words"
        );
        // The same grant name with different scopes is refused without --force.
        let read = grants_for("default", Authority::Read).unwrap();
        assert!(invite(&layout, "brian", &read, false, 30, 1_000).is_err());
    }

    #[test]
    fn a_challenge_is_single_use_and_bound_to_its_purpose() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060);
        let c = rp.challenge(Purpose::Login, 10).unwrap();
        assert!(rp.take_challenge(&c, Purpose::Register, 11).is_err());
        let c = rp.challenge(Purpose::Login, 10).unwrap();
        assert!(rp.take_challenge(&c, Purpose::Login, 11).is_ok());
        assert!(rp.take_challenge(&c, Purpose::Login, 12).is_err());
        let c = rp.challenge(Purpose::Login, 10).unwrap();
        assert!(rp
            .take_challenge(&c, Purpose::Login, 10 + CHALLENGE_SECONDS)
            .is_err());
    }

    /// Enroll a passkey `id` under a fresh `brian` grant and open a session for it at `now`,
    /// straight into the table (no assertion: these tests are about what a session does after).
    fn session_for(rp: &Passkeys, id: &str, now: u64) -> String {
        session_as(rp, id, "brian", Authority::Write, now)
    }

    /// [`session_for`] under the grant `grant` holding `authority` over `default`, written to
    /// `gonk/sessions.json` as a sign-in writes it.
    fn session_as(rp: &Passkeys, id: &str, grant: &str, authority: Authority, now: u64) -> String {
        if quic::read_grants(&rp.layout.grants_json())
            .map(|g| !g.contains_key(grant))
            .unwrap_or(true)
        {
            let scopes = grants_for("default", authority).unwrap();
            quic::put_grant(&rp.layout, grant, &scopes, false).unwrap();
        }
        write_passkey(
            &rp.layout,
            &rp.layout.lock_clients().unwrap(),
            &Enrolled {
                credential_id: id.to_string(),
                person: person_iri(&migrated_person_id(id)),
                rp_id: RP_ID.to_string(),
                grants: vec![grant.to_string()],
                label: id.to_string(),
                public_key: "AAAA".to_string(),
                sign_count: 0,
            },
        )
        .unwrap();
        let scopes = scopes_of(&rp.layout, grant).unwrap();
        let token = random_b64(32).unwrap();
        let mut state = rp.state.lock().unwrap();
        state.sessions.insert(
            sha256_hex(token.as_bytes()),
            Session {
                credential_id: id.to_string(),
                grants: vec![grant.to_string()],
                issued: now,
                expires: now + rp.lifetime(&scopes),
                last_seen: now,
                stored_seen: now,
                proof_key: None,
            },
        );
        state.dirty = true;
        rp.save(&mut state);
        token
    }

    /// What the passkey resource is asked when a request's capability carries the principal
    /// the HTTP door stamped from the cookie but not the key of the session that cookie names:
    /// a request that reached it by any route but `/auth/{op}` (the mechanical
    /// `/iki/gonk/passkey/{op}`, or a `/k` command), so `doors::session_marker` is not in it.
    fn principal_only_session_get(rp: &Passkeys, token: &str, now: u64) -> Option<Identity> {
        let who = rp.identity(token, now)?;
        let iri = passkey_iri(&who.enrolled.credential_id);
        rp.signed_in(SignedIn::Principal(Some(&iri)), now)
    }

    /// One browser's requests keep only ITS session alive. Session `a` (this laptop) keeps
    /// polling; session `b` of the same passkey (a machine left signed in elsewhere) carries no
    /// request at all, and ends at the idle bound. It used to be kept alive: a request that
    /// named the passkey but not its session was answered from, and refreshed, the passkey's
    /// NEWEST session.
    #[test]
    fn one_sessions_requests_do_not_keep_another_session_of_the_passkey_alive() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060).with_idle_seconds(600);
        let a = session_for(&rp, "c2FtZQ", 1_000);
        let b = session_for(&rp, "c2FtZQ", 1_010);
        let mut now = 1_010;
        while now < 1_010 + 3 * 600 {
            now += 300;
            assert!(rp.identity(&a, now).is_some(), "a is busy at {now}");
            let _ = principal_only_session_get(&rp, &a, now);
        }
        assert!(
            rp.identity(&b, now).is_none(),
            "session b carried no request for {} s, past the 600 s idle bound, and is still live",
            now - 1_010
        );
        assert!(rp.identity(&a, now).is_some(), "a stays signed in");
    }

    /// A request is told about its OWN session or none, never about a later sign-in of the
    /// same passkey elsewhere: a page whose write has lapsed must not be told it may write.
    #[test]
    fn the_session_answer_is_the_cookies_own_session_or_none() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060)
            .with_idle_seconds(READ_ONLY_SESSION_SECONDS)
            .with_max_seconds(READ_ONLY_SESSION_SECONDS);
        let old = session_for(&rp, "c2FtZQ", 1_000);
        let _new = session_for(&rp, "c2FtZQ", 1_000 + SESSION_SECONDS - 60);
        let now = 1_000 + SESSION_SECONDS + 60;
        // What the door's capability holds for `old`: write has lapsed.
        let held = rp.identity(&old, now).expect("old reads on");
        assert_eq!(held.write_seconds(now), 0, "old's write lapsed");
        // What the request is told when the passkey resource has only the principal.
        let told = principal_only_session_get(&rp, &old, now);
        assert_eq!(
            told.as_ref().map(|t| t.write_seconds(now)).unwrap_or(0),
            0,
            "the page is told it may still write, while its own capability cannot"
        );
        assert!(told.is_none(), "a principal alone names no session");
        // With the session's key, as `/auth/{op}` carries it, the answer is old's own.
        let iri = passkey_iri("c2FtZQ");
        let key = session_id(&old);
        let own = rp
            .signed_in(
                SignedIn::Session {
                    key: &key,
                    principal: Some(&iri),
                },
                now,
            )
            .expect("old's own session");
        assert_eq!(own.write_seconds(now), 0);
    }

    /// The enrolled passkey `id`, as `clients.json` holds it now.
    fn enrolled(rp: &Passkeys, id: &str) -> Enrolled {
        read_passkeys(&rp.layout).unwrap().remove(id).unwrap()
    }

    /// Enroll a second passkey `id` for the PERSON `of`'s passkey names (ledger #5357): a
    /// phone's beside a laptop's.
    fn second_passkey(rp: &Passkeys, id: &str, of: &str) -> Enrolled {
        let mut entry = enrolled(rp, of);
        entry.credential_id = id.to_string();
        entry.label = id.to_string();
        write_passkey(&rp.layout, &rp.layout.lock_clients().unwrap(), &entry).unwrap();
        enrolled(rp, id)
    }

    /// How many sessions the person `id`'s passkey names holds, over all their passkeys.
    fn held_by_person(rp: &Passkeys, id: &str) -> usize {
        let people = passkey_people(&rp.layout).unwrap();
        let person = &people[&passkey_iri(id)];
        rp.state
            .lock()
            .unwrap()
            .sessions
            .values()
            .filter(|s| people.get(&passkey_iri(&s.credential_id)) == Some(person))
            .count()
    }

    /// ★ Ledger #5357, the reproduction: sixteen people, each signing in sixteen times (the
    /// old per-passkey bound), filled the old server bound of 256, and a seventeenth person was
    /// refused. Now each person holds at most [`DEFAULT_SESSIONS_PER_PERSON`], so the same
    /// sign-ins hold 128 sessions and the seventeenth person signs in.
    #[test]
    fn sixteen_people_signing_in_sixteen_times_do_not_refuse_a_seventeenth() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060).with_max_sessions(256);
        for p in 0..16u64 {
            let id = format!("cGVvcGxl{p:02}");
            session_as(&rp, &id, "reader", Authority::Read, 1_000);
            let key = enrolled(&rp, &id);
            for n in 1..16 {
                rp.open_session(key.clone(), "login", None, 1_000 + n)
                    .unwrap();
            }
            assert_eq!(held_by_person(&rp, &id), DEFAULT_SESSIONS_PER_PERSON);
        }
        assert_eq!(rp.state.lock().unwrap().sessions.len(), 16 * 8);
        session_as(&rp, "c2V2ZW50ZWVu", "owner", Authority::Write, 1_100);
        let seventeenth = rp.open_session(enrolled(&rp, "c2V2ZW50ZWVu"), "login", None, 1_101);
        assert!(
            seventeenth.is_ok(),
            "the seventeenth person is refused: {}",
            seventeenth.err().unwrap_or_default()
        );
    }

    /// One person (a collaborator's read-only passkey, say) cannot use up the server's bound:
    /// signing in [`DEFAULT_MAX_SESSIONS`] times leaves them [`DEFAULT_SESSIONS_PER_PERSON`],
    /// and the owner's next sign-in opens.
    #[test]
    fn one_person_cannot_use_up_the_servers_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060);
        session_as(&rp, "cmVhZGVy", "reader", Authority::Read, 1_000);
        let phone = second_passkey(&rp, "cGhvbmU", "cmVhZGVy");
        let laptop = enrolled(&rp, "cmVhZGVy");
        for n in 0..DEFAULT_MAX_SESSIONS as u64 {
            let key = if n % 2 == 0 { &laptop } else { &phone };
            rp.open_session(key.clone(), "login", None, 1_000 + n)
                .unwrap();
        }
        assert_eq!(held_by_person(&rp, "cmVhZGVy"), DEFAULT_SESSIONS_PER_PERSON);
        session_as(&rp, "b3duZXI", "owner", Authority::Write, 1_000);
        let opened = rp.open_session(enrolled(&rp, "b3duZXI"), "login", None, 5_000);
        assert!(
            opened.is_ok(),
            "the owner cannot sign in: {}",
            opened.err().unwrap_or_default()
        );
    }

    /// Past [`DEFAULT_SESSIONS_PER_PERSON`], a person's new sign-in, by ANY of their
    /// passkeys, ends that person's OLDEST session, and only that one: their newer sessions
    /// and every other person's stay live, and the identity says one was signed out.
    #[test]
    fn a_persons_sign_in_past_their_bound_ends_their_own_oldest_session() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060);
        let other = session_as(&rp, "b3duZXI", "owner", Authority::Write, 999);
        let first = session_as(&rp, "cmVhZGVy", "reader", Authority::Read, 1_000);
        let phone = second_passkey(&rp, "cGhvbmU", "cmVhZGVy");
        let mut tokens = vec![first];
        for n in 1..DEFAULT_SESSIONS_PER_PERSON as u64 {
            let (token, who) = rp
                .open_session(phone.clone(), "login", None, 1_000 + n)
                .unwrap();
            assert_eq!(who.signed_out, 0);
            tokens.push(token);
        }
        let now = 1_000 + DEFAULT_SESSIONS_PER_PERSON as u64;
        assert!(tokens.iter().all(|t| rp.identity(t, now).is_some()));
        let (newest, who) = rp.open_session(phone, "login", None, now).unwrap();
        assert_eq!(who.signed_out, 1, "the page is told one was signed out");
        assert!(
            rp.identity(&tokens[0], now).is_none(),
            "the oldest ended, though another passkey of the person opened it"
        );
        assert!(tokens[1..].iter().all(|t| rp.identity(t, now).is_some()));
        assert!(
            rp.identity(&newest, now).is_some(),
            "the new sign-in opened"
        );
        assert!(
            rp.identity(&other, now).is_some(),
            "another person's session"
        );
        assert_eq!(held_by_person(&rp, "cmVhZGVy"), DEFAULT_SESSIONS_PER_PERSON);
    }

    /// The session a sign-in past the person's bound ends is the one used least recently,
    /// not the oldest sign-in: a device signed in first but used every day stays signed in,
    /// and a newer session nobody has used since is the one that ends.
    #[test]
    fn a_persons_sign_in_past_their_bound_ends_their_least_recently_used_session() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060);
        let daily = session_as(&rp, "cmVhZGVy", "reader", Authority::Read, 1_000);
        let reader = enrolled(&rp, "cmVhZGVy");
        let mut idle = Vec::new();
        for n in 1..DEFAULT_SESSIONS_PER_PERSON as u64 {
            idle.push(
                rp.open_session(reader.clone(), "login", None, 1_000 + n)
                    .unwrap()
                    .0,
            );
        }
        // The first sign-in is used again; none of the later ones is.
        let now = 1_100;
        assert!(rp.identity(&daily, now).is_some());
        let (newest, _) = rp.open_session(reader, "login", None, now + 1).unwrap();
        assert!(
            rp.identity(&daily, now + 1).is_some(),
            "the session signed in first but used just now stays"
        );
        assert!(
            rp.identity(&idle[0], now + 1).is_none(),
            "the least recently used session ended"
        );
        assert!(idle[1..].iter().all(|t| rp.identity(t, now + 1).is_some()));
        assert!(rp.identity(&newest, now + 1).is_some());
    }

    /// ★ A full server never ends another person's ACTIVE session (ledger #5357). Full of
    /// sessions used in the last [`FULL_IDLE_SECONDS`], a new person is refused, told what is
    /// full and when to try again, and every session stays. Once some have gone unused that
    /// long, the least recently used of them makes room; the one used recently stays.
    #[test]
    fn a_full_server_never_ends_another_persons_active_session() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060).with_max_sessions(3);
        let a = session_as(&rp, "YWFh", "owner", Authority::Write, 1_000);
        let b = session_as(&rp, "YmJi", "owner", Authority::Write, 1_010);
        let c = session_as(&rp, "Y2Nj", "owner", Authority::Write, 1_020);
        session_as(&rp, "ZGRk", "owner", Authority::Write, 1_000);
        // That helper writes straight into the table: take the fourth out again.
        let d = enrolled(&rp, "ZGRk");
        rp.state
            .lock()
            .unwrap()
            .sessions
            .retain(|_, s| s.credential_id != "ZGRk");

        let refused = rp
            .open_session(d.clone(), "login", None, 1_060)
            .expect_err("a full server refuses");
        assert!(refused.contains("full"), "{refused}");
        assert!(
            refused.contains("(3, `gonk.http.sessions.max`)"),
            "{refused}"
        );
        // The least recently used (`a`, at 1000) has gone 15 minutes unused at 1900.
        assert!(refused.ends_with("Try again in 14 minutes"), "{refused}");
        for t in [&a, &b, &c] {
            assert!(rp.identity(t, 1_060).is_some(), "an active session ended");
        }

        // All three were last used at 1060 (just above). `a` and `c` are used again; `b` is
        // not, and is the one that makes room.
        let now = 1_060 + FULL_IDLE_SECONDS;
        assert!(rp.identity(&a, now - 1).is_some());
        assert!(rp.identity(&c, now - 1).is_some());
        let (token, who) = rp.open_session(d, "login", None, now).unwrap();
        assert_eq!(who.signed_out, 0, "nobody of this person's was signed out");
        assert!(rp.identity(&b, now).is_none(), "the idle one made room");
        for t in [&a, &c, &token] {
            assert!(rp.identity(t, now).is_some(), "an active session ended");
        }
    }

    /// The measurement behind [`MOST_MAX_SESSIONS`] (ledger #5357), run by hand in a RELEASE
    /// build: `cargo test --release --lib sign_in_time_at_each_bound -- --ignored --nocapture`.
    /// For each table size it times one sign-in into a table one short of full (the people
    /// scan, the plan and the whole-file rewrite of `gonk/sessions.json`) and one rewrite alone
    /// (what a request refreshing `last_seen` does under the session lock).
    #[test]
    #[ignore = "a measurement, run by hand in a release build"]
    fn sign_in_time_at_each_bound() {
        for bound in [1_024usize, 4_096, 8_192, 16_384, 32_768, 65_536] {
            let dir = tempfile::tempdir().unwrap();
            let mut rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060);
            rp.max_sessions = bound;
            session_as(&rp, "cmVhZGVy", "reader", Authority::Read, 1_000);
            let key = enrolled(&rp, "cmVhZGVy");
            {
                let mut state = rp.state.lock().unwrap();
                state.sessions.clear();
                for n in 0..bound - 1 {
                    state.sessions.insert(
                        format!("{n:064x}"),
                        Session {
                            credential_id: format!("cGVyc29u{n:08}"),
                            grants: vec!["reader".to_string()],
                            issued: 1_000,
                            expires: 1_000 + SESSION_SECONDS,
                            last_seen: 1_000,
                            stored_seen: 1_000,
                            proof_key: Some("B".repeat(87)),
                        },
                    );
                }
                state.dirty = true;
            }
            let started = std::time::Instant::now();
            rp.open_session(key, "login", None, 1_001).unwrap();
            let sign_in = started.elapsed();
            let started = std::time::Instant::now();
            {
                let mut state = rp.state.lock().unwrap();
                state.dirty = true;
                rp.save(&mut state);
            }
            let rewrite = started.elapsed();
            eprintln!("bound {bound}: sign-in {sign_in:?}, rewrite under the lock {rewrite:?}");
        }
    }

    /// ★ Ledger #5357, second round: above the bound, one idle session going does not make
    /// room, so the refusal's time is when ENOUGH can have gone. Five people's sessions, last
    /// used a minute apart, in a table lowered to 2: a sixth person needs four to go, and the
    /// fourth reaches [`FULL_IDLE_SECONDS`] unused at 180 + 900, not the first at 0 + 900.
    #[test]
    fn the_refusal_above_the_bound_says_when_enough_can_have_gone() {
        let dir = tempfile::tempdir().unwrap();
        let mut rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060);
        for (n, id) in ["YWFh", "YmJi", "Y2Nj", "ZGRk", "ZWVl"].iter().enumerate() {
            session_as(&rp, id, "owner", Authority::Write, 1_000 + 60 * n as u64);
        }
        rp.max_sessions = 2;
        session_as(&rp, "ZmZm", "owner", Authority::Write, 1_000);
        let f = enrolled(&rp, "ZmZm");
        rp.state
            .lock()
            .unwrap()
            .sessions
            .retain(|_, s| s.credential_id != "ZmZm");
        let refused = rp
            .open_session(f, "login", None, 1_300)
            .expect_err("an over-full server refuses");
        // 1000 + 180 + 900 = 2080, 780 s after 1300: 13 minutes (the first would say 10).
        assert!(refused.ends_with("Try again in 13 minutes"), "{refused}");
        assert_eq!(rp.state.lock().unwrap().sessions.len(), 5, "nothing ended");
    }

    /// ★ Ledger #5357, second round: with `clients.json` unreadable the person a passkey names
    /// cannot be read, and the bound used to be skipped. It now counts the sessions of the
    /// passkey signing in at least.
    #[test]
    fn an_unreadable_clients_json_still_bounds_the_passkey_signing_in() {
        let dir = tempfile::tempdir().unwrap();
        let rp =
            Passkeys::new(Layout::in_config_home(dir.path()), 1060).with_sessions_per_person(2);
        session_as(&rp, "cmVhZGVy", "reader", Authority::Read, 1_000);
        let key = enrolled(&rp, "cmVhZGVy");
        std::fs::write(rp.layout.clients_json(), "not json").unwrap();
        for n in 0..5 {
            rp.open_session(key.clone(), "login", None, 1_001 + n)
                .unwrap();
        }
        let held = rp
            .state
            .lock()
            .unwrap()
            .sessions
            .values()
            .filter(|s| s.credential_id == "cmVhZGVy")
            .count();
        assert_eq!(held, 2);
    }

    /// ★ A `gonk/sessions.json` the last release wrote (format 2, up to 16 sessions per
    /// passkey) loads whole: a person holding more than [`DEFAULT_SESSIONS_PER_PERSON`] keeps
    /// every one until their next sign-in, which ends their least recently used sessions
    /// down to the bound, new one included, and tells the page.
    #[test]
    fn sessions_an_older_release_wrote_load_and_shrink_at_the_next_sign_in() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::in_config_home(dir.path());
        let rp = Passkeys::new_at(layout.clone(), 1060, 1_000);
        session_as(&rp, "cmVhZGVy", "reader", Authority::Read, 1_000);
        let other = session_as(&rp, "b3duZXI", "owner", Authority::Write, 1_000);
        let other_hash = sha256_hex(other.as_bytes());
        let reader = enrolled(&rp, "cmVhZGVy");
        drop(rp);
        // What the last release wrote: twelve sessions of one passkey, under its old bound of
        // sixteen, beside another person's one. Written as text, the way that release did.
        let mut sessions = Map::new();
        let mut tokens = Vec::new();
        for n in 0..12u64 {
            let token = format!("older-release-token-{n:02}");
            sessions.insert(
                sha256_hex(token.as_bytes()),
                json!({
                    "principal": passkey_iri("cmVhZGVy"),
                    "grants": ["reader"],
                    "issued": 1_000 + n,
                    "last_seen": 1_000 + n,
                    "expires": 1_000 + SESSION_SECONDS,
                    "proof_key": null,
                }),
            );
            tokens.push(token);
        }
        sessions.insert(
            other_hash,
            json!({
                "principal": passkey_iri("b3duZXI"),
                "grants": ["owner"],
                "issued": 1_000,
                "last_seen": 1_000,
                "expires": 1_000 + SESSION_SECONDS,
                "proof_key": null,
            }),
        );
        let log_seen = std::fs::metadata(audit_log(&layout))
            .map(|m| m.len())
            .unwrap_or(0);
        let file = json!({ "format": 2, "log_seen": log_seen, "sessions": sessions });
        std::fs::write(layout.sessions_json(), file.to_string()).unwrap();

        let rp = Passkeys::new_at(layout, 1060, 1_100);
        assert!(
            tokens.iter().all(|t| rp.identity(t, 1_100).is_some()),
            "every session the older release wrote loads"
        );
        assert_eq!(
            held_by_person(&rp, "cmVhZGVy"),
            12,
            "kept until the next sign-in"
        );
        let (newest, who) = rp.open_session(reader, "login", None, 1_200).unwrap();
        assert_eq!(who.signed_out, 12 + 1 - DEFAULT_SESSIONS_PER_PERSON);
        assert_eq!(held_by_person(&rp, "cmVhZGVy"), DEFAULT_SESSIONS_PER_PERSON);
        // All were used at 1100 above, so the oldest sign-ins go first.
        assert!(tokens[..5].iter().all(|t| rp.identity(t, 1_200).is_none()));
        assert!(tokens[5..].iter().all(|t| rp.identity(t, 1_200).is_some()));
        assert!(rp.identity(&newest, 1_200).is_some());
        assert!(
            rp.identity(&other, 1_200).is_some(),
            "another person's session"
        );
    }

    /// ★ What [`DEFAULT_MAX_SESSIONS`] is sized from (ledger #5357): one session as a sign-in
    /// holds it (a 43-character credential id, one grant, a proof key, the 64-hex key) costs
    /// about half a kilobyte in memory and less in `gonk/sessions.json`, so the default bound
    /// holds well under a megabyte and writes a file of well under a megabyte.
    #[test]
    fn one_sessions_memory_and_file_cost_fit_the_default_bound() {
        let session = Session {
            credential_id: "A".repeat(43),
            grants: vec!["reviewer".to_string()],
            issued: 1_000,
            expires: 1_000 + SESSION_SECONDS,
            last_seen: 1_000,
            stored_seen: 1_000,
            proof_key: Some("B".repeat(87)),
        };
        let key = sha256_hex(b"token");
        // The map's entry (key and value inline), and every heap allocation they own.
        let memory = std::mem::size_of::<(String, Session)>()
            + key.capacity()
            + session.credential_id.capacity()
            + session.grants.capacity() * std::mem::size_of::<String>()
            + session.grants.iter().map(String::capacity).sum::<usize>()
            + session.proof_key.as_ref().map_or(0, String::capacity);
        let state = State {
            sessions: HashMap::from([(key, session)]),
            ..State::default()
        };
        let file = quic::pretty(&state.stored()).unwrap().len();
        eprintln!("one session: {memory} bytes in memory, {file} bytes in sessions.json");
        assert!(memory <= 512, "{memory}");
        assert!(file <= 512, "{file}");
        assert!(DEFAULT_MAX_SESSIONS * memory <= 512 * 1024);
        assert!(DEFAULT_MAX_SESSIONS * file <= 512 * 1024);
    }

    /// A NEW relying party over the same state directory: what a restarted gonk builds.
    fn restart(rp: &Passkeys, now: u64) -> Passkeys {
        Passkeys::new_at(rp.layout.clone(), 1060, now)
            .with_idle_seconds(rp.idle_seconds)
            .with_max_seconds(rp.max_seconds)
    }

    /// ★ A session survives a restart (ledger #3229): a new door over the same directory
    /// accepts it, with its idle clock and its end carried over; one already expired is
    /// dropped at load, and one that idled out while the server was down is refused.
    #[test]
    fn a_session_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new_at(Layout::in_config_home(dir.path()), 1060, 1_000);
        let token = session_for(&rp, "Y3JlZA", 1_000);
        let idle = session_for(&rp, "aWRsZQ", 1_000);
        assert!(rp.identity(&token, 2_000).is_some());
        drop(rp);

        let rp = Passkeys::new_at(Layout::in_config_home(dir.path()), 1060, 3_000);
        let who = rp
            .identity(&token, 3_000)
            .expect("accepted after the restart");
        assert_eq!(who.enrolled.credential_id, "Y3JlZA");
        assert_eq!(
            who.expires,
            1_000 + SESSION_SECONDS,
            "its end is carried over"
        );
        assert!(
            rp.identity(&idle, 4_601).is_none(),
            "the idle bound counts from its last request before the restart"
        );
        drop(rp);

        // Past its end: dropped at load, and gone from the file.
        let rp = Passkeys::new_at(
            Layout::in_config_home(dir.path()),
            1060,
            1_000 + SESSION_SECONDS,
        );
        assert!(rp.state.lock().unwrap().sessions.is_empty());
        let file = std::fs::read_to_string(rp.layout.sessions_json()).unwrap();
        assert!(!file.contains(&sha256_hex(token.as_bytes())), "{file}");
    }

    /// A door built from the configuration `text` as `main` builds it, and the passkey bound
    /// [`crate::practices::statements`] states under the same configuration as `id`, in
    /// seconds: the tests below move the clock by the STATED bound, so a statement that drifts
    /// from what the door does fails them (ledger #4569).
    fn configured(dir: &std::path::Path, text: &str, id: &str) -> (Passkeys, u64) {
        let homes = crate::config::Homes {
            home: dir.to_path_buf(),
            config: dir.join("config"),
            data: dir.join("data"),
        };
        let settings =
            crate::config::settings(&crate::config::Flags::default(), text, &homes).unwrap();
        let rp = Passkeys::new_at(Layout::in_config_home(dir), 1060, 1_000)
            .with_idle_seconds(settings.session_idle_seconds)
            .with_max_seconds(settings.session_max_seconds);
        let stated = crate::practices::statements(&settings)
            .into_iter()
            .find(|s| s.id == id)
            .unwrap();
        let seconds = match stated.claim {
            ikigai_vocab::practices::Claim::KeptFor(d)
            | ikigai_vocab::practices::Claim::HonoredWithin(d) => d.as_secs(),
            other => panic!("{id} states no bound: {other:?}"),
        };
        (rp, seconds)
    }

    /// Whether the door holds no record of the session `token` opened: not in its table, and
    /// not in `gonk/sessions.json`.
    fn forgotten(rp: &Passkeys, token: &str) -> bool {
        let key = sha256_hex(token.as_bytes());
        let in_memory = rp.state.lock().unwrap().sessions.contains_key(&key);
        let file = std::fs::read_to_string(rp.layout.sessions_json()).unwrap();
        !in_memory && !file.contains(&key)
    }

    /// ★ The idle bound as stated (`passkey-session-idle`, ledger #4569), at the default
    /// `gonk.http.session_idle_minutes`: a session no request has carried answers one second
    /// before it, and at it is refused and forgotten, in memory and on disk.
    #[test]
    fn a_session_unused_for_the_idle_bound_is_refused_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let (rp, kept) = configured(dir.path(), "", "passkey-session-idle");
        let idle = kept - SESSION_SWEEP_SECONDS;
        assert_eq!(idle, DEFAULT_IDLE_SECONDS);
        let before = session_for(&rp, "YmVmb3Jl", 1_000);
        let past = session_for(&rp, "cGFzdA", 1_000);
        assert!(!forgotten(&rp, &past), "written at the sign-in");

        assert!(rp.identity(&before, 1_000 + idle - 1).is_some());
        assert!(rp.identity(&past, 1_000 + idle).is_none());
        assert!(forgotten(&rp, &past));
        assert!(!forgotten(&rp, &before));
    }

    /// ★ The write bound as stated (`passkey-session-write`, ledger #4569). Under the default
    /// `gonk.http.session_max_hours` a write grant's session writes one second before it, and
    /// at it is refused and forgotten. With the setting at its most, the same bound takes
    /// write away and the session only reads (the rest is [`only_reads_outlive_twelve_hours`]).
    #[test]
    fn a_session_past_the_write_bound_writes_no_more_and_by_default_is_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let (rp, write) = configured(dir.path(), "", "passkey-session-write");
        assert_eq!(write, SESSION_SECONDS);
        let before = session_for(&rp, "YmVmb3Jl", 1_000);
        let past = session_for(&rp, "cGFzdA", 1_000);
        // Keep the idle bound out of the way: a request every half hour.
        for t in (1_000..1_000 + write).step_by(1_800) {
            assert!(rp.identity(&before, t).is_some());
            assert!(rp.identity(&past, t).is_some());
        }
        let who = rp.identity(&before, 1_000 + write - 1).unwrap();
        assert!(!read_only(&who.scopes), "it still writes");
        assert!(rp.identity(&past, 1_000 + write).is_none());
        assert!(forgotten(&rp, &past));

        let dir = tempfile::tempdir().unwrap();
        let text = "gonk.http.session_max_hours = 720\ngonk.http.session_idle_minutes = 43200\n";
        let (rp, write) = configured(dir.path(), text, "passkey-session-write");
        assert_eq!(write, SESSION_SECONDS, "write never outlives 12 hours");
        let token = session_for(&rp, "cmVhZHM", 1_000);
        assert!(!read_only(
            &rp.identity(&token, 1_000 + write - 1).unwrap().scopes
        ));
        let who = rp.identity(&token, 1_000 + write).unwrap();
        assert!(read_only(&who.scopes), "past the write bound it only reads");
    }

    /// ★ The session's end as stated (`passkey-session-end`, ledger #4569), with
    /// `gonk.http.session_max_hours` at the most it accepts, 30 days: a read-only session
    /// reads one second before it, and at it is refused and forgotten, in memory and on disk,
    /// and a restart does not bring it back.
    #[test]
    fn a_session_past_its_end_is_refused_and_forgotten_even_at_thirty_days() {
        let dir = tempfile::tempdir().unwrap();
        let text = "gonk.http.session_max_hours = 720\ngonk.http.session_idle_minutes = 43200\n";
        let (rp, kept) = configured(dir.path(), text, "passkey-session-end");
        let end = kept - SESSION_SWEEP_SECONDS;
        assert_eq!(end, READ_ONLY_SESSION_SECONDS);
        let before = session_as(&rp, "YmVmb3Jl", "reader", Authority::Read, 1_000);
        let past = session_as(&rp, "cGFzdA", "reader", Authority::Read, 1_000);

        assert!(rp.identity(&before, 1_000 + end - 1).is_some());
        assert!(rp.identity(&past, 1_000 + end - 1).is_some());
        assert!(rp.identity(&past, 1_000 + end).is_none());
        assert!(forgotten(&rp, &past));
        let rp = restart(&rp, 1_000 + end);
        assert!(rp.identity(&before, 1_000 + end).is_none());
        assert!(forgotten(&rp, &before));
        assert!(forgotten(&rp, &past));
    }

    /// ★ An ended session's record goes even when nobody presents it (ledger #4569,
    /// both bounds' statements). First the defect: a session past its idle bound, and one
    /// past its end, that nobody presents are STILL in memory and in `gonk/sessions.json`
    /// with the clock moved past both, since only presenting one, a sign-in or a start removed
    /// them. Then the sweep the timer runs every [`SESSION_SWEEP_SECONDS`], run here by hand
    /// at the stated bound after each ended: it removes each, and writes the line a
    /// presented ended session writes; before a session ends, it leaves it alone.
    #[test]
    fn an_ended_session_nobody_presents_is_deleted_by_the_sweep() {
        use std::sync::{Arc, Mutex};
        let dir = tempfile::tempdir().unwrap();
        let text = "gonk.http.session_idle_minutes = 60\ngonk.http.session_max_hours = 2\n";
        let (rp, idle_kept) = configured(dir.path(), text, "passkey-session-idle");
        let (_, end_kept) = configured(dir.path(), text, "passkey-session-end");
        let (idle, end, kept) = (3_600, 7_200, SESSION_SWEEP_SECONDS);
        // What is stated as kept is the session's bound plus the timer's own period.
        assert_eq!((idle_kept, end_kept), (idle + kept, end + kept));
        let lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let keep = Arc::clone(&lines);
        let rp = rp.auditing(crate::access::Record::to(Arc::new(move |l: &str| {
            keep.lock().unwrap().push(l.to_string())
        })));
        // `quiet` is never presented again: it ends at `1_000 + idle`. `busy` is presented
        // every half hour, so it ends at `1_000 + end`, and then nobody presents it.
        let quiet = session_for(&rp, "cXVpZXQ", 1_000);
        let busy = session_for(&rp, "YnVzeQ", 1_000);
        for t in (1_000 + 1_800..1_000 + end).step_by(1_800) {
            assert!(rp.identity(&busy, t).is_some());
        }

        // The defect, without the sweep: at `1_000 + end + kept` both have ended, nobody
        // has presented either since, and both records are still held in memory and in the
        // file. Nothing but the sweep below removes them.
        assert!(!forgotten(&rp, &quiet), "the idle session's record stays");
        assert!(!forgotten(&rp, &busy), "the ended session's record stays");

        // Before either ends the sweep removes nothing, and it removes nothing it should not.
        assert_eq!(rp.sweep_ended(1_000 + idle - 1).unwrap(), 0);
        // At the stated bound after the idle end: `quiet` goes, `busy` stays.
        assert_eq!(rp.sweep_ended(1_000 + idle + kept).unwrap(), 1);
        assert!(forgotten(&rp, &quiet));
        assert!(!forgotten(&rp, &busy));
        assert_eq!(rp.sweep_ended(1_000 + end - 1).unwrap(), 0);
        assert!(!forgotten(&rp, &busy));
        // At the stated bound after `busy`'s end, it goes too.
        assert_eq!(rp.sweep_ended(1_000 + end + kept).unwrap(), 1);
        assert!(forgotten(&rp, &busy));

        let lines = lines.lock().unwrap();
        let ended: Vec<&String> = lines
            .iter()
            .filter(|l| l.contains("urn:iki:gonk:passkey:session"))
            .collect();
        assert_eq!(ended.len(), 2, "{lines:?}");
        assert!(ended[0].contains("idle"), "{}", ended[0]);
        assert!(ended[1].contains("expired"), "{}", ended[1]);
    }

    /// The sweep leaves a quiet table alone (ledger #4569): with no session, or with none
    /// ended, it removes nothing and does not rewrite `gonk/sessions.json`.
    #[test]
    fn the_sweep_rewrites_nothing_when_nothing_ended() {
        let dir = tempfile::tempdir().unwrap();
        let (rp, _) = configured(dir.path(), "", "passkey-session-idle");
        let _ = std::fs::remove_file(rp.layout.sessions_json());
        assert_eq!(rp.sweep_ended(1_000 + 86_400).unwrap(), 0);
        assert!(!rp.layout.sessions_json().exists(), "no session: no write");

        let token = session_for(&rp, "bGl2ZQ", 1_000);
        std::fs::remove_file(rp.layout.sessions_json()).unwrap();
        assert_eq!(rp.sweep_ended(1_000 + 60).unwrap(), 0);
        assert!(
            !rp.layout.sessions_json().exists(),
            "nothing ended: no write"
        );
        assert!(rp.identity(&token, 1_000 + 60).is_some());
    }

    /// ★ The file holds each token's hash, its principal, grant and times, and NEVER the token;
    /// it is readable by this user only.
    #[test]
    fn the_stored_file_holds_no_token() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new_at(Layout::in_config_home(dir.path()), 1060, 1_000);
        let token = session_for(&rp, "Y3JlZA", 1_000);
        let path = rp.layout.sessions_json();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains(&token), "{text}");
        let doc: Value = serde_json::from_str(&text).unwrap();
        let entry = &doc["sessions"][sha256_hex(token.as_bytes())];
        assert_eq!(entry["principal"], passkey_iri("Y3JlZA"));
        assert_eq!(entry["grants"], json!(["brian"]));
        assert_eq!(entry["issued"], 1_000);
        assert_eq!(entry["last_seen"], 1_000);
        assert_eq!(entry["expires"], 1_000 + SESSION_SECONDS);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{mode:o}");
        }
    }

    /// ★ Every way a session ends holds across a restart: a sign-out, sign out everywhere (from
    /// the page or from `passkey logout --all`, run while the server is up or down), and a
    /// revoked passkey, whose sessions do not come back even if it is enrolled again.
    #[test]
    fn an_ended_session_stays_ended_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::in_config_home(dir.path());
        let rp = Passkeys::new_at(layout.clone(), 1060, 1_000);
        let out = session_for(&rp, "b3V0", 1_000);
        let page_all = session_for(&rp, "YWxs", 1_000);
        let cli_up = session_for(&rp, "dXA", 1_000);
        let cli_down = session_for(&rp, "ZG93bg", 1_000);
        let revoked_up = session_for(&rp, "cmV2dXA", 1_000);
        let revoked_down = session_for(&rp, "cmV2ZG93bg", 1_000);
        let kept = session_for(&rp, "a2VwdA", 1_000);

        rp.logout(&out);
        assert_eq!(rp.logout_all(&page_all, 1_001), Some(1));
        end_sessions(&layout, Which::Credential("dXA"), 0).unwrap();
        revoke(&layout, Which::Credential("cmV2dXA"), 0).unwrap();
        // The running server reads the log at its next request.
        assert!(rp.identity(&kept, 1_002).is_some());
        drop(rp);

        // While no server runs.
        end_sessions(&layout, Which::Credential("ZG93bg"), 0).unwrap();
        revoke(&layout, Which::Credential("cmV2ZG93bg"), 0).unwrap();

        let rp = Passkeys::new_at(layout.clone(), 1060, 1_003);
        // The revoked passkeys enrolled again under the same id: their old sessions stay ended.
        for id in ["cmV2dXA", "cmV2ZG93bg"] {
            write_passkey(
                &layout,
                &layout.lock_clients().unwrap(),
                &Enrolled {
                    credential_id: id.to_string(),
                    person: person_iri(&migrated_person_id(id)),
                    rp_id: RP_ID.to_string(),
                    grants: vec!["brian".to_string()],
                    label: id.to_string(),
                    public_key: "AAAA".to_string(),
                    sign_count: 0,
                },
            )
            .unwrap();
        }
        for (what, token) in [
            ("signed out", &out),
            ("signed out everywhere from the page", &page_all),
            ("logout --all while up", &cli_up),
            ("logout --all while down", &cli_down),
            ("revoked while up", &revoked_up),
            ("revoked while down", &revoked_down),
        ] {
            assert!(rp.identity(token, 1_004).is_none(), "{what}");
        }
        assert!(
            rp.identity(&kept, 1_004).is_some(),
            "the others' session is kept"
        );

        // A sign-in after a logout --all is not ended by reading that line again at a restart.
        let fresh = session_for(&rp, "dXA", 1_005);
        drop(rp);
        let rp = Passkeys::new_at(layout.clone(), 1060, 1_006);
        assert!(rp.identity(&fresh, 1_006).is_some());
    }

    #[test]
    fn a_budget_grant_is_kept_unproven_and_past_the_write_bound() {
        let budget = "urn:cap:store:budget:15000".to_string();
        let scopes = vec![
            "urn:cap:ledger:read:acme".to_string(),
            "urn:cap:ledger:write:acme".to_string(),
            budget.clone(),
        ];
        let (kept, rest) = split_unproven(&scopes);
        assert!(
            kept.contains(&budget),
            "unproven keeps the budget: {kept:?}"
        );
        assert_eq!(rest, ["urn:cap:ledger:write:acme"]);
        let (kept, rest) = split_past_write(&scopes);
        assert!(kept.contains(&budget), "{kept:?}");
        assert_eq!(rest, ["urn:cap:ledger:write:acme"]);
        // A budget never makes a read-only grant write, nor a session longer by itself.
        let reader = vec!["urn:cap:ledger:read:acme".to_string(), budget.clone()];
        assert!(split_past_write(&reader).1.is_empty());
        assert!(!read_only(&[budget]));
    }

    /// `BUDGET_PREFIX` is the store's own budget family, `ikigai_store::budget::CAP_BUDGET`,
    /// without its `*`: a hand copy that drifted would keep a scope the store never reads.
    #[test]
    fn the_budget_prefix_is_the_stores_budget_family() {
        assert_eq!(
            BUDGET_PREFIX,
            ikigai_store::budget::CAP_BUDGET.trim_end_matches('*')
        );
    }

    /// What the `## Tokens` section of ledger #4810 rests on: a store budget alone never makes a
    /// session longer. A grant with no read ends at the write bound, with or without a budget or
    /// a write; a read is what outlasts it.
    #[test]
    fn a_budget_never_lengthens_a_session_only_a_read_does() {
        let passkeys = Passkeys::new(
            crate::quic::Layout::in_config_home(std::path::Path::new("/nonexistent")),
            1062,
        )
        .with_max_seconds(240 * 3_600);
        let list = |scopes: &[&str]| scopes.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let write_bound = passkeys.write_seconds();
        let longest = passkeys.max_seconds();
        assert!(longest > write_bound);
        let budget = "urn:cap:store:budget:15000";
        assert_eq!(
            passkeys.lifetime(&list(&[budget])),
            write_bound,
            "budget alone"
        );
        assert_eq!(
            passkeys.lifetime(&list(&["urn:cap:ledger:write:acme", budget])),
            write_bound,
            "a write plus a budget"
        );
        assert_eq!(
            passkeys.lifetime(&list(&["urn:cap:ledger:read:acme", budget])),
            longest,
            "a read plus a budget: the read outlasts the write bound"
        );
        assert_eq!(
            passkeys.lifetime(&list(&["urn:cap:ledger:read:acme"])),
            longest,
            "the read alone, as with the budget"
        );
    }

    /// Only `urn:cap:store:budget:` followed by something is kept: a longer family name and
    /// the bare family are held back by both splits. A value that is not a number is kept and
    /// is inert, since the store ignores a budget it cannot parse.
    #[test]
    fn only_the_budget_family_itself_is_kept() {
        for held in ["urn:cap:store:budgetary:1", "urn:cap:store:budget"] {
            let scopes = vec!["urn:cap:ledger:read:acme".to_string(), held.to_string()];
            assert_eq!(
                split_unproven(&scopes).1,
                [held],
                "unproven holds back {held}"
            );
            assert_eq!(
                split_past_write(&scopes).1,
                [held],
                "past write lapses {held}"
            );
        }
        let base = std::time::Duration::from_secs(5);
        let budget = ikigai_store::budget::TimeBudget::new(base);
        for inert in [
            "urn:cap:store:budget:forever",
            "urn:cap:store:budget:",
            "urn:cap:store:budget:*",
        ] {
            let scopes = vec!["urn:cap:ledger:read:acme".to_string(), inert.to_string()];
            assert!(split_unproven(&scopes).1.is_empty(), "{inert} is kept");
            assert!(split_past_write(&scopes).1.is_empty(), "{inert} is kept");
            assert_eq!(
                budget.for_capability(&ikigai_core::Capability::scoped(scopes)),
                base,
                "the store gives the base for {inert}"
            );
        }
    }

    /// ★ `gonk.http.session_max_hours = 240` (ledger #3229): a read-only grant's session runs
    /// past 12 h, to 240 h, across a restart, and never had write to lose; a write grant's
    /// session under the same setting only reads past 12 h (ledger #3815); and so does a
    /// read-only grant widened to write.
    #[test]
    fn only_reads_outlive_twelve_hours() {
        let dir = tempfile::tempdir().unwrap();
        let hours = crate::config::session_max_seconds(Some("240")).unwrap();
        let rp = Passkeys::new_at(Layout::in_config_home(dir.path()), 1060, 1_000)
            .with_idle_seconds(hours)
            .with_max_seconds(hours);
        let reader = session_as(&rp, "cmVhZA", "reader", Authority::Read, 1_000);
        let writer = session_as(&rp, "d3JpdGU", "writer", Authority::Write, 1_000);
        let widened = session_as(&rp, "d2lkZQ", "widened", Authority::Read, 1_000);

        let twelve = 1_000 + SESSION_SECONDS;
        let who = rp.identity(&writer, twelve - 1).unwrap();
        assert!(!read_only(&who.scopes));
        let who = rp
            .identity(&writer, twelve)
            .expect("a write grant still reads");
        assert!(read_only(&who.scopes), "a write grant only reads at 12 h");
        assert!(!who.restore.is_empty());
        let who = rp
            .identity(&reader, twelve + 3_600)
            .expect("read-only past 12 h");
        assert_eq!(who.expires, 1_000 + 240 * 3_600);
        assert!(
            who.restore.is_empty(),
            "nothing to restore: it never could write"
        );
        assert_eq!(who.write_seconds(twelve + 3_600), 0);
        let who = rp.identity(&reader, 1_100).unwrap();
        assert_eq!(
            who.write_seconds(1_100),
            0,
            "a read-only grant has no write"
        );

        quic::put_grant(
            &rp.layout,
            "widened",
            &grants_for("default", Authority::Write).unwrap(),
            true,
        )
        .unwrap();
        let who = rp
            .identity(&widened, twelve + 3_600)
            .expect("a grant that can write now still reads");
        assert!(
            read_only(&who.scopes),
            "and writes no longer, 12 h after the sign-in"
        );
        assert!(!who.restore.is_empty());

        let rp = restart(&rp, twelve + 7_200);
        assert!(rp.identity(&reader, 1_000 + 239 * 3_600).is_some());
        assert!(rp.identity(&reader, 1_000 + 240 * 3_600).is_none());
    }

    /// ★ **Write lapses, reads run on** (ledger #3815): under `gonk.http.session_max_hours =
    /// 240`, a session whose grant holds read and write scopes writes until 12 h after its
    /// sign-in, is refused the write after that, and still reads until 240 h. A request at
    /// 11 h does not move the write bound.
    #[test]
    fn write_lapses_at_twelve_hours_and_reads_run_on() {
        let dir = tempfile::tempdir().unwrap();
        let hours = crate::config::session_max_seconds(Some("240")).unwrap();
        let rp = Passkeys::new_at(Layout::in_config_home(dir.path()), 1060, 1_000)
            .with_idle_seconds(hours)
            .with_max_seconds(hours);
        let token = session_as(&rp, "bWl4ZWQ", "mixed", Authority::Write, 1_000);
        let all = scopes_of(&rp.layout, "mixed").unwrap();
        let mut reads = grants_for("default", Authority::Read).unwrap();
        reads.push(ikigai_store::cap_read_graph(crate::participants::GRAPH));
        let lapsed: Vec<String> = all.iter().filter(|s| !reads.contains(s)).cloned().collect();
        assert!(lapsed.iter().any(|s| s.contains(":write:")), "{lapsed:?}");
        let write = 1_000 + SESSION_SECONDS;

        // ★ Busy all the way: a request every five minutes does not move the write bound.
        let mut now = 1_000;
        while now < write - 300 {
            now += 300;
            let who = rp.identity(&token, now).expect("writes before 12 h");
            assert_eq!(
                who.scopes, all,
                "every scope before the write bound, at {now}"
            );
            assert!(who.restore.is_empty());
            assert_eq!(who.write_seconds(now), write - now);
            assert_eq!(who.expires, 1_000 + 240 * 3_600);
        }

        let who = rp.identity(&token, write).expect("still signed in at 12 h");
        assert_eq!(
            who.scopes, reads,
            "only the read scopes past the write bound"
        );
        assert!(read_only(&who.scopes));
        assert_eq!(who.restore, lapsed, "what a fresh sign-in restores");
        assert_eq!(who.write_seconds(write), 0);
        assert_eq!(who.expires, 1_000 + 240 * 3_600);

        let rp = restart(&rp, write + 3_600);
        let who = rp
            .identity(&token, 1_000 + 239 * 3_600)
            .expect("reads to 240 h");
        assert_eq!(who.scopes, reads);
        assert!(rp.identity(&token, 1_000 + 240 * 3_600).is_none());
    }

    /// ★ `session` says so (ledger #3815): `writeSeconds` counts down beside `seconds`, then is
    /// 0 with `restore` naming the scopes a fresh sign-in gives back; a read-only grant's
    /// `writeSeconds` is 0 from the start with nothing to restore.
    #[test]
    fn the_session_answer_counts_write_down_and_names_what_a_sign_in_restores() {
        let dir = tempfile::tempdir().unwrap();
        let hours = crate::config::session_max_seconds(Some("240")).unwrap();
        let rp = Passkeys::new_at(Layout::in_config_home(dir.path()), 1060, 1_000)
            .with_idle_seconds(hours)
            .with_max_seconds(hours);
        let writer = session_as(&rp, "d3JpdGU", "writer", Authority::Write, 1_000);
        let reader = session_as(&rp, "cmVhZA", "reader", Authority::Read, 1_000);
        let answer = |token: &str, now: u64| {
            crate::web::session_answer(&rp.identity(token, now).unwrap(), &rp.labels(), now)
        };
        let end = 1_000 + 240 * 3_600;
        let write = 1_000 + SESSION_SECONDS;

        let early = answer(&writer, 1_000 + 60);
        assert_eq!(early["seconds"], end - 1_060);
        assert_eq!(early["writeSeconds"], write - 1_060);
        assert_eq!(early["restore"], json!([]));
        let later = answer(&writer, write - 60);
        assert_eq!(later["writeSeconds"], 60, "counting down: {later}");

        let lapsed = answer(&writer, write);
        assert_eq!(lapsed["writeSeconds"], 0);
        assert_eq!(lapsed["seconds"], end - write);
        let restore = lapsed["restore"].as_array().unwrap();
        assert!(!restore.is_empty(), "{lapsed}");
        assert!(
            restore
                .iter()
                .all(|s| !read_only(&[s.as_str().unwrap().to_string()])),
            "{lapsed}"
        );
        assert!(
            restore
                .iter()
                .all(|s| !lapsed["scopes"].as_array().unwrap().contains(s)),
            "{lapsed}"
        );

        let never = answer(&reader, 1_000 + 60);
        assert_eq!(never["writeSeconds"], 0, "{never}");
        assert_eq!(never["restore"], json!([]), "{never}");
        assert_eq!(never["seconds"], end - 1_060);
    }

    /// ★ Ledger #4745: the session answer names its passkey's person as `{ iri, label }`, the
    /// label being the person's as an authored item shows it, or the IRI's id when no label is
    /// known; a passkey that names no person answers no `person` at all, never a null.
    #[test]
    fn the_session_answer_names_the_person_or_omits_it() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new_at(Layout::in_config_home(dir.path()), 1060, 1_000);
        let token = session_as(&rp, "d3JpdGU", "writer", Authority::Write, 1_000);
        let mut who = rp.identity(&token, 1_000).unwrap();
        let iri = who.enrolled.person.clone();
        let labels = rp.labels();
        let answer = crate::web::session_answer(&who, &labels, 1_000);
        assert_eq!(
            answer["person"],
            json!({ "iri": iri, "label": labels[&iri] }),
            "{answer}"
        );
        assert_eq!(answer["label"], "d3JpdGU", "the passkey's own label stays");

        let unread = crate::web::session_answer(&who, &BTreeMap::new(), 1_000);
        assert_eq!(
            unread["person"]["label"],
            person_id(&iri).unwrap(),
            "{unread}"
        );

        who.enrolled.person = String::new();
        let none = crate::web::session_answer(&who, &labels, 1_000);
        assert!(none.get("person").is_none(), "{none}");
    }

    /// ★ A grant with no read scope has nothing left past the write bound (ledger #3815): its
    /// session ends there, at 12 h, under `gonk.http.session_max_hours = 240`.
    #[test]
    fn a_write_only_grant_ends_at_the_write_bound() {
        let dir = tempfile::tempdir().unwrap();
        let hours = crate::config::session_max_seconds(Some("240")).unwrap();
        let rp = Passkeys::new_at(Layout::in_config_home(dir.path()), 1060, 1_000)
            .with_idle_seconds(hours)
            .with_max_seconds(hours);
        let writes = vec!["urn:cap:ledger:comment:default".to_string()];
        quic::put_grant(&rp.layout, "commenter", &writes, false).unwrap();
        let token = session_as(&rp, "Y29tbWVudA", "commenter", Authority::Write, 1_000);
        assert_eq!(rp.lifetime(&writes), SESSION_SECONDS);
        let write = 1_000 + SESSION_SECONDS;
        let who = rp.identity(&token, write - 1).expect("writes before 12 h");
        assert_eq!(who.scopes, writes);
        assert_eq!(who.expires, write);
        assert_eq!(who.write_seconds(write - 1), 1);
        assert!(
            rp.identity(&token, write).is_none(),
            "ends at the write bound"
        );
        assert!(
            rp.identity(&token, write - 1).is_none(),
            "deleted, not just refused"
        );
    }

    /// Under a `gonk.http.session_max_hours` shorter than 12 h the write bound is the session's
    /// end: nothing lapses before it.
    #[test]
    fn a_short_setting_is_also_the_write_bound() {
        let dir = tempfile::tempdir().unwrap();
        let hours = crate::config::session_max_seconds(Some("2")).unwrap();
        let rp = Passkeys::new_at(Layout::in_config_home(dir.path()), 1060, 1_000)
            .with_idle_seconds(hours)
            .with_max_seconds(hours);
        assert_eq!(rp.write_seconds(), hours);
        let token = session_for(&rp, "c2hvcnQ", 1_000);
        let who = rp.identity(&token, 1_000 + hours - 1).unwrap();
        assert!(who.restore.is_empty());
        assert_eq!(who.write_seconds(1_000 + hours - 1), 1);
        assert!(rp.identity(&token, 1_000 + hours).is_none());
    }

    /// ★ **The point of the exec split** (ledger #3820): a passkey whose grant is a ledger's
    /// reads plus `urn:cap:exec:read:git` (what a Git object read and ikigai-repo 0.6.0's git
    /// facades require) only reads, so under `gonk.http.session_max_hours = 240` its session
    /// runs to 240 h. The retired spelling `urn:cap:exec:git` never passed [`read_only`], which
    /// held every reader of code links to 12 h.
    #[test]
    fn reads_and_git_reads_get_the_read_only_session() {
        let mut git_reader = grants_for("default", Authority::Read).unwrap();
        git_reader.push(crate::grants::CAP_EXEC_READ_GIT.to_string());
        assert!(read_only(&git_reader), "{git_reader:?}");
        let mut retired = grants_for("default", Authority::Read).unwrap();
        retired.push("urn:cap:exec:git".to_string());
        assert!(!read_only(&retired), "the old spelling was never a read");

        let dir = tempfile::tempdir().unwrap();
        let hours = crate::config::session_max_seconds(Some("240")).unwrap();
        let rp = Passkeys::new_at(Layout::in_config_home(dir.path()), 1060, 1_000)
            .with_idle_seconds(hours)
            .with_max_seconds(hours);
        quic::put_grant(&rp.layout, "code-reader", &git_reader, false).unwrap();
        let token = session_as(&rp, "Y29kZQ", "code-reader", Authority::Read, 1_000);
        assert_eq!(rp.lifetime(&git_reader), hours);
        let who = rp
            .identity(&token, 1_000 + SESSION_SECONDS + 3_600)
            .expect("a git reader's session outlives 12 h");
        assert_eq!(who.expires, 1_000 + 240 * 3_600);
    }

    /// ★ The idle bound ends a session no request has carried for that long, and a request
    /// restarts its clock; the absolute bound ends it however busy it is. Either way the
    /// session is DELETED, so a later request inside the window cannot find it again.
    #[test]
    fn an_idle_session_ends_and_a_busy_one_ends_at_the_absolute_bound() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060).with_idle_seconds(600);
        let token = session_for(&rp, "Y3JlZA", 1_000);
        assert!(
            rp.identity(&token, 1_599).is_some(),
            "inside the idle bound"
        );
        assert!(
            rp.identity(&token, 2_198).is_some(),
            "the last request restarted it"
        );
        assert!(
            rp.identity(&token, 2_799).is_none(),
            "600 s with no request"
        );
        assert!(
            rp.identity(&token, 2_200).is_none(),
            "deleted, not just refused"
        );

        let busy = session_for(&rp, "YnVzeQ", 1_000);
        let mut now = 1_000;
        while now < 1_000 + SESSION_SECONDS - 300 {
            now += 300;
            assert!(rp.identity(&busy, now).is_some(), "busy at {now}");
        }
        assert!(rp.identity(&busy, 1_000 + SESSION_SECONDS).is_none());
    }

    /// ★ A revocation is read from `passkeys.log`, so it reaches this server from another
    /// process; but a line written before this server started is history, and a line that
    /// ends sessions ends only the ones open when it is read, never one a later sign-in opens.
    #[test]
    fn the_log_ends_sessions_open_when_it_is_read_and_no_others() {
        let dir = tempfile::tempdir().unwrap();
        let layout = Layout::in_config_home(dir.path());
        std::fs::create_dir_all(layout.clients_json().parent().unwrap()).unwrap();
        let old = Enrolled {
            credential_id: "b2xk".to_string(),
            person: person_iri(&migrated_person_id("b2xk")),
            rp_id: RP_ID.to_string(),
            grants: vec!["brian".to_string()],
            label: "old".to_string(),
            public_key: "AAAA".to_string(),
            sign_count: 0,
        };
        record(&layout, REVOKED, &old, 0).unwrap();
        let rp = Passkeys::new(layout.clone(), 1060);
        let token = session_for(&rp, "b2xk", 10);
        assert!(
            rp.identity(&token, 11).is_some(),
            "a line from before this server started ends nothing"
        );

        let other = session_for(&rp, "b3RoZXI", 10);
        end_sessions(&layout, Which::Credential("b2xk"), 0).unwrap();
        assert!(rp.identity(&token, 12).is_none());
        assert!(
            rp.identity(&other, 12).is_some(),
            "only the passkey the line names"
        );
        let fresh = session_for(&rp, "b2xk", 13);
        assert!(rp.identity(&fresh, 14).is_some(), "a line is read once");

        // A half-written line is read when it is whole, and a replaced file from its start.
        append_line(
            &audit_log(&layout),
            "2026-10-17T00:00:00.000Z gonk:PasskeySessionsEnded ",
        )
        .unwrap();
        assert!(rp.identity(&fresh, 15).is_some());
        append_line(&audit_log(&layout), &format!("{}\n", passkey_iri("b2xk"))).unwrap();
        assert!(rp.identity(&fresh, 16).is_none());
        let again = session_for(&rp, "b2xk", 17);
        std::fs::write(audit_log(&layout), "").unwrap();
        assert!(rp.identity(&again, 18).is_some());
        record(&layout, REVOKED, &old, 0).unwrap();
        assert!(rp.identity(&again, 19).is_none());
    }

    /// ★ Minting challenges holds nothing (ledger #2804): past [`MAX_PENDING`] a challenge
    /// is still minted, and the FIRST one minted is still answerable — nothing is refused and
    /// nothing is evicted.
    #[test]
    fn past_any_bound_a_challenge_is_minted_and_none_is_evicted() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060);
        let first = rp.challenge(Purpose::Login, 0).unwrap();
        for _ in 0..4 * MAX_PENDING {
            rp.challenge(Purpose::Login, 0).unwrap();
            rp.challenge(Purpose::Register, 0).unwrap();
        }
        let last = rp.challenge(Purpose::Login, 0).unwrap();
        assert!(rp.state.lock().unwrap().answered.is_empty());
        assert!(rp.take_challenge(&first, Purpose::Login, 1).is_ok());
        assert!(rp.take_challenge(&last, Purpose::Login, 1).is_ok());
    }

    /// A challenge is believed only under THIS server's seal: another server's, one with a
    /// byte changed, and one with its purpose or expiry rewritten are all refused.
    #[test]
    fn a_challenge_sealed_elsewhere_or_altered_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060);
        let other = Passkeys::new(Layout::in_config_home(dir.path()), 1060);
        rp.challenge(Purpose::Login, 0).unwrap();
        let foreign = other.challenge(Purpose::Login, 0).unwrap();
        assert!(rp.take_challenge(&foreign, Purpose::Login, 1).is_err());
        let ours = URL_SAFE_NO_PAD
            .decode(rp.challenge(Purpose::Register, 0).unwrap())
            .unwrap();
        for at in [0, NONCE_BYTES, NONCE_BYTES + 1, SEALED_BYTES - 1] {
            let mut altered = ours.clone();
            altered[at] ^= if at == NONCE_BYTES { b'r' ^ b'l' } else { 1 };
            let altered = URL_SAFE_NO_PAD.encode(&altered);
            assert!(rp.take_challenge(&altered, Purpose::Login, 1).is_err());
            assert!(rp.take_challenge(&altered, Purpose::Register, 1).is_err());
        }
        for junk in ["", "AAAA", "not base64!"] {
            assert!(rp.take_challenge(junk, Purpose::Login, 1).is_err());
        }
        let ours = URL_SAFE_NO_PAD.encode(&ours);
        assert!(rp.take_challenge(&ours, Purpose::Register, 1).is_ok());
    }

    /// The answered set forgets a challenge once it has expired: it grows only with
    /// ceremonies answered inside one [`CHALLENGE_SECONDS`].
    #[test]
    fn an_answered_challenge_is_forgotten_once_it_expires() {
        let dir = tempfile::tempdir().unwrap();
        let rp = Passkeys::new(Layout::in_config_home(dir.path()), 1060);
        let c = rp.challenge(Purpose::Login, 0).unwrap();
        assert!(rp.take_challenge(&c, Purpose::Login, 1).is_ok());
        assert_eq!(rp.state.lock().unwrap().answered.len(), 1);
        let d = rp.challenge(Purpose::Login, CHALLENGE_SECONDS).unwrap();
        assert!(rp
            .take_challenge(&d, Purpose::Login, CHALLENGE_SECONDS + 1)
            .is_ok());
        assert_eq!(rp.state.lock().unwrap().answered.len(), 1);
    }
}
