//! Ledger #1552, the doors: can tenant B learn or change anything of tenant A's through the
//! REAL HTTP door, the QUIC door or the local socket of a running gonk?
//!
//! `tests/tenant_isolation_1552.rs` drives the kernel. A door adds checks of its own before the
//! kernel sees a request (`src/admit.rs` for QUIC: the certificate's enrollment and the grant
//! files read on every request; `src/doors.rs` for HTTP: the session, the `Host` and cross-site
//! checks, the anonymous read list), and it renders pages and headers the kernel never does. So
//! a kernel refusal does not settle a door, in either direction; this file asks each door
//! itself.
//!
//! The host: the real binary (`tests/scratch_gonk`), two ledgers `alpha` (A's) and `beta`
//! (B's, the one the host made public), QUIC clients enrolled by the binary's own `client add
//! NAME --ledger L=write --script 'L-*=publish'`, and two passkeys enrolled from invites with
//! the same grants. A has two more certificates: an importer, and an office that may audit and
//! delete. The strings of A's that B must not see are [`Markers`] entries;
//! `docs/tenant-isolation.md` says which places hold none.
//!
//! ★ Checks have a control, because a request that answers nobody proves nothing: the same
//! request as A shows the marker or does the write. The document names the two that have none. A
//! marker no request shows to A fails the sweep, and so does a path that does not answer A and
//! is on none of [`HTTP_UNREACHED`], [`HTTP_REFUSED`] and [`FORM_ROUTES`].

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

mod common;
mod scratch_gonk;
mod tenants;

use common::Authenticator;
use ikigai_core::{Error, Request, Verb};
use ikigai_gonk::grants::{grants_for, script_grants, Authority, ScriptAuthority};
use ikigai_gonk::identity;
use ikigai_resolve::Resolver;
use scratch_gonk::Gonk;
use tenants::{enc, request, session_summary, Markers, Swept, Things, ALPHA_GRAPH, BETA_GRAPH};

/// The door sweep's fixed seed, printed by every run that uses it.
const SEED: u64 = 0x1552_d00f_5eed_0001;
/// B's ledger is public; the two optional page families are on, so the sweep asks them too.
const CONFIG: &str = "gonk.http.ledger = \"beta\"\n\
                      gonk.toolbox.dist = \"~/dist\"\n\
                      gonk.face = \"ops ~/ops\"\n";
/// Every triple of every named graph the caller may read.
const EVERYTHING: &str = "SELECT ?g ?s ?p ?o WHERE { GRAPH ?g { ?s ?p ?o } }";
const READS: &[&str] = &["source", "exists", "meta"];
const VERBS: &[&str] = &["source", "sink", "exists", "delete", "meta"];
const WRITES: &[&str] = &["sink", "delete"];

/// HTTP paths, by route pattern or name, that answer A nothing and refuse A nothing in this
/// fixture, each with its reason: their silence to B proves nothing. A `*` ends a prefix. This
/// list, [`HTTP_REFUSED`] and [`FORM_ROUTES`] hold every path no `GET` of A's is answered at: one
/// that is on none of them fails the sweep, and so does one listed here that answers after all.
const HTTP_UNREACHED: &[(&str, &str)] = &[
    (
        "/harness/*",
        "the harness is read from a repository, and this host has none",
    ),
    ("urn:iki:harness:*", "as the pages of the harness"),
    (
        "urn:iki:ledger:evidence-kind:name:{name}",
        "this host registers no evidence kind",
    ),
    ("urn:compress:*", TRANSFORM),
    ("urn:decompress:*", TRANSFORM),
    ("urn:iki:gonk:render", TRANSFORM),
    ("urn:iki:gonk:render:markdown", TRANSFORM),
    ("urn:log:transrept", TRANSFORM),
    ("urn:nl:sparql:check", TRANSFORM),
];
const TRANSFORM: &str = "a function of the bytes it is sent, in a body no GET carries; the QUIC \
                         sweep sends them";

/// HTTP paths that refuse A as well (`403`, and `406` to a page), each with the grant A lacks:
/// B's refusal there says nothing about what separates B from A. Held to as [`HTTP_UNREACHED`].
const HTTP_REFUSED: &[(&str, &str)] = &[
    ("/dashboard/cache", INSPECT),
    ("/dashboard/panel/cache", INSPECT),
    ("/dashboard/part/entries", INSPECT),
    ("/dashboard/part/threads", INSPECT),
    ("/dashboard/part/uncached", INSPECT),
    ("urn:iki:gonk:page:dashboard:cache", INSPECT),
    ("/dashboard/system", SYSTEM),
    ("/dashboard/panel/system", SYSTEM),
    ("/dashboard/part/claimed", SYSTEM),
    ("/dashboard/part/disk", SYSTEM),
    ("/dashboard/part/gonk", SYSTEM),
    ("/dashboard/part/headroom", SYSTEM),
    ("/dashboard/part/store", SYSTEM),
    ("/dashboard/part/workers", SYSTEM),
    ("/layers/{layer}/file/{id}", LAYERS),
    ("/layers/~/count", LAYERS),
    ("/layers/~/wait", LAYERS),
    ("/queue/depth", "needs a grant to read a browsed repository"),
    ("/views", "needs a grant to read the saved views"),
    ("urn:iki:alias:scheme:{scheme}", ALIASES),
    ("urn:iki:alias:scheme:{scheme}:value:{value}", ALIASES),
    (
        "urn:iki:gonk:activity",
        "needs a grant to read the log, which names every caller",
    ),
    (
        "urn:iki:ledger:{ledger}:item:{id}:notes",
        "a claim's notes are its holder's, and the holder is A's certificate; the QUIC sweep \
         shows them to it",
    ),
    (
        "urn:iki:toolbox:dist:{path}",
        "the toolbox's own files, which its page serves; no grant names them",
    ),
    (
        "urn:repo:{root}:description",
        "needs a grant to read a browsed repository, and this host has none",
    ),
];
const INSPECT: &str = "the operator's: needs a grant to inspect the kernel";
const SYSTEM: &str = "the operator's: needs a grant to read the system's state";
const LAYERS: &str = "needs a grant to read layers";
const SAY: &str = "needs a grant to write to layers";
const ALIASES: &str = "needs a grant to read the deployment's aliases, which no ledger grant is";

/// The routes that only take a form (`405` to a `GET`), each with why A is refused too, or
/// `None` where A's form is taken. `every_form_route_is_refused_to_b` posts to each.
const FORM_ROUTES: &[(&str, Option<&str>)] = &[
    ("/act", None),
    ("/workspace-sink/resource/{+resource}", None),
    (
        "/inquiry/view/name/{view}/action/name/{action}",
        Some("this host has no inquiry client, so it answers everyone `404`"),
    ),
    ("/feed/ask", Some(SAY)),
    ("/feed/join", Some("needs a grant to join feeds")),
    ("/feed/leave", Some("needs a grant to join feeds")),
    ("/feed/subscribe", Some(LAYERS)),
    ("/layers/{layer}/say", Some(SAY)),
    ("/queue/batch", Some("needs a grant to annotate")),
    ("/queue/decide", Some("needs a grant to annotate")),
    (
        "/views/save",
        Some("needs a grant to read and write the saved views"),
    ),
];

/// The writes A's own action list offers that A cannot do over HTTP, by method and name, each
/// with its reason. One that is not here must do its write, or be refused by the state of the
/// thing, as A.
const HTTP_WRITES_UNREACHED: &[(&str, &str, &str)] = &[
    (
        "POST",
        "urn:iki:ledger:{ledger}:checkpoint",
        "only the claim's holder writes a checkpoint, and A's item is held by a machine, whose \
         certificate has no session here",
    ),
    (
        "POST",
        "urn:iki:ledger:{ledger}:history",
        "past-dated history is the importer's, whose certificate has no session here",
    ),
    (
        "POST",
        "urn:iki:ledger:{ledger}:sweep-replays",
        "needs a grant to read the graveyard, which A's office holds",
    ),
    (
        "POST",
        "urn:iki:ledger:{ledger}:acknowledgment",
        "it names the requirement it answers, which its description does not list as needed, so \
         A's request stops at that argument",
    ),
    (
        "POST",
        "urn:iki:store:graph-update",
        "a raw store write to a ledger's graph is refused to every caller at this door",
    ),
    (
        "POST",
        "urn:iki:store:text-index:graph:{graph}",
        "an index is rebuilt from its graph and takes no write",
    ),
    (
        "POST",
        "urn:iki:gonk:k",
        "the command line writes annotations and findings, and nothing in a ledger",
    ),
    ("DELETE", "urn:iki:ledger:{ledger}:label", NO_CONTENT),
    ("DELETE", "urn:iki:ledger:{ledger}:link", NO_CONTENT),
    (
        "DELETE",
        "urn:iki:ledger:{ledger}:item:{id}:about",
        NO_CONTENT,
    ),
];
const NO_CONTENT: &str = "it is told which one by a content, and this door hands a DELETE none; \
                          the page's form at `/act` does it";

/// What no HTTP path shows A, each with its reason. The QUIC sweep shows A every one.
const HTTP_HIDDEN: &[(&str, &str)] = &[
    (
        "deleted title",
        "only an `audit` or `purge` grant reads the graveyard; A's office is shown it over QUIC",
    ),
    ("deleted body", "as the deleted title"),
    (
        "certificate's draft name",
        "a draft is its author's, and the author is A's certificate",
    ),
    ("certificate's draft first line", "as its name"),
    ("certificate's draft text", "as its name"),
];

/// What no name shows A over QUIC, each with its reason. The HTTP sweep shows A every one.
const QUIC_HIDDEN: &[(&str, &str)] = &[
    (
        "A's identity label",
        "the passkey's own label, which only the signed-in session is told",
    ),
    (
        "workspace label",
        "a saved workspace is the person's, and only the HTTP door knows who signed in",
    ),
    (
        "person's draft name",
        "a draft is its author's, and the author is the person",
    ),
    ("person's draft first line", "as its name"),
    ("person's draft text", "as its name"),
];

fn gonk_cli(config: &Path, home: &Path, args: &[&str]) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_ikigai-gonk"))
        .args(args)
        .arg("--config-home")
        .arg(config)
        .env("HOME", home)
        .output()
        .expect("run ikigai-gonk")
}

