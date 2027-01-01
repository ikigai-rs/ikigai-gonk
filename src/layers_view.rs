//! The Layers page: a person reads and posts layer traffic where they already look (ledger
//! [#1675](http://localhost:1062/l/default/item/1675)).
//!
//! ```toml
//! gonk.layers.view = "quic://ikigai-rs.dev:4434 ~/.ikigai/layers-client/brian"
//! ```
//!
//! One line names a layer host's door and the certificate directory of the identity the page
//! reads and posts AS (`client.crt`, `client.key` and the `server.crt` it pins, laid out as
//! `ikigai --cert-dir` expects). Read once, at start. Without it the page says it is not
//! configured and how to configure it.
//!
//! ```text
//! /layers                    urn:iki:gonk:page:layers                    Source  the first tab with unread entries, else the first
//! /layers/kind/{key}         urn:iki:gonk:page:layers:kind:{key}         Source  one tab: the layers of one kind
//! /layers/{layer}            urn:iki:gonk:page:layer:{layer}             Source  one layer: entries, or tuples and takes
//! /layers/~/wait             urn:iki:gonk:fragment:layers-wait           Source  an open page's short poll (layer=, after=, door=)
//! /layers/~/count            urn:iki:gonk:fragment:layers-count          Source  the header's unread count (seen=, open=, quiet=, kinds=)
//! /layers/{layer}/say        urn:iki:gonk:layers:say:{layer}             Sink    a form → one entry, said as the identity
//! /layers/{layer}/file/{id}  urn:iki:gonk:layers:file:{layer}:{id}       Source  a file entry's bytes, checked first
//! ```
//!
//! # ★ The identity is the CONFIGURED one, and nothing else in gonk can use it
//!
//! The door this view talks through ([`LayersView`]'s [`Door`]) is NOT mounted into gonk's
//! kernel: no `urn:layer:` name resolves through it from the socket, QUIC, a script or the
//! model. Only this module's endpoints call it, and only with names under [`PREFIXES`]
//! (`urn:layer:`, `urn:layers:`, `urn:collab:`, the three the hub's MCP entry overrides);
//! `Confined` refuses anything else before it leaves. It never falls back to gonk's own
//! machine identity: a `gonk.layer` binding's certificate directory is refused here
//! ([`check_not_a_binding`]), and the page posts only when the door says the identity is a
//! PERSON (`urn:layers:me`'s `kind`), so what Brian posts is stamped as Brian.
//!
//! # ★ Who may use the page: a signed-in passkey holding the page's own tokens
//!
//! gonk's HTTP face answers any process on this machine, and an anonymous loopback caller holds
//! the configured ledgers' tokens. The layers are someone's conversations, and a post here is
//! stamped as that someone, so neither half is anonymous: reading needs [`CAP_READ`] and
//! posting [`CAP_SAY`], which this server mints for NO anonymous caller. A passkey's grant
//! carries them (`grants.json`), the way `urn:cap:annotate` carries the Queue. A write is
//! a `POST` and passes the door's same-origin rule (`crate::doors::http_refusal`) like every
//! other write; another page's navigation keeps neither token (`crate::admit::FOREIGN_PAGE_KEEPS`).
//!
//! # ★ One long poll at the door, whatever the browser does
//!
//! A follower thread ([`LayersView::start`]) holds the one `urn:layers:feed after=<cursor>
//! wait=50` for every layer the identity may follow, and reads ONLY what an event says is new:
//! `entries after=<last seq read>`, never from 0 on every load (an entries page is O(entries)
//! at the door, and nothing is ever removed). Where it wants only the newest, it asks for them
//! (`entries last=N`). Every entries read goes through one reader, which follows a byte-budget
//! answer's truncation cursor (`layers:continueAfter`, ledger #4758). A page and its long poll
//! read this process's copy; an unreachable door is one banner ([`Snapshot::down`]), not an
//! error per read.
//!
//! # ★ An open page asks every three seconds, and holds nothing in between (ledger [#1705](http://localhost:1062/l/default/item/1705))
//!
//! The page's watcher asks [`WAIT_PATH`] [`LIVE_EVERY_SECS`] after it lands, and the answer
//! comes AT ONCE from this process's copy, carrying the next watcher. It used to be a long poll
//! that gonk held for up to 45 seconds: one of the browser's six HTTP/1.1 connections to this
//! origin per open Layers tab, so six open tabs left none for a click. A short poll holds none
//! between asks, and the cost is up to three seconds before a new entry shows, which a
//! conversation can afford. And it used to be a chain that a single failed ask (a network
//! error, gonk restarting) ended for good, silently; now `web/gonk.js` re-arms a failed ask
//! with a backoff (5 seconds, doubling, at most 60) and says so once, in words, in the page's
//! `#layers-reconnect` status, and stops with a sentence saying why when the answer is a
//! refusal no retry can fix (a 403 after gonk restarted and forgot the sign-in, a 404).
//!
//! # Unread
//!
//! Per viewer (the signed-in person's IRI) and per layer, the last feed position the viewer
//! was shown, kept in `<data home>/layers-view/cursors.json`: opening a layer, or a live update
//! arriving on its open page, moves it. The overview counts the events after it.
//!
//! ★ **A person adopts what its passkeys kept** (ledger #4436). Before people (ledger #4305)
//! the viewer was the signed-in PASSKEY's IRI, so both per-viewer stores (the cursors and
//! `subscription.json`) hold entries under passkey IRIs. A person with no entry, or a smaller
//! one, takes those of every passkey that names it ([`LayersView::adopt_former`]): the larger
//! cursor per layer, and the union of the subscriptions, where a feed the person already has
//! keeps the person's concepts. They are written under the person at the store's next save,
//! the passkeys' entries stay for an older gonk after a downgrade, and what was adopted is
//! marked in `cursors-adopted.json` and `subscription-adopted.json` beside them, so a feed the
//! person later unsubscribes from is not adopted again. A passkey IRI that no enrolled passkey
//! names is never read.
//!
//! ★ **The page's own events are not new** (ledger #5401). An event stamped with the page's
//! own identity (`urn:layers:me`) is not new to its viewer, on every layer: someone reading as
//! Brian does not need to be told what Brian did. The follower keeps the newest [`EVENTS_KEPT`]
//! feed events of each layer whose feed it reads ([`Kept`]: position, kind and principal, never
//! content), from the long poll's answer or, at start and after a post, the layer's own feed.
//! A position older than what is kept, or on a layer without the feed grant, counts as new as
//! before. The header, the tabs, each row and the total all count through
//! [`LayersView::unread`]'s one rule.
//!
//! # ★ One Inquiries row (ledger [#5401](http://localhost:1062/l/default/item/5401))
//!
//! For a reader of the inquiry views (`crate::inquiry`'s read token), the five layers the
//! inquiry client names are ONE row, "Inquiries": links to the waiting, spam and confirmed
//! pages, how many messages wait in the inquiry, holding and spam layers, and how many are new,
//! in words. A message is new when it is pending (a confirmed copy in spam is kept, not
//! waiting), arrived (`ik:seq`) after the viewer's cursor on its layer, and was not put there by
//! the page's own identity (`prov:wasAttributedTo`); opening the waiting page moves the inquiry
//! and holding cursors, the spam page the spam one. A removal, an example and an intent never
//! count. For any other viewer the five are neither listed nor counted; without the client,
//! and for a layer it does not name, every layer is its own row. The row carries numbers and
//! fixed words only. Each of the Waiting inquiries and Spam links carries its own new count in
//! its name, and the heading says "in spam" when every new one is spam (ledger #5499).
//!
//! # ★ The header's count: a short poll of this process's copy (ledger [#1700](http://localhost:1062/l/default/item/1700))
//!
//! Every gonk page a reader of the layers opens carries the unread total in its header's Layers
//! link ("Layers 3", named "Layers, 3 new"). It is [`COUNT_IRI`], polled at the Queue badge's
//! cadence (`crate::queue::BADGE_EVERY`, one request per open page whatever the number of
//! layers), and it reads ONLY this process's copy and the cursors: never the door, which the
//! follower alone reads. ⚠ **Not a long poll, on purpose.** A long poll on every page holds one
//! of the browser's six HTTP/1.1 connections to this origin per open tab for as long as it
//! waits, so six open gonk tabs would leave none for a click; a ten-second answer from memory
//! holds none. The cost is up to ten seconds of latency, which a header indicator can afford;
//! the open layer's own page polls every three seconds (above).
//!
//! # ★ Tabs by kind (ledger [#3883](http://localhost:1062/l/default/item/3883))
//!
//! The overview is a tabbed list: one tab per kind of layer ([`crate::layer_kinds`]: the
//! definition's `ik:layerKind`, named and ordered by the vocabulary) of which the viewer sees at
//! least one layer, and "Other" last for a layer whose definition names no kind. A tab is a
//! resource ([`KIND_PAGE_PATH`]) and a plain link in a `nav` labeled "Layer kinds",
//! `aria-current="page"` on the one shown, so the page works without a script. Each tab carries a
//! "new" mark when any of its layers has unread entries, and the mark comes from the header's
//! count (`kinds=1`), out of band: still one request per open page per poll.
//!
//! # ★ Public feeds without a configured identity (ledger [#3291](http://localhost:1062/l/default/item/3291))
//!
//! [`crate::feeds_join`] adds a second identity beside this view's, or instead of it. It reads
//! through a [`PublicReader`], which the view's door routes by layer name, so the one copy, the
//! cursors, the subscriptions and the pages stay as they are and only discovery and the follower
//! know that there are two doors. See that module for what the identity may do.
//!
//! # ★ Feeds (ledger [#3285](http://localhost:1062/l/default/item/3285))
//!
//! ```text
//! /feed            urn:iki:gonk:page:feed          Source  every feed the identity reads, Subscribe, the concept filter
//! /feed/subscribe  urn:iki:gonk:layers:subscribe   Sink    subscribe, unsubscribe or save a filter, for this viewer
//! /feed/ask        urn:iki:gonk:layers:ask         Sink    an ik:Question about a feed entry, in the viewer's own channel
//! /feed/join       urn:iki:gonk:feeds:join         Sink    join the host's public feeds ([`crate::feeds_join`])
//! /feed/leave      urn:iki:gonk:feeds:leave        Sink    delete that identity
//! ```
//!
//! A feed is a channel whose definition is typed `ik:Feed` (ikigai-layers 0.8, ledger #3284).
//!
//! - **A reader is found by asking, not by the manifest.** A feed's manifest names only its
//!   publishers, so that no answer counts its readers; a mount that does not name this identity
//!   is probed: a definition it may read and that is typed `ik:Feed` is a feed it reads.
//! - **Subscriptions are per viewer** (`{feed, concepts}` in `subscription.json`, beside the read
//!   cursors) and are never sent to the layer host. The door hears only what the one configured
//!   identity reads: the `concept=` of a filtered page, and which feeds the follower waits on.
//! - **The follower waits only on a feed somebody here subscribes to** ([`LayersView::followed`]),
//!   and an unsubscribed feed is not in that viewer's Layers view at all. ⚠ A first subscriber's
//!   feed joins the long poll when the one already in flight returns, so its first live update
//!   can take up to [`FEED_WAIT_SECS`]; the entries already published are read at once.
//! - **A filtered page reads the door** (`entries concept=`, which follows `skos:broader*`), so a
//!   narrow filter is not limited to the newest [`WINDOW`] of the whole feed. The poll and the
//!   unread counts answer from this process's copy and the scheme, so they count within the
//!   newest [`WINDOW`] entries.
//! - **A feed page is read-only, for every identity**, publishers included; a question about an
//!   entry goes to the viewer's own channel instead.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use ikigai_core::{
    ArgRef, ArgSpec, Description, Endpoint, EndpointSpace, Error, Exact, Invocation, Iri, ReprType,
    Representation, Request, Result, UriTemplate, Verb,
};
use ikigai_inquiry::Layers;
use oxigraph::io::{RdfFormat, RdfParser, RdfSerializer};
use oxigraph::model::{Literal, NamedNode, Term, Triple};
use sha2::{Digest, Sha256};

use crate::feeds_join::{PublicFeeds, CAP_JOIN, JOIN_IRI, JOIN_PATH, LEAVE_IRI, LEAVE_PATH};
use crate::layer::Door;
use crate::layer_kinds;
use crate::mount::{LazyMount, Target};
use crate::render::{self, element, envelope, wrap};
use crate::web::{self, Web};

/// The config key.
pub const KEY: &str = "gonk.layers.view";

/// The config key naming who else, besides the page's own identity, writes on this host's side
/// of a layer (ledger [#1856](http://localhost:1062/l/default/item/1856)):
///
/// ```toml
/// gonk.layers.local = "hub, plasma-gonk"
/// ```
///
/// A bare `ledger #N` in an entry one of them wrote links to this gonk's `default` ledger; in
/// anyone else's entry it names THEIR ledger and is shown as text ([`crate::render::layer_refs`]).
/// Default: nobody else, so only the page's own identity (`urn:layers:me`) counts as local.
/// See [`parse_local`].
pub const LOCAL_KEY: &str = "gonk.layers.local";

/// Reading the page, its short poll and a file: held by no anonymous caller.
pub const CAP_READ: &str = "urn:cap:gonk:layers:read";

/// Posting through the page, as the configured identity.
pub const CAP_SAY: &str = "urn:cap:gonk:layers:say";

/// The overview.
pub const PAGE_IRI: &str = "urn:iki:gonk:page:layers";
/// Its path.
pub const PAGE_PATH: &str = "/layers";
/// One layer's page.
pub const LAYER_PAGE_TEMPLATE: &str = "urn:iki:gonk:page:layer:{layer}";
/// One tab of the Layers page, the layers of one kind (ledger #3883).
pub const KIND_PAGE_TEMPLATE: &str = "urn:iki:gonk:page:layers:kind:{key}";
/// Its path.
pub const KIND_PAGE_PATH: &str = "/layers/kind/{key}";
/// What an open Layers page asks every few seconds.
pub const WAIT_IRI: &str = "urn:iki:gonk:fragment:layers-wait";
/// Its path: `~` is not a layer-name character, so no layer's page can shadow it.
pub const WAIT_PATH: &str = "/layers/~/wait";
/// The header's unread count.
pub const COUNT_IRI: &str = "urn:iki:gonk:fragment:layers-count";
/// Its path, beside the page's own poll.
pub const COUNT_PATH: &str = "/layers/~/count";
/// The say adapter.
pub const SAY_TEMPLATE: &str = "urn:iki:gonk:layers:say:{layer}";
/// A checked file download.
pub const FILE_TEMPLATE: &str = "urn:iki:gonk:layers:file:{layer}:{id}";
/// The Feeds page.
pub const FEEDS_IRI: &str = "urn:iki:gonk:page:feed";
/// Its path.
pub const FEEDS_PATH: &str = "/feed";
/// Subscribe, unsubscribe or save a concept filter.
pub const SUBSCRIBE_IRI: &str = "urn:iki:gonk:layers:subscribe";
/// Its path.
pub const SUBSCRIBE_PATH: &str = "/feed/subscribe";
/// A question about a feed entry, posted to the viewer's own channel.
pub const ASK_IRI: &str = "urn:iki:gonk:layers:ask";
/// Its path.
pub const ASK_PATH: &str = "/feed/ask";

/// The `Content-Security-Policy` a file download is served under: no script, no plugin, no
/// same-origin, nothing loaded, whatever the bytes are.
pub const FILE_CSP: &str = "sandbox; default-src 'none'";

/// The only names this view sends to its door.
pub const PREFIXES: [&str; 3] = ["urn:layer:", "urn:layers:", "urn:collab:"];

/// How long the follower's feed read asks the door to wait, in seconds: the brief's `wait=50`,
/// under the door's bound of 60.
pub const FEED_WAIT_SECS: u64 = 50;

/// How long an open Layers page waits between asks of gonk what changed: a SHORT poll of this
/// process's copy, answered at once (ledger [#1705](http://localhost:1062/l/default/item/1705)).
pub const LIVE_EVERY_SECS: u64 = 3;

/// The same while the door cannot be reached: nothing will change until it answers again.
pub const DOWN_EVERY_SECS: u64 = 15;

/// How many entries of a channel the page shows (and this process keeps), newest first.
pub const WINDOW: usize = 50;

/// How often the follower re-reads who the identity is and what it holds.
pub const REDISCOVER: Duration = Duration::from_secs(10 * 60);

/// How long a page waits for the FIRST read of the door before it renders what it has.
pub const FIRST_READ: Duration = Duration::from_secs(10);

/// The largest entries page asked for at once (the door's default).
const PAGE: u64 = 100;

/// How many pending tuples one read of a tuplespace asks for: the most the host answers.
const PENDING_LIMIT: u64 = 1000;

/// How many pages of pending tuples a catch-up reads (ledger #5401): past
/// `PENDING_LIMIT * PENDING_PAGES` (10,000) a layer's waiting count says "or more", and every
/// feed position after the newest one read counts as new.
const PENDING_PAGES: usize = 10;

/// Where [`LayersView::read_entries`] starts reading a layer's entries.
#[derive(Clone, Copy, Debug)]
enum Start {
    /// After this `ik:seq` (`after=`), a page of [`PAGE`] at a time.
    After(u64),
    /// The newest this many (`last=`, ikigai-layers 0.14.1), fewer than [`PAGE`]. A host
    /// that does not answer `last=` is paged from the start instead, keeping the newest this
    /// many ([`LayersView::read_entries`]).
    Last(usize),
}

/// The longest a file entry's bytes may be, decoded: the door's `MAX_ENTRY_MAX` (1 MiB).
const MAX_FILE_BYTES: usize = 1024 * 1024;

const IK: &str = "https://ikigai-rs.dev/ns#";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
const DCT_TITLE: &str = "http://purl.org/dc/terms/title";
const DCT_CREATED: &str = "http://purl.org/dc/terms/created";
const DCT_SUBJECT: &str = "http://purl.org/dc/terms/subject";
const PROV_ATTRIBUTED: &str = "http://www.w3.org/ns/prov#wasAttributedTo";
const PROV_USED: &str = "http://www.w3.org/ns/prov#used";
const PROV_ASSOCIATED: &str = "http://www.w3.org/ns/prov#wasAssociatedWith";
const PROV_ENDED: &str = "http://www.w3.org/ns/prov#endedAtTime";
const PROV_ACTIVITY: &str = "http://www.w3.org/ns/prov#Activity";
const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";
const XSD_NON_NEGATIVE: &str = "http://www.w3.org/2001/XMLSchema#nonNegativeInteger";
const PARTICIPANT_PREFIX: &str = "urn:collab:participant:";

fn ik(local: &str) -> String {
    format!("{IK}{local}")
}

// ------------------------------------------------------------------------------ config

/// One `gonk.layers.view` line, parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewConfig {
    /// The layer host's door and the identity presented there.
    pub target: Target,
    /// The principals besides the page's own identity whose entries are this host's own side
    /// ([`LOCAL_KEY`]): a bare `ledger #N` they write links to `default`. Set by the config from
    /// its own key, never from the view line.
    pub local: Vec<String>,
}

/// Parse `gonk.layers.view`: `<quic://host:port> <cert dir>`. `home` is `$HOME`, for `~/`.
///
/// ```
/// use ikigai_gonk::layers_view::parse;
/// let certs = tempfile::tempdir().unwrap();
/// for file in ["client.crt", "client.key", "server.crt"] {
///     std::fs::write(certs.path().join(file), "pem").unwrap();
/// }
/// let line = format!("quic://127.0.0.1:4434 {}", certs.path().display());
/// let view = parse(&line, std::path::Path::new("/home/u")).unwrap();
/// assert_eq!(view.target.to_string(), "quic://127.0.0.1:4434");
/// assert!(parse("quic://h:1", std::path::Path::new("/home/u")).is_err());
/// assert!(parse(&format!("/tmp/x.sock {}", certs.path().display()), std::path::Path::new("/")).is_err());
/// ```
///
/// # Errors
///
/// A field missing or extra, a door that is not `quic://host:port`, a certificate directory
/// that is not one or lacks one of its three files.
pub fn parse(line: &str, home: &Path) -> std::result::Result<ViewConfig, String> {
    let shape = "expected `<quic://host:port> <certificate directory>`";
    let words: Vec<&str> = line.split_whitespace().collect();
    let [url, dir] = words[..] else {
        return Err(format!("{KEY} `{line}`: {shape}"));
    };
    let Some(authority) = url.strip_prefix("quic://").filter(|a| a.contains(':')) else {
        return Err(format!(
            "{KEY} `{line}`: the door is `quic://host:port`, not `{url}`: a layer host is \
             reached over QUIC with the certificate of the identity this page reads and posts as"
        ));
    };
    let certs = crate::mount::expand_home(dir, home);
    if !certs.is_dir() {
        return Err(format!(
            "{KEY} `{line}`: {} is not a directory (the client.crt, client.key and server.crt \
             of the identity this page reads and posts as)",
            certs.display()
        ));
    }
    for file in ["client.crt", "client.key", "server.crt"] {
        if !certs.join(file).is_file() {
            return Err(format!(
                "{KEY} `{line}`: {} has no {file}; the directory is a certificate set as \
                 `ikigai --cert-dir` expects it (client.crt, client.key, server.crt)",
                certs.display()
            ));
        }
    }
    Ok(ViewConfig {
        target: Target::Quic {
            authority: authority.to_string(),
            certs,
        },
        local: Vec::new(),
    })
}

/// Parse [`LOCAL_KEY`]: participants separated by commas or spaces. A bare name is a layer
/// participant's, `urn:collab:participant:{name}`; a word holding a `:` is taken as the principal
/// IRI itself (a machine's `urn:iki:host:…`, say).
///
/// ```
/// use ikigai_gonk::layers_view::parse_local;
/// assert_eq!(
///     parse_local("hub, plasma-gonk urn:iki:host:plasma:gonk").unwrap(),
///     vec![
///         "urn:collab:participant:hub".to_string(),
///         "urn:collab:participant:plasma-gonk".to_string(),
///         "urn:iki:host:plasma:gonk".to_string(),
///     ]
/// );
/// assert!(parse_local("Hub").is_err());
/// assert!(parse_local("a b/c").is_err());
/// assert!(parse_local(" , ").is_err());
/// ```
///
/// # Errors
///
/// A word that is neither a participant's name (lowercase letters, digits, `-`, `_`) nor an
/// IRI, or a line naming nobody.
pub fn parse_local(line: &str) -> std::result::Result<Vec<String>, String> {
    let mut out = Vec::new();
    for word in line.split([',', ' ', '\t']).filter(|w| !w.is_empty()) {
        let principal = if word.contains(':') {
            Iri::parse(word)
                .map(|_| word.to_string())
                .map_err(|e| format!("{LOCAL_KEY} `{line}`: `{word}` is not an IRI: {e:?}"))?
        } else if word
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        {
            format!("{PARTICIPANT_PREFIX}{word}")
        } else {
            return Err(format!(
                "{LOCAL_KEY} `{line}`: `{word}` is not a participant's name (lowercase letters, \
                 digits, `-` and `_`, as in `urn:collab:participant:{{name}}`) or a principal's IRI"
            ));
        };
        if !out.contains(&principal) {
            out.push(principal);
        }
    }
    if out.is_empty() {
        return Err(format!(
            "{LOCAL_KEY} `{line}` names nobody; leave the line out for only the page's own \
             identity"
        ));
    }
    Ok(out)
}

/// Refuse a view whose certificates are a `gonk.layer` binding's: that is THIS SERVER's own
/// identity at the layer door, and a person's page never speaks as the server.
///
/// # Errors
///
/// When `view` presents the same certificate directory as one of `bindings`.
pub fn check_not_a_binding(
    view: &ViewConfig,
    bindings: &[crate::layer::Binding],
) -> std::result::Result<(), String> {
    let Target::Quic { certs, .. } = &view.target else {
        return Ok(());
    };
    let same = |other: &Path| {
        let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        canonical(certs) == canonical(other)
    };
    for binding in bindings {
        if let Target::Quic { certs: theirs, .. } = &binding.target {
            if same(theirs) {
                return Err(format!(
                    "{KEY}: {} is the certificate directory gonk.layer `{}` presents, which is \
                     THIS SERVER's identity at the layer door. The Layers page reads and posts as \
                     a person: name that person's certificate set",
                    certs.display(),
                    binding.layer
                ));
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------------------------ the door

/// A door that sends nothing outside [`PREFIXES`].
struct Confined(Arc<dyn Door>);

impl Door for Confined {
    fn call(&self, request: Request) -> std::result::Result<Representation, Error> {
        let target = request.target.as_str();
        if !PREFIXES.iter().any(|p| target.starts_with(p)) {
            return Err(Error::Denied(
                format!(
                    "the Layers page sends only names under {} to its door, not {target}",
                    PREFIXES.join(", ")
                )
                .into(),
            ));
        }
        self.0.call(request)
    }
}

/// `door`, confined to [`PREFIXES`] as this page's own door is: what another client of the same
/// door and identity (the inquiry client, [`crate::inquiry`]) sends through, so nothing outside
/// those names leaves through it either.
pub fn confined(door: Arc<dyn Door>) -> Arc<dyn Door> {
    Arc::new(Confined(door))
}

/// A door on `config`'s target, presenting its certificates: a [`LazyMount`], uncacheable, under
/// the layer bindings' short call deadline, that nothing dials until it is first called. The
/// Layers page dials two ([`LayersView::connect`]); the inquiry client ([`crate::inquiry`]) one
/// of its own, so a view's reads never queue behind the page's.
pub fn dial(config: &ViewConfig) -> Arc<dyn Door> {
    Arc::new(LazyMount::fresh(config.target.clone()).with_call_timeout(crate::layer::CALL_TIMEOUT))
}

/// The layer a name under `urn:layer:` is about.
fn layer_of(target: &str) -> Option<&str> {
    let rest = target.strip_prefix("urn:layer:")?;
    Some(rest.split(':').next().unwrap_or(rest))
}

/// A door that only reads: the joined identity's (ledger #3291). Its grant holds nothing but
/// `read` and `feed`, and this says so again here, so no post can reach the host under it.
struct ReadOnly(Arc<dyn Door>);

impl Door for ReadOnly {
    fn call(&self, request: Request) -> std::result::Result<Representation, Error> {
        if request.verb != Verb::Source {
            return Err(Error::Denied(
                "the identity that joined the public feeds only reads".into(),
            ));
        }
        self.0.call(request)
    }
}

/// The door behind a view with no identity of its own to read or post as.
struct NoOwnDoor;

impl Door for NoOwnDoor {
    fn call(&self, request: Request) -> std::result::Result<Representation, Error> {
        Err(Error::Denied(format!(
            "this server has no {KEY} line, and the identity that joined the public feeds does              not read {}",
            request.target.as_str()
        ).into()))
    }
}

/// The joined identity as a view reads it: two read-only doors, like the view's own, and the
/// layers it may add ([`crate::feeds_join`]).
pub struct PublicReader {
    door: Confined,
    feed_door: Confined,
    principal: String,
    layers: BTreeSet<String>,
    /// The layers actually read through this reader: public, and not already the view
    /// identity's. Decided at discovery, read by [`Routed`].
    routed: Mutex<BTreeSet<String>>,
    /// Whether this reader's follower is running.
    following: AtomicBool,
    /// Whether this reader's host answers `entries last=` as a host older than ikigai-layers
    /// 0.14.1 does (see [`LayersView::read_entries`]).
    no_last: AtomicBool,
}

impl PublicReader {
    /// A reader over two doors dialed with the joined identity's certificate.
    pub fn new(
        door: Arc<dyn Door>,
        feed: Arc<dyn Door>,
        principal: String,
        layers: BTreeSet<String>,
    ) -> Arc<PublicReader> {
        Arc::new(PublicReader {
            door: Confined(Arc::new(ReadOnly(door))),
            feed_door: Confined(Arc::new(ReadOnly(feed))),
            principal,
            layers,
            routed: Mutex::new(BTreeSet::new()),
            following: AtomicBool::new(false),
            no_last: AtomicBool::new(false),
        })
    }

    fn routes(&self, layer: &str) -> bool {
        lock(&self.routed).contains(layer)
    }
}

/// The joined reader a view holds, shared with its door.
type PublicSlot = Arc<Mutex<Option<Arc<PublicReader>>>>;

/// The view's door: a layer the joined identity reads goes through it, and everything else
/// through the view's own identity. One door, so the one copy, its cursors and the pages need
/// not know which identity read what.
struct Routed {
    own: Arc<dyn Door>,
    public: PublicSlot,
}

impl Door for Routed {
    fn call(&self, request: Request) -> std::result::Result<Representation, Error> {
        let reader = lock(&self.public).clone();
        if let Some(reader) = reader {
            if layer_of(request.target.as_str()).is_some_and(|l| reader.routes(l)) {
                return reader.door.call(request);
            }
        }
        self.own.call(request)
    }
}

fn get(iri: &str, args: &[(&str, String)]) -> Request {
    let mut request = Request::new(
        Verb::Source,
        Iri::parse(iri).unwrap_or_else(|_| panic!("a layer IRI: {iri}")),
    );
    for (name, value) in args {
        request = request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec()));
    }
    request
}

fn text(representation: &Representation) -> String {
    String::from_utf8_lossy(&representation.bytes).into_owned()
}

pub(crate) fn json(
    representation: &Representation,
) -> std::result::Result<serde_json::Value, String> {
    serde_json::from_slice(&representation.bytes).map_err(|e| format!("not JSON: {e}"))
}

// ------------------------------------------------------------------------------ the data

/// A layer's access model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Model {
    /// Append-only entries.
    Channel,
    /// Tuples, taken atomically, with receipts.
    Tuplespace,
    /// A model this page does not know.
    Other(String),
}

/// What the identity holds on one layer, and what the layer is.
#[derive(Debug, Clone)]
pub struct LayerInfo {
    /// `urn:layer:{name}`.
    pub name: String,
    /// The definition's `rdfs:label`, or the name.
    pub label: String,
    /// The definition's `ik:layerModel`.
    pub model: Model,
    /// The verbs the identity's collaborations grant it here.
    pub verbs: BTreeSet<String>,
    /// A feed layer's SKOS scheme; `None` for every other layer.
    pub feed: Option<Scheme>,
    /// Whether the host's definition says this feed is public (`public = true`).
    pub public: bool,
    /// The definition's `ik:layerKind`: a concept of `ik:LayerKinds`, or `None` when it names
    /// none (ledger #3883, [`crate::layer_kinds`]).
    pub kind: Option<String>,
}

impl LayerInfo {
    fn holds(&self, verb: &str) -> bool {
        self.verbs.contains(verb)
    }

    fn is_feed(&self) -> bool {
        self.feed.is_some()
    }
}

/// A feed's SKOS concept scheme, as `urn:layer:{feed}:scheme` answers it.
#[derive(Debug, Clone, Default)]
pub struct Scheme {
    /// Its concepts, by notation.
    pub concepts: Vec<Concept>,
}

/// One concept of a [`Scheme`].
#[derive(Debug, Clone)]
pub struct Concept {
    /// Its IRI.
    pub iri: String,
    /// `skos:prefLabel`.
    pub label: String,
    /// `skos:broader`.
    pub broader: Vec<String>,
}

impl Scheme {
    fn has(&self, iri: &str) -> bool {
        self.concepts.iter().any(|c| c.iri == iri)
    }

    /// Whether one of `subjects` is one of `wanted` or under one through `skos:broader*`.
    fn covers(&self, wanted: &[String], subjects: &[String]) -> bool {
        subjects.iter().any(|subject| {
            let mut seen = BTreeSet::new();
            let mut stack = vec![subject.as_str()];
            while let Some(iri) = stack.pop() {
                if !seen.insert(iri) {
                    continue;
                }
                if wanted.iter().any(|w| w == iri) {
                    return true;
                }
                if let Some(concept) = self.concepts.iter().find(|c| c.iri == iri) {
                    stack.extend(concept.broader.iter().map(String::as_str));
                }
            }
            false
        })
    }
}

/// A file entry's description: never its bytes, which are read at download.
#[derive(Debug, Clone)]
pub struct FileMeta {
    /// `ik:fileName`.
    pub name: String,
    /// `ik:mediaType`.
    pub media_type: String,
    /// `ik:contentHash`, `sha256:<hex>`.
    pub hash: String,
    /// `ik:byteSize`.
    pub size: Option<u64>,
}

/// One entry of a channel, or one tuple of a tuplespace.
#[derive(Debug, Clone)]
pub struct Entry {
    /// Its IRI.
    pub iri: String,
    /// The last segment of the IRI.
    pub id: String,
    /// `ik:seq`.
    pub seq: u64,
    /// The local name of its `rdf:type`.
    pub kind: String,
    /// `prov:wasAttributedTo`.
    pub who: String,
    /// `dcterms:created`.
    pub created: String,
    /// `dcterms:title`.
    pub title: Option<String>,
    /// `ik:body`, or a tuple's `ik:brief` or `ik:note`.
    pub body: Option<String>,
    /// `ik:repository`.
    pub repository: Option<String>,
    /// `ik:severity`'s local name.
    pub severity: Option<String>,
    /// `ik:inReplyTo`.
    pub in_reply_to: Option<String>,
    /// `ik:supersedes`.
    pub supersedes: Option<String>,
    /// `ik:addressedTo` (a tuple).
    pub addressed_to: Option<String>,
    /// `ik:offer` (a report on a tuple).
    pub offer: Option<String>,
    /// A file entry's description.
    pub file: Option<FileMeta>,
    /// `dcterms:subject`: a feed entry's concepts, or the feed entry a question is about.
    pub subjects: Vec<String>,
}

/// One take in a tuplespace.
#[derive(Debug, Clone)]
pub struct Receipt {
    /// The receipt's IRI.
    pub iri: String,
    /// `ik:seq`: the take's place in the feed.
    pub seq: u64,
    /// `prov:wasAssociatedWith`.
    pub taker: String,
    /// `prov:endedAtTime`.
    pub ended: String,
    /// `prov:used`: the tuple taken.
    pub tuple: String,
    /// The tuple's title, when the receipt carries it.
    pub title: Option<String>,
    /// The tuple's `ik:offer`, when the receipt carries it (a report on an offer).
    pub offer: Option<String>,
}

/// One layer as this process has read it.
#[derive(Debug, Clone)]
pub struct LayerView {
    /// What it is and what the identity holds.
    pub info: LayerInfo,
    /// The last feed position read.
    pub last: u64,
    /// Whether it has been read at all since it was discovered.
    pub synced: bool,
    /// A channel's newest entries, ascending by `seq`, at most [`WINDOW`].
    pub entries: Vec<Entry>,
    /// A tuplespace's pending tuples, ascending: all of them when [`LayerView::whole`].
    pub tuples: Vec<Entry>,
    /// Whether `tuples` holds every pending tuple (ledger #5401): false past the bound a
    /// catch-up reads, and before the first read.
    pub whole: bool,
    /// A tuplespace's recent takes, ascending.
    pub receipts: Vec<Receipt>,
    /// The layer's newest feed events, who did what, kept to count (ledger #5401).
    pub events: Kept,
}

/// How many feed events of each layer this process keeps to count (ledger #5401): one feed
/// page at the door (ikigai-layers' `MAX_EVENTS`). A cursor older than the oldest kept event
/// counts the events it cannot see as new, as before: never "nothing new" for the unknown.
pub const EVENTS_KEPT: usize = 1000;

/// One feed event, as the feed names it: no content, only who did what to which IRI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedEvent {
    /// Its place in the layer's feed.
    pub seq: u64,
    /// The principal that did it.
    pub by: String,
}

/// A layer's newest feed events: every event after `after` up to `to`, at most
/// [`EVENTS_KEPT`], ascending. `None` when nothing is known (no feed grant, not read yet).
#[derive(Debug, Clone, Default)]
pub struct Kept {
    /// The range kept, `(after, to]`.
    pub range: Option<(u64, u64)>,
    /// The events in it.
    pub events: Vec<FeedEvent>,
}

impl Kept {
    /// Keep `read`, every event of `(from, to]`: added to what is kept when it adjoins it, in
    /// place of it when it does not.
    fn keep(&mut self, from: u64, to: u64, read: Vec<FeedEvent>) {
        if to <= from {
            return;
        }
        match self.range {
            Some((after, top)) if from >= after && from <= top => {
                self.events
                    .extend(read.into_iter().filter(|e| e.seq > top && e.seq <= to));
                self.range = Some((after, top.max(to)));
            }
            _ => {
                self.events = read
                    .into_iter()
                    .filter(|e| e.seq > from && e.seq <= to)
                    .collect();
                self.range = Some((from, to));
            }
        }
        self.events.sort_by_key(|e| e.seq);
        self.events.dedup_by_key(|e| e.seq);
        let excess = self.events.len().saturating_sub(EVENTS_KEPT);
        if excess > 0 {
            let dropped = self.events[excess - 1].seq;
            self.events.drain(..excess);
            if let Some((after, _)) = &mut self.range {
                *after = dropped;
            }
        }
    }

    /// How many of `(seen, last]` are new to the page's identity `me` (ledger #5401): every
    /// position but the kept events stamped with `me`. A position nothing is known about, read
    /// short or past what is kept, counts as new: never "nothing new" for the unknown.
    fn new_after(&self, seen: u64, last: u64, me: Option<&str>) -> u64 {
        if last <= seen {
            return 0;
        }
        let Some(me) = me else {
            return last - seen;
        };
        let mine = self
            .events
            .iter()
            .filter(|e| e.seq > seen && e.seq <= last && e.by == me)
            .count() as u64;
        (last - seen).saturating_sub(mine)
    }
}

/// The feed events of a feed answer's `events`, of `layer` when it names one.
fn feed_events(body: &serde_json::Value, layer: Option<&str>) -> Vec<FeedEvent> {
    body["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| layer.is_none_or(|l| e["layer"].as_str().is_none_or(|n| n == l)))
        .filter_map(|e| {
            Some(FeedEvent {
                seq: e["seq"].as_u64()?,
                by: e["by"].as_str()?.to_string(),
            })
        })
        .collect()
}

/// Who the door says the identity is (`urn:layers:me`).
#[derive(Debug, Clone)]
pub struct Me {
    /// The principal the door minted.
    pub principal: String,
    /// `person`, `agent`, `machine` or `other`.
    pub kind: Option<String>,
}

/// What a page renders: a copy, taken under the lock and released before rendering.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// Who the identity is, once read.
    pub me: Option<Me>,
    /// Every layer the identity may read, by name.
    pub layers: BTreeMap<String, LayerView>,
    /// Whether the door has been read once.
    pub discovered: bool,
    /// Why the door cannot be reached, when it cannot.
    pub down: Option<String>,
    /// Bumped on every change.
    pub epoch: u64,
}

// ------------------------------------------------------------------------------ cursors

/// Viewer → key (a layer, or a feed) → what that viewer keeps there.
type ViewerMap<V> = BTreeMap<String, BTreeMap<String, V>>;

/// What a person took over from the passkeys it was known by before people (ledger #4436).
///
/// Since people (ledger #4305) a signed-in request names the PERSON, so each person adopts
/// what its passkeys kept under their passkey IRIs, the way a dispatcher cursor is adopted
/// ([`crate::dispatch::space_with_former`]). Only the passkeys `former` names are read:
/// a passkey IRI no enrolled passkey names is never moved. The passkeys' own entries stay in
/// the file, for an older gonk after a downgrade.
///
/// Each adoption is marked with the passkey's entry as it was adopted, beside the store, once
/// the store has saved the person's entries (until then a restart adopts again, to the same
/// result). A later start takes only what changed in that passkey's entry since (an older gonk
/// moved it after a downgrade), so a feed the person unsubscribed from stays unsubscribed.
struct Adopted<V> {
    path: Option<PathBuf>,
    former: Former,
    /// Person → passkey IRI → that passkey's entry as it was last adopted.
    marks: ViewerMap<BTreeMap<String, V>>,
    /// The viewers already looked at by this process.
    checked: BTreeSet<String>,
    unsaved: bool,
}

/// The principals a viewer was known by before people: [`crate::dispatch::Former`].
pub type Former = crate::dispatch::Former;

fn no_former() -> Former {
    Arc::new(|_: &str| Vec::new())
}

impl<V> Adopted<V>
where
    V: Clone + PartialEq + serde::Serialize + serde::de::DeserializeOwned,
{
    fn open(path: Option<PathBuf>) -> Adopted<V> {
        let marks = path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Adopted {
            path,
            former: no_former(),
            marks,
            checked: BTreeSet::new(),
            unsaved: false,
        }
    }

    fn follow(&mut self, former: Former) {
        self.former = former;
        self.checked.clear();
    }

    /// Give `viewer` what its former principals keep in `map` that it has not adopted yet,
    /// `merge`d into an entry it already has (`mine`, `theirs`).
    fn adopt(&mut self, map: &mut ViewerMap<V>, viewer: &str, merge: fn(&mut V, &V)) {
        if !self.checked.insert(viewer.to_string()) {
            return;
        }
        for old in (self.former)(viewer) {
            if old == viewer {
                continue;
            }
            let Some(theirs) = map.get(&old).cloned() else {
                continue;
            };
            let marked = self.marks.get(viewer).and_then(|m| m.get(&old)).cloned();
            if marked.as_ref() == Some(&theirs) {
                continue;
            }
            let mine = map.entry(viewer.to_string()).or_default();
            for (key, value) in &theirs {
                if marked.as_ref().and_then(|m| m.get(key)) == Some(value) {
                    continue;
                }
                match mine.get_mut(key) {
                    Some(held) => merge(held, value),
                    None => {
                        mine.insert(key.clone(), value.clone());
                    }
                }
            }
            self.marks
                .entry(viewer.to_string())
                .or_default()
                .insert(old, theirs);
            self.unsaved = true;
        }
    }

    /// Mark what was adopted, once the store has saved it.
    fn saved(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        if !self.unsaved {
            return;
        }
        match write_atomically(
            path,
            &serde_json::to_vec_pretty(&self.marks).unwrap_or_default(),
        ) {
            Ok(()) => self.unsaved = false,
            Err(e) => eprintln!(
                "gonk: layers view: cannot save what people adopted to {}: {e}",
                path.display()
            ),
        }
    }
}

/// The store and what its people adopted, under one lock.
struct Keyed<V> {
    map: ViewerMap<V>,
    adopted: Adopted<V>,
}

impl<V> Keyed<V>
where
    V: Clone + PartialEq + serde::Serialize + serde::de::DeserializeOwned,
{
    fn ready(&mut self, viewer: &str, merge: fn(&mut V, &V)) {
        self.adopted.adopt(&mut self.map, viewer, merge);
    }
}

fn adopted_path(path: &Option<PathBuf>, name: &str) -> Option<PathBuf> {
    path.as_ref().map(|p| p.with_file_name(name))
}

/// A cursor two principals kept: the larger.
fn larger(mine: &mut u64, theirs: &u64) {
    *mine = (*mine).max(*theirs);
}

/// A feed both subscribe to: the person keeps its own concepts.
fn keep_mine(_: &mut Vec<String>, _: &Vec<String>) {}

/// How a long poll at the feed door ended.
enum Polled {
    /// With an answer, or nothing to poll.
    Answered,
    /// Refused as a conflict: a cursor past a layer's end. Polled again only after a wait.
    Refused,
}

/// The per-viewer, per-layer feed position each viewer was last shown.
struct Cursors {
    path: Option<PathBuf>,
    map: Mutex<Keyed<u64>>,
}

impl Cursors {
    fn open(path: Option<PathBuf>) -> Cursors {
        let map = path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let adopted = Adopted::open(adopted_path(&path, "cursors-adopted.json"));
        Cursors {
            path,
            map: Mutex::new(Keyed { map, adopted }),
        }
    }

    fn follow(&self, former: Former) {
        lock(&self.map).adopted.follow(former);
    }

    fn get(&self, viewer: &str, layer: &str) -> u64 {
        let mut keyed = lock(&self.map);
        keyed.ready(viewer, larger);
        keyed
            .map
            .get(viewer)
            .and_then(|m| m.get(layer))
            .copied()
            .unwrap_or(0)
    }

    /// Move `viewer`'s cursor on `layer` to `seq`. A cursor past the layer's end (a restored
    /// host) is pulled back to it.
    fn set(&self, viewer: &str, layer: &str, seq: u64) {
        let mut keyed = lock(&self.map);
        keyed.ready(viewer, larger);
        let slot = keyed
            .map
            .entry(viewer.to_string())
            .or_default()
            .entry(layer.to_string())
            .or_insert(0);
        if *slot == seq {
            return;
        }
        *slot = seq;
        Cursors::save(self.path.as_deref(), &mut keyed);
    }

    /// Every viewer's cursor on `layer` back to 0 (ledger #5406): its host came back at an
    /// earlier position, so what a cursor passed on the old numbering says nothing of the new
    /// one. Everything kept of the layer counts as new again rather than a waiting message
    /// being missed.
    fn rebase(&self, layer: &str) {
        let mut keyed = lock(&self.map);
        let mut moved = false;
        for cursors in keyed.map.values_mut() {
            if let Some(slot) = cursors.get_mut(layer) {
                moved |= *slot != 0;
                *slot = 0;
            }
        }
        if moved {
            Cursors::save(self.path.as_deref(), &mut keyed);
        }
    }

    fn save(path: Option<&Path>, keyed: &mut Keyed<u64>) {
        if let Some(path) = path {
            // Best effort, and said when it fails: an unread marker is a convenience, and a page
            // must not fail because its directory is read-only.
            match write_atomically(
                path,
                &serde_json::to_vec_pretty(&keyed.map).unwrap_or_default(),
            ) {
                Ok(()) => keyed.adopted.saved(),
                Err(e) => eprintln!(
                    "gonk: layers view: cannot save the unread cursors to {}: {e}",
                    path.display()
                ),
            }
        }
    }
}

// ------------------------------------------------------------------------------ subscriptions

/// Viewer → feed → the concepts the viewer filters it by (none: the whole feed).
type SubscriptionMap = ViewerMap<Vec<String>>;

/// Who subscribes to which feed, kept beside the cursors and never sent to the layer host.
struct Subscriptions {
    path: Option<PathBuf>,
    map: Mutex<Keyed<Vec<String>>>,
}

impl Subscriptions {
    fn open(path: Option<PathBuf>) -> Subscriptions {
        let map = path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .map(|json| Subscriptions::parse(&json))
            .unwrap_or_default();
        let adopted = Adopted::open(adopted_path(&path, "subscription-adopted.json"));
        Subscriptions {
            path,
            map: Mutex::new(Keyed { map, adopted }),
        }
    }

    fn follow(&self, former: Former) {
        lock(&self.map).adopted.follow(former);
    }

    fn parse(json: &serde_json::Value) -> SubscriptionMap {
        let mut map = SubscriptionMap::new();
        for (viewer, rows) in json.as_object().into_iter().flatten() {
            let feeds = map.entry(viewer.clone()).or_default();
            for row in rows.as_array().into_iter().flatten() {
                let Some(feed) = row["feed"].as_str() else {
                    continue;
                };
                let concepts = row["concepts"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c.as_str().map(str::to_string))
                    .collect();
                feeds.insert(feed.to_string(), concepts);
            }
        }
        map
    }

    fn get(&self, viewer: &str, feed: &str) -> Option<Vec<String>> {
        let mut keyed = lock(&self.map);
        keyed.ready(viewer, keep_mine);
        keyed.map.get(viewer)?.get(feed).cloned()
    }

    fn anyone(&self, feed: &str) -> bool {
        lock(&self.map).map.values().any(|f| f.contains_key(feed))
    }

    /// Change `viewer`'s subscriptions, saved before it takes effect: unlike an unread marker, a
    /// subscription that would vanish at the next restart is refused rather than kept quietly.
    fn change(
        &self,
        viewer: &str,
        update: impl FnOnce(&mut BTreeMap<String, Vec<String>>),
    ) -> Result<()> {
        let mut keyed = lock(&self.map);
        keyed.ready(viewer, keep_mine);
        let mut next = keyed.map.clone();
        update(next.entry(viewer.to_string()).or_default());
        if let Some(path) = &self.path {
            let rows: BTreeMap<&String, Vec<serde_json::Value>> = next
                .iter()
                .map(|(viewer, feeds)| {
                    let rows = feeds
                        .iter()
                        .map(|(feed, concepts)| {
                            serde_json::json!({ "feed": feed, "concepts": concepts })
                        })
                        .collect();
                    (viewer, rows)
                })
                .collect();
            write_atomically(path, &serde_json::to_vec_pretty(&rows).unwrap_or_default()).map_err(
                |e| {
                    Error::Endpoint(format!(
                        "the subscription could not be saved to {}: {e}",
                        path.display()
                    ))
                },
            )?;
        }
        keyed.map = next;
        keyed.adopted.saved();
        Ok(())
    }
}

fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, path)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

// ------------------------------------------------------------------------------ the view

/// The Layers page's state: one door, one follower, one copy of what was read.
pub struct LayersView {
    /// Whether this view has an identity of its own ([`KEY`]); `false` is a view of the joined
    /// identity alone ([`LayersView::public_only`]).
    own: bool,
    public: PublicSlot,
    door: Confined,
    /// The follower's long poll, on a door of its own: a QUIC door answers the calls on one
    /// connection ONE AT A TIME (ikigai-quic's `serve_bounded`), so a 50-second feed read on
    /// the same connection would hold every post and download behind it past their deadline.
    feed_door: Confined,
    origin: String,
    feed_wait: u64,
    post_read_timeout: Duration,
    cursors: Cursors,
    subscriptions: Subscriptions,
    /// A filtered feed's newest entries, by (feed, concepts), as read at the feed position
    /// held beside them: one read per filter per publish, whoever asks.
    filtered: Mutex<FilteredEntries>,
    state: Mutex<Snapshot>,
    discovered_at: Mutex<Option<Instant>>,
    changed: Condvar,
    started: AtomicBool,
    /// Serializes reads of the door that change the copy (the follower's, a post's catch-up).
    sync: Mutex<()>,
    /// Who else writes on this host's side ([`LOCAL_KEY`]).
    local: Mutex<BTreeSet<String>>,
    /// Whether the view's own host answers `entries last=` as a host older than ikigai-layers
    /// 0.14.1 does (see [`LayersView::read_entries`]). Decided once, for the process.
    no_last: AtomicBool,
    /// How far a catch-up reads a tuplespace's pending tuples: pages of this many, at most
    /// this many pages ([`PENDING_LIMIT`], [`PENDING_PAGES`]; ledger #5401).
    pending_bound: Mutex<(u64, usize)>,
    /// This copy's random id, chosen when it is made: `/rev/feed` folds it in ([`FeedsRev`]),
    /// so a `feeds leave` then `feeds join`, whose fresh copy counts its epoch from 0 again,
    /// still reads as a change (ledger #5080).
    copy: u64,
}

/// (feed, concepts) → (the feed position they were read at, the newest entries matching).
type FilteredEntries = BTreeMap<(String, Vec<String>), (u64, Vec<Entry>)>;

/// How many filters [`LayersView::filtered`] remembers before it starts over.
const FILTERS_KEPT: usize = 256;

/// How a test sizes the waits.
#[derive(Debug, Clone, Copy)]
pub struct Waits {
    /// The follower's `wait=` at the door, in seconds.
    pub feed_secs: u64,
}

impl Default for Waits {
    fn default() -> Waits {
        Waits {
            feed_secs: FEED_WAIT_SECS,
        }
    }
}

impl LayersView {
    /// Read a tuplespace's pending tuples `limit` at a time, at most `pages` pages, in place of
    /// [`PENDING_LIMIT`] and [`PENDING_PAGES`]: for tests of what a count says past that bound
    /// without writing 10,000 messages (ledger #5401).
    #[doc(hidden)]
    pub fn bound_pending(&self, limit: u64, pages: usize) {
        *lock(&self.pending_bound) = (limit.max(1), pages.max(1));
    }

    /// A view over `door`, named `origin` in what the page says. `cursors` is where the unread
    /// cursors are kept (`None`: in memory only).
    pub fn new(
        door: Arc<dyn Door>,
        origin: String,
        cursors: Option<PathBuf>,
        waits: Waits,
    ) -> Arc<LayersView> {
        LayersView::with_feed_door(Arc::clone(&door), door, origin, cursors, waits)
    }

    /// [`LayersView::new`], with the follower's long poll on `feed`, a door of its own.
    pub fn with_feed_door(
        door: Arc<dyn Door>,
        feed: Arc<dyn Door>,
        origin: String,
        cursors: Option<PathBuf>,
        waits: Waits,
    ) -> Arc<LayersView> {
        Self::with_feed_door_and_post_timeout(
            door,
            feed,
            origin,
            cursors,
            waits,
            crate::layer::CALL_TIMEOUT,
        )
    }

    /// Like [`Self::with_feed_door`], with an explicit catch-up deadline for tests.
    #[doc(hidden)]
    pub fn with_feed_door_and_post_timeout(
        door: Arc<dyn Door>,
        feed: Arc<dyn Door>,
        origin: String,
        cursors: Option<PathBuf>,
        waits: Waits,
        post_read_timeout: Duration,
    ) -> Arc<LayersView> {
        Self::assemble(true, door, feed, origin, cursors, waits, post_read_timeout)
    }

    /// A view of the joined identity alone: there is no [`KEY`] line, so every layer it shows
    /// is one `reader` reads.
    pub(crate) fn public_only(
        reader: Arc<PublicReader>,
        origin: String,
        cursors: Option<PathBuf>,
        waits: Waits,
    ) -> Arc<LayersView> {
        let none: Arc<dyn Door> = Arc::new(NoOwnDoor);
        let view = Self::assemble(
            false,
            Arc::clone(&none),
            none,
            origin,
            cursors,
            waits,
            crate::layer::CALL_TIMEOUT,
        );
        view.attach_public(reader);
        view
    }

    fn assemble(
        own: bool,
        door: Arc<dyn Door>,
        feed: Arc<dyn Door>,
        origin: String,
        cursors: Option<PathBuf>,
        waits: Waits,
        post_read_timeout: Duration,
    ) -> Arc<LayersView> {
        let subscriptions = cursors
            .as_ref()
            .map(|path| path.with_file_name("subscription.json"));
        let public = PublicSlot::default();
        Arc::new(LayersView {
            own,
            door: Confined(Arc::new(Routed {
                own: door,
                public: Arc::clone(&public),
            })),
            public,
            feed_door: Confined(feed),
            origin,
            feed_wait: waits.feed_secs.min(60),
            post_read_timeout,
            cursors: Cursors::open(cursors),
            subscriptions: Subscriptions::open(subscriptions),
            filtered: Mutex::new(FilteredEntries::new()),
            state: Mutex::new(Snapshot::default()),
            discovered_at: Mutex::new(None),
            changed: Condvar::new(),
            started: AtomicBool::new(false),
            sync: Mutex::new(()),
            local: Mutex::new(BTreeSet::new()),
            no_last: AtomicBool::new(false),
            pending_bound: Mutex::new((PENDING_LIMIT, PENDING_PAGES)),
            copy: {
                let mut bytes = [0u8; 8];
                getrandom::fill(&mut bytes).expect("the operating system's random source");
                u64::from_le_bytes(bytes)
            },
        })
    }

    /// The view `gonk.layers.view` configures: two [`LazyMount`]s on its door (one for the
    /// follower's long poll, one for everything else), uncacheable, under the layer bindings'
    /// short call deadline, that nothing dials until the page is first used.
    pub fn connect(config: &ViewConfig, cursors: Option<PathBuf>) -> Arc<LayersView> {
        let view = LayersView::with_feed_door(
            dial(config),
            dial(config),
            config.target.to_string(),
            cursors,
            Waits::default(),
        );
        view.treat_as_local(config.local.iter().cloned());
        view
    }

    /// Count `principals` as this host's own side of every layer, beside the page's own
    /// identity ([`LOCAL_KEY`]): a bare `ledger #N` in an entry one of them wrote links to
    /// `default`.
    pub fn treat_as_local(&self, principals: impl IntoIterator<Item = String>) {
        lock(&self.local).extend(principals);
    }

    /// Let each person adopt the unread cursors and feed subscriptions its passkeys kept
    /// before people (ledger #4436): `former` names a viewer's former principals, as
    /// [`crate::identity::former_principals`] does. Without it a viewer adopts nothing.
    pub fn adopt_former(&self, former: Former) {
        self.cursors.follow(Arc::clone(&former));
        self.subscriptions.follow(former);
    }

    /// The last feed position of `layer` that `viewer` was shown (0: none): what the unread
    /// count starts after.
    pub fn cursor(&self, viewer: &str, layer: &str) -> u64 {
        self.cursors.get(viewer, layer)
    }

    /// The concepts `viewer` filters `feed` by (empty: the whole feed), or `None` when the
    /// viewer does not subscribe to it.
    pub fn subscription(&self, viewer: &str, feed: &str) -> Option<Vec<String>> {
        self.subscriptions.get(viewer, feed)
    }

    /// The door, as the page names it.
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// Start the follower, once. Called by the first page that needs the copy.
    pub fn start(self: &Arc<Self>) {
        if !self.started.swap(true, Ordering::SeqCst) {
            let view = Arc::clone(self);
            std::thread::Builder::new()
                .name("gonk-layers-view".to_string())
                .spawn(move || view.follow())
                .expect("a thread for the layers follower");
        }
        self.follow_public();
    }

    /// Read the public feeds this view's identity lacks through `reader` from now on.
    pub(crate) fn attach_public(self: &Arc<Self>, reader: Arc<PublicReader>) {
        *lock(&self.public) = Some(reader);
        *lock(&self.discovered_at) = None;
        if self.started.load(Ordering::SeqCst) {
            self.follow_public();
        }
    }

    /// Stop reading with the joined identity, and forget what only it read.
    pub(crate) fn detach_public(&self) {
        let Some(reader) = lock(&self.public).take() else {
            return;
        };
        let routed = std::mem::take(&mut *lock(&reader.routed));
        self.changed_with(|s| {
            for name in &routed {
                s.layers.remove(name);
            }
            !routed.is_empty()
        });
        *lock(&self.discovered_at) = None;
    }

    /// Whether the door has been read and the joined identity reads nothing there any more.
    pub(crate) fn public_lapsed(&self) -> bool {
        let reader = lock(&self.public).clone();
        let reads = reader.is_none_or(|r| !lock(&r.routed).is_empty());
        !reads && lock(&self.state).discovered
    }

    /// Whether this view's own identity is on `host` and reads a feed that host says is public:
    /// then there is nothing a joined identity could add from there.
    pub(crate) fn reads_public_at(&self, host: &str) -> bool {
        self.own
            && crate::feeds_join::host_of(&self.origin).as_deref() == Some(host)
            && lock(&self.state)
                .layers
                .values()
                .any(|l| l.info.is_feed() && l.info.public)
    }