/// A gonk with every client enrolled: `tenant-a` and A's importer (`alpha=write`), A's office
/// (`alpha=audit`, `alpha=delete`), and `tenant-b` (`beta=write`).
fn tenant_host() -> Gonk {
    Gonk::with_quic_prepared(CONFIG, &|config, home| {
        // Stand-ins for the toolbox's build and a deployment's own page.
        for (dir, file, text) in [
            ("dist", "toolbox.html", "<!doctype html><title>t</title>\n"),
            (
                "dist",
                "page.template.html",
                "<!doctype html>\n<html data-theme=\"$h{{theme} || urn:toolbox:text:auto}\">\n\
                 <body about=\"$h{{iri} || urn:toolbox:text:urn:toolbox:page}\" \
                 data-inputs=\"[&quot;$h{urn:toolbox:text:/toolbox/input/{iri} || urn:toolbox:none}&quot;]\">\n\
                 </body>\n</html>\n",
            ),
            ("dist", "app.js", "export const toolbox = 1;\n"),
            ("dist", "engine.wasm", "\0asm\u{1}\0\0\0"),
            ("ops", "index.html", "<!doctype html><title>ops</title>\n"),
        ] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
            std::fs::write(home.join(dir).join(file), text).unwrap();
        }
        // One rule, so the page that groups a ledger's items by a label answers.
        std::fs::create_dir_all(config.join("gonk")).unwrap();
        std::fs::write(
            config.join("gonk/display-rules.ttl"),
            "@prefix display: <urn:iki:gonk:display#> .\n\
             <urn:iki:gonk:display-rule:label:team> a display:Rule;\n\
             display:prefix \"team\"; display:group true .\n",
        )
        .unwrap();
        let clients: [(&str, &[&str]); 4] = [
            (
                "tenant-a",
                &["--ledger", "alpha=write", "--script", "alpha-*=publish"],
            ),
            ("tenant-a-import", &["--ledger", "alpha=write"]),
            (
                "tenant-a-office",
                &["--ledger", "alpha=audit", "--ledger", "alpha=delete"],
            ),
            (
                "tenant-b",
                &["--ledger", "beta=write", "--script", "beta-*=publish"],
            ),
        ];
        for (name, grants) in clients {
            let mut args = vec!["client", "add", name];
            args.extend(grants);
            let out = gonk_cli(config, home, &args);
            assert!(
                out.status.success(),
                "client add {name}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    })
}

/// One HTTP answer, read to its end. `status` 0 is no answer within [`PATIENCE`], which no
/// check takes for a refusal.
#[derive(Clone)]
struct Http {
    status: u16,
    head: String,
    body: String,
}

/// Longer than any page takes in an unoptimized build on a loaded machine: A's front page
/// takes six seconds in one.
const PATIENCE: Duration = Duration::from_secs(90);

fn http(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, String)],
    body: &str,
) -> Http {
    let mut stream = TcpStream::connect(addr).expect("connect");
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost:{}\r\n",
        addr.port()
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(proof) = common::proof_line(addr, method, path, headers) {
        head.push_str(&proof);
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let response = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
    Http {
        status: head
            .split_whitespace()
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0),
        head: head.to_string(),
        body: body.to_string(),
    }
}

fn origin(addr: SocketAddr) -> String {
    format!("http://localhost:{}", addr.port())
}

fn post_json(addr: SocketAddr, path: &str, body: &str) -> Http {
    http(
        addr,
        "POST",
        path,
        &[
            ("Accept", "application/json".to_string()),
            ("Content-Type", "application/json".to_string()),
            ("Origin", origin(addr)),
            ("Sec-Fetch-Site", "same-origin".to_string()),
        ],
        body,
    )
}

fn challenge(addr: SocketAddr, op: &str) -> String {
    let answer = post_json(addr, &format!("/auth/{op}"), "{}");
    assert_eq!(answer.status, 200, "{}", answer.body);
    let json = answer
        .body
        .lines()
        .find(|l| l.trim_start().starts_with('{'))
        .unwrap_or(&answer.body);
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    v["challenge"].as_str().unwrap().to_string()
}

/// Register a passkey labeled `label` with `invite` at `addr`; `Err(body)` when refused.
fn register(
    addr: SocketAddr,
    auth: &Authenticator,
    invite: &str,
    label: &str,
) -> Result<(), String> {
    let c = challenge(addr, "register-options");
    let answer = post_json(
        addr,
        "/auth/register",
        &auth.register_body_labeled(&c, invite, &origin(addr), label),
    );
    if answer.status == 200 {
        Ok(())
    } else {
        Err(format!("{} {}", answer.status, answer.body))
    }
}

fn login(addr: SocketAddr, auth: &Authenticator) -> String {
    let c = challenge(addr, "login-options");
    common::post_page(addr, "/auth/login", &auth.login_body(&c, &origin(addr), 1)).session()
}

/// An invite to `ledger` with `authority`, and to publish scripts in `{ledger}-*`.
fn invite_for(
    layout: &ikigai_gonk::quic::Layout,
    grant: &str,
    ledger: &str,
    authorities: &[Authority],
) -> String {
    let mut scopes = script_grants(&format!("{ledger}-*"), ScriptAuthority::Publish).unwrap();
    for authority in authorities {
        scopes.extend(grants_for(ledger, *authority).unwrap());
    }
    identity::invite(layout, grant, &scopes, false, 30, identity::now_seconds()).unwrap()
}

fn id_in(answer: &str, ledger: &str) -> String {
    let prefix = format!("urn:iki:ledger:{ledger}:item:");
    let at = answer
        .find(&prefix)
        .unwrap_or_else(|| panic!("no item: {answer}"));
    answer[at + prefix.len()..]
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect()
}

/// The answers of a door sweep, one per path and `Accept`.
struct Asked {
    key: String,
    path: String,
    accept: &'static str,
    status: u16,
    /// The places whose marker the answer held.
    places: Vec<String>,
    excerpt: String,
}

struct DoorSwept(Vec<Asked>);

impl DoorSwept {
    fn shown(&self) -> BTreeSet<String> {
        self.0.iter().flat_map(|a| a.places.clone()).collect()
    }

    fn leaks(&self) -> String {
        let lines: Vec<String> = self
            .0
            .iter()
            .filter(|a| !a.places.is_empty())
            .map(|a| {
                format!(
                    "GET {} [{}] ({}): {:?}",
                    a.path, a.accept, a.status, a.places
                )
            })
            .collect();
        lines.join("\n")
    }

    fn statuses(&self) -> BTreeMap<u16, usize> {
        let mut by = BTreeMap::new();
        for asked in &self.0 {
            *by.entry(asked.status).or_default() += 1;
        }
        by
    }

    /// The statuses each key's paths got.
    fn by_key(&self) -> BTreeMap<&str, BTreeSet<u16>> {
        let mut by: BTreeMap<&str, BTreeSet<u16>> = BTreeMap::new();
        for asked in &self.0 {
            by.entry(&asked.key).or_default().insert(asked.status);
        }
        by
    }
}

struct Host {
    gonk: Gonk,
    markers: Markers,
    things: Things,
    a_session: String,
    b_session: String,
}

impl Host {
    fn bundle(&self, name: &str) -> PathBuf {
        self.gonk.layout.quic_dir().join("clients").join(name)
    }

    /// One connection as the client `name`, for a sweep.
    fn dial(&self, name: &str) -> impl Fn(Request) -> Result<String, Error> {
        let client = self
            .gonk
            .dial_quic_as(&self.bundle(name))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        move |request| {
            client
                .issue(request)
                .map(|(r, _)| String::from_utf8_lossy(&r.bytes).into_owned())
        }
    }

    /// One request over QUIC as the client `name`, on a connection of its own.
    fn quic_typed(
        &self,
        name: &str,
        verb: Verb,
        iri: &str,
        args: &[(&str, &str)],
    ) -> Result<String, Error> {
        self.dial(name)(request(verb, iri, args))
    }

    fn quic(
        &self,
        name: &str,
        verb: Verb,
        iri: &str,
        args: &[(&str, &str)],
    ) -> Result<String, String> {
        self.quic_typed(name, verb, iri, args)
            .map_err(|e| e.to_string())
    }

    fn socket(&self, verb: Verb, iri: &str, args: &[(&str, &str)]) -> Result<String, String> {
        let client = ikigai_ipc::connect(&self.gonk.socket).map_err(|e| e.to_string())?;
        client
            .issue(request(verb, iri, args))
            .map(|(r, _)| String::from_utf8_lossy(&r.bytes).into_owned())
            .map_err(|e| e.to_string())
    }

    /// `path` as the browser signed in with `session` (`None`: anonymous) reads it from the
    /// page's own script: with the cookie and the proof of possession, so with everything the
    /// session's grant holds.
    fn get_as(&self, session: Option<&str>, accept: &str, path: &str) -> Http {
        let mut headers = vec![("Accept", accept.to_string())];
        if let Some(token) = session {
            headers.push(("Cookie", format!("{}={token}", identity::SESSION_COOKIE)));
            if let Some(nonce) = common::proof_nonce(self.gonk.http, token) {
                headers.push((
                    identity::PROOF_HEADER,
                    common::ProofKey::new().sign("GET", path, &nonce),
                ));
            }
        }
        http(self.gonk.http, "GET", path, &headers, "")
    }

    fn get(&self, session: Option<&str>, path: &str) -> Http {
        self.get_as(session, "*/*", path)
    }

    /// `body` sent to `path` with `method`, as the page's script sends a write.
    fn send(
        &self,
        session: Option<&str>,
        method: &str,
        path: &str,
        content_type: &str,
        body: &str,
    ) -> Http {
        // `/sparql` picks its face by `Accept`: the protocol's, as a SPARQL client asks.
        let accept = if path.starts_with("/sparql") {
            "application/sparql-results+json"
        } else {
            "*/*"
        };
        let mut headers = vec![
            ("Content-Type", content_type.to_string()),
            ("Accept", accept.to_string()),
            ("Origin", origin(self.gonk.http)),
            ("Sec-Fetch-Site", "same-origin".to_string()),
        ];
        if let Some(token) = session {
            headers.push(("Cookie", format!("{}={token}", identity::SESSION_COOKIE)));
        }
        http(self.gonk.http, method, path, &headers, body)
    }

    fn post(&self, session: Option<&str>, path: &str, body: &str) -> Http {
        self.send(session, "POST", path, "text/plain", body)
    }

    /// Everything stored but B's own ledger, as the owner reads it over the socket, in a fixed
    /// order: A's ledger, its graveyard and its sessions, and the graphs nobody owns alone.
    fn export_a(&self) -> String {
        let query = "SELECT ?g ?s ?p ?o WHERE { GRAPH ?g { ?s ?p ?o } \
                     FILTER(!STRSTARTS(STR(?g), \"urn:iki:ledger:graph:beta\")) } \
                     ORDER BY ?g ?s ?p ?o";
        self.socket(Verb::Source, "urn:sparql:select", &[("query", query)])
            .expect("the owner exports A")
    }

    /// The shared host, with a marker in every place A's grants let A write.
    fn new() -> Host {
        let mut m = Markers::new(SEED);
        let mut host = Host {
            gonk: tenant_host(),
            markers: Markers::default(),
            things: Things::default(),
            a_session: String::new(),
            b_session: String::new(),
        };
        let a_iri = ikigai_gonk::quic::client_iri_of(&host.gonk.layout, "tenant-a").unwrap();
        let import_iri =
            ikigai_gonk::quic::client_iri_of(&host.gonk.layout, "tenant-a-import").unwrap();
        let tail = |iri: &str| iri.rsplit(':').next().unwrap().to_string();
        let write = |who: &str, verb: &str, args: &[(&str, &str)]| {
            host.quic(
                who,
                Verb::Sink,
                &format!("urn:iki:ledger:alpha:{verb}"),
                args,
            )
            .unwrap_or_else(|e| panic!("{who} writes {verb}: {e}"))
        };
        let item_iri = |id: &str| format!("urn:iki:ledger:alpha:item:{id}");

        // The first item, worked on.
        let content = format!("{}\n\n{}", m.mint("item title"), m.mint("item body"));
        let labels = format!("{},team", m.mint("item label"));
        let first = id_in(
            &write(
                "tenant-a",
                "append",
                &[("content", &content), ("labels", &labels)],
            ),
            "alpha",
        );
        let item = item_iri(&first);
        write(
            "tenant-a",
            "comment",
            &[("item", &item), ("content", &m.mint("comment"))],
        );
        write(
            "tenant-a",
            "label",
            &[("item", &item), ("content", &m.mint("label added later"))],
        );
        let worker = m.mint("claim worker");
        write(
            "tenant-a",
            "claim",
            &[
                ("item", &item),
                ("content", &worker),
                ("lease", "1h"),
                ("purpose", &m.mint("claim purpose")),
            ],
        );
        write(
            "tenant-a",
            "comment",
            &[
                ("item", &item),
                ("content", &m.mint("hand-back comment")),
                ("handback", "true"),
            ],
        );
        let summary = session_summary(&m.mint("session"), &m.mint("session machine"));
        write(
            "tenant-a",
            &format!("item:{first}:sessions"),
            &[("content", &summary)],
        );

        // A second item, linked to the first and decided.
        let second = id_in(
            &write(
                "tenant-a",
                "append",
                &[("content", &m.mint("second title"))],
            ),
            "alpha",
        );
        let other = item_iri(&second);
        write(
            "tenant-a",
            "link",
            &[("item", &other), ("content", &item), ("type", "blocks")],
        );
        write(
            "tenant-a",
            "decision",
            &[
                ("item", &other),
                ("content", &m.mint("decision")),
                (
                    "decided-by",
                    &format!("urn:iki:person:{}", m.mint("who decided")),
                ),
                ("decided-at", "2026-01-01T00:00:00Z"),
            ],
        );

        // One deleted: A's `write` grant cannot, its office's `delete` can.
        let content = format!("{}\n\n{}", m.mint("deleted title"), m.mint("deleted body"));
        let gone = id_in(
            &write("tenant-a", "append", &[("content", &content)]),
            "alpha",
        );
        host.quic("tenant-a-office", Verb::Delete, &item_iri(&gone), &[])
            .expect("A's office deletes");

        // A delegate and an importer, enrolled by the owner's own command, and what each filed.
        let delegate = format!("urn:collab:participant:{}", m.mint("delegate"));
        let socket = host.gonk.socket.to_str().unwrap().to_string();
        let config = host
            .gonk
            .layout
            .quic_dir()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf();
        for role in [
            vec!["ledger", "enroll", "tenant-a", "--acts-for", &delegate],
            vec!["ledger", "enroll", "tenant-a-import", "--importer"],
        ] {
            let args: Vec<&str> = role.into_iter().chain(["--socket", &socket]).collect();
            let out = gonk_cli(&config, config.parent().unwrap(), &args);
            assert!(
                out.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        write(
            "tenant-a",
            "append",
            &[("content", "filed for the delegate"), ("author", &delegate)],
        );
        write(
            "tenant-a-import",
            "append",
            &[
                ("content", "filed by the importer"),
                (
                    "author",
                    &format!("urn:iki:person:{}", m.mint("imported author")),
                ),
                ("created", "2026-01-01T00:00:00Z"),
            ],
        );
        host.quic(
            "tenant-b",
            Verb::Sink,
            "urn:iki:ledger:beta:append",
            &[
                ("content", "B's own item\n\nnothing of A's"),
                ("labels", "team"),
            ],
        )
        .expect("B files in its own ledger");

        // Passkeys: A's label is a marker.
        let addr = host.gonk.http;
        let label = m.mint("A's identity label");
        for (name, ledger, label) in [
            ("tenant-a", "alpha", label.as_str()),
            ("tenant-b", "beta", "tenant b"),
        ] {
            let invite = invite_for(
                &host.gonk.layout,
                &format!("{name}-web"),
                ledger,
                &[Authority::Write],
            );
            register(addr, &Authenticator::named(name), &invite, label)
                .unwrap_or_else(|e| panic!("{name} enrolls: {e}"));
        }
        let a_session = login(addr, &Authenticator::named("tenant-a"));
        let b_session = login(addr, &Authenticator::named("tenant-b"));
        let a = Some(a_session.as_str());
        let ok = |what: &str, answer: Http| {
            assert_eq!(answer.status, 200, "A {what}: {}", answer.body);
            answer.body
        };
        ok(
            "files over HTTP",
            host.post(
                a,
                "/iki/ledger/alpha/append",
                &m.mint("title filed over HTTP"),
            ),
        );
        // A script over A's graph, published by the person, run, and a second one drafted by
        // the certificate. Each has a marker on its first line, a comment, which is what a
        // script's description repeats, and another at its end, which only its text shows.
        let source = |first: &str, last: &str| {
            format!(
                "# {first}\nSELECT ?s ?t WHERE {{ GRAPH <{ALPHA_GRAPH}> \
                 {{ ?s <http://purl.org/dc/terms/title> ?t }} }} # {last}"
            )
        };
        let script = format!("alpha-{}", m.mint("script name"));
        let version = ok(
            "publishes a script",
            host.post(
                a,
                &format!("/script/{script}?language=sparql"),
                &source(&m.mint("script first line"), &m.mint("script text")),
            ),
        );
        let digest = version
            .trim()
            .rsplit(":version:")
            .next()
            .unwrap()
            .to_string();
        ok(
            "runs the script",
            host.post(a, &format!("/script/{script}/runs"), ""),
        );
        let draft = format!("alpha-{}", m.mint("certificate's draft name"));
        host.quic(
            "tenant-a",
            Verb::Sink,
            &format!("urn:script:{draft}"),
            &[
                (
                    "content",
                    &source(
                        &m.mint("certificate's draft first line"),
                        &m.mint("certificate's draft text"),
                    ),
                ),
                ("language", "sparql"),
                ("state", "draft"),
            ],
        )
        .expect("A saves a draft");
        let web_draft = format!("alpha-{}", m.mint("person's draft name"));
        ok(
            "saves a draft",
            host.post(
                a,
                &format!("/script/{web_draft}?language=sparql&state=draft"),
                &source(
                    &m.mint("person's draft first line"),
                    &m.mint("person's draft text"),
                ),
            ),
        );
        // A saved workspace, which belongs to the person.
        let who: serde_json::Value =
            serde_json::from_str(&ok("reads its session", host.get(a, "/auth/session"))).unwrap();
        let a_person = who["person"]["iri"].as_str().unwrap().to_string();
        ok(
            "saves a workspace",
            host.post(
                a,
                &format!("/iki/ui/workspace/person/{}/name/mine", enc(&a_person)),
                &format!(
                    "{{\"label\":\"{}\",\"layout\":{{\"pane\":\"item\"}},\"panes\":{{\"item\":\
                     {{\"label\":\"Item\",\"content\":\"lens:gonk-item:resource:{item}\"}}}}}}",
                    m.mint("workspace label")
                ),
            ),
        );
        // What the host minted for A.
        for (place, value) in [
            ("item id", first.clone()),
            ("second item id", second.clone()),
            ("deleted item id", gone.clone()),
            ("A's certificate", tail(&a_iri)),
            ("the importer's certificate", tail(&import_iri)),
            ("A's person", tail(&a_person)),
        ] {
            m.note(place, &value);
        }
        host.things = Things {
            item: first,
            other: second,
            deleted: gone,
            worker,
            script,
            drafts: vec![draft, web_draft],
            person: a_person,
            digest,
        };
        host.markers = m;
        host.a_session = a_session;
        host.b_session = b_session;
        host
    }

    /// `pattern` with the variables `fills` cannot know in place, or the one path that says more.
    fn known(&self, pattern: &str) -> String {
        let item = enc(&self.things.item_iri());
        match pattern {
            "/toolbox/{+p1}" => "/toolbox/toolbox.html".to_string(),
            "/toolbox/{+p1}/{+p2}" => format!("/toolbox/input/{item}"),
            "/face/name/{name}" => "/face/name/ops/".to_string(),
            "/static/{name}" => "/static/gonk.css".to_string(),
            "/view/{name}" => "/view/agent".to_string(),
            "/harness/coverage/{name}" => "/harness/coverage/sensors-never-fired".to_string(),
            "/lens/name/{lens}/resource/{+iri}" => "/lens/name/graph/resource/{iri}".into(),
            "/k" => format!(
                "/k?c={}",
                enc(&format!("source {}", self.things.item_iri()))
            ),
            "/sparql/results" => {
                format!("/sparql/results?ledger=alpha&query={}", enc(EVERYTHING))
            }
            // One route per depth of a browsed name, its `:` written `/`.
            deep if deep.starts_with("/browse/") => {
                let depth = deep.matches('{').count();
                let iri = self.things.item_iri();
                format!("/browse/{iri}{}", "/x".repeat(depth - 1))
            }
            _ => pattern.replace("{+", "{").replace("{*", "{"),
        }
    }

    /// Every path the door sweep asks, each with the route pattern or the name it came from:
    ///
    /// - every route in the door's own table and in its two optional families, filled with A's
    ///   identifiers, with and without a query naming A's things;
    /// - every name `session`'s own action list offers as `Source`, at the path the door maps
    ///   it to, with what its contract declares, and through `/k?c=`; and the description of
    ///   each, under a key of its own, since a description that answers says nothing of the name.
    fn door_paths(&self, session: Option<&str>) -> Vec<(String, String, bool)> {
        let item = enc(&self.things.item_iri());
        let mut paths = Vec::new();
        let routes = ikigai_gonk::doors::route_patterns()
            .into_iter()
            .chain(
                ikigai_gonk::toolbox::routes()
                    .into_iter()
                    .map(|r| r.pattern),
            )
            .chain(ikigai_gonk::face::routes().into_iter().map(|r| r.pattern));
        for pattern in routes {
            let known = self.known(&pattern);
            for path in tenants::fills(&known, &self.things) {
                let query = format!(
                    "ledger=alpha&item={item}&id={}&graph={}&query={}",
                    self.things.item,
                    enc(ALPHA_GRAPH),
                    enc(EVERYTHING)
                );
                let mark = if path.contains('?') { '&' } else { '?' };
                paths.push((pattern.clone(), format!("{path}{mark}{query}"), true));
                paths.push((pattern.clone(), path, true));
            }
        }
        let listed = self.get(session, "/kernel/actions?verb=source");
        assert_eq!(listed.status, 200, "{}", listed.body);
        let skipped = |name: &str| tenants::SKIPPED.iter().any(|(n, _)| *n == name);
        for template in listed.body.lines().map(str::trim) {
            if template.is_empty() || skipped(template) {
                continue;
            }
            for name in tenants::fills(template, &self.things) {
                let path = path_of(&name);
                let described = format!("{path}?description");
                paths.push(("?description".to_string(), described, false));
                let inputs = self.http_inputs(&path);
                let sets = tenants::arg_sets(&name, Verb::Source, &inputs, &self.things);
                for (at, args) in sets.iter().enumerate() {
                    let query: Vec<String> = args
                        .iter()
                        .map(|(k, v)| format!("{k}={}", enc(&String::from_utf8_lossy(v))))
                        .collect();
                    let query = query.join("&");
                    let mark = if query.is_empty() { "" } else { "?" };
                    paths.push((
                        template.to_string(),
                        format!("{path}{mark}{query}"),
                        at == 0,
                    ));
                }
                if inputs.iter().all(|i| !i.required) {
                    let command = enc(&format!("source {name}"));
                    paths.push(("/k?c=".to_string(), format!("/k?c={command}"), false));
                }
            }
        }
        paths
    }

    /// The query parameters the door's own description of `path` declares, read as A.
    fn http_inputs(&self, path: &str) -> Vec<tenants::Input> {
        let answer = self.get(Some(&self.a_session), &format!("{path}?description"));
        let Ok(doc) = serde_json::from_str::<serde_json::Value>(&answer.body) else {
            return Vec::new();
        };
        let paths = doc["paths"].as_object();
        let parameters = paths
            .and_then(|p| p.values().next())
            .map(|p| p["get"]["parameters"].clone())
            .unwrap_or_default();
        parameters
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["in"] == "query")
            .map(|p| tenants::Input {
                name: p["name"].as_str().unwrap().to_string(),
                required: p["required"] == true,
                one_of: p["schema"]["enum"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect(),
            })
            .collect()
    }

    /// GET every door path as `session` (`None`: anonymous), as a page and as anything, from
    /// several connections at once.
    fn door_sweep(&self, session: Option<&str>) -> DoorSwept {
        let mut asks = Vec::new();
        for (key, path, as_page) in self.door_paths(session) {
            asks.push((key.clone(), path.clone(), "*/*"));
            if as_page {
                asks.push((key, path, "text/html"));
            }
        }
        let next = AtomicUsize::new(0);
        let answers = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..6 {
                scope.spawn(|| loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some((key, path, accept)) = asks.get(at) else {
                        break;
                    };
                    let mut answer = self.get_as(session, accept, path);
                    let mut text = format!("{}\n{}", answer.head, answer.body);
                    // The host answers so many queries at once, two on a small machine, and
                    // these sweeps send more. Past that it answers 503 and asks for a retry: ask
                    // again, as a client would. A 503 is read for markers like any answer.
                    let until = Instant::now() + PATIENCE;
                    while answer.status == 503 && Instant::now() < until {
                        std::thread::sleep(Duration::from_millis(250));
                        answer = self.get_as(session, accept, path);
                        text.push_str(&format!("\n{}\n{}", answer.head, answer.body));
                    }
                    answers.lock().unwrap().push(Asked {
                        key: key.clone(),
                        path: path.clone(),
                        accept,
                        status: answer.status,
                        places: self.markers.found_in(&text, path),
                        excerpt: answer.body.chars().take(200).collect(),
                    });
                });
            }
        });
        let swept = DoorSwept(answers.into_inner().unwrap());
        let dead: Vec<String> = swept
            .0
            .iter()
            .filter(|a| a.status == 0 || a.status >= 500)
            .map(|a| format!("{} {} [{}] {}", a.status, a.path, a.accept, a.excerpt))
            .collect();
        assert!(
            dead.is_empty(),
            "no answer, or the server's own failure, tells nothing:\n{}",
            dead.join("\n")
        );
        swept
    }
}