    /// Start the joined reader's follower, once per reader.
    fn follow_public(self: &Arc<Self>) {
        let Some(reader) = lock(&self.public).clone() else {
            return;
        };
        if reader.following.swap(true, Ordering::SeqCst) {
            return;
        }
        let view = Arc::clone(self);
        std::thread::Builder::new()
            .name("gonk-layers-public".to_string())
            .spawn(move || view.follow_reader(reader))
            .expect("a thread for the public feeds' follower");
    }

    /// The joined identity's long poll, for as long as it stays attached.
    fn follow_reader(self: Arc<Self>, reader: Arc<PublicReader>) {
        let mut backoff = Duration::from_secs(1);
        while lock(&self.public)
            .as_ref()
            .is_some_and(|now| Arc::ptr_eq(now, &reader))
        {
            match self.long_poll(&reader.feed_door, Some(self.feed_wait), |name| {
                reader.routes(name)
            }) {
                Ok(Polled::Answered) => backoff = Duration::from_secs(1),
                // Refused: polled again after a wait, never at once (ledger #5406).
                Ok(Polled::Refused) => {
                    std::thread::sleep(backoff);
                    backoff = (backoff * 2).min(Duration::from_secs(60));
                }
                Err(why) => {
                    // With an identity of its own the view is not down because of this one.
                    if !self.own {
                        self.set_down(Some(why));
                    }
                    std::thread::sleep(backoff);
                    backoff = (backoff * 2).min(Duration::from_secs(60));
                }
            }
        }
    }

    /// A copy of what was read.
    pub fn snapshot(&self) -> Snapshot {
        lock(&self.state).clone()
    }

    /// A page's revision token (ledger #4682), read under the lock without copying what was
    /// read: with no `names`, the copy's epoch, which moves on every change; with `names`, each
    /// named layer's last feed position (`-` for one this identity does not follow), so a change
    /// to another layer is no news. The door's state (down, or not yet read) is in both.
    pub fn mark(&self, names: &[&str]) -> String {
        let state = lock(&self.state);
        let door = match (&state.down, state.discovered) {
            (Some(_), _) => "down",
            (None, false) => "unread",
            (None, true) => "up",
        };
        if names.is_empty() {
            return format!("{door}.{}", state.epoch);
        }
        let mut out = door.to_string();
        for name in names {
            match state.layers.get(*name) {
                Some(layer) => out.push_str(&format!(".{}", layer.last)),
                None => out.push_str(".-"),
            }
        }
        out
    }

    /// What `viewer` subscribes to and filters by, as a token's part: a subscription made in
    /// another tab moves what the Feeds page shows this viewer.
    fn subscribed_mark(&self, viewer: &str) -> String {
        let mut keyed = lock(&self.subscriptions.map);
        keyed.ready(viewer, keep_mine);
        format!("{:?}", keyed.map.get(viewer))
    }

    fn changed_with(&self, update: impl FnOnce(&mut Snapshot) -> bool) {
        let mut state = lock(&self.state);
        if update(&mut state) {
            state.epoch += 1;
            self.changed.notify_all();
        }
    }

    fn set_down(&self, down: Option<String>) {
        self.changed_with(|s| {
            if s.down == down {
                return false;
            }
            s.down = down;
            true
        });
    }

    /// The copy's change count: it moves on every change to what was read, the follower's and a
    /// post's alike.
    pub fn epoch(&self) -> u64 {
        lock(&self.state).epoch
    }

    /// Block until the copy's change count moves past `seen`, at most `within`; the count then.
    /// What waits for the follower to read something waits on the follower's own signal with it,
    /// never on a clock (ledger #5290).
    pub fn wait_past(&self, seen: u64, within: Duration) -> u64 {
        let deadline = Instant::now() + within;
        let mut state = lock(&self.state);
        while state.epoch == seen {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
        state.epoch
    }

    /// Block until the door has been read once (or found unreachable), at most `within`.
    pub fn wait_first_read(&self, within: Duration) {
        let deadline = Instant::now() + within;
        let mut state = lock(&self.state);
        while !state.discovered && state.down.is_none() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            state = self
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(|p| p.into_inner())
                .0;
        }
    }

    /// What `viewer` has not been shown yet, across every layer but `except` (the layer whose
    /// page is open, which reads its entries as they arrive): `None` until the door has been
    /// read once, so "nothing known" is never drawn as "nothing new". Read from this process's
    /// copy and the cursors, never the door. The page's own identity's events are not new
    /// (ledger #5401); every layer counts as itself, as on a server without the inquiry client.
    pub fn unread(&self, viewer: &str, except: Option<&str>) -> Option<u64> {
        self.unread_for(viewer, except, Inquiries::None)
    }

    /// [`LayersView::unread`] for a reader of the inquiry views whose five layers are `layers`:
    /// those five counted as one Inquiries row's new messages (ledger #5401), as the header
    /// counts them for that reader.
    pub fn unread_with_inquiries(&self, viewer: &str, layers: &Layers) -> Option<u64> {
        self.unread_for(viewer, None, Inquiries::Row(layers))
    }

    /// [`LayersView::unread`], the inquiry layers counted as `inquiries` says (ledger #5401):
    /// as one Inquiries row's messages waiting for the viewer, or not at all.
    pub(crate) fn unread_for(
        &self,
        viewer: &str,
        except: Option<&str>,
        inquiries: Inquiries<'_>,
    ) -> Option<u64> {
        let state = lock(&self.state);
        if !state.discovered {
            return None;
        }
        let me = state.me.as_ref().map(|m| m.principal.as_str());
        let row = match inquiries {
            Inquiries::Row(layers) => self
                .inquiry_count(&state.layers, viewer, me, layers, except)
                .map_or(0, |c| c.new),
            _ => 0,
        };
        Some(
            state
                .layers
                .values()
                .filter(|l| Some(l.info.name.as_str()) != except)
                .filter(|l| !inquiries.grouped(&l.info.name))
                .map(|l| self.unread_of(viewer, l, me))
                .sum::<u64>()
                + row,
        )
    }

    /// How many of `layer`'s entries `viewer` has not been shown: nothing on a feed the viewer
    /// does not subscribe to, and on a filtered feed only what the filter lets through. An
    /// event stamped with the page's own identity (`me`) is not new (ledger #5401).
    fn unread_of(&self, viewer: &str, layer: &LayerView, me: Option<&str>) -> u64 {
        if !self.shown(viewer, &layer.info) {
            return 0;
        }
        let seen = self.cursors.get(viewer, &layer.info.name).min(layer.last);
        let concepts = self.filter_of(viewer, &layer.info);
        match (&layer.info.feed, concepts.is_empty()) {
            (Some(scheme), false) => layer
                .entries
                .iter()
                .filter(|e| e.seq > seen && scheme.covers(&concepts, &e.subjects))
                .filter(|e| Some(e.who.as_str()) != me)
                .count() as u64,
            _ => layer.events.new_after(seen, layer.last, me),
        }
    }

    /// The Inquiries row's numbers for `viewer` (ledger #5401): the messages waiting in the
    /// inquiry, holding and spam layers, and how many of them are new. `None` when the door
    /// names none of the five layers.
    ///
    /// A message is new when it is pending, arrived (`ik:seq`) after the viewer's cursor on its
    /// layer, and was not put there by the page's own identity (`prov:wasAttributedTo`). A
    /// confirmed copy in spam is not waiting. Read from the copy's pending tuples, every one up
    /// to [`PENDING_PAGES`] pages of [`PENDING_LIMIT`]: past them the count says "or more", and
    /// every later feed position counts as new.
    fn inquiry_count(
        &self,
        layers: &BTreeMap<String, LayerView>,
        viewer: &str,
        me: Option<&str>,
        names: &Layers,
        except: Option<&str>,
    ) -> Option<InquiryCount> {
        if !inquiry_names(names).iter().any(|n| layers.contains_key(*n)) {
            return None;
        }
        let mut count = InquiryCount {
            read: true,
            ..InquiryCount::default()
        };
        for (i, name) in [&names.inquiry, &names.holding, &names.spam]
            .into_iter()
            .enumerate()
        {
            let Some(layer) = layers.get(name.as_str()) else {
                continue;
            };
            count.read &= layer.synced;
            count.present[i] = true;
            count.synced[i] = layer.synced;
            let waiting: Vec<&Entry> = layer
                .tuples
                .iter()
                .filter(|t| !is_confirmed_copy(&t.iri))
                .collect();
            let full = !layer.whole;
            count.waiting[i] = (waiting.len() as u64, full);
            if Some(name.as_str()) == except {
                continue;
            }
            let seen = self.cursors.get(viewer, name).min(layer.last);
            let mut new = waiting
                .iter()
                .filter(|t| t.seq > seen && Some(t.who.as_str()) != me)
                .count() as u64;
            if full {
                let top = layer.tuples.iter().map(|t| t.seq).max().unwrap_or(0);
                new += layer.last.saturating_sub(seen.max(top));
            }
            count.fresh[i] = new;
            count.new += new;
        }
        Some(count)
    }

    /// The tab the Inquiries row is under: the inquiry layer's kind, else the first of the five
    /// the door names.
    fn inquiry_tab(layers: &BTreeMap<String, LayerView>, names: &Layers) -> Option<&'static str> {
        inquiry_names(names)
            .iter()
            .find_map(|n| layers.get(*n))
            .map(|l| tab_key(&l.info))
    }

    /// Mark what an inquiry view shows as seen by `viewer` (ledger #5401): each of `names` at
    /// the feed position `lasts` read before the view was (a message arriving meanwhile stays
    /// new). A layer not read yet is left as it is.
    pub(crate) fn seen_inquiries(&self, viewer: &str, lasts: &[(String, u64)]) {
        for (name, last) in lasts {
            self.cursors.set(viewer, name, *last);
        }
    }

    /// The feed positions of `names` in the copy, for [`LayersView::seen_inquiries`]: only the
    /// layers read at least once.
    pub(crate) fn lasts(&self, names: &[&str]) -> Vec<(String, u64)> {
        let state = lock(&self.state);
        names
            .iter()
            .filter_map(|n| state.layers.get(*n))
            .filter(|l| l.synced)
            .map(|l| (l.info.name.clone(), l.last))
            .collect()
    }

    /// The tabs of `viewer`'s Layers page, in `ik:LayerKindOrder`'s order and "Other" last:
    /// one per kind of which the viewer sees at least one layer, with its unread total. `None`
    /// until the door has been read once. Read from this process's copy and the cursors, as
    /// [`LayersView::unread`] is, never the door.
    pub fn tabs(&self, viewer: &str) -> Option<Vec<Tab>> {
        self.tabs_for(viewer, Inquiries::None)
    }

    /// [`LayersView::tabs`], the inquiry layers as `inquiries` says (ledger #5401).
    pub(crate) fn tabs_for(&self, viewer: &str, inquiries: Inquiries<'_>) -> Option<Vec<Tab>> {
        let state = lock(&self.state);
        if !state.discovered {
            return None;
        }
        let me = state.me.as_ref().map(|m| m.principal.clone());
        Some(self.tabs_of(&state.layers, viewer, me.as_deref(), inquiries))
    }

    fn tabs_of(
        &self,
        layers: &BTreeMap<String, LayerView>,
        viewer: &str,
        me: Option<&str>,
        inquiries: Inquiries<'_>,
    ) -> Vec<Tab> {
        let mut unread: BTreeMap<&'static str, u64> = BTreeMap::new();
        for layer in layers.values() {
            if self.shown(viewer, &layer.info) && !inquiries.grouped(&layer.info.name) {
                *unread.entry(tab_key(&layer.info)).or_default() +=
                    self.unread_of(viewer, layer, me);
            }
        }
        if let Inquiries::Row(names) = inquiries {
            if let (Some(key), Some(count)) = (
                Self::inquiry_tab(layers, names),
                self.inquiry_count(layers, viewer, me, names, None),
            ) {
                *unread.entry(key).or_default() += count.new;
            }
        }
        let tab = |key: &str, label: &str, unread: u64| Tab {
            key: key.to_string(),
            label: label.to_string(),
            unread,
        };
        let mut tabs: Vec<Tab> = layer_kinds::order()
            .iter()
            .filter_map(|k| {
                unread
                    .get(k.key.as_str())
                    .map(|n| tab(&k.key, &k.label, *n))
            })
            .collect();
        if let Some(n) = unread.get(layer_kinds::OTHER_KEY) {
            tabs.push(tab(layer_kinds::OTHER_KEY, layer_kinds::OTHER_LABEL, *n));
        }
        tabs
    }

    /// Whether the follower reads this layer: anything but a feed nobody here subscribes to.
    pub fn followed(&self, info: &LayerInfo) -> bool {
        !info.is_feed() || self.subscriptions.anyone(&info.name)
    }

    /// Whether `viewer`'s Layers view has this layer: anything but a feed they do not subscribe to.
    fn shown(&self, viewer: &str, info: &LayerInfo) -> bool {
        !info.is_feed() || self.subscriptions.get(viewer, &info.name).is_some()
    }

    /// Catch up a posted channel only while this view follows it and may read its feed.
    fn catch_up_post(&self, name: &str) -> std::result::Result<(), String> {
        let _sync = lock(&self.sync);
        let (info, last, synced) = lock(&self.state)
            .layers
            .get(name)
            .map(|l| (l.info.clone(), l.last, l.synced))
            .ok_or_else(|| "channel no longer followed".to_string())?;
        if !self.followed(&info) {
            return Err("channel is not followed".to_string());
        }
        if !info.holds("feed") {
            // Preserve the existing unfed-channel read, but keep it within the post's deadline.
            self.catch_up(&info, last, u64::MAX)?;
            return Err("channel feed is not readable".to_string());
        }
        let from = if synced { last } else { 0 };
        let (now, events) = self.feed_last(&info, from)?;
        self.catch_up_with(&info, from, now, events)
    }

    /// The concepts `viewer` filters this feed by, leaving out any the scheme no longer has (the
    /// door refuses a concept outside it). Empty for the whole feed, and for any other layer.
    fn filter_of(&self, viewer: &str, info: &LayerInfo) -> Vec<String> {
        let Some(scheme) = &info.feed else {
            return Vec::new();
        };
        let mut concepts = self
            .subscriptions
            .get(viewer, &info.name)
            .unwrap_or_default();
        concepts.retain(|c| scheme.has(c));
        concepts
    }

    /// Read a feed up to its end now, so a new subscriber's page is not empty until the long
    /// poll comes round.
    fn catch_up_feed(&self, name: &str) -> std::result::Result<(), String> {
        let _sync = lock(&self.sync);
        let Some((info, last, synced)) = lock(&self.state)
            .layers
            .get(name)
            .map(|l| (l.info.clone(), l.last, l.synced))
        else {
            return Ok(());
        };
        let from = if synced { last } else { 0 };
        let (now, events) = self.feed_last(&info, from)?;
        self.catch_up_with(&info, from, now, events)
    }

    /// The newest entries of `info` whose subject is under one of `concepts`, read at the door
    /// and kept until the feed moves past `last`.
    fn filtered_entries(
        &self,
        info: &LayerInfo,
        concepts: &[String],
        last: u64,
    ) -> std::result::Result<Vec<Entry>, String> {
        let key = (info.name.clone(), concepts.to_vec());
        if let Some((at, kept)) = lock(&self.filtered).get(&key) {
            if *at == last {
                return Ok(kept.clone());
            }
        }
        // The newest WINDOW, asked for as such (`last=`), not paged from the start.
        let (mut read, _) = self.read_entries(
            &info.name,
            Start::Last(WINDOW),
            &[("concept", concepts.join(","))],
        )?;
        read.sort_by_key(|e| e.seq);
        let excess = read.len().saturating_sub(WINDOW);
        read.drain(..excess);
        let mut filtered = lock(&self.filtered);
        if filtered.len() >= FILTERS_KEPT {
            filtered.clear();
        }
        filtered.insert(key, (last, read.clone()));
        Ok(read)
    }

    /// A feed's newest entry, read at the door (`last=1`): for a feed the follower is not
    /// reading. A host known not to answer `last=` is read from just before its feed position
    /// instead, as before ikigai-layers 0.14.1, and from the start only when the view holds no
    /// feed position there (no feed grant).
    fn newest_of(&self, info: &LayerInfo) -> Option<Entry> {
        let start = if self.without_last(&info.name, false) {
            let known = lock(&self.state)
                .layers
                .get(&info.name)
                .map_or(0, |l| l.last);
            match self.feed_last(info, known).ok()?.0 {
                u64::MAX => Start::After(0),
                last => Start::After(last.saturating_sub(1)),
            }
        } else {
            Start::Last(1)
        };
        let (read, _) = self.read_entries(&info.name, start, &[]).ok()?;
        read.into_iter().max_by_key(|e| e.seq)
    }

    /// Whether the host `layer` is read from is known not to answer `entries last=` (see
    /// [`LayersView::read_entries`]); with `learned`, record that it does not. One answer per
    /// host: the view's own, or the joined reader's for a layer it routes.
    fn without_last(&self, layer: &str, learned: bool) -> bool {
        let reader = lock(&self.public).clone().filter(|r| r.routes(layer));
        let flag = reader.as_ref().map_or(&self.no_last, |r| &r.no_last);
        if learned {
            flag.store(true, Ordering::Relaxed);
        }
        flag.load(Ordering::Relaxed)
    }

    /// Read `layer`'s entries (`urn:layer:{layer}:entries`, with `extra` arguments) from
    /// `start` to the end, page by page, and the highest `ik:seq` read (`0`, or the start's
    /// `after=`, when nothing was).
    ///
    /// A page continues from its truncation cursor (`layers:continueAfter`, the layer host's
    /// byte budget ending an answer early, ikigai-layers 0.14.1) when it carries one, else from
    /// its highest `ik:seq` when it is full (`limit=` entries). It stops on an empty page, on a
    /// short page with no cursor, on a `last=` answer with no cursor (it is the whole of what
    /// was asked), and on a cursor or page that does not advance past where it was read from:
    /// a host repeating itself is never followed round.
    ///
    /// A host older than ikigai-layers 0.14.1 does not know `last=`. One that refuses it as an
    /// invalid argument, or ignores it and answers its first `after=0` page (more entries
    /// than were asked for, as 0.13 does), is paged from the start instead, and the newest
    /// asked for are kept: the same entries. The view remembers that of the host for the
    /// process and asks it with `after=` from then on.
    fn read_entries(
        &self,
        layer: &str,
        start: Start,
        extra: &[(&str, String)],
    ) -> std::result::Result<(Vec<Entry>, u64), String> {
        let iri = format!("urn:layer:{layer}:entries");
        let prefix = format!("urn:layer:{layer}:entry:");
        let (mut after, mut window) = match start {
            Start::After(after) => (after, None),
            // An ignored `last=` is told by an answer longer than asked for, so only fewer
            // than an old host's first page (its default limit, `PAGE`) is asked for so.
            Start::Last(n) if n == 0 || n as u64 >= PAGE || self.without_last(layer, false) => {
                (0, None)
            }
            Start::Last(n) => (0, Some(n)),
        };
        let mut read = Vec::new();
        loop {
            let last = window.take();
            let mut args = match last {
                Some(n) => vec![("last", n.to_string())],
                None => vec![("after", after.to_string()), ("limit", PAGE.to_string())],
            };
            args.extend(extra.iter().cloned());
            let answer = match self.door.call(get(&iri, &args)) {
                // A host that refuses `last=`: page from the start.
                Err(Error::InvalidArgument { name, .. }) if last.is_some() && name == "last" => {
                    self.without_last(layer, true);
                    continue;
                }
                answer => answer.map_err(|e| format!("reading {iri}: {e}"))?,
            };
            let graph = Graph::parse(&answer.bytes).map_err(|e| format!("{iri}: {e}"))?;
            let page = entries_of(&graph, &prefix);
            if last.is_some_and(|n| page.len() > n) {
                // A host that ignored `last=` and answered from the start: page from the start.
                self.without_last(layer, true);
                continue;
            }
            let cursor = graph.continue_after();
            let full = page.len() as u64 >= PAGE;
            let empty = page.is_empty();
            let top = page.iter().map(|e| e.seq).max().unwrap_or(after);
            read.extend(page);
            match entries_next(after, top, cursor, empty, full, last.is_some()) {
                Ok(Some(next)) => after = next,
                Ok(None) | Err(_) => {
                    after = after.max(top);
                    break;
                }
            }
        }
        if let Start::Last(n) = start {
            // Paged from the start, from a host that does not answer `last=`.
            read.sort_by_key(|e| e.seq);
            read.drain(..read.len().saturating_sub(n));
        }
        Ok((read, after))
    }

    /// Read the door now: discover when due, sync what is unsynced, catch up the layers no
    /// feed covers. The follower's step without its long poll; a test calls it to settle.
    ///
    /// # Errors
    ///
    /// What the door answered, as a sentence.
    pub fn refresh(&self) -> std::result::Result<(), String> {
        let _sync = lock(&self.sync);
        let due = lock(&self.discovered_at).is_none_or(|at| at.elapsed() >= REDISCOVER);
        if due {
            let (me, infos) = self.discover()?;
            *lock(&self.discovered_at) = Some(Instant::now());
            self.changed_with(|s| {
                s.me = Some(me);
                let mut layers = BTreeMap::new();
                for info in infos {
                    let name = info.name.clone();
                    let layer = match s.layers.remove(&name) {
                        Some(mut kept) if kept.info.model == info.model => {
                            kept.info = info;
                            kept
                        }
                        _ => LayerView {
                            info,
                            last: 0,
                            synced: false,
                            entries: Vec::new(),
                            tuples: Vec::new(),
                            whole: false,
                            receipts: Vec::new(),
                            events: Kept::default(),
                        },
                    };
                    layers.insert(name, layer);
                }
                s.layers = layers;
                true
            });
        }
        let unsynced: Vec<LayerInfo> = lock(&self.state)
            .layers
            .values()
            .filter(|l| !l.synced && self.followed(&l.info))
            .map(|l| l.info.clone())
            .collect();
        for info in unsynced {
            let (last, events) = self.feed_last(&info, 0)?;
            self.catch_up_with(&info, 0, last, events)?;
        }
        let unfed: Vec<(LayerInfo, u64)> = lock(&self.state)
            .layers
            .values()
            .filter(|l| !l.info.holds("feed") && self.followed(&l.info))
            .map(|l| (l.info.clone(), l.last))
            .collect();
        for (info, last) in unfed {
            let now = self.feed_last(&info, last).map_or(last, |(now, _)| now);
            if now != last {
                self.catch_up(&info, last, now)?;
            }
        }
        // Read once means discovered AND every layer read: a page that waited for the first
        // read must not draw an unread layer as an empty one.
        self.changed_with(|s| !std::mem::replace(&mut s.discovered, true));
        self.set_down(None);
        Ok(())
    }

    /// `urn:layers:me`, then each collaboration's manifest, then each readable layer's
    /// definition.
    fn discover(&self) -> std::result::Result<(Me, Vec<LayerInfo>), String> {
        let reader = lock(&self.public).clone();
        let (principal, kind, mut verbs) = if self.own {
            self.discover_own()?
        } else if let Some(reader) = &reader {
            (reader.principal.clone(), None, BTreeMap::new())
        } else {
            return Err("this view's identity has left the public feeds".to_string());
        };
        if let Some(reader) = &reader {
            let mut routed = BTreeSet::new();
            for name in &reader.layers {
                if verbs.get(name).is_some_and(|held| held.contains("read")) {
                    continue;
                }
                match Self::feed_reader_verbs(&reader.door, name) {
                    Ok(Some(held)) if held.contains("read") => {
                        routed.insert(name.clone());
                        verbs.insert(name.clone(), held);
                    }
                    Ok(_) => {}
                    // A view with its own identity keeps working while this door is away.
                    Err(_) if self.own => {}
                    Err(why) => return Err(why),
                }
            }
            *lock(&reader.routed) = routed;
        }
        let infos = self.layer_infos(verbs)?;
        Ok((Me { principal, kind }, infos))
    }

    /// What the view's own identity holds: `urn:layers:me`, then each collaboration's manifest.
    #[allow(clippy::type_complexity)]
    fn discover_own(
        &self,
    ) -> std::result::Result<(String, Option<String>, BTreeMap<String, BTreeSet<String>>), String>
    {
        let me = self
            .door
            .call(get("urn:layers:me", &[("as", "application/json".into())]))
            .map_err(|e| format!("reading urn:layers:me: {e}"))?;
        let me = json(&me).map_err(|e| format!("urn:layers:me: {e}"))?;
        let principal = me["principal"]
            .as_str()
            .ok_or("urn:layers:me named no principal")?
            .to_string();
        let kind = me["kind"].as_str().map(str::to_string);
        let mut verbs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        // Mounts whose manifest does not name this identity: how a feed's reader looks.
        let mut unnamed: BTreeSet<String> = BTreeSet::new();
        for collab in me["collaborations"].as_array().into_iter().flatten() {
            let Some(collab) = collab.as_str().filter(|c| c.starts_with("urn:collab:")) else {
                continue;
            };
            let manifest = self
                .door
                .call(get(collab, &[("as", "application/json".into())]))
                .map_err(|e| format!("reading {collab}: {e}"))?;
            let manifest = json(&manifest).map_err(|e| format!("{collab}: {e}"))?;
            for mount in manifest["mounts"].as_array().into_iter().flatten() {
                let Some(layer) = mount["layer"]
                    .as_str()
                    .filter(|l| crate::layer::is_layer_name(l))
                else {
                    continue;
                };
                let Some(held) = mount["grants"][principal.as_str()].as_array() else {
                    unnamed.insert(layer.to_string());
                    continue;
                };
                verbs
                    .entry(layer.to_string())
                    .or_default()
                    .extend(held.iter().filter_map(|v| v.as_str()).map(str::to_string));
            }
        }
        for name in unnamed {
            if let std::collections::btree_map::Entry::Vacant(slot) = verbs.entry(name) {
                if let Some(held) = Self::feed_reader_verbs(&self.door, slot.key())? {
                    slot.insert(held);
                }
            }
        }
        Ok((principal, kind, verbs))
    }

    /// Each readable layer's definition.
    fn layer_infos(
        &self,
        verbs: BTreeMap<String, BTreeSet<String>>,
    ) -> std::result::Result<Vec<LayerInfo>, String> {
        let mut infos = Vec::new();
        for (name, held) in verbs {
            if !held.contains("read") {
                continue;
            }
            let iri = format!("urn:layer:{name}");
            let definition = self
                .door
                .call(get(&iri, &[]))
                .map_err(|e| format!("reading {iri}: {e}"))?;
            let graph = Graph::parse(&definition.bytes).map_err(|e| format!("{iri}: {e}"))?;
            let model = match graph.value(&iri, &ik("layerModel")).as_deref() {
                Some("channel") => Model::Channel,
                Some("tuplespace") => Model::Tuplespace,
                Some(other) => Model::Other(other.to_string()),
                None => Model::Other("unstated".to_string()),
            };
            let is_feed = graph.values(&iri, RDF_TYPE).contains(&ik("Feed"));
            let feed = if is_feed {
                Some(self.scheme(&name)?)
            } else {
                None
            };
            let public = is_feed && self.says_public(&iri);
            let kind = graph.value(&iri, &layer_kinds::layer_kind_predicate());
            infos.push(LayerInfo {
                label: graph
                    .value(&iri, RDFS_LABEL)
                    .unwrap_or_else(|| name.clone()),
                name,
                model,
                verbs: held,
                feed,
                public,
                kind,
            });
        }
        Ok(infos)
    }

    /// Whether the definition's JSON face says this feed is public; a door too old to say is
    /// the same as `false`.
    fn says_public(&self, iri: &str) -> bool {
        self.door
            .call(get(iri, &[("as", "application/json".into())]))
            .ok()
            .and_then(|answer| json(&answer).ok())
            .is_some_and(|body| body["public"].as_bool() == Some(true))
    }

    /// What the identity holds on a layer whose manifest does not name it: `read`, and `feed`
    /// when the layer's feed answers, if the layer is a feed it may read. A feed's manifest names
    /// only its publishers, so reading it is the one way to learn this; `None` for anything else.
    fn feed_reader_verbs(
        door: &Confined,
        name: &str,
    ) -> std::result::Result<Option<BTreeSet<String>>, String> {
        let iri = format!("urn:layer:{name}");
        let definition = match door.call(get(&iri, &[])) {
            Ok(definition) => definition,
            Err(Error::Denied(_) | Error::NotFound(_)) => return Ok(None),
            Err(e) => return Err(format!("reading {iri}: {e}")),
        };
        let graph = Graph::parse(&definition.bytes).map_err(|e| format!("{iri}: {e}"))?;
        if !graph.values(&iri, RDF_TYPE).contains(&ik("Feed")) {
            return Ok(None);
        }
        let mut held = BTreeSet::from(["read".to_string()]);
        let feed = get(
            &format!("{iri}:feed"),
            &[("after", "0".into()), ("as", "application/json".into())],
        );
        if door.call(feed).is_ok() {
            held.insert("feed".to_string());
        }
        Ok(Some(held))
    }

    /// `urn:layer:{name}:scheme`, by notation.
    fn scheme(&self, name: &str) -> std::result::Result<Scheme, String> {
        let iri = format!("urn:layer:{name}:scheme");
        let answer = self
            .door
            .call(get(&iri, &[("as", "application/json".into())]))
            .map_err(|e| format!("reading {iri}: {e}"))?;
        let body = json(&answer).map_err(|e| format!("{iri}: {e}"))?;
        let concepts = body["concepts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                Some(Concept {
                    iri: c["@id"].as_str()?.to_string(),
                    label: c["prefLabel"].as_str()?.to_string(),
                    broader: c["broader"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|b| b.as_str().map(str::to_string))
                        .collect(),
                })
            })
            .collect();
        Ok(Scheme { concepts })
    }

    /// The layer's last feed position, from its own feed's JSON face, and the events after
    /// `from` up to it, the newest [`EVENTS_KEPT`] only (ledger #5401). The feed answers a page
    /// of at most [`EVENTS_KEPT`] events and the `last` of that page, so it is read page by page
    /// to its end: one read when the page is short. `(u64::MAX, None)` without the feed grant.
    fn feed_last(
        &self,
        info: &LayerInfo,
        from: u64,
    ) -> std::result::Result<(u64, Option<Vec<FeedEvent>>), String> {
        if !info.holds("feed") {
            // Without the feed grant the last position is the newest entry's or tuple's seq;
            // the catch-up reads it from the entries themselves.
            return Ok((u64::MAX, None));
        }
        let iri = format!("urn:layer:{}:feed", info.name);
        let mut after = from;
        let mut events: Vec<FeedEvent> = Vec::new();
        loop {
            let answer = self
                .door
                .call(get(
                    &iri,
                    &[
                        ("after", after.to_string()),
                        ("as", "application/json".into()),
                    ],
                ))
                .map_err(|e| format!("reading {iri}: {e}"))?;
            let body = json(&answer).map_err(|e| format!("{iri}: {e}"))?;
            let last = body["last"]
                .as_u64()
                .ok_or_else(|| format!("{iri} named no `last`"))?;
            let page = feed_events(&body, None);
            let full = page.len() >= EVENTS_KEPT;
            events.extend(page);
            let excess = events.len().saturating_sub(EVENTS_KEPT);
            events.drain(..excess);
            if !full || last <= after {
                return Ok((last.max(after), Some(events)));
            }
            after = last;
        }
    }

    /// Read what is new on one layer since `from`, up to `to` (`u64::MAX`: whatever there is),
    /// and keep it.
    fn catch_up(&self, info: &LayerInfo, from: u64, to: u64) -> std::result::Result<(), String> {
        self.catch_up_with(info, from, to, None)
    }

    /// The feed events of `(from, to]` that counting needs (ledger #5401): `given` (the long
    /// poll's) when they are every one of them, else read from the layer's feed, the newest
    /// [`EVENTS_KEPT`] only. Nothing for a layer without the feed grant, or an unknown end.
    fn events_for(
        &self,
        info: &LayerInfo,
        from: u64,
        to: u64,
        given: Option<Vec<FeedEvent>>,
    ) -> std::result::Result<Option<(u64, Vec<FeedEvent>)>, String> {
        if !info.holds("feed") || to == u64::MAX || to <= from {
            return Ok(None);
        }
        let start = from.max(to.saturating_sub(EVENTS_KEPT as u64));
        if let Some(mut given) = given {
            given.retain(|e| e.seq > start && e.seq <= to);
            given.sort_by_key(|e| e.seq);
            given.dedup_by_key(|e| e.seq);
            if given.len() as u64 == to - start {
                return Ok(Some((start, given)));
            }
        }
        let iri = format!("urn:layer:{}:feed", info.name);
        let mut read = Vec::new();
        let mut after = start;
        while after < to {
            let answer = self
                .door
                .call(get(
                    &iri,
                    &[
                        ("after", after.to_string()),
                        ("as", "application/json".into()),
                    ],
                ))
                .map_err(|e| format!("reading {iri}: {e}"))?;
            let page = feed_events(&json(&answer).map_err(|e| format!("{iri}: {e}"))?, None);
            let top = page.iter().map(|e| e.seq).max().unwrap_or(after);
            read.extend(page);
            if top <= after {
                break;
            }
            after = top;
        }
        Ok(Some((start, read)))
    }

    /// A tuplespace's pending tuples, ascending, read to the end (ledger #5401) a page of
    /// [`PENDING_LIMIT`] at a time, at most [`PENDING_PAGES`] pages: and whether that was all
    /// of them.
    fn pending_tuples(&self, info: &LayerInfo) -> std::result::Result<(Vec<Entry>, bool), String> {
        let iri = format!("urn:layer:{}:tuples", info.name);
        let prefix = format!("urn:layer:{}:", info.name);
        let mut tuples: Vec<Entry> = Vec::new();
        let mut after = 0;
        let (limit, pages) = *lock(&self.pending_bound);
        for _ in 0..pages {
            let answer = self
                .door
                .call(get(
                    &iri,
                    &[
                        ("after", after.to_string()),
                        ("limit", limit.to_string()),
                        ("as", "text/turtle".into()),
                    ],
                ))
                .map_err(|e| format!("reading {iri}: {e}"))?;
            let graph = Graph::parse(&answer.bytes).map_err(|e| format!("{iri}: {e}"))?;
            let page = entries_of(&graph, &prefix);
            let top = page.iter().map(|t| t.seq).max().unwrap_or(after);
            let next = entries_next(
                after,
                top,
                graph.continue_after(),
                page.is_empty(),
                page.len() as u64 >= limit,
                false,
            )?;
            for tuple in page {
                if !tuples.iter().any(|t| t.iri == tuple.iri) {
                    tuples.push(tuple);
                }
            }
            match next {
                Some(next) => after = next,
                None => {
                    tuples.sort_by_key(|t| t.seq);
                    return Ok((tuples, true));
                }
            }
        }
        tuples.sort_by_key(|t| t.seq);
        Ok((tuples, false))
    }

    fn catch_up_with(
        &self,
        info: &LayerInfo,
        from: u64,
        to: u64,
        given: Option<Vec<FeedEvent>>,
    ) -> std::result::Result<(), String> {
        let events = self.events_for(info, from, to, given)?;
        // A read from the start that finds the host at an earlier position than the copy holds
        // (ledger #5406): the old position, when the copy was replaced.
        let renumbered = std::cell::Cell::new(None);
        let renumber = |layer: &mut LayerView| {
            if from == 0 && to != u64::MAX && to < layer.last {
                renumbered.set(Some(layer.last));
                layer.last = 0;
                layer.entries.clear();
                layer.events = Kept::default();
                // Before the change is told: a page woken by it counts with the cursor it finds.
                self.cursors.rebase(&info.name);
            }
        };
        let keep = |layer: &mut LayerView| {
            if let Some((start, read)) = events.clone() {
                layer.events.keep(start, to, read);
            }
        };
        match info.model {
            Model::Channel => {
                // From the cursor, never from 0: only the newest WINDOW are kept, so a first
                // read starts WINDOW before the end, or, with no feed position to count back
                // from, asks for the newest WINDOW (`last=`).
                let start = match (from, to) {
                    (0, u64::MAX) => Start::Last(WINDOW),
                    (0, to) => Start::After(to.saturating_sub(WINDOW as u64)),
                    (from, _) => Start::After(from),
                };
                let (mut read, after) = self.read_entries(&info.name, start, &[])?;
                // A known end is the end: an entry past it, read here, is left for the next
                // poll, which brings it with its own events. Kept now, it would be past the
                // page's `after` twice and brought, and announced, twice (ledger #5401).
                read.retain(|e| e.seq <= to);
                let last = if to == u64::MAX { after } else { to };
                self.changed_with(|s| {
                    let Some(layer) = s.layers.get_mut(&info.name) else {
                        return false;
                    };
                    let before = (layer.last, layer.entries.len(), layer.synced);
                    renumber(layer);
                    for entry in read {
                        if !layer.entries.iter().any(|e| e.iri == entry.iri) {
                            layer.entries.push(entry);
                        }
                    }
                    layer.entries.sort_by_key(|e| e.seq);
                    let excess = layer.entries.len().saturating_sub(WINDOW);
                    layer.entries.drain(..excess);
                    layer.last = layer.last.max(last);
                    layer.synced = true;
                    keep(layer);
                    before != (layer.last, layer.entries.len(), layer.synced)
                });
            }
            Model::Tuplespace => {
                let iri = format!("urn:layer:{}:tuples", info.name);
                let (tuples, whole) = self.pending_tuples(info)?;
                let window = if to == u64::MAX {
                    0
                } else {
                    to.saturating_sub(PAGE)
                };
                let taken = self
                    .door
                    .call(get(
                        &iri,
                        &[
                            ("state", "taken".into()),
                            ("after", window.to_string()),
                            ("limit", PAGE.to_string()),
                            ("as", "text/turtle".into()),
                        ],
                    ))
                    .map_err(|e| format!("reading {iri} state=taken: {e}"))?;
                let taken = Graph::parse(&taken.bytes).map_err(|e| format!("{iri}: {e}"))?;
                let receipts = receipts_of(&taken);
                let newest = tuples
                    .iter()
                    .map(|t| t.seq)
                    .chain(receipts.iter().map(|r| r.seq))
                    .max()
                    .unwrap_or(0);
                // A known end is the end: an event that landed between the reads is past it,
                // and the next poll brings it with its own events (ledger #5401).
                let last = if to == u64::MAX { newest } else { to };
                self.changed_with(|s| {
                    let Some(layer) = s.layers.get_mut(&info.name) else {
                        return false;
                    };
                    let held = layer.last;
                    renumber(layer);
                    let changed = !layer.synced
                        || layer.last != held
                        || layer.last != last.max(layer.last)
                        || layer.tuples.len() != tuples.len()
                        || layer.receipts.len() != receipts.len()
                        || layer
                            .tuples
                            .iter()
                            .zip(&tuples)
                            .any(|(a, b)| a.iri != b.iri);
                    layer.tuples = tuples;
                    layer.whole = whole;
                    layer.receipts = receipts;
                    layer.last = layer.last.max(last);
                    layer.synced = true;
                    keep(layer);
                    changed
                });
            }
            Model::Other(_) => {
                // Nothing this page can show; the overview says what the model is.
                self.changed_with(|s| match s.layers.get_mut(&info.name) {
                    Some(layer) if !layer.synced => {
                        layer.synced = true;
                        keep(layer);
                        true
                    }
                    _ => false,
                });
            }
        }
        if let Some(old) = renumbered.get() {
            eprintln!(
                "gonk: layers view: layer {} came back at feed position {to}, earlier than the \
                 {old} it was followed at; read again from the start of its window, and what \
                 its readers had seen there counts as new again",
                info.name
            );
        }
        Ok(())
    }

    /// The follower: the one long poll at the door, for as long as the process lives.
    fn follow(self: Arc<Self>) {
        let mut backoff = Duration::from_secs(1);
        loop {
            match self.step() {
                Ok(Polled::Answered) => backoff = Duration::from_secs(1),
                // A refused feed is polled again after the wait a lost connection gets, and
                // the wait grows while the refusals go on (ledger #5406). The door answered, so
                // the view is not down.
                Ok(Polled::Refused) => {
                    std::thread::sleep(backoff);
                    backoff = (backoff * 2).min(Duration::from_secs(60));
                }
                Err(why) => {
                    self.set_down(Some(why));
                    std::thread::sleep(backoff);
                    backoff = (backoff * 2).min(Duration::from_secs(60));
                }
            }
        }
    }

    fn step(&self) -> std::result::Result<Polled, String> {
        self.refresh()?;
        if !self.own {
            // The joined reader's own follower holds the long poll.
            std::thread::sleep(Duration::from_secs(self.feed_wait.max(1)));
            return Ok(Polled::Answered);
        }
        let reader = lock(&self.public).clone();
        self.long_poll(&self.feed_door, Some(self.feed_wait), |name| {
            !reader.as_ref().is_some_and(|r| r.routes(name))
        })
    }

    /// Read the door now, the follower's whole step without waiting: [`LayersView::refresh`],
    /// then one poll of the feeds that answers at once. A test calls it to settle what the
    /// follower would read (ledger #5401).
    ///
    /// # Errors
    ///
    /// What the door answered, as a sentence.
    pub fn poll(&self) -> std::result::Result<(), String> {
        self.refresh()?;
        let reader = lock(&self.public).clone();
        self.long_poll(&self.feed_door, None, |name| {
            !reader.as_ref().is_some_and(|r| r.routes(name))
        })
        .map(|_| ())
    }

    /// One long poll at `door`, over the layers `reads` says that door reads, waiting `wait`
    /// seconds at most (`None`: none, and no sleep when there is nothing to poll).
    fn long_poll(
        &self,
        door: &Confined,
        wait: Option<u64>,
        reads: impl Fn(&str) -> bool,
    ) -> std::result::Result<Polled, String> {
        let cursor: Vec<String> = lock(&self.state)
            .layers
            .values()
            .filter(|l| {
                l.synced && l.info.holds("feed") && self.followed(&l.info) && reads(&l.info.name)
            })
            .map(|l| format!("{}:{}", l.info.name, l.last))
            .collect();
        if cursor.is_empty() {
            if let Some(wait) = wait {
                std::thread::sleep(Duration::from_secs(wait.max(1)));
            }
            return Ok(Polled::Answered);
        }
        let answer = door.call(get(
            "urn:layers:feed",
            &[
                ("after", cursor.join(",")),
                ("wait", wait.unwrap_or(0).to_string()),
                ("as", "application/json".into()),
            ],
        ));
        let answer = match answer {
            Ok(answer) => answer,
            // A cursor past a layer's end: the host was restored or replaced. Read every
            // layer again from its feed, now, so the counts are right while the follower waits
            // to poll again (ledger #5406): a layer whose host is at an earlier position is
            // read again from its start. A read that fails is a lost connection.
            Err(Error::Conflict(_)) => {
                self.changed_with(|s| {
                    for layer in s.layers.values_mut() {
                        layer.synced = false;
                        // Another host's feed: what was kept of this one counts nothing there.
                        layer.events = Kept::default();
                    }
                    true
                });
                self.refresh()?;
                return Ok(Polled::Refused);
            }
            Err(e) => return Err(format!("following urn:layers:feed: {e}")),
        };
        let body = json(&answer).map_err(|e| format!("urn:layers:feed: {e}"))?;
        let mut touched: BTreeMap<String, u64> = BTreeMap::new();
        for event in body["events"].as_array().into_iter().flatten() {
            if let (Some(layer), Some(seq)) = (event["layer"].as_str(), event["seq"].as_u64()) {
                let top = touched.entry(layer.to_string()).or_insert(0);
                *top = (*top).max(seq);
            }
        }
        let _sync = lock(&self.sync);
        for (name, seq) in touched {
            let found = lock(&self.state)
                .layers
                .get(&name)
                .map(|l| (l.info.clone(), l.last));
            if let Some((info, last)) = found {
                // The answer's own events say who did what: no second read when they are all.
                let given = feed_events(&body, Some(&name));
                self.catch_up_with(&info, last, seq, Some(given))?;
            }
        }
        Ok(Polled::Answered)
    }

    /// Post one message or question to `layer`, as the configured identity. Answers the new
    /// entry's IRI.
    fn say(&self, layer: &str, turtle: String) -> Result<String> {
        let iri = format!("urn:layer:{layer}:say");
        let request = Request::new(
            Verb::Sink,
            Iri::parse(&iri).map_err(|e| Error::Endpoint(e.to_string()))?,
        )
        .with_arg("content", ArgRef::Inline(turtle.into_bytes()))
        .with_arg("as", ArgRef::Inline(b"text/plain".to_vec()));
        let answer = self.door.call(request).map_err(|e| {
            door_refusal(
                e,
                &format!("The layer door at {} refused the post: ", self.origin),
            )
        })?;
        Ok(text(&answer).trim().to_string())
    }

    /// A file entry's bytes, read from the door and served only when they match the size and
    /// the `sha256:` digest the entry states (the door does not check them).
    fn file(&self, layer: &str, id: &str) -> Result<(FileMeta, Vec<u8>)> {
        let iri = format!("urn:layer:{layer}:entry:{id}");
        let answer = self.door.call(get(&iri, &[])).map_err(|e| {
            door_refusal(
                e,
                &format!(
                    "The layer door at {} did not answer for the file: ",
                    self.origin
                ),
            )
        })?;
        let graph = Graph::parse(&answer.bytes).map_err(Error::Endpoint)?;
        let entry = entries_of(&graph, &format!("urn:layer:{layer}:entry:"))
            .into_iter()
            .find(|e| e.iri == iri)
            .ok_or_else(|| Error::NotFound(format!("{iri} is not an entry")))?;
        let meta = entry
            .file
            .ok_or_else(|| Error::NotFound(format!("{iri} is not a file entry")))?;
        let content = graph
            .value(&iri, &ik("content"))
            .ok_or_else(|| Error::Conflict(format!("{iri} carries no content")))?;
        let bytes = match graph.value(&iri, &ik("encoding")).as_deref() {
            Some("text") => content.into_bytes(),
            Some("base64") => {
                use base64::Engine;
                base64::engine::general_purpose::STANDARD
                    .decode(content.trim())
                    .map_err(|e| {
                        Error::Conflict(format!(
                            "refused: {iri}'s content is not base64 ({e}); nothing was sent"
                        ))
                    })?
            }
            other => {
                return Err(Error::Conflict(format!(
                    "refused: {iri}'s encoding is {}, not `text` or `base64`; nothing was sent",
                    other.unwrap_or("not stated")
                )))
            }
        };
        check_file(&meta, &bytes)
            .map_err(|why| Error::Conflict(format!("refused: {iri} {why}; nothing was sent")))?;
        Ok((meta, bytes))
    }
}