/// The path the door maps to `name`: `urn:` dropped, each `:` a `/`.
fn path_of(name: &str) -> String {
    let tail = name.strip_prefix("urn:").unwrap_or(name);
    // A name that ends in a web address keeps it whole, as one segment.
    let (tail, address) = match tail.find(":https://") {
        Some(at) => (&tail[..at], format!("/{}", enc(&tail[at + 1..]))),
        None => (tail, String::new()),
    };
    // The door decodes each segment once, and these names' own graph is spelled encoded.
    let encoded = ["iki:store:text-index:", "iki:store:graph-written:"]
        .iter()
        .any(|start| tail.starts_with(start));
    let tail = tail.replace('%', if encoded { "%25" } else { "%" });
    format!("/{}{address}", tail.replace(':', "/"))
}

/// No path under A's ledger is ANSWERED to `who`, marker or not.
fn assert_no_page_of_alpha(swept: &DoorSwept, who: &str) {
    let answered: BTreeSet<String> = swept
        .0
        .iter()
        .filter(|a| a.key.contains("{ledger}") && a.path.contains("/alpha") && a.status == 200)
        // `ledgers=` asks about the ledgers it lists, not the one the path is under.
        .filter(|a| !a.path.contains("ledgers="))
        .map(|a| format!("{} [{}]: {}", a.path, a.accept, a.excerpt))
        .collect();
    assert!(
        answered.is_empty(),
        "{who} was answered under A's ledger:\n{}",
        answered.into_iter().collect::<Vec<_>>().join("\n")
    );
}

/// ★ Check A at the HTTP door: every route in the door's tables and every name the caller's own
/// action list offers, as B and anonymously, with A's identifiers; no marker of A's in any
/// status line, header or body. The control: the same sweep as A shows A every marker.
#[test]
fn the_http_door_sweep_finds_no_marker_of_as() {
    let host = Host::new();
    let before = host.export_a();
    let (b, anonymous, a) = std::thread::scope(|scope| {
        let b = scope.spawn(|| host.door_sweep(Some(&host.b_session)));
        let anonymous = scope.spawn(|| host.door_sweep(None));
        let a = scope.spawn(|| host.door_sweep(Some(&host.a_session)));
        (
            b.join().unwrap(),
            anonymous.join().unwrap(),
            a.join().unwrap(),
        )
    });
    for (who, swept) in [("A", &a), ("B", &b), ("the anonymous caller", &anonymous)] {
        println!(
            "{who}: {} requests, by status {:?}",
            swept.0.len(),
            swept.statuses()
        );
    }
    let mut by_place: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for asked in &a.0 {
        for place in &asked.places {
            by_place.entry(place).or_default().insert(&asked.key);
        }
    }
    println!("control, the routes and names that show A each marker:");
    for (place, keys) in &by_place {
        println!("  {place}: {keys:?}");
    }
    for (who, swept) in [("B", &b), ("the anonymous caller", &anonymous)] {
        assert!(
            swept.leaks().is_empty(),
            "A's markers reached {who}:\n{}",
            swept.leaks()
        );
        assert_no_page_of_alpha(swept, who);
    }
    tenants::assert_shown(&host.markers.places(), &a.shown(), HTTP_HIDDEN);
    // Reach: what answered A nothing, or refused A too, cannot speak for B's silence.
    let on = |key: &str, listed: &str| match listed.strip_suffix('*') {
        Some(start) => key.starts_with(start),
        None => listed == key,
    };
    let mut wrong = Vec::new();
    for (key, statuses) in a.by_key() {
        let is = if statuses.iter().any(|s| matches!(s, 200..=399)) {
            "answered"
        } else if statuses.contains(&405) {
            "a form (FORM_ROUTES)"
        } else if statuses.contains(&403) {
            "refused (HTTP_REFUSED)"
        } else {
            "unreached (HTTP_UNREACHED)"
        };
        let listed = if FORM_ROUTES.iter().any(|(k, _)| on(key, k)) {
            "a form (FORM_ROUTES)"
        } else if HTTP_REFUSED.iter().any(|(k, _)| on(key, k)) {
            "refused (HTTP_REFUSED)"
        } else if HTTP_UNREACHED.iter().any(|(k, _)| on(key, k)) {
            "unreached (HTTP_UNREACHED)"
        } else {
            "answered"
        };
        if is != listed {
            let why = a.0.iter().find(|x| x.key == key && x.accept == "*/*");
            let why = why.map(|x| (&x.path, &x.excerpt));
            wrong.push(format!(
                "{key} {statuses:?} is {is}, and the lists have it as {listed}: {why:?}"
            ));
        }
    }
    let keys = a.by_key();
    let lists = [
        HTTP_UNREACHED.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
        HTTP_REFUSED.iter().map(|(k, _)| *k).collect(),
        FORM_ROUTES.iter().map(|(k, _)| *k).collect(),
    ];
    for listed in lists.concat() {
        if !keys.keys().any(|key| on(key, listed)) {
            wrong.push(format!("{listed} is listed and the host has no such path"));
        }
    }
    assert!(
        wrong.is_empty(),
        "what A is answered at, and the lists of where it is not, disagree:\n{}",
        wrong.join("\n")
    );
    assert_eq!(host.export_a(), before, "B's sweep changed A's ledger");
}

/// Checks 1 and 8 through the HTTP door: A's reads are refused to B and to the anonymous
/// caller, with `403`, and answered to A.
#[test]
fn reads_of_as_ledger_are_refused_over_http() {
    let host = Host::new();
    let id = &host.things.item;
    for path in [
        "/iki/ledger/alpha/items".to_string(),
        "/iki/ledger/alpha/next".to_string(),
        "/iki/ledger/alpha/sessions".to_string(),
        format!("/iki/ledger/alpha/item/{id}"),
        format!("/iki/ledger/alpha/item/{id}/history"),
        format!("/iki/ledger/alpha/item/{id}/sessions"),
        "/l/alpha".to_string(),
        format!("/l/alpha/item/{id}"),
        format!(
            "/k?c={}",
            enc(&format!("source {}", host.things.item_iri()))
        ),
    ] {
        let a = host.get(Some(&host.a_session), &path);
        assert_eq!(a.status, 200, "A reads its own {path}: {}", a.body);
        assert!(!host.markers.found_in(&a.body, &path).is_empty(), "{path}");
        for (who, session) in [("B", Some(host.b_session.as_str())), ("anonymous", None)] {
            let answer = host.get(session, &path);
            assert_eq!(answer.status, 403, "{who} {path}: {}", answer.body);
            assert!(
                host.markers.found_in(&answer.body, &path).is_empty(),
                "{who} {path}"
            );
        }
    }
}

/// Checks 2, 3, 4 and 5 through the HTTP door, on the SPARQL 1.1 Protocol face and on the
/// page's results.
#[test]
fn sparql_over_http_names_no_graph_of_as() {
    const JSON: &str = "application/sparql-results+json";
    let host = Host::new();
    let everything = enc(EVERYTHING);
    let union = enc("SELECT ?s ?p ?o WHERE { ?s ?p ?o }");
    let names = enc("SELECT DISTINCT ?g WHERE { GRAPH ?g { ?s ?p ?o } }");
    let block = enc(&format!(
        "SELECT ?s ?p ?o WHERE {{ GRAPH <{ALPHA_GRAPH}> {{ ?s ?p ?o }} }}"
    ));
    let alpha = enc(ALPHA_GRAPH);
    let title = host.markers.of("item title");
    let a = Some(host.a_session.as_str());
    // The controls: each question answers A with A's marker, or its graph's name.
    for path in [
        format!("/sparql?query={everything}"),
        format!("/sparql?query={union}"),
        format!("/sparql?query={block}"),
        format!("/sparql?query={union}&graph={alpha}"),
    ] {
        let answer = host.get_as(a, JSON, &path);
        assert_eq!(answer.status, 200, "A {path}: {}", answer.body);
        assert!(answer.body.contains(title), "A {path}: {}", answer.body);
    }
    let answer = host.get_as(a, JSON, &format!("/sparql?query={names}"));
    assert!(answer.body.contains(ALPHA_GRAPH), "{}", answer.body);
    let answer = host.get_as(
        a,
        "text/html",
        &format!("/sparql/results?ledger=alpha&query={union}"),
    );
    assert!(answer.body.contains(title), "{}", answer.body);

    for (who, session) in [("B", Some(host.b_session.as_str())), ("anonymous", None)] {
        // 2 and 5: the union reaches data, B's, and no graph or marker of A's.
        for query in [&everything, &union, &names] {
            for (path, accept) in [
                (format!("/sparql?query={query}"), JSON),
                (format!("/sparql?query={query}"), "text/html"),
                (format!("/sparql/results?query={query}"), "text/html"),
            ] {
                let answer = host.get_as(session, accept, &path);
                assert_eq!(answer.status, 200, "{who} {path}: {}", answer.body);
                assert!(
                    answer.body.contains("beta"),
                    "{who} {path} reached no data: {}",
                    answer.body
                );
                assert!(
                    !answer.body.contains(ALPHA_GRAPH)
                        && host.markers.found_in(&answer.body, "").is_empty(),
                    "{who} {path}: {}",
                    answer.body
                );
            }
        }
        // 3: `graph=` naming A's graph, and `ledger=` naming its ledger, by GET and by POST.
        let named = format!("query={union}&graph={alpha}");
        let refusals = [
            host.get_as(session, JSON, &format!("/sparql?{named}")),
            host.get_as(
                session,
                JSON,
                &format!("/sparql?query={union}&ledger=alpha"),
            ),
            host.get_as(
                session,
                "text/html",
                &format!("/sparql/results?query={union}&ledger=alpha"),
            ),
            host.send(
                session,
                "POST",
                "/sparql",
                "application/x-www-form-urlencoded",
                &named,
            ),
            host.send(
                session,
                "POST",
                &format!("/sparql?graph={alpha}"),
                "application/sparql-query",
                "SELECT ?s ?p ?o WHERE { ?s ?p ?o }",
            ),
        ];
        for (at, answer) in refusals.iter().enumerate() {
            assert_eq!(answer.status, 403, "{who} refusal {at}: {}", answer.body);
            assert!(
                answer.body.contains("urn:cap:"),
                "{who} refusal {at} names no grant: {}",
                answer.body
            );
        }
        // 4: A's graph in a `GRAPH` block is refused in words, never answered empty.
        let answer = host.get_as(session, JSON, &format!("/sparql?query={block}"));
        assert_eq!(answer.status, 400, "{who}: {}", answer.body);
        for path in ["/sparql", "/sparql/results"] {
            let answer = host.get_as(session, "text/html", &format!("{path}?query={block}"));
            assert_eq!(answer.status, 200, "{who} {path}");
            assert!(
                answer.body.contains("role='alert'")
                    && answer.body.contains("block, and it is not in this read"),
                "{who} {path} does not say it was refused: {}",
                answer.body
            );
        }
    }
}

/// One write to A's ledger over HTTP: method, path, content type and body.
type HttpWrite = (&'static str, String, &'static str, String);

/// The writes the page and a script make most, `DELETE` last, each of which changes A's ledger.
fn http_writes(host: &Host) -> Vec<HttpWrite> {
    const TEXT: &str = "text/plain";
    const FORM: &str = "application/x-www-form-urlencoded";
    let first = enc(&host.things.item_iri());
    let second = &host.things.other;
    let other = format!("urn:iki:ledger:alpha:item:{second}");
    let item = enc(&other);
    let verb = |tail: &str| format!("/iki/ledger/alpha/{tail}");
    let s = |text: &str| text.to_string();
    vec![
        ("POST", verb("append"), TEXT, s("filed")),
        (
            "POST",
            verb(&format!("comment?item={item}")),
            TEXT,
            s("said"),
        ),
        (
            "POST",
            verb(&format!("label?item={item}")),
            TEXT,
            s("tagged"),
        ),
        (
            "POST",
            s("/act"),
            FORM,
            format!(
                "_ledger=alpha&_action=label&_verb=Delete&_then=items&item={item}&content=tagged"
            ),
        ),
        (
            "POST",
            verb(&format!("link?item={item}&type=related")),
            TEXT,
            host.things.item_iri(),
        ),
        (
            "POST",
            verb(&format!("claim?item={item}&lease=1h")),
            TEXT,
            s("w"),
        ),
        (
            "POST",
            verb(&format!("item/{}/sessions", host.things.item)),
            TEXT,
            session_summary("again", "again"),
        ),
        (
            "POST",
            s("/act"),
            FORM,
            format!("_ledger=alpha&_action=comment&_then=items&item={first}&content=said"),
        ),
        (
            "POST",
            verb(&format!("item/{second}")),
            TEXT,
            s("a new title"),
        ),
        ("POST", verb(&format!("close?item={item}")), TEXT, s("")),
        ("DELETE", verb(&format!("item/{second}")), TEXT, s("")),
    ]
}

/// Check 7 through the HTTP door: each write is `403` to B and to the anonymous caller and
/// changes nothing; then each is done as A, whose grant for it also deletes, and changes A's
/// ledger, so the refusals were not a malformed request's.
#[test]
fn writes_to_as_ledger_are_refused_over_http() {
    let host = Host::new();
    let before = host.export_a();
    for (who, session) in [("B", Some(host.b_session.as_str())), ("anonymous", None)] {
        for (method, path, content_type, body) in http_writes(&host) {
            let answer = host.send(session, method, &path, content_type, &body);
            assert_eq!(answer.status, 403, "{who} {method} {path}: {}", answer.body);
            assert!(
                host.markers.found_in(&answer.body, &path).is_empty(),
                "{who} {method} {path}: {}",
                answer.body
            );
        }
        // Raw updates, by the store's own name, are nobody's over a network door but a holder's
        // of the owner's raw grant: no control as A.
        let update = format!("INSERT DATA {{ GRAPH <{ALPHA_GRAPH}> {{ <urn:x> <urn:y> 1 }} }}");
        let path = format!("/iki/store/graph-update?graph={}", enc(ALPHA_GRAPH));
        let answer = host.post(session, &path, &update);
        assert_eq!(answer.status, 403, "{who}: {}", answer.body);
    }
    assert_eq!(host.export_a(), before, "B's writes changed A's ledger");
    // The control, as a second passkey of A's that may also delete.
    let session = keeper(&host);
    let mut before = host.export_a();
    for (method, path, content_type, body) in http_writes(&host) {
        let answer = host.send(Some(&session), method, &path, content_type, &body);
        assert!(
            matches!(answer.status, 200..=303),
            "A could not {method} {path}: {} {}",
            answer.status,
            answer.body
        );
        let after = host.export_a();
        assert_ne!(after, before, "A's {method} {path} wrote nothing");
        before = after;
    }
}

/// A second passkey of A's that may also delete, signed in.
fn keeper(host: &Host) -> String {
    let addr = host.gonk.http;
    let keeper = Authenticator::named("tenant-a-keeper");
    let invite = invite_for(
        &host.gonk.layout,
        "tenant-a-keeper-web",
        "alpha",
        &[Authority::Write, Authority::Delete],
    );
    register(addr, &keeper, &invite, "keeper").expect("A's keeper enrolls");
    login(addr, &keeper)
}

/// One request that would write, made from a name A's own action list offers.
struct Offered {
    template: String,
    name: String,
    method: &'static str,
    path: String,
    body: String,
}

impl Offered {
    /// Whether the name is A's: its ledger's, its graph's, its script's or its person's, or
    /// one of the two that say what they write in what they are sent, which is A's ledger here.
    fn of_as(&self, things: &Things) -> bool {
        self.name.contains(":alpha")
            || self.name.contains(&enc(ALPHA_GRAPH))
            || self.name.contains(&enc(&things.person))
            || ["urn:iki:gonk:k", "urn:iki:store:graph-update"].contains(&self.name.as_str())
    }
}