/// Whether `bytes` are the file `meta` describes: the stated size, and the stated
/// `sha256:<hex>` digest.
///
/// ```
/// use ikigai_gonk::layers_view::{check_file, FileMeta};
/// let meta = |hash: &str, size| FileMeta {
///     name: "a.txt".into(),
///     media_type: "text/plain".into(),
///     hash: hash.into(),
///     size: Some(size),
/// };
/// let good = "sha256:2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
/// assert!(check_file(&meta(good, 5), b"hello").is_ok());
/// assert!(check_file(&meta(good, 6), b"hello").unwrap_err().contains("size"));
/// assert!(check_file(&meta(good, 5), b"hellO").unwrap_err().contains("digest"));
/// ```
///
/// # Errors
///
/// A sentence naming what does not match.
pub fn check_file(meta: &FileMeta, bytes: &[u8]) -> std::result::Result<(), String> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(format!(
            "is {} bytes, over the {MAX_FILE_BYTES} a file entry may be",
            bytes.len()
        ));
    }
    match meta.size {
        Some(size) if size == bytes.len() as u64 => {}
        Some(size) => {
            return Err(format!(
                "states a size of {size} bytes and its content is {}",
                bytes.len()
            ))
        }
        None => return Err("states no size".to_string()),
    }
    let digest = format!("sha256:{}", hex(&Sha256::digest(bytes)));
    if !digest.eq_ignore_ascii_case(meta.hash.trim()) {
        return Err(format!(
            "states the digest {} and its content's digest is {digest}",
            meta.hash
        ));
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The door's error, kept as the KIND it was (so the HTTP status says the same thing), with
/// `prefix` before its sentence.
fn door_refusal(e: Error, prefix: &str) -> Error {
    match e {
        Error::Denied(m) => {
            let message = format!("{prefix}{m}");
            Error::Denied(m.reworded(message))
        }
        Error::NotFound(m) => Error::NotFound(format!("{prefix}{m}")),
        Error::Conflict(m) => Error::Conflict(format!("{prefix}{m}")),
        Error::Timeout(m) => Error::Timeout(format!("{prefix}{m}")),
        Error::Unavailable(m) => Error::Unavailable(format!("{prefix}{m}")),
        Error::InvalidArgument { name, detail } => Error::InvalidArgument {
            name,
            detail: format!("{prefix}{detail}"),
        },
        Error::MissingArgument(name) => Error::InvalidArgument {
            name: name.clone(),
            detail: format!("{prefix}the door says `{name}` is missing"),
        },
        other => Error::Endpoint(format!("{prefix}{other}")),
    }
}

/// Decide whether an entries answer needs another page. A cursor must advance.
pub(crate) fn entries_next(
    after: u64,
    top: u64,
    cursor: Option<u64>,
    empty: bool,
    full: bool,
    last: bool,
) -> std::result::Result<Option<u64>, String> {
    if empty {
        return Ok(None);
    }
    if let Some(cursor) = cursor {
        if cursor <= after {
            return Err(format!(
                "entries cursor {cursor} does not advance past {after}"
            ));
        }
        return Ok(Some(cursor));
    }
    Ok((!last && full && top > after).then_some(top))
}

// ------------------------------------------------------------------------------ parsing

/// A Turtle answer, by subject.
pub(crate) struct Graph {
    subjects: Vec<String>,
    by: BTreeMap<String, Vec<(String, Term)>>,
}

impl Graph {
    pub(crate) fn parse(bytes: &[u8]) -> std::result::Result<Graph, String> {
        let mut graph = Graph {
            subjects: Vec::new(),
            by: BTreeMap::new(),
        };
        for quad in RdfParser::from_format(RdfFormat::Turtle).for_slice(bytes) {
            let quad = quad.map_err(|e| format!("not Turtle: {e}"))?;
            let subject = match &quad.subject {
                oxigraph::model::NamedOrBlankNode::NamedNode(n) => n.as_str().to_string(),
                oxigraph::model::NamedOrBlankNode::BlankNode(b) => format!("_:{}", b.as_str()),
            };
            if !graph.by.contains_key(&subject) {
                graph.subjects.push(subject.clone());
            }
            graph
                .by
                .entry(subject)
                .or_default()
                .push((quad.predicate.as_str().to_string(), quad.object));
        }
        Ok(graph)
    }

    pub(crate) fn continue_after(&self) -> Option<u64> {
        let predicate = ikigai_layers::rdf::layers_continue_after();
        self.subjects
            .iter()
            .find_map(|subject| self.value(subject, &predicate))
            .and_then(|value| value.parse().ok())
    }

    fn values(&self, subject: &str, predicate: &str) -> Vec<String> {
        self.by
            .get(subject)
            .into_iter()
            .flatten()
            .filter(|(p, _)| p == predicate)
            .map(|(_, o)| match o {
                Term::NamedNode(n) => n.as_str().to_string(),
                Term::BlankNode(b) => format!("_:{}", b.as_str()),
                Term::Literal(l) => l.value().to_string(),
                #[allow(unreachable_patterns)]
                _ => String::new(),
            })
            .collect()
    }

    fn value(&self, subject: &str, predicate: &str) -> Option<String> {
        self.values(subject, predicate).into_iter().next()
    }
}

fn local(iri: &str) -> String {
    iri.rsplit(['#', '/', ':'])
        .next()
        .unwrap_or(iri)
        .to_string()
}

/// Every subject under `prefix` that carries an `ik:seq`, as entries, ascending by `seq`.
fn entries_of(graph: &Graph, prefix: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = graph
        .subjects
        .iter()
        .filter(|s| s.starts_with(prefix))
        .filter_map(|s| {
            let seq = graph.value(s, &ik("seq"))?.parse().ok()?;
            let types = graph.values(s, RDF_TYPE);
            let kind = types
                .iter()
                .find(|t| t.starts_with(IK))
                .or(types.first())
                .map(|t| local(t))
                .unwrap_or_else(|| "Entry".to_string());
            let file = (kind == "File").then(|| FileMeta {
                name: graph.value(s, &ik("fileName")).unwrap_or_default(),
                media_type: graph.value(s, &ik("mediaType")).unwrap_or_default(),
                hash: graph.value(s, &ik("contentHash")).unwrap_or_default(),
                size: graph.value(s, &ik("byteSize")).and_then(|v| v.parse().ok()),
            });
            Some(Entry {
                iri: s.clone(),
                // An entry's id is its last segment; a tuple's, the rest of its subject under
                // the layer (`offer-01m…`), so an offer and a report never share an anchor.
                id: s[prefix.len()..].replace(':', "-"),
                seq,
                kind,
                who: graph.value(s, PROV_ATTRIBUTED).unwrap_or_default(),
                created: graph.value(s, DCT_CREATED).unwrap_or_default(),
                title: graph.value(s, DCT_TITLE),
                body: graph
                    .value(s, &ik("body"))
                    .or_else(|| graph.value(s, &ik("brief")))
                    .or_else(|| graph.value(s, &ik("note"))),
                repository: graph.value(s, &ik("repository")),
                severity: graph.value(s, &ik("severity")).map(|v| local(&v)),
                in_reply_to: graph.value(s, &ik("inReplyTo")),
                supersedes: graph.value(s, &ik("supersedes")),
                addressed_to: graph.value(s, &ik("addressedTo")),
                offer: graph.value(s, &ik("offer")),
                file,
                subjects: graph.values(s, DCT_SUBJECT),
            })
        })
        .collect();
    out.sort_by_key(|e| e.seq);
    out
}

/// Every `prov:Activity` in a receipts answer, ascending by `seq`.
fn receipts_of(graph: &Graph) -> Vec<Receipt> {
    let mut out: Vec<Receipt> = graph
        .subjects
        .iter()
        .filter(|s| graph.values(s, RDF_TYPE).iter().any(|t| t == PROV_ACTIVITY))
        .filter_map(|s| {
            let tuple = graph.value(s, PROV_USED).unwrap_or_default();
            Some(Receipt {
                iri: s.clone(),
                seq: graph.value(s, &ik("seq"))?.parse().ok()?,
                taker: graph.value(s, PROV_ASSOCIATED).unwrap_or_default(),
                ended: graph.value(s, PROV_ENDED).unwrap_or_default(),
                title: graph.value(&tuple, DCT_TITLE),
                offer: graph.value(&tuple, &ik("offer")),
                tuple,
            })
        })
        .collect();
    out.sort_by_key(|r| r.seq);
    out
}

// ------------------------------------------------------------------------------ posting

/// The entry a say form posts: one `ik:Message` or `ik:Question` about `<urn:layer:new>`, with
/// its body and, when it answers one, the entry it replies to — serialized by oxigraph, so
/// the body cannot reshape the Turtle.
///
/// ```
/// use ikigai_gonk::layers_view::say_turtle;
/// let t = say_turtle("question", "Is \"this\" > that?\n", Some("urn:layer:talk:entry:01a")).unwrap();
/// assert!(t.contains("Question"));
/// assert!(t.contains("urn:layer:talk:entry:01a"));
/// assert!(say_turtle("brief", "x", None).is_err());
/// assert!(say_turtle("message", "  ", None).is_err());
/// ```
///
/// # Errors
///
/// A kind other than `message` or `question`, an empty body, a reply target that is not an
/// IRI.
pub fn say_turtle(
    kind: &str,
    body: &str,
    reply_to: Option<&str>,
) -> std::result::Result<String, Error> {
    entry_turtle(kind, body, reply_to, None)
}

/// The `ik:Question` an "Ask a question about this" form posts: [`say_turtle`] with
/// `dcterms:subject` naming the feed entry.
///
/// ```
/// use ikigai_gonk::layers_view::ask_turtle;
/// let t = ask_turtle("Why?", "urn:layer:releases:entry:01a").unwrap();
/// assert!(t.contains("Question"));
/// assert!(t.contains("subject"));
/// assert!(t.contains("urn:layer:releases:entry:01a"));
/// assert!(ask_turtle(" ", "urn:layer:releases:entry:01a").is_err());
/// ```
///
/// # Errors
///
/// An empty body, a subject that is not an IRI.
pub fn ask_turtle(body: &str, subject: &str) -> std::result::Result<String, Error> {
    entry_turtle("question", body, None, Some(subject))
}

fn entry_turtle(
    kind: &str,
    body: &str,
    reply_to: Option<&str>,
    about: Option<&str>,
) -> std::result::Result<String, Error> {
    let class = match kind {
        "message" => "Message",
        "question" => "Question",
        other => {
            return Err(Error::InvalidArgument {
                name: "kind".to_string(),
                detail: format!(
                    "`{other}` is not a kind this page posts: a message or a question (briefs, \
                     issues and files are posted by a client, not this page)"
                ),
            })
        }
    };
    if body.trim().is_empty() {
        return Err(Error::InvalidArgument {
            name: "body".to_string(),
            detail: "the post is empty: write something first".to_string(),
        });
    }
    let named = |iri: &str| {
        NamedNode::new(iri).map_err(|e| Error::InvalidArgument {
            name: "reply_to".to_string(),
            detail: format!("`{iri}` is not an IRI: {e}"),
        })
    };
    let subject = named("urn:layer:new")?;
    let mut triples = vec![
        Triple::new(subject.clone(), named(RDF_TYPE)?, named(&ik(class))?),
        Triple::new(
            subject.clone(),
            named(&ik("body"))?,
            Literal::new_simple_literal(body),
        ),
    ];
    if let Some(reply) = reply_to {
        triples.push(Triple::new(
            subject.clone(),
            named(&ik("inReplyTo"))?,
            named(reply)?,
        ));
    }
    if let Some(about) = about {
        triples.push(Triple::new(subject, named(DCT_SUBJECT)?, named(about)?));
    }
    let mut serializer = RdfSerializer::from_format(RdfFormat::Turtle)
        .with_prefix("ik", IK)
        .map_err(|e| Error::Endpoint(e.to_string()))?
        .for_writer(Vec::new());
    for triple in &triples {
        serializer
            .serialize_triple(triple)
            .map_err(|e| Error::Endpoint(e.to_string()))?;
    }
    let bytes = serializer
        .finish()
        .map_err(|e| Error::Endpoint(e.to_string()))?;
    String::from_utf8(bytes).map_err(|e| Error::Endpoint(e.to_string()))
}

/// Whether `id` is shaped like an entry id: the last segment of an entry IRI.
fn is_entry_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// ------------------------------------------------------------------------------ rendering

/// Who a principal is, in a few words: a participant's short name, `(you)` for the identity.
fn who(principal: &str, me: Option<&Me>) -> String {
    let short = principal
        .strip_prefix(PARTICIPANT_PREFIX)
        .map(str::to_string)
        .or_else(|| {
            principal
                .strip_prefix("urn:iki:host:")
                .and_then(|rest| rest.split(':').next())
                .map(|host| format!("{host} (a machine)"))
        })
        .unwrap_or_else(|| principal.to_string());
    if me.is_some_and(|m| m.principal == principal) {
        format!("{short} (you)")
    } else {
        short
    }
}

/// A file's size in words.
fn size_words(size: Option<u64>) -> String {
    match size {
        None => "size not stated".to_string(),
        Some(n) if n < 1024 => format!("{n} bytes"),
        Some(n) if n < 1024 * 1024 => format!("{:.1} KB ({n} bytes)", n as f64 / 1024.0),
        Some(n) => format!("{:.1} MB ({n} bytes)", n as f64 / (1024.0 * 1024.0)),
    }
}

/// The name a downloaded file is saved under: the bare name, never a path.
fn bare_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = base.chars().filter(|c| !c.is_control()).collect();
    match clean.trim() {
        "" | "." | ".." => "download".to_string(),
        kept => kept.to_string(),
    }
}

fn kind_word(kind: &str) -> String {
    match kind {
        "Message" => "Message",
        "Question" => "Question",
        "Brief" => "Brief",
        "Issue" => "Issue",
        "File" => "File",
        "Offer" => "Offer",
        "Progress" => "Progress report",
        "Release" => "Release",
        "Handback" => "Hand-back",
        other => return other.to_string(),
    }
    .to_string()
}

fn verbs_sentence(info: &LayerInfo) -> String {
    let mut can = Vec::new();
    if info.holds("read") {
        can.push("read");
    }
    if info.holds("feed") {
        can.push("follow");
    }
    let posts = info.holds("say") && info.model == Model::Channel && !info.is_feed();
    if posts {
        can.push("post");
    }
    let mut sentence = format!("You may {}", list_words(&can));
    if !posts {
        sentence.push_str("; this page offers no way to write here");
    }
    sentence.push('.');
    sentence
}

fn list_words(words: &[&str]) -> String {
    match words {
        [] => "nothing".to_string(),
        [one] => (*one).to_string(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

fn model_word(info: &LayerInfo) -> String {
    if info.is_feed() {
        return "a feed: read-only announcements from its publishers".to_string();
    }
    match &info.model {
        Model::Channel => "a channel: messages, questions, briefs, issues and files".to_string(),
        Model::Tuplespace => "a task layer: offers taken atomically, with receipts".to_string(),
        Model::Other(m) => format!("a `{m}` layer, which this page cannot show"),
    }
}

/// What every row of one page is drawn against: who the identity is, and how a layer entry's
/// ledger references link (ledger [#1856](http://localhost:1062/l/default/item/1856)).
struct Rows<'a> {
    /// Who the door says the identity is.
    me: Option<&'a Me>,
    /// The ledgers this gonk holds that the viewer may read: a qualified `bobby#2` links only
    /// into one of them.
    held: Vec<String>,
    /// The principals whose entries are this host's own side: the identity, and [`LOCAL_KEY`]'s.
    local: BTreeSet<String>,
    /// Entry id to rendered body ([`Rows::render_bodies`]). An entry without one is shown as
    /// written.
    markdown: BTreeMap<String, String>,
    /// Every feed the identity reads: its name → its label, and whether this viewer subscribes.
    feeds: BTreeMap<String, (String, bool)>,
    /// On a feed's page, the feed and the channels the viewer may ask in ([`own_channels`]).
    ask: Option<(String, Vec<(String, String)>)>,
}

impl<'a> Rows<'a> {
    /// The rows `inv`'s viewer is shown: the ledgers are the ones the header lists for it
    /// ([`web::readable_ledgers`]), never a name from the layer.
    fn new(web: &Web, inv: &Invocation<'_>, view: &LayersView, me: Option<&'a Me>) -> Rows<'a> {
        let mut local = lock(&view.local).clone();
        if let Some(me) = me {
            local.insert(me.principal.clone());
        }
        Rows {
            me,
            held: web::readable_ledgers(web, inv.capability)
                .iter()
                .map(|l| l.name().to_string())
                .collect(),
            local,
            markdown: BTreeMap::new(),
            feeds: BTreeMap::new(),
            ask: None,
        }
    }

    /// Know the feeds, so a question about one of their entries can link back; and, when
    /// `layer` is a feed, offer its entries' "Ask a question about this".
    fn for_layer(
        &mut self,
        inv: &Invocation<'_>,
        view: &LayersView,
        snapshot: &Snapshot,
        layer: &LayerInfo,
    ) {
        let viewer = viewer(inv);
        self.feeds = snapshot
            .layers
            .values()
            .filter(|l| l.info.is_feed())
            .map(|l| {
                let subscribed = view.shown(&viewer, &l.info);
                (l.info.name.clone(), (l.info.label.clone(), subscribed))
            })
            .collect();
        if layer.is_feed() && crate::admit::offers(inv.capability, CAP_SAY) {
            let channels = own_channels(snapshot);
            if !channels.is_empty() {
                self.ask = Some((layer.name.clone(), channels));
            }
        }
    }

    /// Render `entries`' bodies as Markdown for [`entry_row`], each through the hub's cache.
    async fn render_bodies<'e>(
        &mut self,
        inv: &Invocation<'_>,
        entries: impl Iterator<Item = &'e Entry>,
    ) {
        for entry in entries {
            let Some(body) = entry.body.as_deref() else {
                continue;
            };
            let refs = self.refs(&entry.who);
            if let Some(fragment) = render::rendered_markdown(inv, body, &refs).await {
                self.markdown.insert(entry.id.clone(), fragment);
            }
        }
    }

    /// The [`render::LINKIFY_ATTR`] value of an entry `author` wrote: a bare `ledger #N` is
    /// `default`'s on this host's side and the author's own ledger (not linked) on any other.
    fn refs(&self, author: &str) -> String {
        let held: Vec<&str> = self.held.iter().map(String::as_str).collect();
        let bare = self
            .local
            .contains(author)
            .then_some(crate::config::DEFAULT_LEDGER);
        render::layer_refs(bare, &held)
    }
}

fn entry_row(
    name: &str,
    entry: &Entry,
    layer: &str,
    cx: &Rows<'_>,
    new: bool,
    replies: bool,
    item: Option<&ItemLink>,
) -> String {
    let me = cx.me;
    let anchor = format!("entry-{}", entry.id);
    let mut attributes: Vec<(&str, String)> = vec![
        ("id", entry.id.clone()),
        ("anchor", anchor.clone()),
        ("href", format!("#{anchor}")),
        ("seq", entry.seq.to_string()),
        ("kind", entry.kind.to_lowercase()),
        ("kind-label", kind_word(&entry.kind)),
        ("who", who(&entry.who, me)),
        ("datetime", entry.created.clone()),
        ("when", web::when(&entry.created)),
        ("new", if new { "true" } else { "false" }.to_string()),
    ];
    if let Some(title) = &entry.title {
        attributes.push(("title", title.clone()));
    }
    if let Some(repo) = &entry.repository {
        attributes.push(("repository", repo.clone()));
        if repo.starts_with("https://") {
            attributes.push(("repository-href", repo.clone()));
        }
    }
    if let Some(severity) = &entry.severity {
        attributes.push(("severity", severity.clone()));
    }
    for (name, target) in [
        ("reply", &entry.in_reply_to),
        ("supersedes", &entry.supersedes),
    ] {
        if let Some(target) = target {
            let id = local(target);
            attributes.push((
                if name == "reply" {
                    "reply-label"
                } else {
                    "supersedes-label"
                },
                id.clone(),
            ));
            attributes.push((
                if name == "reply" {
                    "reply-href"
                } else {
                    "supersedes-href"
                },
                format!("#entry-{id}"),
            ));
        }
    }
    if entry.kind == "Question" {
        let about = entry.subjects.iter().find_map(|subject| {
            let (feed, id) = feed_entry(subject)?;
            let (label, subscribed) = cx.feeds.get(feed)?;
            Some((feed, id, label, *subscribed))
        });
        if let Some((feed, id, label, subscribed)) = about {
            attributes.push(("about-label", label.clone()));
            if subscribed {
                attributes.push(("about-href", format!("{PAGE_PATH}/{feed}#entry-{id}")));
            }
        }
    }
    if let Some(to) = &entry.addressed_to {
        attributes.push(("addressed-to", who(to, me)));
    }
    if let Some(offer) = &entry.offer {
        attributes.push(("offer", local(offer)));
    }
    if let Some((words, path)) = item {
        attributes.push(("item-label", words.clone()));
        attributes.push(("item-href", path.clone()));
    }
    if let Some(file) = &entry.file {
        let name = bare_name(&file.name);
        attributes.push(("file-name", name));
        attributes.push(("media-type", file.media_type.clone()));
        attributes.push(("size", size_words(file.size)));
        attributes.push(("digest", file.hash.clone()));
        attributes.push((
            "download-href",
            format!("{PAGE_PATH}/{layer}/file/{}", entry.id),
        ));
    }
    if replies {
        attributes.push((
            "answer-href",
            format!("{PAGE_PATH}/{layer}?reply={}#say", entry.id),
        ));
    }
    let attributes: Vec<(&str, &str)> = attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let refs = cx.refs(&entry.who);
    // A fragment `render::entry_markdown` built is markup; anything else is text.
    let body = match (cx.markdown.get(&entry.id), entry.body.as_deref()) {
        (Some(fragment), _) => render::wrap("rendered", &[], fragment),
        (None, Some(b)) => element("body", &[("linkify", &refs)], b),
        (None, None) => String::new(),
    };
    let ask = match &cx.ask {
        Some((feed, channels)) if name == "entry" => ask_form(feed, &entry.id, channels),
        _ => String::new(),
    };
    wrap(name, &attributes, &format!("{body}{ask}"))
}

/// A feed entry's "Ask a question about this" form.
fn ask_form(feed: &str, id: &str, channels: &[(String, String)]) -> String {
    let rows: String = channels
        .iter()
        .map(|(name, label)| element("ask-channel", &[("name", name), ("label", label)], ""))
        .collect();
    wrap(
        "ask",
        &[
            ("action", ASK_PATH),
            ("feed", feed),
            ("entry", id),
            ("single", if channels.len() == 1 { "true" } else { "false" }),
        ],
        &rows,
    )
}

/// The channels the identity may post a question to: `say` on a channel that is not a feed,
/// and a person posting. Empty hides the form.
fn own_channels(snapshot: &Snapshot) -> Vec<(String, String)> {
    snapshot
        .layers
        .values()
        .filter(|l| may_post(snapshot, &l.info))
        .map(|l| (l.info.name.clone(), l.info.label.clone()))
        .collect()
}

/// `(feed, entry id)` when `iri` names an entry of a layer: `urn:layer:{feed}:entry:{id}`.
fn feed_entry(iri: &str) -> Option<(&str, &str)> {
    let (feed, id) = iri.strip_prefix("urn:layer:")?.split_once(":entry:")?;
    (crate::layer::is_layer_name(feed) && is_entry_id(id)).then_some((feed, id))
}

fn receipt_row(receipt: &Receipt, me: Option<&Me>, new: bool, item: Option<&ItemLink>) -> String {
    let taker = who(&receipt.taker, me);
    let seq = receipt.seq.to_string();
    let when = web::when(&receipt.ended);
    let fallback = local(&receipt.tuple);
    let mut attributes: Vec<(&str, &str)> = vec![
        ("taker", &taker),
        ("datetime", &receipt.ended),
        ("when", &when),
        ("seq", &seq),
        ("what", receipt.title.as_deref().unwrap_or(&fallback)),
        ("new", if new { "true" } else { "false" }),
    ];
    if let Some((words, path)) = item {
        attributes.push(("item-label", words));
        attributes.push(("item-href", path));
    }
    element("receipt", &attributes, "")
}

/// Rows as chunk documents of at most [`render::CHUNK_ROWS`] rows and about half of
/// [`render::MAX_CHUNK_BYTES`]: xrust's cost is superlinear in one document (ledger #519).
fn chunks(rows: &[String]) -> Vec<String> {
    let budget = render::MAX_CHUNK_BYTES / 2;
    let tag_budget = render::MAX_MARKDOWN_TAGS;
    let mut out = Vec::new();
    let mut current = String::new();
    let mut count = 0;
    let mut tags = 0;
    for row in rows {
        let row_tags = row.matches('<').count();
        if count > 0
            && (count >= render::CHUNK_ROWS
                || current.len() + row.len() > budget
                || tags + row_tags > tag_budget)
        {
            out.push(render::chunk(&std::mem::take(&mut current)));
            count = 0;
            tags = 0;
        }
        tags += row_tags;
        current.push_str(row);
        count += 1;
    }
    if count > 0 {
        out.push(render::chunk(&current));
    }
    out
}

async fn rendered(inv: &Invocation<'_>, rows: &[String]) -> Result<String> {
    render::rendered_chunks(inv, &chunks(rows)).await
}

/// The notices a page shows above its content: not configured, or the door down.
fn notices(view: Option<&LayersView>, snapshot: &Snapshot) -> String {
    let mut out = String::new();
    match view {
        None => out.push_str(&element(
            "notice",
            &[
                ("kind", "info"),
                (
                    "config",
                    &format!("{KEY} = \"quic://<host>:<port> <certificate directory>\""),
                ),
            ],
            "The Layers page is not configured on this server. Add one line to config.toml and \
             restart gonk: the layer host's door, and the certificate directory of the identity \
             to read and post as (its client.crt, client.key and the server.crt it pins). It \
             never uses this server's own certificates.",
        )),
        Some(view) => {
            if let Some(down) = &snapshot.down {
                out.push_str(&element(
                    "notice",
                    &[("kind", "error")],
                    &format!(
                        "The layer door at {} cannot be reached: {down}. This page shows what \
                         was read before; it updates when the door answers again.",
                        view.origin()
                    ),
                ));
            } else if !snapshot.discovered {
                out.push_str(&element(
                    "notice",
                    &[("kind", "info")],
                    &format!("Reading the layers from {}…", view.origin()),
                ));
            }
        }
    }
    out
}

pub(crate) fn viewer(inv: &Invocation<'_>) -> String {
    inv.capability
        .principal()
        .map(str::to_string)
        .unwrap_or_else(|| "anonymous".to_string())
}

/// What a page says to a caller without [`CAP_READ`].
fn lacking() -> web::Lacking {
    web::Lacking {
        signed_out: "Sign in to read the layers.".to_string(),
        signed_in: "Your passkey's grant doesn't include the Layers page.".to_string(),
        needs: vec![
            (
                CAP_READ.to_string(),
                "to read the layers and follow them".to_string(),
            ),
            (
                CAP_SAY.to_string(),
                "to post to them, as the identity the page is configured with".to_string(),
            ),
        ],
    }
}

/// Whether the identity may post on `layer` through this page: the `say` verb, a channel,
/// and a PERSON, so a post is never stamped as a machine.
fn may_post(snapshot: &Snapshot, info: &LayerInfo) -> bool {
    info.holds("say")
        && info.model == Model::Channel
        && !info.is_feed()
        && snapshot
            .me
            .as_ref()
            .is_some_and(|m| m.kind.as_deref() == Some("person"))
}

/// What the page's banner says about the door, as its watcher carries it (`door=`): an answer
/// sends the banner only when this differs, so a poll that changes nothing replaces nothing a
/// person may be reading.
fn door_state(snapshot: &Snapshot) -> &'static str {
    if snapshot.down.is_some() {
        "down"
    } else if !snapshot.discovered {
        "reading"
    } else {
        "ok"
    }
}

/// The page's watcher: asks `url` once, [`LIVE_EVERY_SECS`] after it is put on the page
/// ([`DOWN_EVERY_SECS`] while the door is down), and is replaced by the answer, which carries
/// the next one. A failed ask is re-armed by `web/gonk.js` with a backoff (ledger #1705).
fn watch(url: String, down: bool) -> String {
    let trigger = format!(
        "load delay:{}s",
        if down {
            DOWN_EVERY_SECS
        } else {
            LIVE_EVERY_SECS
        }
    );
    element("watch", &[("url", &url), ("trigger", &trigger)], "")
}

pub(crate) async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("gonk-layers-call".to_string())
        .spawn(move || {
            let _ = tx.send(work());
        })
        .map_err(|e| Error::Endpoint(format!("no thread for the layer door: {e}")))?;
    rx.await
        .map_err(|_| Error::Endpoint("the layer door's call panicked".to_string()))
}

/// Bound the whole read, including waiting for the follower's synchronization lock.
async fn catch_up_post(view: &Arc<LayersView>, name: &str) -> bool {
    let view = Arc::clone(view);
    let name = name.to_string();
    matches!(
        crate::agents::within(
            Instant::now() + view.post_read_timeout,
            off_thread(move || view.catch_up_post(&name))
        )
        .await,
        Some(Ok(Ok(())))
    )
}

/// Start the follower and wait (off the async thread) for the first read.
/// Whether the viewer may read `layer` on the Layers page (ledger #3238): the page's own grant,
/// and the layer among those this server reads. The name resolver's check, at follow time.
pub(crate) async fn may_read_layer(
    view: Option<&Arc<LayersView>>,
    inv: &Invocation<'_>,
    layer: &str,
) -> bool {
    let Some(view) = view else { return false };
    let viewer = viewer(inv);
    inv.capability.allows(CAP_READ)
        && ready(view).await.is_ok_and(|snapshot| {
            snapshot
                .layers
                .get(layer)
                .is_some_and(|l| view.shown(&viewer, &l.info))
        })
}

async fn ready(view: &Arc<LayersView>) -> Result<Snapshot> {
    view.start();
    let waiting = Arc::clone(view);
    off_thread(move || {
        waiting.wait_first_read(FIRST_READ);
        waiting.snapshot()
    })
    .await
}

fn layer_binding(inv: &Invocation<'_>) -> Result<String> {
    let layer = web::binding(inv, "layer")?;
    if !crate::layer::is_layer_name(&layer) {
        return Err(Error::NotFound(format!("`{layer}` is not a layer name")));
    }
    Ok(layer)
}

fn arg(name: &str, summary: &str) -> ArgSpec {
    ArgSpec::new(name).summary(summary).class(XSD_STRING)
}

fn layer_arg() -> ArgSpec {
    arg("layer", "the layer's name: `urn:layer:{layer}`").binding()
}

// ------------------------------------------------------------------------------ the pages

/// How the inquiry client's five layers stand for one viewer of the Layers page (ledger #5401).
#[derive(Debug, Clone, Copy)]
pub(crate) enum Inquiries<'a> {
    /// No inquiry client: every layer is listed and counted as itself.
    None,
    /// The client is configured and this viewer does not hold its read token: the five layers
    /// it names are neither listed nor counted.
    Hidden(&'a Layers),
    /// The viewer reads the client: the five are one Inquiries row.
    Row(&'a Layers),
}

impl Inquiries<'_> {
    /// Whether `name` is one of the five the configuration names, so not a row of its own.
    fn grouped(&self, name: &str) -> bool {
        match self {
            Inquiries::None => false,
            Inquiries::Hidden(layers) | Inquiries::Row(layers) => {
                inquiry_names(layers).contains(&name)
            }
        }
    }
}

/// The five layers an inquiry client names, in [`crate::inquiry::LAYER_KEYS`]' order.
fn inquiry_names(layers: &Layers) -> [&str; 5] {
    [
        &layers.inquiry,
        &layers.spam,
        &layers.holding,
        &layers.examples,
        &layers.intents,
    ]
    .map(String::as_str)
}

/// A spam message a person confirmed (`…:inquiry:id:{id}:confirmed:{seq}`, ikigai-inquiry's
/// `confirmed_subject`): kept, not waiting.
fn is_confirmed_copy(iri: &str) -> bool {
    iri.contains(":confirmed:")
}

/// The Inquiries row's numbers ([`LayersView::inquiry_count`]).
#[derive(Debug, Clone, Default)]
pub(crate) struct InquiryCount {
    /// Waiting in inquiry, holding and spam: how many, and whether the copy's page of pending
    /// messages was full (so there may be more).
    waiting: [(u64, bool); 3],
    /// How many of them are new to the viewer: the sum of `fresh`, which the header, the tab
    /// and the row's heading say.
    pub(crate) new: u64,
    /// How many are new in each of inquiry, holding and spam (ledger #5499), so the row can say
    /// which page has them.
    fresh: [u64; 3],
    /// Whether the door names each of inquiry, holding and spam, and whether each has been
    /// read: a link says "not read yet" while a layer behind it is named and not read.
    present: [bool; 3],
    synced: [bool; 3],
    /// Whether all three layers have been read.
    read: bool,
}

impl InquiryCount {
    /// The row's heading (ledger #5499): "N new", and "N new, in spam" when every new message
    /// is in spam, so nobody looks for them under Waiting inquiries. Never "nothing new" for a
    /// layer not read yet.
    fn heading_words(&self) -> String {
        let words = unread_words(self.read, self.new);
        if self.read && self.new > 0 && self.fresh[2] == self.new {
            format!("{words}, in spam")
        } else {
            words
        }
    }

    /// What a link to the page showing `layers` (indexes into inquiry, holding and spam) says
    /// beside its name (ledger #5499): "2 new", "2 or more new" when a layer's page of pending
    /// messages was full, "not read yet", or nothing when nothing there is new. A layer the
    /// door does not name was never read and counts nothing.
    fn link_words(&self, layers: &[usize]) -> String {
        if layers.iter().any(|&i| self.present[i] && !self.synced[i]) {
            return "not read yet".to_string();
        }
        let new: u64 = layers.iter().map(|&i| self.fresh[i]).sum();
        let more = layers.iter().any(|&i| self.waiting[i].1);
        match (new, more) {
            (0, _) => String::new(),
            (n, true) => format!("{n} or more new"),
            (n, false) => format!("{n} new"),
        }
    }

    /// "Waiting: 2 inquiries, no held message and 1 spam message."
    fn waiting_words(&self) -> String {
        let say = |(n, more): (u64, bool), one: &str, many: &str| match (n, more) {
            (n, true) => format!("{n} or more {many}"),
            (0, false) => format!("no {one}"),
            (1, false) => format!("1 {one}"),
            (n, false) => format!("{n} {many}"),
        };
        format!(
            "Waiting: {}, {} and {}.",
            say(self.waiting[0], "inquiry", "inquiries"),
            say(self.waiting[1], "held message", "held messages"),
            say(self.waiting[2], "spam message", "spam messages"),
        )
    }
}

/// Which view a page reads right now: the identity [`KEY`] configures, or the one that joined
/// the public feeds ([`crate::feeds_join`]), which can appear and go while the server runs.
#[derive(Clone, Default)]
pub struct Views {
    own: Option<Arc<LayersView>>,
    feeds: Option<Arc<PublicFeeds>>,
    inquiry: Option<Arc<crate::inquiry::Inquiry>>,
}

impl Views {
    /// The pages' views: the configured one, and the public feeds this server may join.
    pub fn new(own: Option<Arc<LayersView>>, feeds: Option<Arc<PublicFeeds>>) -> Views {
        Views {
            own,
            feeds,
            inquiry: None,
        }
    }

    pub(crate) fn with_inquiry(mut self, inquiry: Option<Arc<crate::inquiry::Inquiry>>) -> Self {
        self.inquiry = inquiry;
        self
    }

    pub(crate) fn inquiry_layers(&self, inv: &Invocation<'_>) -> Option<&Layers> {
        self.inquiry.as_ref()?.readable_layers(inv.capability)
    }

    /// How the inquiry layers stand for this caller (ledger #5401): one row for a reader of the
    /// inquiry views, hidden from anyone else, and themselves without the client.
    pub(crate) fn inquiries(&self, inv: &Invocation<'_>) -> Inquiries<'_> {
        match &self.inquiry {
            None => Inquiries::None,
            Some(inquiry) => match inquiry.readable_layers(inv.capability) {
                Some(layers) => Inquiries::Row(layers),
                None => Inquiries::Hidden(inquiry.layers()),
            },
        }
    }

    /// The view that reads for a page now; `None` when nothing is configured or joined.
    pub fn current(&self) -> Option<Arc<LayersView>> {
        match (&self.own, &self.feeds) {
            (Some(own), feeds) => {
                if let Some(feeds) = feeds {
                    feeds.sync();
                }
                Some(Arc::clone(own))
            }
            (None, Some(feeds)) => feeds.view_for_pages(),
            (None, None) => None,
        }
    }
}

impl From<Option<Arc<LayersView>>> for Views {
    fn from(own: Option<Arc<LayersView>>) -> Views {
        Views::new(own, None)
    }
}

/// Bind the page's resources into the HTTP face's page space.
pub fn bind(space: EndpointSpace, web: &Arc<Web>, view: impl Into<Views>) -> EndpointSpace {
    let view: Views = view.into();
    let template = |t: &str| UriTemplate::parse(t).expect("a constant template");
    space
        .bind(
            Exact::new(PAGE_IRI),
            Overview {
                web: Arc::clone(web),
                view: view.clone(),
                by_kind: false,
            },
        )
        .bind(
            template(KIND_PAGE_TEMPLATE),
            Overview {
                web: Arc::clone(web),
                view: view.clone(),
                by_kind: true,
            },
        )
        .bind(
            Exact::new(WAIT_IRI),
            Wait {
                web: Arc::clone(web),
                view: view.clone(),
            },
        )
        .bind(Exact::new(COUNT_IRI), Count { view: view.clone() })
        .bind(
            Exact::new(FEEDS_IRI),
            FeedsPage {
                web: Arc::clone(web),
                view: view.clone(),
            },
        )
        .bind(
            Exact::new(FEEDS_REV_IRI),
            FeedsRev {
                web: Arc::clone(web),
                view: view.clone(),
            },
        )
        .bind(
            Exact::new(SUBSCRIBE_IRI),
            Subscribe {
                web: Arc::clone(web),
                view: view.clone(),
            },
        )
        .bind(
            Exact::new(JOIN_IRI),
            JoinFeeds {
                web: Arc::clone(web),
                view: view.clone(),
            },
        )
        .bind(
            Exact::new(LEAVE_IRI),
            LeaveFeeds {
                web: Arc::clone(web),
                view: view.clone(),
            },
        )
        .bind(Exact::new(ASK_IRI), Ask { view: view.clone() })
        .bind(template(SAY_TEMPLATE), Say { view: view.clone() })
        .bind(template(FILE_TEMPLATE), File { view: view.clone() })
        .bind(
            template(LAYER_PAGE_TEMPLATE),
            LayerPage {
                web: Arc::clone(web),
                view,
            },
        )
}

/// One tab of the Layers page (ledger #3883): a kind of which the viewer sees a layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    /// The kind's `skos:notation`, or [`layer_kinds::OTHER_KEY`]: `/layers/kind/{key}`.
    pub key: String,
    /// The kind's `skos:prefLabel`, or [`layer_kinds::OTHER_LABEL`].
    pub label: String,
    /// How many entries of its layers the viewer has not been shown.
    pub unread: u64,
}

impl Tab {
    fn href(&self) -> String {
        KIND_PAGE_PATH.replace("{key}", &ikigai_fn::html::url_segment(&self.key))
    }
}

/// The tab a layer is under: its kind's key, or "other" for a kind the vocabulary does not list
/// or none at all, so that no layer is ever hidden.
fn tab_key(info: &LayerInfo) -> &'static str {
    info.kind
        .as_deref()
        .and_then(layer_kinds::of_iri)
        .map_or(layer_kinds::OTHER_KEY, |k| k.key.as_str())
}

/// The tab `/layers` shows: the first with unread entries, else the first.
fn landing(tabs: &[Tab]) -> Option<&Tab> {
    tabs.iter().find(|t| t.unread > 0).or(tabs.first())
}

/// The tabs, as the page's elements: the selected one is `current`, and each says whether any of
/// its layers has unread entries.
fn tab_elements(tabs: &[Tab], selected: Option<&str>) -> String {
    tabs.iter()
        .map(|tab| {
            element(
                "layer-kind",
                &[
                    ("key", &tab.key),
                    ("label", &tab.label),
                    ("href", &tab.href()),
                    (
                        "current",
                        if Some(tab.key.as_str()) == selected {
                            "true"
                        } else {
                            "false"
                        },
                    ),
                    ("new", if tab.unread > 0 { "true" } else { "false" }),
                ],
                "",
            )
        })
        .collect()
}

/// Navigation only. Inquiry fields stay behind the inquiry client's own read check.
fn inquiry_link(layers: &Layers, name: &str) -> String {
    let (href, label) = if name == layers.inquiry || name == layers.holding {
        (crate::inquiry::PENDING_PATH, "Pending inquiries")
    } else if name == layers.spam {
        (crate::inquiry::SPAM_PATH, "Spam inquiries")
    } else if name == layers.examples {
        (crate::inquiry::CONFIRMED_PATH, "Confirmed spam")
    } else {
        return String::new();
    };
    element("layer-inquiry-link", &[("href", href)], label)
}

/// What a person reads on one of the five layers' own pages: where its messages are read, and
/// on the intents layer that nothing there is theirs to do (ledger #5401).
fn inquiry_hint(layers: &Layers, name: &str) -> String {
    let note = if name == layers.examples {
        "This layer holds spam a person confirmed so the server can compare later inquiries with it."
    } else if name == layers.intents {
        "This layer holds decisions waiting for the server that runs the contact form to apply them. \
         Each is a note to that server, none of them is a new message, and nothing here is for you \
         to do."
    } else {
        return inquiry_link(layers, name);
    };
    element("inquiry-note", &[], note) + &inquiry_link(layers, name)
}