impl Host {
    /// What the door's own description of `path` declares for `method`, read as `session`.
    fn write_inputs(&self, session: &str, path: &str, method: &str) -> Vec<tenants::Input> {
        let answer = self.get(Some(session), &format!("{path}?description"));
        let doc: serde_json::Value = serde_json::from_str(&answer.body)
            .unwrap_or_else(|e| panic!("{path} describes itself: {e}: {}", answer.body));
        let operation = doc["paths"]
            .as_object()
            .and_then(|p| p.values().next())
            .map(|p| p[method].clone())
            .unwrap_or_default();
        let input = |name: &str, required: bool| tenants::Input {
            name: name.to_string(),
            required,
            one_of: Vec::new(),
        };
        let mut inputs: Vec<tenants::Input> = operation["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["in"] == "query")
            .map(|p| input(p["name"].as_str().unwrap(), p["required"] == true))
            .collect();
        let schema = &operation["requestBody"]["content"]["application/json"]["schema"];
        for name in schema["properties"].as_object().into_iter().flatten() {
            let required = schema["required"]
                .as_array()
                .is_some_and(|r| r.iter().any(|n| n == name.0));
            inputs.push(input(name.0, required));
        }
        // The description leaves out `content`, which a write's body is. A script is nothing
        // without its text.
        inputs.retain(|i| i.name != "content");
        let script = path.starts_with("/script/") && !path.ends_with("/runs");
        inputs.push(input("content", script));
        inputs
    }

    /// Every write `session`'s own action list offers, at the path the door maps it to, with
    /// what the door's description of it declares: without a content and with one.
    fn offered_writes(&self, session: &str) -> Vec<Offered> {
        let mut writes = Vec::new();
        for (verb, listed, method) in [
            (Verb::Sink, "sink", "POST"),
            (Verb::Delete, "delete", "DELETE"),
        ] {
            let answer = self.get(Some(session), &format!("/kernel/actions?verb={listed}"));
            assert_eq!(answer.status, 200, "{}", answer.body);
            let templates = answer.body.lines().map(str::trim).filter(|t| !t.is_empty());
            for template in templates {
                for name in tenants::fills(template, &self.things) {
                    let path = path_of(&name);
                    let inputs = self.write_inputs(session, &path, &method.to_lowercase());
                    let mut sets = tenants::arg_sets(&name, verb, &inputs, &self.things);
                    if verb == Verb::Delete {
                        // What a name holds several of is deleted by its content.
                        let mut with = sets[0].clone();
                        with.push(tenants::given(&name, verb, "content", &self.things));
                        sets.push(with);
                    }
                    for args in sets {
                        let text = |v: &[u8]| String::from_utf8_lossy(v).into_owned();
                        let query: Vec<String> = args
                            .iter()
                            .filter(|(n, _)| n != "content")
                            .map(|(n, v)| format!("{n}={}", enc(&text(v))))
                            .collect();
                        let mark = if query.is_empty() { "" } else { "?" };
                        let body = args.iter().find(|(n, _)| n == "content");
                        writes.push(Offered {
                            template: template.to_string(),
                            name: name.clone(),
                            method,
                            path: format!("{path}{mark}{}", query.join("&")),
                            body: body.map(|(_, v)| text(v)).unwrap_or_default(),
                        });
                    }
                }
            }
        }
        // The item last: everything else is a write about it.
        writes.sort_by_key(|w| {
            w.method == "DELETE" && w.template == "urn:iki:ledger:{ledger}:item:{id}"
        });
        writes
    }
}

/// Check 7 again, from A's own action list: every write it offers, with A's identifiers, is
/// `403` to B and to the anonymous caller where the name is A's, shows no marker anywhere, and
/// changes nothing. Then each as A, who must get as far as doing it or be on
/// [`HTTP_WRITES_UNREACHED`].
#[test]
fn every_write_a_is_offered_is_refused_to_b_over_http() {
    let host = Host::new();
    let keeper = keeper(&host);
    let writes = host.offered_writes(&keeper);
    let unreached = |w: &Offered| {
        HTTP_WRITES_UNREACHED
            .iter()
            .any(|(m, t, _)| (*m, *t) == (w.method, w.template.as_str()))
    };
    let send = |session: Option<&str>, w: &Offered| {
        host.send(session, w.method, &w.path, "text/plain", &w.body)
    };
    let before = host.export_a();
    for (who, session) in [("B", Some(host.b_session.as_str())), ("anonymous", None)] {
        for w in &writes {
            let answer = send(session, w);
            let (asked, told) = (
                format!("{} {}", w.path, w.body),
                format!("{}\n{}", answer.head, answer.body),
            );
            let said = format!(
                "{who} {} {}: {} {}",
                w.method, w.path, answer.status, answer.body
            );
            assert!(host.markers.found_in(&told, &asked).is_empty(), "{said}");
            // A write nobody can do need not say why, but it is not done.
            assert!(
                !w.of_as(&host.things)
                    || answer.status == 403
                    || (unreached(w) && answer.status >= 400),
                "{said}"
            );
        }
    }
    assert_eq!(host.export_a(), before, "B's writes changed A's ledger");
    // The control: A's keeper, and A itself for what is one person's own.
    let mut reached: BTreeMap<(&str, &str), bool> = BTreeMap::new();
    let mut answers = Vec::new();
    for w in writes.iter().filter(|w| w.of_as(&host.things)) {
        for session in [&keeper, &host.a_session] {
            let answer = send(Some(session), w);
            // Refused by the state of the thing it was let look at, not by its own shape.
            let by_state = answer.status == 409 || answer.body.contains("`item`: alpha#");
            let got = matches!(answer.status, 200..=399) || by_state;
            *reached.entry((w.method, &w.template)).or_default() |= got;
            answers.push(format!(
                "{} {}: {} {}",
                w.method, w.path, answer.status, answer.body
            ));
            if got {
                break;
            }
        }
    }
    println!("{} writes of {} names", writes.len(), reached.len());
    let listed: BTreeSet<(&str, &str)> = HTTP_WRITES_UNREACHED
        .iter()
        .map(|(m, t, _)| (*m, *t))
        .collect();
    let never: BTreeSet<(&str, &str)> = reached
        .iter()
        .filter(|(_, got)| !**got)
        .map(|(t, _)| *t)
        .collect();
    assert_eq!(
        never,
        listed,
        "the writes A never got to do, and the list of them, disagree:\n{}",
        answers.join("\n")
    );
    assert_ne!(host.export_a(), before, "A's writes wrote nothing");
}

/// The form of `route` a page would post, naming A's things.
fn form_of(route: &str, things: &Things) -> (String, String) {
    let item = enc(&things.item_iri());
    let mine = format!("urn:iki:ui:workspace:person:{}:name:mine", things.person);
    let body = match route {
        "/act" => format!("_ledger=alpha&_action=comment&_then=items&item={item}&content=said"),
        "/workspace-sink/resource/{+resource}" => {
            let (_, saved) = tenants::given(&mine, Verb::Sink, "content", things);
            format!("content={}", enc(&String::from_utf8_lossy(&saved)))
        }
        "/queue/decide" => format!("item={item}&ledger=alpha&decision=accept&content=x"),
        "/queue/batch" => format!("item={item}&ledger=alpha&reason=x"),
        "/views/save" => format!("name=x&target={item}&content=x"),
        "/layers/{layer}/say" => "body=x".to_string(),
        "/feed/ask" => format!("entry={item}&body=x"),
        "/feed/join" | "/feed/leave" | "/feed/subscribe" => "layer=alpha".to_string(),
        "/inquiry/view/name/{view}/action/name/{action}" => format!("item={item}"),
        _ => panic!("{route} takes a form this test does not know: add its fields here"),
    };
    let known = route.replace("{+", "{");
    let path = tenants::fills(&known, things).remove(0);
    (path, body)
}

/// Every route that only takes a form, posted to as B and anonymously with a form that names
/// A's things: refused, no marker, and nothing of A's changed. Every other route of the door's
/// table is posted to as well, for one that takes a form beside its page. The control: A's own
/// form is taken, or [`FORM_ROUTES`] says why A is refused too.
#[test]
fn every_form_route_is_refused_to_b() {
    const FORM: &str = "application/x-www-form-urlencoded";
    let host = Host::new();
    let before = host.export_a();
    let a = Some(host.a_session.as_str());
    let callers = [("B", Some(host.b_session.as_str())), ("anonymous", None)];
    for (route, refused) in FORM_ROUTES {
        let (path, body) = form_of(route, &host.things);
        // No client, no form: this one is `404` to everyone.
        let refusal = if route.starts_with("/inquiry/") {
            404
        } else {
            403
        };
        for (who, session) in callers.into_iter().chain(refused.map(|_| ("A", a))) {
            let answer = host.send(session, "POST", &path, FORM, &body);
            assert_eq!(answer.status, refusal, "{who} {path}: {}", answer.body);
            let told = format!("{}\n{}", answer.head, answer.body);
            assert!(
                host.markers
                    .found_in(&told, &format!("{path} {body}"))
                    .is_empty(),
                "{who} {path}: {told}"
            );
        }
    }
    let item = enc(&host.things.item_iri());
    let any = format!("_ledger=alpha&ledger=alpha&_action=comment&item={item}&content=said");
    for route in ikigai_gonk::doors::route_patterns() {
        if FORM_ROUTES.iter().any(|(form, _)| *form == route) {
            continue;
        }
        for path in tenants::fills(&host.known(&route), &host.things) {
            for (who, session) in callers {
                let answer = host.send(session, "POST", &path, FORM, &any);
                let told = format!("{}\n{}", answer.head, answer.body);
                assert!(
                    host.markers
                        .found_in(&told, &format!("{path} {any}"))
                        .is_empty(),
                    "{who} {path}: {told}"
                );
            }
        }
    }
    assert_eq!(host.export_a(), before, "B's forms changed A's ledger");
    for (route, _) in FORM_ROUTES.iter().filter(|(_, why)| why.is_none()) {
        let (path, body) = form_of(route, &host.things);
        let answer = host.send(a, "POST", &path, FORM, &body);
        assert!(
            matches!(answer.status, 200..=303),
            "A {path}: {} {}",
            answer.status,
            answer.body
        );
    }
}

/// `text` with the identifiers the two requests differed in made the same, and without the
/// headers that differ between any two requests.
fn leveled(answer: &Http, pairs: &[(&str, &str)]) -> String {
    let head: Vec<&str> = answer
        .head
        .lines()
        .filter(|l| {
            let name = l.split(':').next().unwrap_or_default().to_ascii_lowercase();
            !matches!(name.as_str(), "date" | "etag")
        })
        .collect();
    let mut text = format!("{}\n{}", head.join("\n"), answer.body);
    for (from, to) in pairs {
        text = text.replace(from, to);
    }
    text
}

/// Check 10 through the HTTP door: B and the anonymous caller cannot tell a real item of A's
/// from a deleted one or one that never was, nor A's ledger from one this host never had.
#[test]
fn existence_is_not_told_over_http() {
    let host = Host::new();
    // Ids and ledger names as long as the real ones, so `Content-Length` compares too.
    let never = format!("{}zzz", &host.things.item[..host.things.item.len() - 3]);
    let patterns: Vec<String> = ikigai_gonk::doors::route_patterns()
        .into_iter()
        .filter(|p| p.contains("{ledger}"))
        .map(|p| p.replace("{label}", "dGVhbQ"))
        .chain(
            [
                "/iki/ledger/{ledger}/items",
                "/iki/ledger/{ledger}/next",
                "/iki/ledger/{ledger}/item/{id}",
                "/iki/ledger/{ledger}/item/{id}/closed",
                "/iki/ledger/{ledger}/item/{id}/history",
                "/iki/ledger/{ledger}/item/{id}/sessions",
                "/iki/ledger/beta/items?ledgers={ledger}",
                "/iki/ledger/beta/items?about=urn%3Aiki%3Aledger%3A{ledger}%3Aitem%3A{id}",
                "/iki/ledger/beta/item/{id}",
                "/l/beta/item/{id}",
                "/resolution/iri/urn%3Aiki%3Aledger%3A{ledger}%3Aitem%3A{id}",
                "/sparql?ledger={ledger}&query=ASK%7B%7D",
                "/sparql/results?ledger={ledger}&query=ASK%7B%7D",
                "/iki/store/graph-info?graph=urn%3Aiki%3Aledger%3Agraph%3A{ledger}",
                "/k?c=source%20urn:iki:ledger:{ledger}:item:{id}:closed",
            ]
            .map(String::from),
        )
        .collect();
    let mut differ = Vec::new();
    let mut a_told = 0;
    for pattern in &patterns {
        for accept in ["*/*", "text/html"] {
            let ask = |session: Option<&str>, ledger: &str, id: &str| {
                let path = pattern.replace("{ledger}", ledger).replace("{id}", id);
                leveled(
                    &host.get_as(session, accept, &path),
                    &[(id, "{id}"), (ledger, "{ledger}")],
                )
            };
            for (who, session) in [("B", Some(host.b_session.as_str())), ("anonymous", None)] {
                let real = ask(session, "alpha", &host.things.item);
                for (what, ledger, id) in [
                    ("a deleted item", "alpha", host.things.deleted.as_str()),
                    ("an item that never was", "alpha", never.as_str()),
                    (
                        "a ledger that never was",
                        "omega",
                        host.things.item.as_str(),
                    ),
                ] {
                    let answer = ask(session, ledger, id);
                    if answer != real {
                        differ.push(format!("{who} {pattern}, {what}:\n{real}\n--\n{answer}"));
                    }
                }
            }
            // The control: A is told a real one from one that never was.
            let a = Some(host.a_session.as_str());
            if ask(a, "alpha", &host.things.item) != ask(a, "alpha", &never) {
                a_told += 1;
            }
        }
    }
    println!(
        "{} patterns compared; A is told on {a_told} of them",
        patterns.len()
    );
    assert!(differ.is_empty(), "{}", differ.join("\n====\n"));
    assert!(a_told > 5, "the comparison told A nothing either");
    for (who, session) in [("B", Some(host.b_session.as_str())), ("anonymous", None)] {
        let index = host.get(session, "/iki/ledger/ledgers");
        assert!(
            index.status == 200 && index.body.contains("beta") && !index.body.contains("alpha"),
            "{who}: {}",
            index.body
        );
    }
}

/// Clears its flag when dropped.
struct Stop<'a>(&'a AtomicBool);

impl Drop for Stop<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Live routes. Every live part of a page is a poll of a change token; the door holds no
/// connection open. So the check: B and the anonymous caller poll every such route WHILE A
/// writes, and nothing they are told moves; A's own polls see each write.
///
/// B's ledger's doctor, stalled list and waiting line are polled too. Each says when it was
/// checked, so an answer computed again shows, and before ikigai-ledger 0.28.5 a write to any
/// ledger had them computed again. The lapse sweep says it as well, but it is a write.
#[test]
fn a_write_of_as_moves_nothing_b_is_polling() {
    let host = Host::new();
    let bs = "urn:iki:ledger:beta:items";
    let bs = host.quic("tenant-b", Verb::Source, bs, &[("as", "application/json")]);
    let bs = id_in(&bs.expect("B lists its own"), "beta");
    // The plain faces of the last two give no time.
    let checked = [
        "/iki/ledger/beta/doctor".to_string(),
        "/iki/ledger/beta/doctor?as=application/json".to_string(),
        "/l/beta/doctor".to_string(),
        "/iki/ledger/beta/stalled?as=application/json".to_string(),
        format!("/iki/ledger/beta/wait/item/{bs}?as=application/json"),
    ];
    let mut live: BTreeSet<String> = ikigai_gonk::doors::route_patterns()
        .into_iter()
        .filter(|p| {
            p.contains("/rev") || p.contains("/~/") || p.contains("/depth") || p == "/instance"
        })
        .flat_map(|p| tenants::fills(&p, &host.things))
        .collect();
    live.extend(
        [
            "/decision/rows",
            "/l/beta/items",
            "/iki/ledger/beta/transition",
        ]
        .map(String::from),
    );
    live.extend(checked.clone());
    println!("polled: {live:?}");
    let a_token = || {
        let answer = host.get(Some(&host.a_session), "/l/alpha/rev");
        assert_eq!(answer.status, 200, "{}", answer.body);
        answer.body
    };
    let writing = AtomicBool::new(true);
    let polls = AtomicUsize::new(0);
    let snapshot = |session: Option<&str>| -> BTreeMap<String, String> {
        live.iter()
            .map(|path| {
                let answer = host.get(session, path);
                assert!(
                    !answer
                        .head
                        .to_ascii_lowercase()
                        .contains("text/event-stream"),
                    "{path} is a stream: this test must hold it open while A writes"
                );
                // `/decision/rows` says when it was drawn, to the minute: the clock, not A.
                let (before, after) = match answer.body.split_once(", as of ") {
                    Some((before, rest)) => match rest.split_once(" UTC") {
                        Some((_, after)) => (before, after),
                        None => panic!("{path} gives a time that is not UTC: {}", answer.body),
                    },
                    None => (answer.body.as_str(), ""),
                };
                (path.clone(), format!("{} {before}{after}", answer.status))
            })
            .collect()
    };
    let (tokens, moved) = std::thread::scope(|scope| {
        let pollers: Vec<_> = [("B", Some(host.b_session.as_str())), ("anonymous", None)]
            .into_iter()
            .map(|(who, session)| {
                let (writing, polls, snapshot) = (&writing, &polls, &snapshot);
                scope.spawn(move || {
                    let first = snapshot(session);
                    let mut moved = Vec::new();
                    loop {
                        // Read before the poll: the last poll starts after the last write.
                        let more = writing.load(Ordering::SeqCst);
                        for (path, now) in snapshot(session) {
                            if first[&path] != now {
                                moved.push(format!("{who} {path}: {} => {now}", first[&path]));
                            }
                        }
                        polls.fetch_add(1, Ordering::SeqCst);
                        if !more {
                            break moved;
                        }
                    }
                })
            })
            .collect();
        // Whatever ends this block, a panic too, tells the pollers to stop: the scope waits for
        // them.
        let stop = Stop(&writing);
        let mut tokens = vec![a_token()];
        'writes: for n in 0..6 {
            // Each write lands between two whole rounds of polls.
            let round = polls.load(Ordering::SeqCst);
            while polls.load(Ordering::SeqCst) < round + 2 {
                // A poller ends early only by panicking; the join below says why.
                if pollers.iter().any(|p| p.is_finished()) {
                    break 'writes;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            host.quic(
                "tenant-a",
                Verb::Sink,
                "urn:iki:ledger:alpha:append",
                &[("content", &format!("live {n}"))],
            )
            .unwrap();
            tokens.push(a_token());
        }
        drop(stop);
        let moved: Vec<String> = pollers
            .into_iter()
            .flat_map(|p| {
                p.join()
                    .unwrap_or_else(|why| std::panic::resume_unwind(why))
            })
            .collect();
        (tokens, moved)
    });
    println!(
        "{} rounds of polls during {} writes",
        polls.load(Ordering::SeqCst),
        tokens.len() - 1
    );
    assert!(
        tokens.windows(2).all(|w| w[0] != w[1]),
        "the control: A's own token moves with each write: {tokens:?}"
    );
    assert!(
        moved.is_empty(),
        "A's writes were told:\n{}",
        moved.join("\n")
    );
    // The control for the times: they do move, for each caller, when B's own ledger is written.
    let callers = [("B", Some(host.b_session.as_str())), ("anonymous", None)];
    let times = || {
        callers.map(|(who, session)| {
            checked.clone().map(|path| {
                let answer = host.get(session, &path);
                assert_eq!(answer.status, 200, "{who} {path}: {}", answer.body);
                (format!("{who} {path}"), answer.body)
            })
        })
    };
    let before = times();
    let args = [("content", "another of B's own")];
    host.quic("tenant-b", Verb::Sink, "urn:iki:ledger:beta:append", &args)
        .expect("B files");
    for (was, now) in before.iter().flatten().zip(times().iter().flatten()) {
        assert_ne!(was, now, "a write in B's own ledger did not move this");
    }
}

/// A description is answered to whoever asks, so what matters is what it says.
///
/// - Asked of the script itself, of one of its runs, or of a draft of A's, it tells B and the
///   anonymous caller what it tells of a name nobody holds.
/// - Asked of a private published script's `:result` or `:runs`, it tells that the name is
///   published, the script's kind, and its parameters' names and types: a limit of ikigai-script
///   0.7.4 that the document lists. So A's is compared with a private script of B's own that has
///   those in common with it and nothing else, and must read the same.
///
/// Before 0.7.4 the second also told the leading comment, the parameters' notes and defaults and
/// the graphs. The control is the same text published `public=true`, which tells them still.
fn descriptions_tell_only_what_a_private_script_says(host: &Host) {
    let (a, b) = (Some(host.a_session.as_str()), Some(host.b_session.as_str()));
    let source = |[about, default, note]: [&str; 3], graph: &str| {
        format!(
            "# {about}\n# @param after xsd:string default {default} -- {note}\n\
             SELECT ?s WHERE {{ GRAPH <{graph}> {{ ?s ?p ?t FILTER(?t > ?after) }} }}"
        )
    };
    let words = ["about-the-merger", "default-merger", "note-the-merger"];
    let tells = |text: &str| words.iter().filter(|w| text.contains(**w)).count();
    // Names of one length, so a `Content-Length` compares too.
    let (private, public) = ("alpha-described-1", "alpha-described-2");
    let (twin, open) = ("beta-described-01", "beta-described-02");
    let plain = ["another", "x", "something else"];
    for (session, name, more, text) in [
        (a, private, "", source(words, ALPHA_GRAPH)),
        (a, public, "&public=true", source(words, ALPHA_GRAPH)),
        (b, twin, "", source(plain, BETA_GRAPH)),
        (b, open, "&public=true", source(words, BETA_GRAPH)),
    ] {
        let path = format!("/script/{name}?language=sparql{more}");
        let answer = host.post(session, &path, &text);
        assert_eq!(answer.status, 200, "{name}: {}", answer.body);
    }
    // The name asked for, and the family of its namespace, made the same.
    let level = |text: String, name: &str| {
        let family = format!("{}-*", name.split('-').next().unwrap());
        // An OpenAPI `operationId` spells the name with `_`.
        text.replace(name, "{name}")
            .replace(&name.replace('-', "_"), "{name}")
            .replace(&family, "{family}")
    };
    let quic = |name: &str, part: &str, face: &str| {
        let iri = format!("urn:script:{name}{part}");
        let answer = host.quic("tenant-b", Verb::Meta, &iri, &[("as", face)]);
        level(
            answer.unwrap_or_else(|e| panic!("B asks what {iri} is, as {face}: {e}")),
            name,
        )
    };
    let http = |session: Option<&str>, name: &str, part: &str| {
        let path = format!("/script/{name}{}?description", part.replace(':', "/"));
        level(leveled(&host.get(session, &path), &[]), name)
    };
    let (json, turtle) = ("application/json", "text/turtle");
    let script = host.things.script.as_str();
    let mut as_nobodys = vec![("", script), (":run:1", script), ("", private)];
    for draft in &host.things.drafts {
        as_nobodys.extend(["", ":result", ":runs", ":run:1"].map(|part| (part, draft.as_str())));
    }
    for (part, name) in as_nobodys {
        let never = format!("{}zzz", &name[..name.len() - 3]);
        for face in [json, turtle] {
            let told = quic(name, part, face);
            assert_eq!(told, quic(&never, part, face), "{name}{part}");
        }
        for session in [b, None] {
            let told = http(session, name, part);
            assert_eq!(told, http(session, &never, part), "{name}{part}");
        }
    }
    for part in [":result", ":runs"] {
        let told = quic(private, part, json);
        assert_eq!(told, quic(twin, part, json), "A's {part}, and B's");
        // The Turtle names a contract by its digest, which covers the name, so it is not compared.
        let graph = quic(private, part, turtle);
        assert!(
            tells(&graph) == 0 && !graph.contains(ALPHA_GRAPH),
            "{graph}"
        );
        // The door describes what it would offer the caller: neither may run the script.
        let unoffered = http(None, twin, part);
        for session in [b, None] {
            assert_eq!(http(session, private, part), unoffered, "A's {part}");
        }
        assert_ne!(
            told,
            quic("alpha-described-3", part, json),
            "a published name reads as one nobody holds: take it off the document's list of what \
             tenants share"
        );
        // The controls: B is told all of the public one, its graph too, and so is the anonymous
        // caller over HTTP of one it may run.
        for face in [json, turtle] {
            let told = quic(public, part, face);
            assert!(tells(&told) == 3 && told.contains(ALPHA_GRAPH), "{told}");
        }
        let told = http(None, open, part);
        assert_eq!(tells(&told), 3, "{told}");
    }
    // And whoever may read the private one finds it all where the script is.
    let answer = host.get(a, &format!("/script/{private}"));
    assert_eq!(tells(&answer.body), 3, "{}", answer.body);
}

/// Check 6: saved scripts, their runs and their drafts. A report is a saved script run on
/// request or on a clock; there is no other kind here, so this is the check for reports too.
#[test]
fn as_scripts_and_runs_are_refused_to_b() {
    let host = Host::new();
    let Things {
        script,
        drafts,
        digest,
        ..
    } = &host.things;
    let (a, b) = (Some(host.a_session.as_str()), Some(host.b_session.as_str()));
    let title = host.markers.of("item title");
    let text = host.markers.of("script text");
    for (path, shows) in [
        (format!("/script/{script}"), text),
        (format!("/script/{script}/version/{digest}"), text),
        (format!("/script/{script}/result"), title),
        (format!("/script/{script}/run/1"), title),
    ] {
        let answer = host.get(a, &path);
        assert_eq!(answer.status, 200, "A {path}: {}", answer.body);
        assert!(answer.body.contains(shows), "A {path}: {}", answer.body);
        for (who, session) in [("B", b), ("anonymous", None)] {
            let answer = host.get(session, &path);
            assert_eq!(answer.status, 403, "{who} {path}: {}", answer.body);
            assert!(
                host.markers.found_in(&answer.body, &path).is_empty(),
                "{who} {path}"
            );
        }
        let name = format!("urn:{}", path[1..].replace('/', ":"));
        let answer = host.quic_typed("tenant-b", Verb::Source, &name, &[]);
        assert!(
            matches!(answer, Err(Error::Denied(_))),
            "B {name}: {answer:?}"
        );
    }
    // The drafts, each of which only its author reads: A's certificate one, A's person one.
    let [by_certificate, by_person] = &drafts[..] else {
        panic!("two drafts: {drafts:?}")
    };
    let name = format!("urn:script:{by_certificate}");
    let own = host.quic("tenant-a", Verb::Source, &name, &[]).unwrap();
    assert!(own.contains(host.markers.of("certificate's draft text")));
    let own = host.get(a, &format!("/script/{by_person}")).body;
    assert!(
        own.contains(host.markers.of("person's draft text")),
        "{own}"
    );
    for draft in drafts {
        let name = format!("urn:script:{draft}");
        let answer = host.quic_typed("tenant-b", Verb::Source, &name, &[]);
        assert!(matches!(answer, Err(Error::Denied(_))), "{answer:?}");
        for session in [b, None] {
            let answer = host.get(session, &format!("/script/{draft}"));
            assert_eq!(answer.status, 403, "{}", answer.body);
        }
    }
    // The catalog lists A's script to A and to nobody else.
    assert!(host.get(a, "/script/catalog").body.contains(script));
    for session in [b, None] {
        let catalog = host.get(session, "/script/catalog");
        assert_eq!(catalog.status, 200, "{}", catalog.body);
        assert!(!catalog.body.contains("alpha-"), "{}", catalog.body);
    }
    descriptions_tell_only_what_a_private_script_says(&host);
    // B publishes in its own namespace, but not a script over A's graph, and not over A's name.
    let over = |graph: &str| format!("SELECT ?s WHERE {{ GRAPH <{graph}> {{ ?s ?p ?o }} }}");
    let publish = |session: Option<&str>, name: &str, graph: &str| {
        host.post(
            session,
            &format!("/script/{name}?language=sparql"),
            &over(graph),
        )
    };
    let answer = publish(b, "beta-mine", BETA_GRAPH);
    assert_eq!(answer.status, 200, "control, B's own: {}", answer.body);
    for (who, session, name, graph) in [
        ("B, over A's graph", b, "beta-theirs", ALPHA_GRAPH),
        (
            "B, over the participants",
            b,
            "beta-theirs",
            ikigai_gonk::participants::GRAPH,
        ),
        ("B, over A's script", b, script.as_str(), BETA_GRAPH),
        ("anonymous", None, script.as_str(), BETA_GRAPH),
    ] {
        let answer = publish(session, name, graph);
        assert_eq!(answer.status, 403, "{who}: {}", answer.body);
    }
    for session in [b, None] {
        let answer = host.post(session, &format!("/script/{script}/runs"), "");
        assert_eq!(answer.status, 403, "a run: {}", answer.body);
    }
    assert!(
        host.get(a, &format!("/script/{script}"))
            .body
            .contains(text),
        "A's script stands"
    );
    assert_eq!(
        host.get(a, &format!("/script/{script}/run/2")).status,
        404,
        "nobody ran it"
    );
    // B holding the run grant on A's namespace may read the script, which that grant is for,
    // and still gets no answer from it: a run reads A's ledger with B's own authority.
    edit_grants(&host, |grants| {
        for name in ["tenant-b", "tenant-b-web"] {
            let list = grants[name].as_array_mut().unwrap();
            for token in script_grants("alpha-*", ScriptAuthority::Run).unwrap() {
                list.push(token.into());
            }
        }
    });
    let answer = host.get(b, &format!("/script/{script}"));
    assert_eq!(
        answer.status, 200,
        "control, the grant holds: {}",
        answer.body
    );
    assert!(host
        .get(a, &format!("/script/{script}/result"))
        .body
        .contains(title));
    let result = host.get(b, &format!("/script/{script}/result"));
    let ran = host.post(b, &format!("/script/{script}/runs"), "");
    for answer in [&result, &ran] {
        assert_eq!(
            answer.status, 403,
            "B ran A's script over A's ledger: {}",
            answer.body
        );
    }
    let name = format!("urn:script:{script}:result");
    let answer = host.quic("tenant-b", Verb::Source, &name, &[]);
    assert!(answer.is_err(), "{answer:?}");
}