/// The words of a row's unread count: never "nothing new" for a layer not read yet.
fn unread_words(read: bool, unread: u64) -> String {
    match (read, unread) {
        (false, _) => "not read yet".to_string(),
        (true, 0) => "nothing new".to_string(),
        (true, n) => format!("{n} new"),
    }
}

/// The Inquiries row (ledger #5401): the three pages a person uses, how many messages wait in
/// each layer and how many are new, in words. Numbers and fixed words only, never a message.
///
/// Each of the Waiting inquiries and Spam links says, inside its name, how many of the messages
/// it shows are new (ledger #5499): the waiting page shows inquiry and holding together.
fn inquiries_row(count: &InquiryCount) -> String {
    let pending = count.link_words(&[0, 1]);
    let spam = count.link_words(&[2]);
    let has_new = |words: &str| {
        if words.is_empty() || words == "not read yet" {
            "false"
        } else {
            "true"
        }
    };
    element(
        "inquiries-row",
        &[
            ("pending-href", crate::inquiry::PENDING_PATH),
            ("spam-href", crate::inquiry::SPAM_PATH),
            ("confirmed-href", crate::inquiry::CONFIRMED_PATH),
            ("waiting", &count.waiting_words()),
            ("unread", &count.heading_words()),
            ("has-unread", if count.new > 0 { "true" } else { "false" }),
            ("pending-unread", &pending),
            ("pending-has-unread", has_new(&pending)),
            ("spam-unread", &spam),
            ("spam-has-unread", has_new(&spam)),
        ],
        "",
    )
}

/// The rows of the overview (of the tab `kind`, or every layer), and the total unread across
/// them.
fn overview_rows(
    snapshot: &Snapshot,
    view: &LayersView,
    viewer: &str,
    kind: Option<&str>,
    inquiries: Inquiries<'_>,
) -> (String, u64) {
    let me = snapshot.me.as_ref().map(|m| m.principal.as_str());
    let mut total = 0;
    let mut rows = String::new();
    if let Inquiries::Row(names) = inquiries {
        let tab = LayersView::inquiry_tab(&snapshot.layers, names);
        if let (Some(tab), Some(count)) = (
            tab,
            view.inquiry_count(&snapshot.layers, viewer, me, names, None),
        ) {
            if kind.is_none_or(|k| k == tab) {
                total += count.new;
                rows.push_str(&inquiries_row(&count));
            }
        }
    }
    let layers: String = snapshot
        .layers
        .values()
        .filter(|layer| view.shown(viewer, &layer.info))
        .filter(|layer| !inquiries.grouped(&layer.info.name))
        .filter(|layer| kind.is_none_or(|k| tab_key(&layer.info) == k))
        .map(|layer| {
            let unread = view.unread_of(viewer, layer, me);
            total += unread;
            let newest = layer
                .entries
                .last()
                .map(|e| e.created.clone())
                .or_else(|| layer.tuples.last().map(|t| t.created.clone()))
                .unwrap_or_default();
            wrap(
                "layer-row",
                &[
                    ("name", &layer.info.name),
                    ("label", &layer.info.label),
                    ("href", &format!("{PAGE_PATH}/{}", layer.info.name)),
                    ("model", &model_word(&layer.info)),
                    ("verbs", &verbs_sentence(&layer.info)),
                    ("unread", &unread_words(layer.synced, unread)),
                    ("has-unread", if unread > 0 { "true" } else { "false" }),
                    ("datetime", &newest),
                    ("when", &web::when(&newest)),
                ],
                "",
            )
        })
        .collect();
    rows.push_str(&layers);
    (rows, total)
}

fn me_attributes(snapshot: &Snapshot) -> Vec<(&'static str, String)> {
    match &snapshot.me {
        None => Vec::new(),
        Some(me) => vec![
            ("me", me.principal.clone()),
            (
                "me-kind",
                match me.kind.as_deref() {
                    Some("person") => "a person".to_string(),
                    Some("agent") => "an agent".to_string(),
                    Some("machine") => "a machine".to_string(),
                    Some(other) => other.to_string(),
                    None => "not a participant".to_string(),
                },
            ),
        ],
    }
}

/// `urn:iki:gonk:page:layers`, and `urn:iki:gonk:page:layers:kind:{key}` when `by_kind`: the
/// layers the identity reads, as tabs by kind (ledger #3883). The overview shows the first tab
/// with unread entries, else the first.
struct Overview {
    web: Arc<Web>,
    view: Views,
    by_kind: bool,
}

#[async_trait]
impl Endpoint for Overview {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(
                "the Layers page answers Source only".to_string(),
            ));
        }
        web::html_only(inv)?;
        let asked = if self.by_kind {
            Some(web::binding(inv, "key")?)
        } else {
            None
        };
        let ledgers = web::readable_ledgers(&self.web, inv.capability);
        // The overview announces what is new itself, so the header's count stays quiet here;
        // and it answers each tab's "new" mark too, so the tabs ask nothing of their own.
        let mut children =
            web::nav_on_layers(&self.web, inv.capability, &ledgers, "quiet=1&kinds=1");
        let mut attributes = vec![
            ("view", "layers".to_string()),
            ("full", "true".to_string()),
            ("ui-theme", crate::render::theme_of(inv).to_string()),
            (
                "safe",
                crate::page_assets::flag(crate::page_assets::safe_of(inv)).to_string(),
            ),
            ("title", "Layers".to_string()),
            ("heading", "Layers".to_string()),
        ];
        if !inv.capability.allows(CAP_READ) {
            children.push_str(&lacking().element());
        } else {
            let current = self.view.current();
            let snapshot = match &current {
                Some(view) => ready(view).await?,
                None => Snapshot::default(),
            };
            children.push_str(&notices(current.as_deref(), &snapshot));
            if let Some(view) = &current {
                let who_views = viewer(inv);
                let inquiries = self.view.inquiries(inv);
                let me = snapshot.me.as_ref().map(|m| m.principal.as_str());
                let tabs = view.tabs_of(&snapshot.layers, &who_views, me, inquiries);
                let selected = match &asked {
                    Some(key) => match tabs.iter().find(|t| &t.key == key) {
                        Some(tab) => Some(tab),
                        // A kind none of whose layers this viewer sees has no tab, and no page.
                        None if snapshot.discovered => {
                            return Err(Error::NotFound(format!(
                                "the Layers page has no `{key}` tab for this viewer"
                            )))
                        }
                        None => None,
                    },
                    None => landing(&tabs),
                };
                let (rows, total) = match selected {
                    Some(tab) => {
                        overview_rows(&snapshot, view, &who_views, Some(&tab.key), inquiries)
                    }
                    None => (String::new(), 0),
                };
                let nothing = rows.is_empty();
                children.push_str(&tab_elements(&tabs, selected.map(|t| t.key.as_str())));
                children.push_str(&rows);
                attributes.extend(me_attributes(&snapshot));
                if let Some(tab) = selected {
                    attributes.retain(|(k, _)| *k != "title");
                    attributes.push(("title", format!("{} · Layers", tab.label)));
                    attributes.push(("tab", tab.label.clone()));
                }
                if snapshot.discovered && nothing {
                    attributes.push((
                        "empty",
                        "The door names no layer this identity may read.".to_string(),
                    ));
                }
                let mut url = format!(
                    "{WAIT_PATH}?after={}&seen={total}&door={}",
                    snapshot.epoch,
                    door_state(&snapshot)
                );
                if let Some(tab) = selected {
                    url.push_str(&format!("&kind={}", ikigai_fn::html::url_segment(&tab.key)));
                }
                children.push_str(&watch(url, snapshot.down.is_some()));
            }
        }
        let attributes: Vec<(&str, &str)> =
            attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let doc = envelope("page", &attributes, &children);
        Ok(web::html(
            render::render(&doc, true).map_err(web::render_err)?,
        ))
    }

    fn name(&self) -> &str {
        if self.by_kind {
            "gonk-layers-kind"
        } else {
            "gonk-layers"
        }
    }

    fn describe(&self) -> Description {
        let description =
            if self.by_kind {
                crate::web::page_description("gonk-layers-kind")
                    .title("Layers, one kind")
                    .summary(
                        "One tab of the Layers page: the layers of one kind (`ik:layerKind`'s \
                     `skos:notation`, or `other` for a layer whose definition names none) that \
                     the configured identity may read, with what is new since this viewer last \
                     looked. A kind none of whose layers this viewer sees has no tab: 404.",
                    )
                    .input(arg("key", "the kind's `skos:notation`, or `other`").binding())
            } else {
                crate::web::page_description("gonk-layers").title("Layers").summary(
                "The layers the configured identity may read at its layer door, as one tab per \
                 kind: the first tab with unread entries, else the first. Shows the grant it \
                 needs to a caller without urn:cap:gonk:layers:read.",
            )
            };
        description
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .input(web::as_html_arg())
            .output("text/html")
    }
}

/// `urn:iki:gonk:page:layer:{layer}`: one layer's entries, or its tuples and takes.
struct LayerPage {
    web: Arc<Web>,
    view: Views,
}

#[async_trait]
impl Endpoint for LayerPage {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(
                "a layer page answers Source only".to_string(),
            ));
        }
        web::html_only(inv)?;
        let layer = layer_binding(inv)?;
        let ledgers = web::readable_ledgers(&self.web, inv.capability);
        // The open layer reads its entries as they arrive: the header counts the others.
        let mut children = web::nav_on_layers(
            &self.web,
            inv.capability,
            &ledgers,
            &format!("open={layer}"),
        );
        let mut attributes = vec![
            ("view", "layer".to_string()),
            ("full", "true".to_string()),
            ("title", layer.clone()),
            ("name", layer.clone()),
            ("ui-theme", crate::render::theme_of(inv).to_string()),
            (
                "safe",
                crate::page_assets::flag(crate::page_assets::safe_of(inv)).to_string(),
            ),
        ];
        let mut slots: Vec<(String, String)> = Vec::new();
        if !inv.capability.allows(CAP_READ) {
            children.push_str(&lacking().element());
        } else if let Some(view) = &self.view.current() {
            let snapshot = ready(view).await?;
            children.push_str(&notices(Some(view), &snapshot));
            let who_views = viewer(inv);
            let Some(found) = snapshot
                .layers
                .get(&layer)
                .filter(|l| view.shown(&who_views, &l.info))
            else {
                if snapshot.layers.contains_key(&layer) {
                    return Err(Error::NotFound(format!(
                        "you do not subscribe to the feed `{layer}`; subscribe on {FEEDS_PATH}"
                    )));
                }
                if snapshot.discovered {
                    return Err(Error::NotFound(format!(
                        "the identity this page reads as holds no read grant on a layer \
                         `{layer}` at {}",
                        view.origin()
                    )));
                }
                let attributes: Vec<(&str, &str)> =
                    attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
                let doc = envelope("page", &attributes, &children);
                return Ok(web::html(
                    render::render(&doc, true).map_err(web::render_err)?,
                ));
            };
            if let Some(layers) = self.view.inquiry_layers(inv) {
                children.push_str(&inquiry_hint(layers, &layer));
            }
            let seen = view.cursors.get(&who_views, &layer).min(found.last);
            let me = snapshot.me.as_ref();
            let mut cx = Rows::new(&self.web, inv, view, me);
            cx.for_layer(inv, view, &snapshot, &found.info);
            attributes[2].1 = found.info.label.clone();
            attributes.push(("model", model_word(&found.info)));
            attributes.push(("verbs", verbs_sentence(&found.info)));
            attributes.extend(me_attributes(&snapshot));
            // `offers`, not `allows` (ledger #4543): a page load carries no proof, so the say scope
            // arrives as its unproven marker. The form is offered on the marker; the POST itself
            // still requires CAP_SAY, which only a signed request holds.
            let posts =
                may_post(&snapshot, &found.info) && crate::admit::offers(inv.capability, CAP_SAY);
            if posts {
                let reply = crate::web::optional_nonblank(inv, "reply")?;
                if reply.as_deref().is_some_and(|id| !is_entry_id(id)) {
                    return Err(Error::InvalidArgument {
                        name: "reply".to_string(),
                        detail: "expected a layer entry ID".to_string(),
                    });
                }
                // A well-formed reply target can age out of the visible page.
                let reply = reply.filter(|id| found.entries.iter().any(|e| &e.id == id));
                children.push_str(&say_form(&layer, &found.info.label, reply.as_deref()));
            } else if found.info.is_feed() {
                attributes.push((
                    "no-post",
                    if cx.ask.is_some() {
                        "A feed is read-only here. To ask about an entry, use its \"Ask a \
                         question about this\": the question goes to your own channel."
                            .to_string()
                    } else {
                        "A feed is read-only here.".to_string()
                    },
                ));
            } else if found.info.holds("say") && found.info.model == Model::Channel {
                attributes.push((
                    "no-post",
                    if !crate::admit::offers(inv.capability, CAP_SAY) {
                        format!("Your passkey's grant doesn't include posting here ({CAP_SAY}).")
                    } else {
                        "The identity this page is configured with is not a person, so the page \
                         does not post as it."
                            .to_string()
                    },
                ));
            }
            if !found.synced {
                attributes.push((
                    "reading",
                    format!(
                        "Reading {} from the door; it appears here when it is read.",
                        found.info.label
                    ),
                ));
            }
            // ★ A layer not yet read still gets its (empty) lists (ledger #1718): the page's poll
            // adds what arrives INTO them (`afterbegin:#layer-entries`, and the tuplespace's two
            // lists by id), so a page drawn before the first read had nowhere for live entries
            // to land until it was reloaded. `entries="pending"` draws the list without the
            // "nothing has been said" sentence, which would be a claim nobody has checked.
            match found.info.model {
                Model::Channel if !found.synced => {
                    attributes.push(("entries", "pending".to_string()));
                    children.push_str(&render::slot("entries"));
                    slots.push(("entries".to_string(), rendered(inv, &[]).await?));
                }
                Model::Channel => {
                    let concepts = view.filter_of(&who_views, &found.info);
                    let filtered = !concepts.is_empty();
                    let entries = if filtered {
                        let reading = Arc::clone(view);
                        let (info, last) = (found.info.clone(), found.last);
                        let read =
                            off_thread(move || reading.filtered_entries(&info, &concepts, last))
                                .await?;
                        read.unwrap_or_else(|why| {
                            children.push_str(&element(
                                "notice",
                                &[("kind", "error")],
                                &format!("The filtered entries could not be read: {why}."),
                            ));
                            Vec::new()
                        })
                    } else {
                        found.entries.clone()
                    };
                    if let Some(scheme) = &found.info.feed {
                        attributes.push((
                            "feed-filter",
                            filter_words(scheme, &view.filter_of(&who_views, &found.info)),
                        ));
                    }
                    cx.render_bodies(inv, entries.iter()).await;
                    // The page's own identity's posts are not new (ledger #5401).
                    let me = snapshot.me.as_ref().map(|m| m.principal.as_str());
                    let fresh = |e: &Entry| e.seq > seen && Some(e.who.as_str()) != me;
                    let rows: Vec<String> = entries
                        .iter()
                        .rev()
                        .map(|e| entry_row("entry", e, &layer, &cx, fresh(e), posts, None))
                        .collect();
                    let unread_shown = entries.iter().filter(|e| fresh(e)).count() as u64;
                    let unread = found.events.new_after(seen, found.last, me);
                    if !filtered && unread > unread_shown {
                        attributes.push((
                            "older-unread",
                            format!(
                                "{} more new entries are older than the newest {WINDOW} shown \
                                 here.",
                                unread - unread_shown
                            ),
                        ));
                    }
                    attributes.push(("entries", (!rows.is_empty()).to_string()));
                    children.push_str(&render::slot("entries"));
                    slots.push(("entries".to_string(), rendered(inv, &rows).await?));
                }
                Model::Tuplespace => {
                    attributes.push(("tuplespace", "true".to_string()));
                    let links = item_links(&self.web, inv, &layer).await;
                    cx.render_bodies(inv, found.tuples.iter()).await;
                    let (tuples, receipts) = tuple_rows(found, &cx, seen, &links);
                    children.push_str(&render::slot("tuples"));
                    children.push_str(&render::slot("receipts"));
                    slots.push(("tuples".to_string(), rendered(inv, &tuples).await?));
                    slots.push(("receipts".to_string(), rendered(inv, &receipts).await?));
                }
                _ => {}
            }
            // Opening the layer is reading it.
            if found.synced {
                view.cursors.set(&who_views, &layer, found.last);
            }
            children.push_str(&watch(
                format!(
                    "{WAIT_PATH}?layer={layer}&after={}&door={}",
                    found.last,
                    door_state(&snapshot)
                ),
                snapshot.down.is_some(),
            ));
        } else {
            children.push_str(&notices(None, &Snapshot::default()));
        }
        let attributes: Vec<(&str, &str)> =
            attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let doc = envelope("page", &attributes, &children);
        let shell = render::render(&doc, true).map_err(web::render_err)?;
        Ok(web::html(
            render::splice(shell, &slots).map_err(web::render_err)?,
        ))
    }

    fn name(&self) -> &str {
        "gonk-layer"
    }

    fn describe(&self) -> Description {
        crate::web::page_description("gonk-layer")
            .title("A layer")
            .summary(
                "One layer as the configured identity reads it: a channel's newest entries, \
                 newest first, with a form to post a message or a question where the identity \
                 holds `say`; a task layer's pending tuples and recent takes, read-only. \
                 Opening it marks it read for this viewer.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .input(layer_arg())
            .input(arg("reply", "the id of the entry the form answers").optional())
            .input(web::as_html_arg())
            .output("text/html")
    }
}

fn tuple_rows(
    layer: &LayerView,
    cx: &Rows<'_>,
    seen: u64,
    links: &ItemLinks,
) -> (Vec<String>, Vec<String>) {
    // What the page's own identity did is not new (ledger #5401).
    let me = cx.me.map(|m| m.principal.as_str());
    let fresh = |seq: u64, by: &str| seq > seen && Some(by) != me;
    let tuples = layer
        .tuples
        .iter()
        .rev()
        .map(|t| {
            // An offer is its own subject; a report names the offer it is on.
            let offer = if t.kind == "Offer" {
                Some(&t.iri)
            } else {
                t.offer.as_ref()
            };
            let item = offer.and_then(|o| links.get(o));
            entry_row(
                "tuple",
                t,
                &layer.info.name,
                cx,
                fresh(t.seq, &t.who),
                false,
                item,
            )
        })
        .collect();
    let receipts = layer
        .receipts
        .iter()
        .rev()
        .map(|r| {
            let offer = r.offer.as_ref().unwrap_or(&r.tuple);
            receipt_row(r, cx.me, fresh(r.seq, &r.taker), links.get(offer))
        })
        .collect();
    (tuples, receipts)
}

/// An item of this gonk's ledgers, as [`crate::layer::item_link`] words it: `(words, path)`.
type ItemLink = (String, String);

/// The items of this gonk's ledgers that a task layer's tuples are about: offer IRI → item.
type ItemLinks = BTreeMap<String, ItemLink>;

/// Which item of this gonk's ledgers each of `layer`'s offers belongs to (ledger
/// [#1856](http://localhost:1062/l/default/item/1856)): the item an OFFERING gonk offered under
/// it, or the item a TAKING gonk filed from it. Both sides record the offer's IRI on the item
/// as an `about` edge ([`crate::mirror`], [`crate::taker`]), and an offering gonk from before
/// ikigai-ledger 0.10 as a comment keyed [`crate::mirror::offered_key`], so one query per ledger
/// finds every pairing.
///
/// ★ **Only this gonk's own ledgers, and only what the viewer may read.** A tuple never carries
/// an item or a ledger (the mirror's egress rule), so the other side's item is not named on the
/// page and nothing here comes from the layer: the offer IRI is only a lookup key, and the link
/// is built from the item's IRI and number as this gonk's store answers them, in the ledger the
/// item's OWN IRI names ([`crate::layer::item_link`]). A ledger the viewer cannot read, or whose
/// graph it cannot query, is skipped; a failed query leaves its links out rather than failing
/// the page.
async fn item_links(web: &Web, inv: &Invocation<'_>, layer: &str) -> ItemLinks {
    use ikigai_ledger::vocabulary as v;
    let mut links = ItemLinks::new();
    if !crate::layer::is_layer_name(layer) {
        return links;
    }
    let offers = format!("urn:layer:{layer}:");
    let keyed = crate::mirror::offered_key(layer, "");
    let query = format!(
        "SELECT ?item ?n ?about ?key WHERE {{ \
         {{ ?item <{about}> ?about . FILTER(STRSTARTS(STR(?about), \"{offers}\")) }} \
         UNION {{ ?c <{on}> ?item ; <{key}> ?key . FILTER(STRSTARTS(STR(?key), \"{keyed}\")) }} \
         ?item <{number}> ?n . }}",
        about = v::ABOUT,
        on = v::ON_ITEM,
        key = v::COMMENT_KEY,
        number = v::NUMBER,
    );
    for ledger in web::readable_ledgers(web, inv.capability) {
        let graph = ledger.graph();
        if !inv.capability.allows(&ikigai_store::cap_read_graph(&graph)) {
            continue;
        }
        let request = Request::new(
            Verb::Source,
            Iri::parse("urn:iki:store:graph-select").expect("a constant IRI"),
        )
        .with_arg("graph", ArgRef::Inline(graph.as_bytes().to_vec()))
        .with_arg("query", ArgRef::Inline(query.as_bytes().to_vec()));
        let Ok(answer) = inv.issue(request).await else {
            continue;
        };
        let Ok(json) = serde_json::from_slice::<serde_json::Value>(&answer.bytes) else {
            continue;
        };
        for row in json
            .pointer("/results/bindings")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
        {
            let value = |name: &str| row.pointer(&format!("/{name}/value"))?.as_str();
            let offer = value("about").or_else(|| value("key")?.strip_prefix(&keyed));
            let number = value("n").and_then(|n| n.parse::<i64>().ok());
            if let (Some(item), Some(offer), Some(number)) = (value("item"), offer, number) {
                if let Some(link) = crate::layer::item_link(item, number) {
                    links.entry(offer.to_string()).or_insert(link);
                }
            }
        }
    }
    links
}

fn say_form(layer: &str, label: &str, reply: Option<&str>) -> String {
    let mut attributes = vec![
        ("layer", layer.to_string()),
        ("label", label.to_string()),
        ("action", format!("{PAGE_PATH}/{layer}/say")),
        ("cancel-href", format!("{PAGE_PATH}/{layer}#say")),
    ];
    if let Some(id) = reply {
        attributes.push(("reply-to", format!("urn:layer:{layer}:entry:{id}")));
        attributes.push(("reply-label", id.to_string()));
        attributes.push(("reply-href", format!("#entry-{id}")));
    }
    let attributes: Vec<(&str, &str)> = attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
    element("say", &attributes, "")
}

fn seen_arg(inv: &Invocation<'_>, dash_means_unknown: bool) -> Result<Option<u64>> {
    let seen = inv.optional_str("seen")?.map(str::trim);
    match seen {
        None => Ok(None),
        Some("-") if dash_means_unknown => Ok(None),
        Some(seen) => seen.parse().map(Some).map_err(|_| Error::InvalidArgument {
            name: "seen".to_string(),
            detail: if dash_means_unknown {
                "expected a non-negative integer, or - if no count is shown"
            } else {
                "expected a non-negative integer"
            }
            .to_string(),
        }),
    }
}

/// `urn:iki:gonk:fragment:layers-wait`: what an open Layers page asks every few seconds. It
/// answers AT ONCE, from this process's copy and the cursors (never the door), with a new watcher
/// and whatever changed since the page's: the new entries, a task layer's lists, the overview's
/// rows, the banner, a sentence for the live region. A poll that brings nothing new sends only
/// the next watcher. The name is from when it was a long poll (ledger #1705 says why it is not).
struct Wait {
    web: Arc<Web>,
    view: Views,
}

#[async_trait]
impl Endpoint for Wait {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        let current = self.view.current();
        let view = current
            .as_ref()
            .ok_or_else(|| Error::NotFound("the Layers page is not configured".to_string()))?;
        let after: u64 =
            inv.inline_str("after")?
                .trim()
                .parse()
                .map_err(|_| Error::InvalidArgument {
                    name: "after".to_string(),
                    detail: "not a non-negative integer".to_string(),
                })?;
        let layer = crate::web::optional_nonblank(inv, "layer")?;
        if let Some(name) = &layer {
            if !crate::layer::is_layer_name(name) {
                return Err(Error::InvalidArgument {
                    name: "layer".to_string(),
                    detail: format!("`{name}` is not a layer name"),
                });
            }
        }
        // What the page's banner shows; absent (a page from before ledger #1705), it differs.
        let door_was = crate::web::optional_nonblank(inv, "door")?;
        // The follower is started by the page; after a restart of gonk it is this ask that
        // starts it again, and until it has read the door the copy says "reading".
        view.start();
        let snapshot = view.snapshot();
        let down = snapshot.down.is_some();
        let door_now = door_state(&snapshot);
        let mut attributes: Vec<(&str, String)> = vec![("view", "layers-wait".to_string())];
        let mut children = String::new();
        let mut slots = Vec::new();
        if door_was.as_deref() != Some(door_now) {
            attributes.push(("banner", "true".to_string()));
            children.push_str(&notices(Some(view), &snapshot));
        }
        let who_views = viewer(inv);
        match &layer {
            None => {
                let seen_before = seen_arg(inv, false)?.unwrap_or(0);
                let kind = crate::web::optional_nonblank(inv, "kind")?;
                let (rows, total) = overview_rows(
                    &snapshot,
                    view,
                    &who_views,
                    kind.as_deref(),
                    self.view.inquiries(inv),
                );
                // ★ The rows are replaced only when they changed: the copy moved (`after` is
                // the epoch the page shows; a restarted gonk counts from 0 again, so any
                // difference counts), or the viewer's unread total did, which is how a layer
                // opened in ANOTHER tab reaches this one. Replacing them on every poll would
                // take the keyboard focus out of the list every few seconds.
                if snapshot.epoch != after || total != seen_before {
                    attributes.push(("rows", "true".to_string()));
                    children.push_str(&rows);
                }
                if total > seen_before {
                    attributes.push(("announce", format!("{total} new in the layers.")));
                }
                let mut url = format!(
                    "{WAIT_PATH}?after={}&seen={total}&door={door_now}",
                    snapshot.epoch
                );
                if let Some(kind) = &kind {
                    url.push_str(&format!("&kind={}", ikigai_fn::html::url_segment(kind)));
                }
                children.push_str(&watch(url, down));
            }
            Some(name) => {
                let found = snapshot
                    .layers
                    .get(name)
                    .filter(|l| view.shown(&who_views, &l.info));
                let last = found.map_or(after, |l| l.last);
                if let Some(found) = found.filter(|l| l.last > after) {
                    let mut cx = Rows::new(&self.web, inv, view, snapshot.me.as_ref());
                    cx.for_layer(inv, view, &snapshot, &found.info);
                    match found.info.model {
                        Model::Channel => {
                            let posts = may_post(&snapshot, &found.info)
                                && crate::admit::offers(inv.capability, CAP_SAY);
                            let concepts = view.filter_of(&who_views, &found.info);
                            // What the page's filter lets through, read from the copy.
                            let new: Vec<&Entry> = found
                                .entries
                                .iter()
                                .filter(|e| e.seq > after)
                                .filter(|e| {
                                    concepts.is_empty()
                                        || found
                                            .info
                                            .feed
                                            .as_ref()
                                            .is_some_and(|s| s.covers(&concepts, &e.subjects))
                                })
                                .collect();
                            cx.render_bodies(inv, new.iter().copied()).await;
                            // The page's own identity's posts are shown, never as new
                            // (ledger #5401).
                            let me = snapshot.me.as_ref().map(|m| m.principal.as_str());
                            let theirs = |e: &Entry| Some(e.who.as_str()) != me;
                            let rows: Vec<String> = new
                                .iter()
                                .rev()
                                .map(|e| entry_row("entry", e, name, &cx, theirs(e), posts, None))
                                .collect();
                            let fresh = new.iter().filter(|e| theirs(e)).count();
                            if fresh > 0 {
                                attributes.push((
                                    "announce",
                                    match fresh {
                                        1 => format!("1 new entry in {}.", found.info.label),
                                        n => format!("{n} new entries in {}.", found.info.label),
                                    },
                                ));
                            }
                            if !rows.is_empty() {
                                attributes.push(("entries", "true".to_string()));
                                children.push_str(&render::slot("entries"));
                                slots.push(("entries".to_string(), rendered(inv, &rows).await?));
                            }
                        }
                        Model::Tuplespace => {
                            let seen = view.cursors.get(&who_views, name).min(found.last);
                            let links = item_links(&self.web, inv, name).await;
                            cx.render_bodies(inv, found.tuples.iter()).await;
                            let (tuples, receipts) =
                                tuple_rows(found, &cx, seen.min(after), &links);
                            attributes.push(("tuplespace", "true".to_string()));
                            attributes.push(("announce", format!("{} changed.", found.info.label)));
                            children.push_str(&render::slot("tuples"));
                            children.push_str(&render::slot("receipts"));
                            slots.push(("tuples".to_string(), rendered(inv, &tuples).await?));
                            slots.push(("receipts".to_string(), rendered(inv, &receipts).await?));
                        }
                        Model::Other(_) => {}
                    }
                    // Delivered to an open page: the viewer has it.
                    view.cursors.set(&who_views, name, found.last);
                }
                children.push_str(&watch(
                    format!("{WAIT_PATH}?layer={name}&after={last}&door={door_now}"),
                    down,
                ));
            }
        }
        let attributes: Vec<(&str, &str)> =
            attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let doc = envelope("page", &attributes, &children);
        let shell = render::render(&doc, false).map_err(web::render_err)?;
        Ok(web::html(
            render::splice(shell, &slots).map_err(web::render_err)?,
        ))
    }

    fn name(&self) -> &str {
        "gonk-layers-wait"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-layers-wait")
            .title("What changed on an open Layers page")
            .summary(
                "Answers at once, from gonk's copy, the fragment that brings an open Layers \
                 page up to date: what a layer holds past `after` (or, without `layer`, the \
                 overview's rows when they changed), the banner when the door's state differs \
                 from `door`, and the next watcher, which asks again in 3 seconds (15 while the \
                 door is down). A short poll: it never holds a connection. gonk holds the one \
                 long poll at the door.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(CAP_READ)
            .input(
                ArgSpec::new("after")
                    .summary(
                        "the feed position (with `layer`) or the overview's epoch the page has",
                    )
                    .class(XSD_NON_NEGATIVE),
            )
            .input(arg("layer", "the layer the page shows; absent for the overview").optional())
            .input(
                arg("door", "what the page's banner shows about the door")
                    .one_of(["ok", "down", "reading"])
                    .optional(),
            )
            .input(arg("seen", "the overview's unread total as the page shows it").optional())
            .input(
                arg(
                    "kind",
                    "the overview's tab: its rows only (ledger #3883); absent for every layer",
                )
                .optional(),
            )
            .output("text/html")
    }
}