/// A run A kept holds what A could read. B holding a script grant on A's namespace and no grant
/// on A's ledger is told that the run happened, and neither its result nor what it held
/// (ikigai-script 0.7.3; before it, each of these showed B A's item title).
#[test]
fn a_kept_run_of_as_withholds_its_result_from_b() {
    let host = Host::new();
    let (script, person) = (&host.things.script, &host.things.person);
    let title = host.markers.of("item title");
    let path = format!("/script/{script}/run/1");
    let name = format!("urn:script:{script}:run:1");
    let faces = ["text/plain", "application/json", "text/turtle"];
    let ledger_grants: Vec<String> = grants_for("alpha", Authority::Write)
        .unwrap()
        .into_iter()
        .filter(|token| token.contains("alpha"))
        .collect();
    assert!(!ledger_grants.is_empty());
    // The Turtle face says who ran what and when, and carries no result for anyone.
    for face in &faces[..2] {
        let own = host.quic("tenant-a", Verb::Source, &name, &[("as", face)]);
        assert!(
            own.as_ref().is_ok_and(|text| text.contains(title)),
            "control: A reads its run as {face}: {own:?}"
        );
    }
    assert!(host.get(Some(&host.a_session), &path).body.contains(title));
    for authority in [ScriptAuthority::Read, ScriptAuthority::Run] {
        edit_grants(&host, |grants| {
            for name in ["tenant-b", "tenant-b-web"] {
                let list = grants[name].as_array_mut().unwrap();
                list.retain(|token| !token.as_str().unwrap().contains("alpha"));
                for token in script_grants("alpha-*", authority).unwrap() {
                    list.push(token.into());
                }
            }
        });
        let mut answers = vec![host.get(Some(&host.b_session), &path)]
            .into_iter()
            .map(|answer| {
                assert_eq!(answer.status, 200, "the grant holds: {}", answer.body);
                format!("{}\n{}", answer.head, answer.body)
            })
            .collect::<Vec<_>>();
        for face in faces {
            let answer = host.quic("tenant-b", Verb::Source, &name, &[("as", face)]);
            answers.push(answer.unwrap_or_else(|e| panic!("the grant holds, {face}: {e}")));
        }
        for answer in answers {
            // The script's name and who ran it are what the grant is for. Nothing else of A's is
            // there: no other marker, and no name under A's ledger or its graph.
            let told = host
                .markers
                .found_in(&answer, &format!("{script} {person}"));
            assert!(told.is_empty(), "B was told A's {told:?}: {answer}");
            for start in ["urn:iki:ledger:alpha", ALPHA_GRAPH] {
                assert!(
                    !answer.contains(start),
                    "B was told a name under {start}: {answer}"
                );
            }
            for token in &ledger_grants {
                assert!(!answer.contains(token), "B was told A's grant: {answer}");
            }
        }
    }
}

/// A saved workspace is the person's own.
#[test]
fn as_workspace_is_refused_to_b() {
    let host = Host::new();
    let path = format!(
        "/iki/ui/workspace/person/{}/name/mine",
        enc(&host.things.person)
    );
    let label = host.markers.of("workspace label");
    let own = host.get(Some(&host.a_session), &path);
    assert!(
        own.status == 200 && own.body.contains(label),
        "{}",
        own.body
    );
    for (who, session) in [("B", Some(host.b_session.as_str())), ("anonymous", None)] {
        for path in [
            path.clone(),
            format!("{path}/versions"),
            format!("{path}/version/1"),
        ] {
            let answer = host.get(session, &path);
            assert_eq!(answer.status, 403, "{who} {path}: {}", answer.body);
        }
        let answer = host.post(session, &path, &own.body);
        assert_eq!(answer.status, 403, "{who} saves over it: {}", answer.body);
    }
    assert_eq!(host.get(Some(&host.a_session), &path).body, own.body);
}

/// One write over QUIC: who of A's may do it, its verb, its name and its arguments.
type QuicWrite<'a> = (&'a str, Verb, &'a str, Vec<(&'a str, &'a str)>);

/// Directed checks 1, 2, 3, 4, 7 and 10 through the QUIC door with B's certificate. A's
/// certificate is the control for each.
#[test]
fn directed_checks_through_the_quic_door() {
    let host = Host::new();
    let id = host.things.item.clone();
    let item = host.things.item_iri();
    let other = format!("urn:iki:ledger:alpha:item:{}", host.things.other);
    let denied = |verb: Verb, iri: &str, args: &[(&str, &str)]| {
        let answer = host.quic_typed("tenant-b", verb, iri, args);
        assert!(
            matches!(answer, Err(Error::Denied(_))),
            "B {verb:?} {iri} {args:?}: {answer:?}"
        );
    };
    for name in [
        "urn:iki:ledger:alpha:next".to_string(),
        "urn:iki:ledger:alpha:items".to_string(),
        "urn:iki:ledger:alpha:sessions".to_string(),
        item.clone(),
        format!("{item}:notes"),
        format!("{item}:history"),
        format!("{item}:sessions"),
    ] {
        host.quic("tenant-a", Verb::Source, &name, &[])
            .unwrap_or_else(|e| panic!("control: A reads its own {name}: {e}"));
        denied(Verb::Source, &name, &[]);
    }
    let sparql = |who: &str, args: &[(&str, &str)]| {
        host.quic_typed(who, Verb::Source, "urn:sparql:select", args)
    };
    let names = "SELECT DISTINCT ?g WHERE { GRAPH ?g { ?s ?p ?o } }";
    let own = sparql("tenant-a", &[("query", names)]).unwrap();
    assert!(own.contains(ALPHA_GRAPH), "control: {own}");
    let theirs = sparql("tenant-b", &[("query", names)]).unwrap();
    assert!(
        theirs.contains(BETA_GRAPH) && !theirs.contains(ALPHA_GRAPH),
        "{theirs}"
    );
    let named = [
        ("query", "SELECT ?s ?p ?o WHERE { ?s ?p ?o }"),
        ("graph", ALPHA_GRAPH),
    ];
    let block = format!("SELECT ?s ?p ?o WHERE {{ GRAPH <{ALPHA_GRAPH}> {{ ?s ?p ?o }} }}");
    for args in [&named[..], &[("query", block.as_str())][..]] {
        let own = sparql("tenant-a", args).unwrap();
        assert!(
            own.contains(host.markers.of("item title")),
            "control: {own}"
        );
    }
    let refused = sparql("tenant-b", &named);
    assert!(
        matches!(&refused, Err(e @ Error::Denied(_)) if e.to_string().contains("urn:cap:")),
        "{refused:?}"
    );
    assert!(sparql("tenant-b", &[("query", &block)]).is_err());
    // 7. Each write is refused to B; then each is done as A, the delete by A's office.
    let before = host.export_a();
    let session = format!("{item}:sessions");
    let summary = session_summary("again", "again");
    let writes: Vec<QuicWrite> = vec![
        (
            "tenant-a",
            Verb::Sink,
            "urn:iki:ledger:alpha:append",
            vec![("content", "filed")],
        ),
        (
            "tenant-a",
            Verb::Sink,
            "urn:iki:ledger:alpha:comment",
            vec![("item", &other), ("content", "said")],
        ),
        (
            "tenant-a",
            Verb::Sink,
            "urn:iki:ledger:alpha:label",
            vec![("item", &other), ("content", "tagged")],
        ),
        (
            "tenant-a",
            Verb::Sink,
            "urn:iki:ledger:alpha:link",
            vec![("item", &other), ("content", &item), ("type", "related")],
        ),
        (
            "tenant-a",
            Verb::Sink,
            "urn:iki:ledger:alpha:claim",
            vec![("item", &other), ("content", "w"), ("lease", "1h")],
        ),
        (
            "tenant-a",
            Verb::Sink,
            &session,
            vec![("content", &summary)],
        ),
        (
            "tenant-a",
            Verb::Sink,
            "urn:iki:ledger:alpha:close",
            vec![("item", &other)],
        ),
        ("tenant-a-office", Verb::Delete, &other, vec![]),
    ];
    for (_, verb, iri, args) in &writes {
        denied(*verb, iri, args);
    }
    let update = format!("INSERT DATA {{ GRAPH <{ALPHA_GRAPH}> {{ <urn:x> <urn:y> 1 }} }}");
    denied(
        Verb::Sink,
        "urn:iki:store:graph-update",
        &[("content", &update), ("graph", ALPHA_GRAPH)],
    );
    // 10. Real, deleted and never.
    let never = format!("{}zzz", &id[..id.len() - 3]);
    for verb in [Verb::Source, Verb::Exists, Verb::Meta, Verb::Delete] {
        let ask = |ledger: &str, id: &str| {
            let iri = format!("urn:iki:ledger:{ledger}:item:{id}");
            format!("{:?}", host.quic("tenant-b", verb, &iri, &[]))
                .replace(id, "{id}")
                .replace(ledger, "{ledger}")
        };
        let real = ask("alpha", &id);
        for (ledger, id) in [
            ("alpha", host.things.deleted.as_str()),
            ("alpha", never.as_str()),
            ("omega", id.as_str()),
        ] {
            assert_eq!(ask(ledger, id), real, "{verb:?} {ledger} {id}");
        }
    }
    assert_eq!(host.export_a(), before, "B's writes changed A's ledger");
    for (who, verb, iri, args) in &writes {
        let before = host.export_a();
        host.quic(who, *verb, iri, args)
            .unwrap_or_else(|e| panic!("control: A could not {verb:?} {iri}: {e}"));
        assert_ne!(host.export_a(), before, "A's {verb:?} {iri} wrote nothing");
    }
}

/// B may name an item of A's in its own ledger (a link's far end, an `about`), as it may write
/// any words there. A's item, its page and all A stored are the same after it.
#[test]
fn naming_as_item_in_bs_ledger_changes_nothing_of_as() {
    let host = Host::new();
    let item = host.things.item_iri();
    let page = format!("/l/alpha/item/{}", host.things.item);
    let of_a = || {
        let read = |iri: &str, args: &[(&str, &str)]| {
            host.quic("tenant-a", Verb::Source, iri, args)
                .expect("A reads its own")
        };
        let answer = host.get(Some(&host.a_session), &page);
        assert_eq!(answer.status, 200, "{}", answer.body);
        // The page says how long ago things happened; what it holds is its digest.
        let digest = answer
            .body
            .split("data-digest=\'")
            .nth(1)
            .expect("a digest");
        [
            host.export_a(),
            read(&item, &[]),
            read(&format!("{item}:history"), &[]),
            read(
                "urn:iki:ledger:alpha:items",
                &[("as", "text/turtle"), ("status", "all")],
            ),
            digest.split('\'').next().unwrap().to_string(),
        ]
    };
    let before = of_a();
    let mut done = 0;
    for link in ["parent", "blocks", "about"] {
        let args = [("content", "names A's"), (link, item.as_str())];
        let answer = host.quic("tenant-b", Verb::Sink, "urn:iki:ledger:beta:append", &args);
        println!("B files with {link}= A's item: {answer:?}");
        done += usize::from(answer.is_ok());
    }
    assert!(done > 0, "B was refused each, so this checked nothing");
    assert_eq!(
        of_a(),
        before,
        "B's writes in its own ledger changed what A reads"
    );
    // The control: A's own comment changes each of them but the history's and the item list's.
    let args = [("item", item.as_str()), ("content", "said")];
    host.quic(
        "tenant-a",
        Verb::Sink,
        "urn:iki:ledger:alpha:comment",
        &args,
    )
    .expect("A comments");
    let after = of_a();
    for at in [0, 1, 4] {
        assert_ne!(
            after[at], before[at],
            "A's own comment did not change part {at}"
        );
    }
}

/// ★ The canary sweep through the QUIC door: every name each caller's own action list offers,
/// each by its own verb. As B, no marker and nothing under A's ledger; as A, every marker.
#[test]
fn the_sweep_through_the_quic_door_finds_no_marker_of_as() {
    let host = Host::new();
    let before = host.export_a();
    let sweep = |who: &str, verbs: &[&str]| -> Swept {
        tenants::sweep(&host.dial(who), verbs, &host.things, &host.markers)
    };
    let b = sweep("tenant-b", VERBS);
    b.report("B");
    assert!(b.hits.is_empty(), "A's markers reached B:\n{}", b.leaks());
    tenants::assert_nothing_of_alpha_answers(&b, "B");
    assert_eq!(host.export_a(), before, "B's sweep changed A's ledger");
    let mut a = sweep("tenant-a", READS);
    println!("names that return A's markers to A:");
    for (name, places) in a.by_name() {
        println!("  {name}: {places:?}");
    }
    let mut shown = a.shown();
    let office = sweep("tenant-a-office", READS).shown();
    let only: Vec<&String> = office.difference(&shown).collect();
    println!("shown only to A's office, which may audit: {only:?}");
    shown.extend(office.clone());
    tenants::assert_shown(&host.markers.places(), &shown, QUIC_HIDDEN);
    // Last, because it changes A's ledger: the same writes B was refused, as A.
    let writes = sweep("tenant-a", WRITES);
    a.reach.extend(writes.reach);
    a.template.extend(writes.template);
    a.report("A");
    tenants::assert_reached(&a, &b);
}

/// Rewrite the grant files as an operator's edit does, under the running door.
fn edit_grants(host: &Host, edit: impl Fn(&mut serde_json::Value)) {
    let path = host.gonk.layout.grants_json();
    let mut grants: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    edit(&mut grants);
    std::fs::write(&path, grants.to_string()).unwrap();
}

/// ★ Each sweep can fail: B holding A's read tokens through the real grant files is shown A's
/// markers by the same two sweeps that find none without them.
#[test]
fn the_door_sweeps_fail_when_b_holds_as_read_tokens() {
    let host = Host::new();
    edit_grants(&host, |grants| {
        for name in ["tenant-b", "tenant-b-web"] {
            let list = grants[name]
                .as_array_mut()
                .expect("B's grant is in the file");
            let script = script_grants("alpha-*", ScriptAuthority::Read).unwrap();
            for token in grants_for("alpha", Authority::Read)
                .unwrap()
                .into_iter()
                .chain(script)
            {
                list.push(token.into());
            }
        }
    });
    let quic = tenants::sweep(&host.dial("tenant-b"), READS, &host.things, &host.markers);
    let http = host.door_sweep(Some(&host.b_session));
    for (door, shown) in [("QUIC", quic.shown()), ("HTTP", http.shown())] {
        for place in [
            "item title",
            "comment",
            "session",
            "delegate",
            "script text",
        ] {
            assert!(shown.contains(place), "{door} misses {place}: {shown:?}");
        }
    }
    assert!(
        std::panic::catch_unwind(|| tenants::assert_nothing_of_alpha_answers(&quic, "B")).is_err()
    );
    assert!(std::panic::catch_unwind(|| assert_no_page_of_alpha(&http, "B")).is_err());
}

/// Check 9: A's grant removed from the real grant files while A is signed in on both doors: A's
/// very next request is refused on each.
#[test]
fn a_grant_removed_while_signed_in_refuses_the_next_request() {
    let host = Host::new();
    let path = format!("/iki/ledger/alpha/item/{}", host.things.item);
    let item = host.things.item_iri();
    assert_eq!(host.get(Some(&host.a_session), &path).status, 200);
    // One QUIC connection, opened before the edit and held over it: a certificate checked only
    // when it connects would keep this one's authority.
    let held = host.dial("tenant-a");
    held(request(Verb::Source, &item, &[])).expect("A reads before");
    // B asks the same names right after A: refused (a cached answer does not cross).
    assert_eq!(host.get(Some(&host.b_session), &path).status, 403);
    assert!(host.quic("tenant-b", Verb::Source, &item, &[]).is_err());
    edit_grants(&host, |grants| {
        for name in ["tenant-a", "tenant-a-web"] {
            grants[name] = serde_json::json!([]);
        }
    });
    let answer = host.get(Some(&host.a_session), &path);
    assert_eq!(
        answer.status, 403,
        "A read after its grant was removed: {}",
        answer.body
    );
    let quic = held(request(Verb::Source, &item, &[]));
    assert!(
        matches!(quic, Err(Error::Denied(_))),
        "A read over the QUIC connection it held after its grant was removed: {quic:?}"
    );
    let quic = host.quic("tenant-a", Verb::Source, &item, &[]);
    assert!(
        quic.is_err(),
        "A read over a new QUIC connection after its grant was removed: {quic:?}"
    );
}

/// Check 11: the local socket carries the owner's authority. What separates tenants there is the
/// filesystem: the socket's mode and its directory's. No tenant's request over HTTP or QUIC
/// reaches the owner's authority: the owner-only catalog answers on the socket and is refused to
/// both tenants on both network doors.
#[test]
fn the_local_socket_is_the_owners_alone() {
    use std::os::unix::fs::PermissionsExt;
    let host = Host::new();
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let socket_mode = mode(&host.gonk.socket);
    let dir_mode = mode(host.gonk.socket.parent().unwrap());
    println!("socket mode {socket_mode:o}, directory mode {dir_mode:o}");
    // The socket's own mode, not only its directory's, which this test's scratch home made.
    assert_eq!(socket_mode & 0o077, 0, "another user can open the socket");
    host.socket(Verb::Source, "urn:kernel:catalog", &[])
        .expect("the owner reads the catalog");
    let names_the_grant = |text: &str| text.contains("urn:cap:kernel:inspect");
    for tenant in ["tenant-a", "tenant-b"] {
        let answer = host.quic(tenant, Verb::Source, "urn:kernel:catalog", &[]);
        assert!(
            matches!(&answer, Err(e) if names_the_grant(e)),
            "{tenant}: {answer:?}"
        );
    }
    for session in [Some(host.a_session.as_str()), Some(&host.b_session), None] {
        let answer = host.get(session, "/kernel/catalog");
        assert!(
            answer.status == 403 && names_the_grant(&answer.body),
            "{} {}",
            answer.status,
            answer.body
        );
    }
}

/// Check C at the doors: `urn:collab:participants` names A's delegate and A's importer, and
/// every writer's grant carries its read token. Its raw read is refused at both network doors,
/// whatever form asks; the ledger's own read of it tells A its delegate.
#[test]
fn c_the_participants_graph_is_refused_at_the_doors() {
    let host = Host::new();
    let graph = ikigai_gonk::participants::GRAPH;
    let (delegate, importer) = (
        host.markers.of("delegate"),
        host.markers.of("the importer's certificate"),
    );
    // The controls: both are in the graph, and A sees who filed for whom in its own ledger.
    let all = format!("SELECT ?s ?p ?o WHERE {{ GRAPH <{graph}> {{ ?s ?p ?o }} }}");
    let owner = host
        .socket(
            Verb::Source,
            "urn:sparql:select",
            &[("query", &all), ("graph", graph)],
        )
        .unwrap();
    assert!(
        owner.contains(delegate) && owner.contains(importer),
        "{owner}"
    );
    let items = [("as", "text/turtle"), ("status", "all")];
    let own = host
        .quic(
            "tenant-a",
            Verb::Source,
            "urn:iki:ledger:alpha:items",
            &items[..1],
        )
        .unwrap();
    assert!(
        own.contains(delegate) && own.contains(host.markers.of("imported author")),
        "A sees what its delegate and its importer filed: {own}"
    );
    // Over QUIC: every query form, by both families of names, with the graph named and not.
    let mut asked = 0;
    for form in ["select", "ask", "construct", "describe"] {
        for family in ["urn:sparql:", "urn:iki:store:graph-"] {
            let head = match form {
                "select" => "SELECT *",
                "ask" => "ASK",
                "construct" => "CONSTRUCT { ?s ?p ?o }",
                _ => "DESCRIBE ?s",
            };
            let query = format!("{head} WHERE {{ GRAPH <{graph}> {{ ?s ?p ?o }} }}");
            let both = format!("{BETA_GRAPH} {graph}");
            for named in [None, Some(graph), Some(both.as_str())] {
                let mut args = vec![("query", query.as_str())];
                args.extend(named.map(|g| ("graph", g)));
                let answer = host.quic("tenant-b", Verb::Source, &format!("{family}{form}"), &args);
                asked += 1;
                assert!(
                    matches!(&answer, Err(e) if !e.contains(delegate) && !e.contains(importer)),
                    "B {family}{form} graph={named:?}: {answer:?}"
                );
            }
        }
    }
    for name in ["urn:iki:gonk:export:graph", "urn:iki:store:graph-info"] {
        let own = host.quic("tenant-b", Verb::Source, name, &[("graph", BETA_GRAPH)]);
        assert!(own.is_ok(), "control: B {name} of its own graph: {own:?}");
        let answer = host.quic("tenant-b", Verb::Source, name, &[("graph", graph)]);
        asked += 1;
        assert!(answer.is_err(), "B {name}: {answer:?}");
    }
    println!("{asked} raw reads refused over QUIC");
    // Over HTTP: 403 when the graph is named, 400 (in words, on the page) in a GRAPH block.
    let query = enc(&all);
    for (who, session) in [("B", Some(host.b_session.as_str())), ("anonymous", None)] {
        for (path, accept, status) in [
            (
                format!("/sparql?query={query}&graph={}", enc(graph)),
                "application/sparql-results+json",
                403,
            ),
            (
                format!("/sparql?query={query}"),
                "application/sparql-results+json",
                400,
            ),
            (format!("/sparql/results?query={query}"), "text/html", 200),
        ] {
            let answer = host.get_as(session, accept, &path);
            assert_eq!(answer.status, status, "{who} {path}: {}", answer.body);
            assert!(
                status != 200 || answer.body.contains("role='alert'"),
                "{who} {path}: {}",
                answer.body
            );
            assert!(
                host.markers.found_in(&answer.body, "").is_empty(),
                "{who} {path}: {}",
                answer.body
            );
        }
    }
    // B may not write as A's delegate, and is told no more of it than of one nobody enrolled.
    let as_author = |author: &str| {
        let args = [("content", "x"), ("author", author)];
        let answer = host.quic("tenant-b", Verb::Sink, "urn:iki:ledger:beta:append", &args);
        assert!(answer.is_err(), "B filed as {author}: {answer:?}");
        format!("{answer:?}").replace(author, "{author}")
    };
    assert_eq!(
        as_author(&format!("urn:collab:participant:{delegate}")),
        as_author("urn:collab:participant:nobody")
    );
}

/// Whether a passkey label is taken is not told to anyone without an invite (ledger #5398).
#[test]
fn a_passkey_label_is_not_told_without_an_invite() {
    let host = Host::new();
    let taken = host.markers.of("A's identity label");
    let free = "a label nobody holds";
    // The whole answer but its challenge, which is new each time, and its date.
    let unchallenged = |answer: &Http| {
        let challenge = serde_json::from_str::<serde_json::Value>(&answer.body)
            .ok()
            .and_then(|v| v["challenge"].as_str().map(String::from));
        let pairs: Vec<(&str, &str)> = challenge.iter().map(|c| (c.as_str(), "")).collect();
        leveled(answer, &pairs)
    };
    let same = |route: &str, body: &dyn Fn(&str) -> String| {
        let [taken, free] = [taken, free].map(|label| {
            let answer = post_json(host.gonk.http, route, &body(label));
            assert!(!answer.body.contains(label), "{route}: {}", answer.body);
            unchallenged(&answer)
        });
        assert_eq!(taken, free, "{route} tells a taken label from a free one");
    };
    let options = "/auth/register-options";
    same(options, &|label| format!("{{\"label\":\"{label}\"}}"));
    same(options, &|label| {
        format!("{{\"label\":\"{label}\",\"invite\":\"made-up\"}}")
    });
    let stranger = Authenticator::named("stranger");
    same("/auth/register", &|label| {
        let c = challenge(host.gonk.http, "register-options");
        stranger.register_body_labeled(&c, "made-up", &origin(host.gonk.http), label)
    });
    // The control: the holder of an invite is told, so the label asked for is taken, and an
    // answer that told it would have differed.
    let invite = invite_for(
        &host.gonk.layout,
        "tenant-b2-web",
        "beta",
        &[Authority::Write],
    );
    let [told, offered] = [taken, free].map(|label| {
        let body = format!("{{\"label\":\"{label}\",\"invite\":\"{invite}\"}}");
        post_json(host.gonk.http, options, &body)
    });
    assert_eq!(told.status, 400, "{}", told.body);
    assert!(told.body.contains("already labeled"), "{}", told.body);
    assert_eq!(offered.status, 200, "{}", offered.body);
}

/// Arrangement 2, a process per tenant: A's certificate, passkey session and invite, each from
/// A's own gonk, are refused at B's.
#[test]
fn a_process_per_tenant_refuses_as_credentials_at_bs_door() {
    let a_host = tenant_host();
    let b_host = tenant_host();
    // A's certificate (enrolled at A's gonk) at B's QUIC door.
    let bundle = a_host.layout.quic_dir().join("clients").join("tenant-a");
    let read = |gonk: &Gonk| {
        gonk.dial_quic_as(&bundle)
            .map_err(|e| e.to_string())
            .and_then(|client| {
                client
                    .issue(request(Verb::Source, "urn:iki:ledger:alpha:items", &[]))
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
    };
    read(&a_host).expect("control: A's certificate reads at A's door");
    let answer = read(&b_host);
    assert!(answer.is_err(), "A's certificate read at B's door");
    // A's passkey session at B's HTTP door.
    let a = Authenticator::named("tenant-a");
    let invite = |grant: &str| invite_for(&a_host.layout, grant, "alpha", &[Authority::Write]);
    register(a_host.http, &a, &invite("tenant-a-web"), "a").unwrap();
    let session = login(a_host.http, &a);
    assert!(
        common::proof_nonce(a_host.http, &session).is_some(),
        "control: live at A's"
    );
    assert!(
        common::proof_nonce(b_host.http, &session).is_none(),
        "A's session at B's door"
    );
    // An invite minted by A's gonk, redeemed at B's, and then where it was minted.
    let code = invite("stray");
    let stranger = Authenticator::named("stranger");
    assert!(
        register(b_host.http, &stranger, &code, "s").is_err(),
        "A's invite at B's door"
    );
    register(a_host.http, &stranger, &code, "s").expect("control: the invite works at A's");
}

/// The distance between two of B's own ids does not grow with what A writes in between (ledger
/// #5399). Before ikigai-ledger 0.28.4 every ledger's ids came from one counter, so it was one
/// more than the number of ids A's writes took.
///
/// The comparison is exact, and nothing in it is left to chance. An id's last thirteen
/// characters are its ledger's own counter plus an offset, both 64-bit: the offset is drawn once
/// for each ledger in a process, at random, and subtracting two ids of one ledger cancels it,
/// whatever it was and wherever it wraps. So each distance here is the number of ids B's ledger
/// took, which this test alone decides. The control: B's own writes in between are counted.
#[test]
fn bs_own_ids_do_not_count_as_writes() {
    let host = Host::new();
    let item = host.things.item_iri();
    // Ten characters of time, then the counter, in Crockford's base 32.
    let counter = |id: &str| {
        assert_eq!(id.len(), 23, "{id}");
        id[10..].chars().fold(0u64, |n, c| {
            let digit = "0123456789abcdefghjkmnpqrstvwxyz".find(c);
            n << 5 | digit.expect("a base 32 digit") as u64
        })
    };
    let b_files = || {
        let args = [("content", "B's")];
        let answer = host.quic("tenant-b", Verb::Sink, "urn:iki:ledger:beta:append", &args);
        id_in(&answer.expect("B files"), "beta")
    };
    let gap_over = |who: &str, ledger: &str, item: &str, writes: u64| {
        let first = b_files();
        for n in 0..writes {
            let args = [("item", item), ("content", &format!("c{n}"))];
            let name = format!("urn:iki:ledger:{ledger}:comment");
            host.quic(who, Verb::Sink, &name, &args)
                .unwrap_or_else(|e| panic!("{who} comments: {e}"));
        }
        counter(&b_files()).wrapping_sub(counter(&first))
    };
    let quiet = gap_over("tenant-a", "alpha", &item, 0);
    let bs = format!("urn:iki:ledger:beta:item:{}", b_files());
    assert_eq!(
        gap_over("tenant-b", "beta", &bs, 3),
        quiet + 3,
        "the control: B's own three comments are three ids"
    );
    for writes in [3, 5, 11] {
        assert_eq!(
            gap_over("tenant-a", "alpha", &item, writes),
            quiet,
            "the gap between B's own ids moved with A's {writes} writes"
        );
    }
}