/// `urn:iki:gonk:fragment:layers-count`: the header's unread count for the viewer, from this
/// process's copy (see the module docs for why it is a short poll). It answers at once, the
/// badge and the URL of the next poll; a sentence for the header's live region only when the
/// count ROSE past `seen`, so a poll that brings nothing new says nothing.
struct Count {
    view: Views,
}

/// The URL the header's count polls: `seen` is the count the page shows (`None`: none known).
fn count_url(seen: Option<u64>, open: Option<&str>, quiet: bool, kinds: bool) -> String {
    let mut url = format!(
        "{COUNT_PATH}?seen={}",
        seen.map_or_else(|| "-".to_string(), |n| n.to_string())
    );
    if let Some(layer) = open {
        url.push_str(&format!("&open={layer}"));
    }
    if quiet {
        url.push_str("&quiet=1");
    }
    if kinds {
        url.push_str("&kinds=1");
    }
    url
}

#[async_trait]
impl Endpoint for Count {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(
                "the header's layers count answers Source only".to_string(),
            ));
        }
        // The floor refuses first (`describe` requires it); said again here so the count can
        // never answer a caller the Layers page would not.
        if !inv.capability.allows(CAP_READ) {
            return Err(Error::Denied(
                format!("the layers' unread count needs {CAP_READ}").into(),
            ));
        }
        let seen = seen_arg(inv, true)?;
        let open = crate::web::optional_nonblank(inv, "open")?;
        if let Some(name) = &open {
            if !crate::layer::is_layer_name(name) {
                return Err(Error::InvalidArgument {
                    name: "open".to_string(),
                    detail: format!("`{name}` is not a layer name"),
                });
            }
        }
        let quiet = crate::web::optional_nonblank(inv, "quiet")?.as_deref() == Some("1");
        let kinds = crate::web::optional_nonblank(inv, "kinds")?.as_deref() == Some("1");
        let mut attributes: Vec<(&str, String)> = vec![("view", "layers-count".to_string())];
        let mut children = String::new();
        // Not configured: an inert badge, and no next poll.
        if let Some(view) = &self.view.current() {
            // The first count a reader of the layers asks for starts the follower; until it
            // has read the door once there is no count to show.
            view.start();
            let inquiries = self.view.inquiries(inv);
            let count = view.unread_for(&viewer(inv), open.as_deref(), inquiries);
            // ★ The Layers page's tabs (ledger #3883): each tab's "new" mark rides on this same
            // answer, out of band, so an open Layers page asks ONE request per poll whatever the
            // number of tabs. Never a poll of their own: see the module docs on the six
            // connections.
            if kinds {
                for tab in view.tabs_for(&viewer(inv), inquiries).unwrap_or_default() {
                    children.push_str(&element(
                        "kind-new",
                        &[
                            ("key", tab.key.as_str()),
                            ("new", if tab.unread > 0 { "true" } else { "false" }),
                        ],
                        "",
                    ));
                }
            }
            if let Some(n) = count.filter(|n| *n > 0) {
                attributes.push(("count", n.to_string()));
            }
            if let (Some(before), Some(now)) = (seen, count) {
                if now > before && !quiet {
                    attributes.push((
                        "announce",
                        match now {
                            1 => "1 new entry in the layers.".to_string(),
                            n => format!("{n} new entries in the layers."),
                        },
                    ));
                }
            }
            attributes.push(("url", count_url(count, open.as_deref(), quiet, kinds)));
            attributes.push(("every", crate::queue::BADGE_EVERY.to_string()));
        }
        let attributes: Vec<(&str, &str)> =
            attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let doc = envelope("page", &attributes, &children);
        Ok(web::html(
            render::render(&doc, false).map_err(web::render_err)?,
        ))
    }

    fn name(&self) -> &str {
        "gonk-layers-count"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-layers-count")
            .title("The layers' unread count, for the header")
            .summary(
                "How many layer entries this viewer has not been shown, across every layer the \
                 configured identity reads (but `open`, the layer whose page is open), polled by \
                 the header's Layers link at the Queue badge's cadence. Read from gonk's copy, \
                 never the door. Answers the badge, the next poll, and a sentence for a polite \
                 live region only when the count rose past `seen`.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(CAP_READ)
            .input(
                arg(
                    "seen",
                    "the count the page shows; `-` or absent when it shows none",
                )
                .optional(),
            )
            .input(
                arg(
                    "open",
                    "the layer whose page is open, which is not counted; absent elsewhere",
                )
                .optional(),
            )
            .input(
                arg(
                    "quiet",
                    "`1` on the overview, which announces what is new itself",
                )
                .optional(),
            )
            .input(
                arg(
                    "kinds",
                    "`1` on the Layers page: each tab's \"new\" mark too, out of band",
                )
                .optional(),
            )
            .output("text/html")
    }
}

/// `urn:iki:gonk:layers:say:{layer}`: a say form → one entry at the door, as the configured
/// identity.
struct Say {
    view: Views,
}

#[async_trait]
impl Endpoint for Say {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Sink {
            return Err(Error::Endpoint("a post answers Sink only".to_string()));
        }
        let current = self.view.current();
        let view = current
            .as_ref()
            .ok_or_else(|| Error::NotFound("the Layers page is not configured".to_string()))?;
        if !view.own {
            return Err(Error::Denied(
                "this server reads the public feeds with a joined identity, which never posts"
                    .to_string()
                    .into(),
            ));
        }
        let layer = layer_binding(inv)?;
        let fields = web::form(inv.inline_str("content")?);
        let snapshot = ready(view).await?;
        let info = snapshot
            .layers
            .get(&layer)
            .map(|l| l.info.clone())
            .ok_or_else(|| {
                Error::NotFound(format!(
                    "the identity this page posts as reads no layer `{layer}` at {}",
                    view.origin()
                ))
            })?;
        if info.is_feed() {
            return Err(Error::Denied(
                format!(
                    "`{layer}` is a feed and this page never posts to one: it is read-only here, \
                 publishers included"
                )
                .into(),
            ));
        }
        if !info.holds("say") || info.model != Model::Channel {
            return Err(Error::Denied(
                format!(
                "the identity this page posts as holds no `say` on the channel `{layer}`, so the \
                 page does not offer it"
            )
                .into(),
            ));
        }
        if !may_post(&snapshot, &info) {
            return Err(Error::Denied(
                format!(
                    "the door says the identity this page is configured with is {}, not a person; \
                 the page posts only as a person",
                    snapshot
                        .me
                        .as_ref()
                        .and_then(|m| m.kind.clone())
                        .unwrap_or_else(|| "unknown".to_string())
                )
                .into(),
            ));
        }
        let kind = fields
            .get("kind")
            .map(|k| k.trim().to_string())
            .unwrap_or_else(|| "message".to_string());
        let body = fields.get("body").cloned().unwrap_or_default();
        let reply = match fields
            .get("reply_to")
            .map(|r| r.trim())
            .filter(|r| !r.is_empty())
        {
            None => None,
            Some(target) => {
                let id = target
                    .strip_prefix(&format!("urn:layer:{layer}:entry:"))
                    .unwrap_or(target);
                if !is_entry_id(id) {
                    return Err(Error::InvalidArgument {
                        name: "reply_to".to_string(),
                        detail: format!("`{target}` is not an entry of `{layer}`"),
                    });
                }
                Some(format!("urn:layer:{layer}:entry:{id}"))
            }
        };
        let turtle = say_turtle(&kind, &body, reply.as_deref())?;
        let posting = Arc::clone(view);
        let on = layer.clone();
        let said = off_thread(move || posting.say(&on, turtle)).await??;
        let mut flash = format!("Posted to {} as a {kind}: {said}.", info.label);
        if !catch_up_post(view, &layer).await {
            flash.push_str(" It appears in the list when the door's feed carries it.");
        }
        let doc = envelope(
            "page",
            &[("view", "layers-say"), ("flash", &flash)],
            &say_form(&layer, &info.label, None),
        );
        Ok(web::html(
            render::render(&doc, false).map_err(web::render_err)?,
        ))
    }

    fn name(&self) -> &str {
        "gonk-layers-say"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-layers-say")
            .title("Post to a layer")
            .summary(
                "A form (`kind` message or question, `body`, optional `reply_to`) → one entry \
                 said at the layer door as the identity this page is configured with, which \
                 must hold `say` on the channel and be a person. The door's refusal is the \
                 answer when it refuses.",
            )
            .verb(Verb::Sink)
            .verb(Verb::Meta)
            .requires(CAP_SAY)
            .input(layer_arg())
            .input(arg(
                "content",
                "the form, url-encoded: kind, body, reply_to",
            ))
            .output("text/html")
    }
}

// ------------------------------------------------------------------------------ feeds

/// The feed page's sentence saying what the viewer's filter shows.
fn filter_words(scheme: &Scheme, concepts: &[String]) -> String {
    if concepts.is_empty() {
        return "Showing the whole feed.".to_string();
    }
    let labels: Vec<&str> = scheme
        .concepts
        .iter()
        .filter(|c| concepts.contains(&c.iri))
        .map(|c| c.label.as_str())
        .collect();
    format!(
        "Showing only {}, and everything under {}.",
        list_words(&labels),
        if labels.len() == 1 { "it" } else { "them" }
    )
}

/// A feed's scheme as nested `view:concept`s, by notation. A concept with several broader
/// concepts is drawn once, under its first; the door's filter still follows every one of them.
/// A cycle has no root, so what the walk from the roots did not reach is drawn at the top.
fn concept_tree(scheme: &Scheme, checked: &[String]) -> String {
    let mut children: BTreeMap<&str, Vec<&Concept>> = BTreeMap::new();
    let mut roots = Vec::new();
    for concept in &scheme.concepts {
        match concept.broader.iter().find(|b| scheme.has(b)) {
            Some(broader) => children.entry(broader).or_default().push(concept),
            None => roots.push(concept),
        }
    }
    fn draw<'a>(
        concept: &'a Concept,
        children: &BTreeMap<&str, Vec<&'a Concept>>,
        checked: &[String],
        seen: &mut BTreeSet<&'a str>,
    ) -> String {
        if !seen.insert(&concept.iri) {
            return String::new();
        }
        let narrower: String = children
            .get(concept.iri.as_str())
            .into_iter()
            .flatten()
            .map(|c| draw(c, children, checked, seen))
            .collect();
        wrap(
            "concept",
            &[
                ("iri", &concept.iri),
                ("label", &concept.label),
                (
                    "checked",
                    if checked.contains(&concept.iri) {
                        "true"
                    } else {
                        "false"
                    },
                ),
            ],
            &narrower,
        )
    }
    let mut seen = BTreeSet::new();
    let mut out = String::new();
    for root in roots {
        out.push_str(&draw(root, &children, checked, &mut seen));
    }
    for concept in &scheme.concepts {
        out.push_str(&draw(concept, &children, checked, &mut seen));
    }
    out
}

/// One feed's row on `/feed`.
fn feed_row(
    layer: &LayerView,
    subscribed: Option<&[String]>,
    newest: Option<&Entry>,
) -> Option<String> {
    let scheme = layer.info.feed.as_ref()?;
    let mut attributes: Vec<(&str, String)> = vec![
        ("name", layer.info.name.clone()),
        ("label", layer.info.label.clone()),
        ("action", SUBSCRIBE_PATH.to_string()),
        (
            "subscribed",
            if subscribed.is_some() {
                "true"
            } else {
                "false"
            }
            .to_string(),
        ),
    ];
    if subscribed.is_some() {
        attributes.push(("href", format!("{PAGE_PATH}/{}", layer.info.name)));
    }
    if let Some(entry) = newest {
        attributes.push((
            "newest-title",
            entry
                .title
                .clone()
                .or_else(|| entry.body.as_ref().map(|b| b.chars().take(120).collect()))
                .unwrap_or_else(|| entry.id.clone()),
        ));
        attributes.push(("datetime", entry.created.clone()));
        attributes.push(("when", web::when(&entry.created)));
    }
    let attributes: Vec<(&str, &str)> = attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let tree = subscribed.map_or_else(String::new, |checked| concept_tree(scheme, checked));
    Some(wrap("feed-row", &attributes, &tree))
}

/// `/feed` itself, with `flash` above the list after a change.
async fn feeds_page(
    web: &Arc<Web>,
    views: &Views,
    inv: &Invocation<'_>,
    flash: Option<(&str, &str)>,
) -> Result<String> {
    let view = views.current();
    let ledgers = web::readable_ledgers(web, inv.capability);
    let mut children = web::nav_on_feeds(web, inv.capability, &ledgers);
    let mut attributes = vec![
        ("view", "feed".to_string()),
        ("full", "true".to_string()),
        ("ui-theme", crate::render::theme_of(inv).to_string()),
        (
            "safe",
            crate::page_assets::flag(crate::page_assets::safe_of(inv)).to_string(),
        ),
        ("title", "Feeds".to_string()),
    ];
    if !inv.capability.allows(CAP_READ) {
        children.push_str(&lacking().element());
    } else if let Some(view) = &view {
        let snapshot = ready(view).await?;
        children.push_str(&notices(Some(view), &snapshot));
        if let Some((kind, flash)) = flash {
            children.push_str(&element("flash", &[("kind", kind)], flash));
        }
        let who_views = viewer(inv);
        let mut rows = String::new();
        for layer in snapshot.layers.values().filter(|l| l.info.is_feed()) {
            let newest = match layer.entries.last() {
                Some(entry) if layer.synced => Some(entry.clone()),
                // A feed the follower is not reading: asked once, for this page.
                _ if snapshot.down.is_none() => {
                    let reading = Arc::clone(view);
                    let info = layer.info.clone();
                    off_thread(move || reading.newest_of(&info)).await?
                }
                _ => None,
            };
            let subscribed = view
                .subscriptions
                .get(&who_views, &layer.info.name)
                .map(|_| view.filter_of(&who_views, &layer.info));
            rows.extend(feed_row(layer, subscribed.as_deref(), newest.as_ref()));
        }
        if snapshot.discovered && rows.is_empty() {
            attributes.push((
                "empty",
                "The door names no feed this identity may read.".to_string(),
            ));
        }
        children.push_str(&rows);
    } else if let Some(feeds) = &views.feeds {
        if let Some((kind, flash)) = flash {
            children.push_str(&element("flash", &[("kind", kind)], flash));
        }
        if !crate::admit::offers(inv.capability, CAP_JOIN) {
            attributes.push((
                "empty",
                format!(
                    "This server reads no feeds yet. Joining the public feeds of {} needs \
                     {CAP_JOIN} in your passkey's grant.",
                    feeds.door()
                ),
            ));
        }
    } else {
        children.push_str(&notices(None, &Snapshot::default()));
    }
    children.push_str(&join_controls(views, inv));
    let attributes: Vec<(&str, &str)> = attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let doc = envelope("page", &attributes, &children);
    render::render(&doc, true).map_err(web::render_err)
}

/// The Join or Leave button: only for a holder of [`CAP_JOIN`], and Join only when this server
/// holds no identity that reads this door's public feeds.
fn join_controls(views: &Views, inv: &Invocation<'_>) -> String {
    let Some(feeds) = &views.feeds else {
        return String::new();
    };
    if !crate::admit::offers(inv.capability, CAP_JOIN) {
        return String::new();
    }
    let host = feeds.door();
    if feeds.joined().is_some() {
        let lapsed = views.current().is_some_and(|view| view.public_lapsed());
        let note = if lapsed {
            format!(
                "The identity this server joined {host} with no longer reads any of its public \
                 feeds: the host lets an identity expire when it stops being read. Join again \
                 to read them, or leave to delete it here."
            )
        } else {
            format!(
                "This server reads the public feeds of {host} with an identity of its own, \
                 which only reads. Leaving deletes that identity here; the host lets it expire."
            )
        };
        let mut controls = element(
            "feeds-join",
            &[("state", "joined"), ("action", LEAVE_PATH), ("note", &note)],
            "",
        );
        if lapsed {
            controls.push_str(&element(
                "feeds-join",
                &[("state", "offer"), ("action", JOIN_PATH), ("note", "")],
                "",
            ));
        }
        return controls;
    }
    let covered = crate::feeds_join::host_of(host)
        .is_some_and(|name| views.own.as_ref().is_some_and(|o| o.reads_public_at(&name)));
    if covered {
        return String::new();
    }
    element(
        "feeds-join",
        &[
            ("state", "offer"),
            ("action", JOIN_PATH),
            (
                "note",
                &format!(
                    "Joining makes this server a certificate of its own and asks {host} to let \
                     it read its public feeds and nothing else. No person approves it, and it \
                     can never post."
                ),
            ),
        ],
        "",
    )
}

/// `urn:iki:gonk:page:feed`: every feed the identity reads, and the viewer's Subscribe buttons
/// and concept filters.
struct FeedsPage {
    web: Arc<Web>,
    view: Views,
}

#[async_trait]
impl Endpoint for FeedsPage {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(
                "the Feeds page answers Source only".to_string(),
            ));
        }
        web::html_only(inv)?;
        Ok(web::html(
            feeds_page(&self.web, &self.view, inv, None).await?,
        ))
    }

    fn name(&self) -> &str {
        "gonk-feeds"
    }

    fn describe(&self) -> Description {
        crate::web::page_description("gonk-feeds")
            .title("Feeds")
            .summary(
                "Every layer the configured identity reads whose definition is typed ik:Feed: \
                 its label, its newest entry, and Subscribe or Unsubscribe, for this viewer. A \
                 subscribed feed has a tree of concepts to filter it by. Shows the grant it \
                 needs to a caller without urn:cap:gonk:layers:read.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .input(web::as_html_arg())
            .output("text/html")
    }
}

/// The Feeds page's revision token (ledger #4682, group 6), routed at [`FEEDS_REV_PATH`].
pub const FEEDS_REV_IRI: &str = "urn:iki:gonk:fragment:rev:feed";
/// Where the HTTP door routes it.
pub const FEEDS_REV_PATH: &str = "/rev/feed";

/// `/rev/feed`: the layer's token for `/feed`. This process's random epoch
/// ([`crate::web::rev::Revs`], so a restart always reads as a change), this process's copy of
/// the layers (its random id, so a leave and a rejoin read as a change, and its own epoch,
/// [`LayersView::mark`]), which view reads for pages now (the
/// server's own, a joined public identity, or none), and this viewer's subscriptions, digested. Read from memory under one
/// lock each, with no door call and nothing rendered; a caller without [`CAP_READ`] is
/// answered `-`, which never moves.
struct FeedsRev {
    web: Arc<Web>,
    view: Views,
}

#[async_trait]
impl Endpoint for FeedsRev {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(
                "a revision answers Source only".to_string(),
            ));
        }
        let rev = if !inv.capability.allows(CAP_READ) {
            "-".to_string()
        } else {
            use std::hash::{Hash, Hasher};
            let mut digest = std::collections::hash_map::DefaultHasher::new();
            match self.view.current() {
                Some(view) => {
                    view.subscribed_mark(&viewer(inv)).hash(&mut digest);
                    format!(
                        "{}.{:016x}.{}.{:016x}",
                        self.web.revs.epoch(),
                        view.copy,
                        view.mark(&[]),
                        digest.finish()
                    )
                }
                None => "none".to_string(),
            }
        };
        Ok(crate::web::rev::token(&rev))
    }

    fn name(&self) -> &str {
        "gonk-fragment-rev-feed"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-fragment-rev-feed")
            .title("The Feeds page's revision token")
            .summary(
                "One token over this server's copy of the layers it reads and the viewer's \
                 subscriptions, and how often a page should ask. A page redraws only when it \
                 changes.",
            )
            .verb(Verb::Source)
            .output("text/html")
    }
}

/// `urn:iki:gonk:layers:subscribe`: one viewer's subscribe, unsubscribe or concept filter.
/// Subscribing is reading, so it needs [`CAP_READ`] and nothing about posting.
struct Subscribe {
    web: Arc<Web>,
    view: Views,
}

#[async_trait]
impl Endpoint for Subscribe {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Sink {
            return Err(Error::Endpoint(
                "a subscription answers Sink only".to_string(),
            ));
        }
        if !inv.capability.allows(CAP_READ) {
            return Err(Error::Denied(
                format!("a subscription needs {CAP_READ}").into(),
            ));
        }
        let current = self.view.current();
        let view = current
            .as_ref()
            .ok_or_else(|| Error::NotFound("the Layers page is not configured".to_string()))?;
        let pairs = web::form_pairs(inv.inline_str("content")?);
        let field = |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.trim().to_string())
                .unwrap_or_default()
        };
        let feed = field("feed");
        let snapshot = ready(view).await?;
        let found = snapshot
            .layers
            .get(&feed)
            .filter(|l| l.info.is_feed())
            .ok_or_else(|| {
                Error::NotFound(format!(
                    "the identity this page reads as reads no feed `{feed}` at {}",
                    view.origin()
                ))
            })?;
        let who_views = viewer(inv);
        let label = found.info.label.clone();
        let flash = match field("action").as_str() {
            "subscribe" => {
                let name = feed.clone();
                view.subscriptions.change(&who_views, move |feeds| {
                    feeds.entry(name).or_default();
                })?;
                let reading = Arc::clone(view);
                let name = feed.clone();
                let read = off_thread(move || reading.catch_up_feed(&name)).await?;
                // What was already published is not news to a new subscriber.
                let last = view
                    .snapshot()
                    .layers
                    .get(&feed)
                    .map_or(found.last, |l| l.last);
                view.cursors.set(&who_views, &feed, last);
                match read {
                    Ok(()) => format!("Subscribed to {label}. It is in your Layers view."),
                    Err(why) => format!(
                        "Subscribed to {label}. It shows in your Layers view once the door \
                         answers ({why})."
                    ),
                }
            }
            "unsubscribe" => {
                let name = feed.clone();
                view.subscriptions.change(&who_views, move |feeds| {
                    feeds.remove(&name);
                })?;
                format!("Unsubscribed from {label}.")
            }
            "filter" => {
                let scheme = found.info.feed.as_ref().expect("filtered on is_feed above");
                if view.subscriptions.get(&who_views, &feed).is_none() {
                    return Err(Error::Conflict(format!(
                        "you do not subscribe to {label}, so it has no filter to save"
                    )));
                }
                let mut concepts: Vec<String> = pairs
                    .iter()
                    .filter(|(k, _)| k == "concept")
                    .map(|(_, v)| v.trim().to_string())
                    .collect();
                concepts.sort();
                concepts.dedup();
                if let Some(unknown) = concepts.iter().find(|c| !scheme.has(c)) {
                    return Err(Error::InvalidArgument {
                        name: "concept".to_string(),
                        detail: format!("`{unknown}` is no concept of {label}'s scheme"),
                    });
                }
                let words = filter_words(scheme, &concepts);
                let name = feed.clone();
                view.subscriptions.change(&who_views, move |feeds| {
                    feeds.insert(name, concepts);
                })?;
                format!("Filter saved for {label}. {words}")
            }
            other => {
                return Err(Error::InvalidArgument {
                    name: "action".to_string(),
                    detail: format!("`{other}` is not subscribe, unsubscribe or filter"),
                })
            }
        };
        Ok(web::html(
            feeds_page(&self.web, &self.view, inv, Some(("ok", &flash))).await?,
        ))
    }

    fn name(&self) -> &str {
        "gonk-feeds-subscribe"
    }

    fn describe(&self) -> Description {
        crate::web::page_description("gonk-feeds-subscribe")
            .title("Subscribe to a feed")
            .summary(
                "A form (`feed`, `action` subscribe, unsubscribe or filter, and for a filter \
                 any number of `concept`s of the feed's scheme) → this viewer's subscription, \
                 kept by this server and never sent to the layer host; answers the Feeds page.",
            )
            .verb(Verb::Sink)
            .verb(Verb::Meta)
            .requires(CAP_READ)
            .input(arg(
                "content",
                "the form, url-encoded: feed, action, concept (repeated)",
            ))
            .output("text/html")
    }
}

/// `urn:iki:gonk:feeds:join`: join the door's public feeds ([`crate::feeds_join`]). Answers the
/// Feeds page, with the host's reason on it when the host refused.
struct JoinFeeds {
    web: Arc<Web>,
    view: Views,
}

#[async_trait]
impl Endpoint for JoinFeeds {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Sink {
            return Err(Error::Endpoint("a join answers Sink only".to_string()));
        }
        if !inv.capability.allows(CAP_JOIN) {
            return Err(Error::Denied(format!("joining needs {CAP_JOIN}").into()));
        }
        let feeds =
            self.view.feeds.clone().ok_or_else(|| {
                Error::NotFound("this server does not join public feeds".to_string())
            })?;
        let joining = Arc::clone(&feeds);
        let flash = match off_thread(move || joining.join()).await? {
            Ok(joined) => {
                if let Some(view) = self.view.current() {
                    let _ = off_thread(move || view.refresh()).await?;
                }
                (
                    "ok",
                    format!(
                        "Joined the public feeds of {}. Subscribe to one below to read it in \
                         your Layers view.",
                        joined.host
                    ),
                )
            }
            Err(why) => ("error", why),
        };
        Ok(web::html(
            feeds_page(&self.web, &self.view, inv, Some((flash.0, &flash.1))).await?,
        ))
    }

    fn name(&self) -> &str {
        "gonk-feeds-join"
    }

    fn describe(&self) -> Description {
        crate::web::page_description("gonk-feeds-join")
            .title("Join the public feeds")
            .summary(
                "Reads the host's descriptor over web PKI, checks its door's certificate against \
                 the sha256 it states, makes a certificate for this server if it has none, and \
                 asks the door's join lobby for read and feed on every public feed it lists. \
                 Answers the Feeds page, with the host's reason when it refused.",
            )
            .verb(Verb::Sink)
            .verb(Verb::Meta)
            .requires(CAP_JOIN)
            .input(arg("content", "the form, url-encoded (empty)").optional())
            .output("text/html")
    }
}

/// `urn:iki:gonk:feeds:leave`: delete the joined identity.
struct LeaveFeeds {
    web: Arc<Web>,
    view: Views,
}

#[async_trait]
impl Endpoint for LeaveFeeds {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Sink {
            return Err(Error::Endpoint("leaving answers Sink only".to_string()));
        }
        if !inv.capability.allows(CAP_JOIN) {
            return Err(Error::Denied(format!("leaving needs {CAP_JOIN}").into()));
        }
        let feeds =
            self.view.feeds.clone().ok_or_else(|| {
                Error::NotFound("this server does not join public feeds".to_string())
            })?;
        let leaving = Arc::clone(&feeds);
        let flash = match off_thread(move || leaving.leave()).await? {
            Ok(()) => (
                "ok",
                "You left the public feeds. This server no longer holds that identity; the \
                 host lets it expire."
                    .to_string(),
            ),
            Err(why) => ("error", why),
        };
        Ok(web::html(
            feeds_page(&self.web, &self.view, inv, Some((flash.0, &flash.1))).await?,
        ))
    }

    fn name(&self) -> &str {
        "gonk-feeds-leave"
    }

    fn describe(&self) -> Description {
        crate::web::page_description("gonk-feeds-leave")
            .title("Leave the public feeds")
            .summary(
                "Deletes the identity this server joined the public feeds with and stops \
                 reading with it. The host is not told: it lets the identity expire.",
            )
            .verb(Verb::Sink)
            .verb(Verb::Meta)
            .requires(CAP_JOIN)
            .input(arg("content", "the form, url-encoded (empty)").optional())
            .output("text/html")
    }
}

/// `urn:iki:gonk:layers:ask`: an `ik:Question` about a feed entry, in the viewer's own channel.
struct Ask {
    view: Views,
}

#[async_trait]
impl Endpoint for Ask {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Sink {
            return Err(Error::Endpoint("a question answers Sink only".to_string()));
        }
        let current = self.view.current();
        let view = current
            .as_ref()
            .ok_or_else(|| Error::NotFound("the Layers page is not configured".to_string()))?;
        let fields = web::form(inv.inline_str("content")?);
        let field = |name: &str| {
            fields
                .get(name)
                .map(|v| v.trim().to_string())
                .unwrap_or_default()
        };
        let (feed, id, channel) = (field("feed"), field("entry"), field("channel"));
        let snapshot = ready(view).await?;
        let found = snapshot
            .layers
            .get(&feed)
            .filter(|l| l.info.is_feed())
            .ok_or_else(|| Error::NotFound(format!("no feed `{feed}` is read here")))?;
        if !is_entry_id(&id) {
            return Err(Error::InvalidArgument {
                name: "entry".to_string(),
                detail: format!("`{id}` is not an entry of `{feed}`"),
            });
        }
        let channels = own_channels(&snapshot);
        let Some((_, label)) = channels.iter().find(|(name, _)| *name == channel) else {
            return Err(Error::Denied(
                format!("`{channel}` is not a channel this page may ask a question in").into(),
            ));
        };
        let subject = format!("urn:layer:{feed}:entry:{id}");
        let turtle = ask_turtle(fields.get("body").map_or("", String::as_str), &subject)?;
        let posting = Arc::clone(view);
        let on = channel.clone();
        let said = off_thread(move || posting.say(&on, turtle)).await??;
        let mut flash = format!("Asked in {label}: {said}.");
        if !catch_up_post(view, &channel).await {
            flash.push_str(" It appears there when the door's feed carries it.");
        }
        let doc = envelope(
            "page",
            &[("view", "layers-ask"), ("flash", &flash)],
            &ask_form(&found.info.name, &id, &channels),
        );
        Ok(web::html(
            render::render(&doc, false).map_err(web::render_err)?,
        ))
    }

    fn name(&self) -> &str {
        "gonk-feeds-ask"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-feeds-ask")
            .title("Ask a question about a feed entry")
            .summary(
                "A form (`feed`, `entry`, `channel`, `body`) → one ik:Question said in `channel` \
                 with dcterms:subject naming the feed entry. The channel must be one the \
                 configured identity, a person, may say on and not a feed.",
            )
            .verb(Verb::Sink)
            .verb(Verb::Meta)
            .requires(CAP_SAY)
            .input(arg(
                "content",
                "the form, url-encoded: feed, entry, channel, body",
            ))
            .output("text/html")
    }
}

/// `urn:iki:gonk:layers:file:{layer}:{id}`: a file entry's bytes, after the check.
struct File {
    view: Views,
}

#[async_trait]
impl Endpoint for File {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        let current = self.view.current();
        let view = current
            .as_ref()
            .ok_or_else(|| Error::NotFound("the Layers page is not configured".to_string()))?;
        let layer = layer_binding(inv)?;
        let id = web::binding(inv, "id")?;
        if !is_entry_id(&id) {
            return Err(Error::NotFound(format!("`{id}` is not an entry id")));
        }
        let snapshot = ready(view).await?;
        if !snapshot.layers.contains_key(&layer) {
            return Err(Error::NotFound(format!(
                "the identity this page reads as reads no layer `{layer}`"
            )));
        }
        let reading = Arc::clone(view);
        let (_meta, bytes) = off_thread(move || reading.file(&layer, &id)).await??;
        // ★ Never the stated media type: served as bytes, so a browser saves it and never
        // renders it (an HTML "file" would otherwise run as this origin). The route's CSP
        // sandboxes it besides (crate::doors).
        Ok(Representation::new(
            ReprType::new("application/octet-stream"),
            bytes,
        ))
    }

    fn name(&self) -> &str {
        "gonk-layers-file"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-layers-file")
            .title("A layer file")
            .summary(
                "A file entry's bytes, read from the layer door and answered only when they \
                 match the entry's stated size and sha256 digest; always \
                 application/octet-stream, never rendered.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(CAP_READ)
            .input(layer_arg())
            .input(arg("id", "the file entry's id").binding())
            .output("application/octet-stream")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counted(fresh: [u64; 3], synced: [bool; 3], full: [bool; 3]) -> InquiryCount {
        InquiryCount {
            waiting: [
                (fresh[0], full[0]),
                (fresh[1], full[1]),
                (fresh[2], full[2]),
            ],
            new: fresh.iter().sum(),
            fresh,
            present: [true; 3],
            synced,
            read: synced.iter().all(|s| *s),
        }
    }

    /// Each link says the new count of the page it opens, in words, and the heading says when
    /// every new one is spam (ledger #5499).
    #[test]
    fn each_inquiry_link_says_its_own_new_count_5499() {
        let read = [true; 3];
        let whole = [false; 3];
        // (fresh, heading, waiting link, spam link)
        for (fresh, heading, pending, spam) in [
            ([0, 0, 1], "1 new, in spam", "", "1 new"),
            ([1, 0, 0], "1 new", "1 new", ""),
            ([0, 1, 0], "1 new", "1 new", ""),
            ([1, 1, 2], "4 new", "2 new", "2 new"),
            ([0, 0, 0], "nothing new", "", ""),
        ] {
            let count = counted(fresh, read, whole);
            assert_eq!(count.heading_words(), heading, "{fresh:?}");
            assert_eq!(count.link_words(&[0, 1]), pending, "{fresh:?}");
            assert_eq!(count.link_words(&[2]), spam, "{fresh:?}");
            let row = inquiries_row(&count);
            assert!(
                row.contains(&format!("pending-unread=\"{pending}\"")),
                "{row}"
            );
            assert!(row.contains(&format!("spam-unread=\"{spam}\"")), "{row}");
        }
    }

    /// A layer not read yet holds back only its own link's count, and never says "nothing
    /// new"; a full page of pending messages says "or more" on its own link (ledger #5499).
    #[test]
    fn an_inquiry_link_keeps_not_read_yet_and_or_more_to_itself_5499() {
        let count = counted([0, 0, 1], [true, true, false], [false; 3]);
        assert_eq!(count.heading_words(), "not read yet");
        assert_eq!(count.link_words(&[0, 1]), "");
        assert_eq!(count.link_words(&[2]), "not read yet");
        let count = counted([2, 0, 0], [true, false, true], [false; 3]);
        assert_eq!(count.link_words(&[0, 1]), "not read yet");
        assert_eq!(count.link_words(&[2]), "");
        let count = counted([2, 0, 1], [true; 3], [true, false, false]);
        assert_eq!(count.link_words(&[0, 1]), "2 or more new");
        assert_eq!(count.link_words(&[2]), "1 new");
        // A layer the door does not name is never read, and does not hold its link back.
        let mut count = counted([1, 0, 0], [true, false, true], [false; 3]);
        count.present[1] = false;
        assert_eq!(count.link_words(&[0, 1]), "1 new");
        let row = inquiries_row(&counted([0, 0, 0], [true, true, false], [false; 3]));
        assert!(row.contains("spam-unread=\"not read yet\""), "{row}");
        assert!(row.contains("spam-has-unread=\"false\""), "{row}");
    }

    /// A feed read that answered no events, while the layer's position moved on two, counts
    /// those two positions as new: nothing is known about them (ledger #5401).
    #[test]
    fn a_short_feed_read_counts_what_it_did_not_answer_as_new_5401() {
        let mut kept = Kept::default();
        kept.keep(10, 12, Vec::new());
        assert_eq!(kept.new_after(10, 12, Some("urn:me")), 2);
        // One answered as the page's own identity's is not new; the other still is.
        kept.keep(
            12,
            14,
            vec![FeedEvent {
                seq: 13,
                by: "urn:me".to_string(),
            }],
        );
        assert_eq!(kept.new_after(10, 14, Some("urn:me")), 3);
        assert_eq!(Kept::default().new_after(0, 2, Some("urn:me")), 2);
    }

    #[test]
    fn entries_cursor_must_advance() {
        assert!(entries_next(7, 8, Some(7), false, false, false).is_err());
        assert!(entries_next(7, 8, Some(6), false, false, false).is_err());
        assert_eq!(
            entries_next(7, 8, Some(8), false, false, false).unwrap(),
            Some(8)
        );
        assert_eq!(entries_next(7, 7, None, true, false, false).unwrap(), None);
        assert_eq!(entries_next(7, 8, None, false, false, false).unwrap(), None);
        assert_eq!(
            entries_next(7, 8, None, false, true, false).unwrap(),
            Some(8)
        );
    }

    /// A door that refuses like a host that no longer knows this certificate.
    struct Expired;

    impl Door for Expired {
        fn call(&self, request: Request) -> std::result::Result<Representation, Error> {
            Err(Error::Denied(
                format!("no grant on {}", request.target.as_str()).into(),
            ))
        }
    }

    #[test]
    fn a_joined_identity_the_host_let_expire_is_noticed() {
        let reader = PublicReader::new(
            Arc::new(Expired),
            Arc::new(Expired),
            "urn:iki:host:edge:client:ab".to_string(),
            BTreeSet::from(["releases".to_string()]),
        );
        let view = LayersView::public_only(reader, "door".to_string(), None, Waits::default());
        assert!(!view.public_lapsed(), "nothing has been read yet");
        view.refresh().expect("a refusal is an answer");
        assert!(view.public_lapsed());
        assert!(view.snapshot().layers.is_empty());
    }

    #[test]
    fn the_joined_door_refuses_everything_but_reading() {
        struct Passes;
        impl Door for Passes {
            fn call(&self, _: Request) -> std::result::Result<Representation, Error> {
                panic!("a write never reaches the host under the joined identity")
            }
        }
        let door = ReadOnly(Arc::new(Passes));
        let say = Request::new(
            Verb::Sink,
            Iri::parse("urn:layer:releases:say").expect("an IRI"),
        );
        assert!(matches!(door.call(say), Err(Error::Denied(_))));
    }

    #[test]
    fn a_bare_name_is_never_a_path() {
        assert_eq!(bare_name("../../etc/passwd"), "passwd");
        assert_eq!(bare_name("a\\b.txt"), "b.txt");
        assert_eq!(bare_name(".."), "download");
        assert_eq!(bare_name("ok name.pdf"), "ok name.pdf");
    }

    #[test]
    fn chunks_split_by_rows_and_by_bytes() {
        let small: Vec<String> = (0..25)
            .map(|i| format!("<view:entry id=\"{i}\"/>"))
            .collect();
        assert_eq!(chunks(&small).len(), 3);
        let big = "x".repeat(render::MAX_CHUNK_BYTES / 3);
        // Two rows of a third of the bound are over half of it together: one chunk each.
        let rows = vec![big.clone(), big.clone(), big];
        assert_eq!(chunks(&rows).len(), 3);
        let small = "x".repeat(render::MAX_CHUNK_BYTES / 5);
        assert_eq!(chunks(&[small.clone(), small]).len(), 1);
    }

    #[test]
    fn the_door_refuses_a_name_outside_the_three_prefixes() {
        struct Never;
        impl Door for Never {
            fn call(&self, _: Request) -> std::result::Result<Representation, Error> {
                panic!("nothing outside the prefixes reaches the door")
            }
        }
        let door = Confined(Arc::new(Never));
        let refused = door
            .call(get("urn:iki:ledger:default:items", &[]))
            .unwrap_err();
        assert!(matches!(refused, Error::Denied(_)), "{refused:?}");
    }

    // ------------------------------------------------- people adopt their passkeys' (#4436)

    const LAPTOP: &str = "urn:iki:gonk:passkey:bGFwdG9w";
    const PHONE: &str = "urn:iki:gonk:passkey:cGhvbmU";
    const STRAY: &str = "urn:iki:gonk:passkey:c3RyYXk";
    const PERSON: &str = "urn:iki:gonk:person:id:mSR27WSXo2kx";

    /// The laptop and the phone are PERSON's; no enrolled passkey names [`STRAY`].
    fn people() -> Former {
        Arc::new(|principal: &str| {
            if principal == PERSON {
                vec![LAPTOP.to_string(), PHONE.to_string()]
            } else {
                Vec::new()
            }
        })
    }

    fn write_json(path: &Path, value: serde_json::Value) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    }

    fn read_json(path: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    // ------------------------------------------- an entries answer's cursor (ledger #4758)

    /// A layer host that answers `urn:layer:t:entries` by `answer(after, last)` (each the
    /// argument, if given): the entries' `ik:seq`s and the truncation cursor. It keeps what it
    /// was asked, as `after=N` or `last=N`. With `refuse_last` it refuses `last=` as an
    /// invalid argument instead.
    struct Scripted<F> {
        answer: F,
        refuse_last: bool,
        asked: Mutex<Vec<String>>,
    }

    impl<F> Door for Scripted<F>
    where
        F: Fn(Option<u64>, Option<u64>) -> (Vec<u64>, Option<u64>) + Send + Sync,
    {
        fn call(&self, request: Request) -> std::result::Result<Representation, Error> {
            let arg = |name: &str| match request.args.get(name) {
                Some(ArgRef::Inline(bytes)) => std::str::from_utf8(bytes).ok()?.parse().ok(),
                _ => None,
            };
            if request.target.as_str() == "urn:layer:t:feed" {
                // The feed position: the newest entry the scripted layer holds.
                let mut top = 0;
                while let Some(next) = (self.answer)(Some(top), None).0.into_iter().max() {
                    if next <= top {
                        break;
                    }
                    top = next;
                }
                lock(&self.asked).push("feed".to_string());
                return Ok(Representation::new(
                    ReprType::new("application/json"),
                    format!("{{\"last\":{top}}}").into_bytes(),
                ));
            }
            let (after, last) = (arg("after"), arg("last"));
            lock(&self.asked).push(match (after, last) {
                (_, Some(n)) => format!("last={n}"),
                (after, None) => format!("after={}", after.unwrap_or(0)),
            });
            if self.refuse_last && last.is_some() {
                return Err(Error::InvalidArgument {
                    name: "last".into(),
                    detail: "not an argument of urn:layer:t:entries".into(),
                });
            }
            let (seqs, cursor) = (self.answer)(after, last);
            let mut turtle = String::new();
            if let Some(cursor) = cursor {
                turtle.push_str(&format!(
                    "<urn:layer:t:entries> <{}> \"{cursor}\"^^<http://www.w3.org/2001/XMLSchema#integer> .\n",
                    ikigai_layers::rdf::layers_continue_after()
                ));
            }
            for seq in seqs {
                turtle.push_str(&format!(
                    "<urn:layer:t:entry:e{seq}> <{IK}seq> \"{seq}\"^^<http://www.w3.org/2001/XMLSchema#integer> .\n"
                ));
            }
            Ok(Representation::new(
                ReprType::new("text/turtle"),
                turtle.into_bytes(),
            ))
        }
    }

    /// Read `t`'s entries from `start` through a [`Scripted`] host: the `ik:seq`s read, the
    /// position returned and what the host was asked.
    fn read_through(
        start: Start,
        answer: impl Fn(Option<u64>, Option<u64>) -> (Vec<u64>, Option<u64>) + Send + Sync + 'static,
    ) -> (Vec<u64>, u64, Vec<String>) {
        let (view, door) = scripted_view(answer, false);
        let (read, at) = view
            .read_entries("t", start, &[])
            .expect("the host answers");
        let asked = lock(&door.asked).clone();
        (read.iter().map(|e| e.seq).collect(), at, asked)
    }

    /// A view over a [`Scripted`] host, and the host.
    // The returned pair names the scripted host's generic answer type; an alias would hide
    // the `F` the caller passes in.
    #[allow(clippy::type_complexity)]
    fn scripted_view<F>(answer: F, refuse_last: bool) -> (Arc<LayersView>, Arc<Scripted<F>>)
    where
        F: Fn(Option<u64>, Option<u64>) -> (Vec<u64>, Option<u64>) + Send + Sync + 'static,
    {
        let door = Arc::new(Scripted {
            answer,
            refuse_last,
            asked: Mutex::new(Vec::new()),
        });
        let view = LayersView::new(
            Arc::clone(&door) as Arc<dyn Door>,
            "door".to_string(),
            None,
            Waits::default(),
        );
        (view, door)
    }

    /// A host older than ikigai-layers 0.14.1 over a layer of `1..=total`: it knows no
    /// `last=`, so it answers as if none were given (`after=0`, its default page), as 0.13
    /// does.
    fn before_last(total: u64) -> impl Fn(Option<u64>, Option<u64>) -> (Vec<u64>, Option<u64>) {
        move |after, _| {
            let from = after.unwrap_or(0);
            ((from + 1..=total).take(PAGE as usize).collect(), None)
        }
    }

    /// Against a host older than ikigai-layers 0.14.1, that refuses `last=` or ignores it,
    /// the newest are read by paging from the start: the same entries, the same position. The
    /// host is asked `last=` once: the view remembers its answer.
    #[test]
    fn a_host_without_last_is_paged_for_the_same_newest_entries() {
        for refuse_last in [true, false] {
            let (view, door) = scripted_view(before_last(150), refuse_last);
            let (read, at) = view.read_entries("t", Start::Last(5), &[]).unwrap();
            let seqs: Vec<u64> = read.iter().map(|e| e.seq).collect();
            assert_eq!(seqs, [146, 147, 148, 149, 150], "refuse_last={refuse_last}");
            assert_eq!(at, 150);
            assert_eq!(
                *lock(&door.asked),
                ["last=5", "after=0", "after=100"],
                "refuse_last={refuse_last}"
            );
            // Next time, and for the newest entry on /feed, it pages without asking `last=`.
            lock(&door.asked).clear();
            let info = LayerInfo {
                name: "t".to_string(),
                label: "t".to_string(),
                model: Model::Channel,
                verbs: BTreeSet::new(),
                feed: None,
                public: false,
                kind: None,
            };
            // Without the feed grant there is no feed position: it pages from the start.
            let newest = view.newest_of(&info).expect("the newest entry");
            assert_eq!(newest.seq, 150, "refuse_last={refuse_last}");
            assert_eq!(*lock(&door.asked), ["after=0", "after=100"]);
            // With it, it reads from just before the feed position, as before 0.14.1.
            lock(&door.asked).clear();
            let fed = LayerInfo {
                verbs: BTreeSet::from(["feed".to_string()]),
                ..info
            };
            let newest = view.newest_of(&fed).expect("the newest entry");
            assert_eq!(newest.seq, 150, "refuse_last={refuse_last}");
            assert_eq!(*lock(&door.asked), ["feed", "after=149"]);
        }
        // A small layer, whole in an old host's first page: the same newest, never more.
        let (view, door) = scripted_view(before_last(7), false);
        let (read, at) = view.read_entries("t", Start::Last(5), &[]).unwrap();
        let seqs: Vec<u64> = read.iter().map(|e| e.seq).collect();
        assert_eq!((seqs, at), (vec![3, 4, 5, 6, 7], 7));
        assert_eq!(*lock(&door.asked), ["last=5", "after=0"]);
        // A host that answers `last=` is asked it again.
        let (view, door) = scripted_view(budgeted(150, u64::MAX), false);
        for _ in 0..2 {
            let (read, _) = view.read_entries("t", Start::Last(5), &[]).unwrap();
            assert_eq!(read.len(), 5);
        }
        assert_eq!(*lock(&door.asked), ["last=5", "last=5"]);
    }

    /// A layer of `1..=total` whose answers hold at most `budget` entries, as a byte budget
    /// cuts them: a cut answer says where to continue.
    fn budgeted(
        total: u64,
        budget: u64,
    ) -> impl Fn(Option<u64>, Option<u64>) -> (Vec<u64>, Option<u64>) {
        move |after, last| {
            let from = match last {
                Some(n) => total.saturating_sub(n),
                None => after.unwrap_or(0),
            };
            let page: Vec<u64> = (from + 1..=total).take(PAGE as usize).collect();
            if page.len() as u64 > budget {
                let kept = page[..budget as usize].to_vec();
                let cursor = kept.last().copied();
                (kept, cursor)
            } else {
                (page, None)
            }
        }
    }

    #[test]
    fn a_short_page_with_a_cursor_is_continued_from_the_cursor() {
        let (read, at, asked) = read_through(Start::After(0), budgeted(5, 2));
        assert_eq!(read, [1, 2, 3, 4, 5]);
        assert_eq!(at, 5);
        assert_eq!(asked, ["after=0", "after=2", "after=4"]);
    }

    #[test]
    fn a_full_page_without_a_cursor_pages_on_and_a_short_one_ends() {
        let (read, at, asked) = read_through(Start::After(0), budgeted(150, u64::MAX));
        assert_eq!(read, (1..=150).collect::<Vec<_>>());
        assert_eq!(at, 150);
        assert_eq!(asked, ["after=0", "after=100"]);
        let (read, at, asked) = read_through(Start::After(7), budgeted(7, u64::MAX));
        assert!(read.is_empty());
        assert_eq!(at, 7, "an empty page leaves the position where it was");
        assert_eq!(asked, ["after=7"]);
    }

    #[test]
    fn last_asks_for_the_newest_and_follows_its_cursor() {
        let (read, at, asked) = read_through(Start::Last(1), budgeted(9, 2));
        assert_eq!((read, at), (vec![9], 9));
        assert_eq!(
            asked,
            ["last=1"],
            "a whole last= answer is all that was asked"
        );
        let (read, at, asked) = read_through(Start::Last(5), budgeted(9, 2));
        assert_eq!(read, [5, 6, 7, 8, 9]);
        assert_eq!(at, 9);
        assert_eq!(asked, ["last=5", "after=6", "after=8"]);
    }

    #[test]
    fn a_cursor_or_page_that_does_not_advance_is_not_followed() {
        // A host repeating its first page, with a cursor that points back at its start.
        let (read, at, asked) = read_through(Start::After(0), |_, _| (vec![1, 2], Some(2)));
        assert_eq!(read, [1, 2, 1, 2], "read once more, then refused");
        assert_eq!(at, 2);
        assert_eq!(asked, ["after=0", "after=2"]);
        // A cursor behind where the page was read from.
        let (_, at, asked) = read_through(Start::After(10), |_, _| (vec![11], Some(3)));
        assert_eq!(at, 11);
        assert_eq!(asked, ["after=10"]);
        // A full page whose entries are all at or before where it was read from.
        let (_, at, asked) = read_through(Start::After(500), |_, _| ((1..=PAGE).collect(), None));
        assert_eq!(at, 500);
        assert_eq!(asked, ["after=500"]);
    }

    /// A view over a door nobody reads, its stores in `dir`, its people [`people`].
    fn view_in(dir: &Path) -> Arc<LayersView> {
        let view = LayersView::new(
            Arc::new(Expired),
            "door".to_string(),
            Some(dir.join("layers-view").join("cursors.json")),
            Waits::default(),
        );
        view.adopt_former(people());
        view
    }

    fn info(name: &str, feed: Option<Scheme>) -> LayerInfo {
        LayerInfo {
            name: name.to_string(),
            label: name.to_string(),
            model: Model::Channel,
            verbs: BTreeSet::new(),
            feed,
            public: false,
            kind: None,
        }
    }

    /// Discovered: `name` at feed position `last`.
    fn holding(view: &LayersView, layers: &[(LayerInfo, u64)]) {
        let mut state = lock(&view.state);
        state.discovered = true;
        for (info, last) in layers {
            state.layers.insert(
                info.name.clone(),
                LayerView {
                    info: info.clone(),
                    last: *last,
                    synced: true,
                    entries: Vec::new(),
                    tuples: Vec::new(),
                    whole: false,
                    receipts: Vec::new(),
                    events: Kept::default(),
                },
            );
        }
    }

    #[test]
    fn a_person_adopts_its_passkeys_cursor_and_subscriptions() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("layers-view");
        write_json(
            &store.join("cursors.json"),
            serde_json::json!({ LAPTOP: { "chat": 7 } }),
        );
        write_json(
            &store.join("subscription.json"),
            serde_json::json!({ LAPTOP: [{ "feed": "news", "concepts": [] }] }),
        );
        let view = view_in(dir.path());
        holding(
            &view,
            &[
                (info("chat", None), 10),
                (info("news", Some(Scheme::default())), 4),
            ],
        );
        assert_eq!(view.subscription(PERSON, "news"), Some(Vec::new()));
        assert_eq!(
            view.unread(PERSON, None),
            Some(3 + 4),
            "only what came after the passkey's cursor, and the subscribed feed"
        );
        assert_eq!(view.tabs(PERSON).unwrap()[0].unread, 7);

        // The next save writes the person's entries, and keeps the passkey's for a downgrade.
        view.cursors.set(PERSON, "news", 4);
        let saved = read_json(&store.join("cursors.json"));
        assert_eq!(saved[PERSON]["chat"], 7, "{saved}");
        assert_eq!(saved[LAPTOP]["chat"], 7, "{saved}");
        view.subscriptions
            .change(PERSON, |feeds| {
                feeds.insert("events".to_string(), Vec::new());
            })
            .unwrap();
        let saved = read_json(&store.join("subscription.json"));
        assert_eq!(saved[PERSON].as_array().unwrap().len(), 2, "{saved}");
        assert_eq!(saved[LAPTOP].as_array().unwrap().len(), 1, "{saved}");
    }

    #[test]
    fn two_passkeys_of_one_person_give_the_larger_cursor_per_layer() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("layers-view");
        write_json(
            &store.join("cursors.json"),
            serde_json::json!({ LAPTOP: { "chat": 7, "ops": 1 }, PHONE: { "chat": 3, "ops": 5 } }),
        );
        write_json(
            &store.join("subscription.json"),
            serde_json::json!({
                LAPTOP: [{ "feed": "news", "concepts": ["urn:c:a"] }],
                PHONE: [{ "feed": "news", "concepts": ["urn:c:b"] }, { "feed": "events", "concepts": [] }]
            }),
        );
        let view = view_in(dir.path());
        assert_eq!(view.cursor(PERSON, "chat"), 7);
        assert_eq!(view.cursor(PERSON, "ops"), 5);
        assert_eq!(view.subscription(PERSON, "events"), Some(Vec::new()));
        assert!(view.subscription(PERSON, "news").is_some(), "the union");
    }

    #[test]
    fn a_person_with_its_own_cursor_and_feed_keeps_the_larger_and_its_concepts() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("layers-view");
        write_json(
            &store.join("cursors.json"),
            serde_json::json!({ LAPTOP: { "chat": 7, "ops": 2 }, PERSON: { "chat": 4, "ops": 9 } }),
        );
        write_json(
            &store.join("subscription.json"),
            serde_json::json!({
                LAPTOP: [{ "feed": "news", "concepts": ["urn:c:a"] }, { "feed": "events", "concepts": [] }],
                PERSON: [{ "feed": "news", "concepts": ["urn:c:mine"] }]
            }),
        );
        let view = view_in(dir.path());
        assert_eq!(view.cursor(PERSON, "chat"), 7);
        assert_eq!(view.cursor(PERSON, "ops"), 9);
        assert_eq!(
            view.subscription(PERSON, "news"),
            Some(vec!["urn:c:mine".to_string()])
        );
        assert_eq!(view.subscription(PERSON, "events"), Some(Vec::new()));
    }

    #[test]
    fn a_passkey_no_enrolled_passkey_names_stays_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("layers-view");
        let cursors = serde_json::json!({ STRAY: { "chat": 7 } });
        let subscriptions = serde_json::json!({ STRAY: [{ "feed": "news", "concepts": [] }] });
        write_json(&store.join("cursors.json"), cursors.clone());
        write_json(&store.join("subscription.json"), subscriptions.clone());
        let view = view_in(dir.path());
        assert_eq!(view.cursor(PERSON, "chat"), 0);
        assert_eq!(view.subscription(PERSON, "news"), None);
        view.cursors.set(PERSON, "ops", 1);
        view.subscriptions
            .change(PERSON, |feeds| {
                feeds.insert("events".to_string(), Vec::new());
            })
            .unwrap();
        assert_eq!(view.cursor(STRAY, "chat"), 7, "the stray keeps its own");
        let saved = read_json(&store.join("cursors.json"));
        assert_eq!(saved[STRAY], cursors[STRAY], "{saved}");
        assert!(saved[PERSON].get("chat").is_none(), "{saved}");
        let saved = read_json(&store.join("subscription.json"));
        assert_eq!(saved[STRAY], subscriptions[STRAY], "{saved}");
        assert_eq!(saved[PERSON].as_array().unwrap().len(), 1, "{saved}");
    }

    #[test]
    fn an_unsubscribed_feed_is_not_adopted_again_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("layers-view");
        write_json(
            &store.join("subscription.json"),
            serde_json::json!({ LAPTOP: [{ "feed": "news", "concepts": [] }, { "feed": "events", "concepts": [] }] }),
        );
        let view = view_in(dir.path());
        view.subscriptions
            .change(PERSON, |feeds| {
                feeds.remove("news");
            })
            .unwrap();
        drop(view);
        let view = view_in(dir.path());
        assert_eq!(
            view.subscription(PERSON, "news"),
            None,
            "stays unsubscribed"
        );
        assert_eq!(view.subscription(PERSON, "events"), Some(Vec::new()));
        // An older gonk, after a downgrade, subscribes the laptop to a feed: the next start
        // adopts that one, and only that one.
        drop(view);
        write_json(
            &store.join("subscription.json"),
            serde_json::json!({
                LAPTOP: [{ "feed": "news", "concepts": [] }, { "feed": "events", "concepts": [] },
                         { "feed": "releases", "concepts": [] }],
                PERSON: [{ "feed": "events", "concepts": [] }]
            }),
        );
        let view = view_in(dir.path());
        assert_eq!(view.subscription(PERSON, "releases"), Some(Vec::new()));
        assert_eq!(view.subscription(PERSON, "news"), None);
    }
}
