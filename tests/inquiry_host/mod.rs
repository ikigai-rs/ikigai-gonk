//! A scratch layer host holding owner `brian`'s inquiry layers (ledger #3695), opened on the
//! layer files `ikigai-inquiry` 0.1.0 ships (`layers/`, as `ikigai_inquiry::vocab` carries them)
//! the way that crate's own tests open them, and a door onto it that mints a participant, as
//! the door's enrollment would, and counts what reaches it.

#![allow(dead_code)]

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use futures::executor::block_on;
use ikigai_core::{
    ArgRef, Capability, Error, Fallback, Iri, Kernel, Representation, Request, Space, SystemClock,
    Verb,
};
use ikigai_gonk::layer::Door;
use ikigai_inquiry::vocab;
use serde_json::{json, Value};

#[path = "../layers_key/mod.rs"]
mod layers_key;

pub const OWNER: &str = "brian";
pub const INQUIRY: &str = "inquiry-brian";
pub const SPAM: &str = "inquiry-spam-brian";
pub const HOLD: &str = "inquiry-hold-brian";
pub const EXAMPLE: &str = "inquiry-example-brian";
pub const INTENT: &str = "inquiry-intent-brian";

/// Who holds what at the host: Brian (a person) uses every view and action, the edge drops
/// arrivals, the auditor reads everything for the tests' own checks, and `plasma-gonk` is a
/// machine holding Brian's verbs. Olive is a person on the grant an operator had before
/// ikigai-inquiry 0.4.0 (ledger #4909): `read` on the holding layer, no `take`, and `say` on the
/// examples layer with no `read`, as before ikigai-inquiry 0.5.0 (ledger #5306).
/// A stand-in for the edge's keyed sender hash: 64 lowercase hex digits, distinct per inquiry
/// id (the id's bytes in hex, zero-padded on the left). Ids in these tests are well under 32
/// bytes, so no two collide.
fn sender_of(id: &str) -> String {
    let hex: String = id.bytes().map(|b| format!("{b:02x}")).collect();
    assert!(
        hex.len() <= 64,
        "test inquiry id `{id}` is too long for a stand-in key"
    );
    format!("{hex:0>64}")
}

fn verbs(slug: &str, layer: &str, feed: bool) -> &'static [&'static str] {
    match (slug, layer) {
        // What a real host grants the owner's Layers page (ledger #5401): its feeds too.
        ("brian", INQUIRY | SPAM) if feed => &["read", "out", "take", "feed"],
        ("brian", HOLD) if feed => &["read", "take", "feed"],
        ("brian", EXAMPLE) if feed => &["read", "say", "feed"],
        ("brian", INTENT) if feed => &["out", "feed"],
        ("brian" | "plasma-gonk", INQUIRY | SPAM) => &["read", "out", "take"],
        // ikigai-inquiry 0.4.0's held actions take from the holding layer (ledger #4909).
        ("brian" | "plasma-gonk", HOLD) => &["read", "take"],
        ("olive", INQUIRY | SPAM) => &["read", "out", "take"],
        ("olive", HOLD) => &["read"],
        ("olive", EXAMPLE) => &["say"],
        ("olive", INTENT) => &["out"],
        // ikigai-inquiry 0.5.0's Confirm as spam, Held Spam and confirmed view read the
        // examples layer (ledger #5306); Olive keeps the older grant, `say` only.
        ("brian" | "plasma-gonk", EXAMPLE) => &["read", "say"],
        ("brian" | "plasma-gonk", INTENT) => &["out"],
        ("edge", INQUIRY | SPAM | HOLD) => &["out"],
        ("auditor", _) => &["read"],
        _ => &[],
    }
}

const LAYERS: [&str; 5] = [INQUIRY, SPAM, HOLD, EXAMPLE, INTENT];
const SLUGS: [&str; 5] = ["brian", "plasma-gonk", "edge", "auditor", "olive"];

pub fn participant(slug: &str) -> String {
    format!("urn:collab:participant:{slug}")
}

/// What the door's enrollment grants `slug`.
fn grant(slug: &str, feed: bool) -> Capability {
    let mut scopes = vec!["urn:cap:collab:read:inquiry".to_string()];
    for layer in LAYERS {
        scopes.extend(
            verbs(slug, layer, feed)
                .iter()
                .map(|v| format!("urn:cap:layer:{v}:{layer}")),
        );
    }
    Capability::scoped(scopes)
        .with_principal(&participant(slug))
        .unwrap()
}

/// A participant at the door: mints its principal and grant, and counts every request.
pub struct As {
    kernel: Arc<Kernel>,
    capability: Capability,
    seen: Arc<AtomicUsize>,
    targets: Arc<Mutex<Vec<String>>>,
}

impl Door for As {
    fn call(&self, request: Request) -> Result<Representation, Error> {
        self.seen.fetch_add(1, Ordering::SeqCst);
        self.targets.lock().unwrap().push(format!(
            "{:?} {}",
            request.verb,
            request.target.as_str()
        ));
        block_on(Kernel::issue(&self.kernel, request, &self.capability))
    }
}

/// The scratch host.
pub struct Host {
    _config: tempfile::TempDir,
    _state: tempfile::TempDir,
    _layers: Arc<ikigai_layers::Host>,
    kernel: Arc<Kernel>,
    seen: Arc<AtomicUsize>,
    targets: Arc<Mutex<Vec<String>>>,
    feed: bool,
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

impl Host {
    pub fn open() -> Host {
        Host::open_with(false)
    }

    /// The scratch host, Brian holding `feed` on the five layers as a real host grants it
    /// (ledger #5401).
    pub fn with_feed() -> Host {
        Host::open_with(true)
    }

    /// The scratch host, with or without Brian's `feed` grant.
    pub fn open_with(feed: bool) -> Host {
        let config = tempfile::tempdir().unwrap();
        let dir = config.path();
        write(dir, "layers/inquiry.context.jsonld", vocab::CONTEXT);
        write(dir, "layers/inquiry.shapes.ttl", vocab::INQUIRY_SHAPES);
        write(dir, "layers/example.shapes.ttl", vocab::EXAMPLE_SHAPES);
        write(dir, "layers/intent.shapes.ttl", vocab::INTENT_SHAPES);
        for layer in [INQUIRY, SPAM, HOLD] {
            write(
                dir,
                &format!("layers/{layer}.toml"),
                "model = \"tuplespace\"\nshapes = \"inquiry.shapes.ttl\"\n\
                 context = \"inquiry.context.jsonld\"\n",
            );
        }
        write(
            dir,
            &format!("layers/{INTENT}.toml"),
            "model = \"tuplespace\"\nshapes = \"intent.shapes.ttl\"\n\
             context = \"inquiry.context.jsonld\"\n",
        );
        write(
            dir,
            &format!("layers/{EXAMPLE}.toml"),
            "model = \"channel\"\nshapes = \"example.shapes.ttl\"\n\
             context = \"inquiry.context.jsonld\"\n",
        );
        write(
            dir,
            "participants.ttl",
            "@prefix foaf: <http://xmlns.com/foaf/0.1/> .\n\
             @prefix prov: <http://www.w3.org/ns/prov#> .\n\
             @prefix ik: <https://ikigai-rs.dev/ns#> .\n\
             <urn:collab:participant:brian> a foaf:Person .\n\
             <urn:collab:participant:auditor> a foaf:Person .\n\
             <urn:collab:participant:olive> a foaf:Person .\n\
             <urn:collab:participant:plasma-gonk> a ik:Machine ; \
             prov:actedOnBehalfOf <urn:collab:participant:brian> .\n\
             <urn:collab:participant:edge> a prov:SoftwareAgent ; \
             prov:actedOnBehalfOf <urn:collab:participant:brian> .\n",
        );
        let mut manifest = String::new();
        for layer in LAYERS {
            manifest.push_str(&format!("[[mount]]\nlayer = \"{layer}\"\n"));
            for slug in SLUGS {
                let held = verbs(slug, layer, feed);
                if !held.is_empty() {
                    let held: Vec<String> = held.iter().map(|v| format!("\"{v}\"")).collect();
                    manifest.push_str(&format!("{slug} = [{}]\n", held.join(", ")));
                }
            }
            manifest.push('\n');
        }
        write(dir, "collabs/inquiry.toml", &manifest);
        let state = tempfile::tempdir().unwrap();
        let key = layers_key::state_key(dir);
        let layers = ikigai_layers::Host::open(dir, state.path(), &key).expect("the host opens");
        let spaces: Vec<Arc<dyn Space>> = vec![Arc::new(ikigai_layers::space(&layers))];
        let kernel = Arc::new(
            Kernel::with_meta_renderer(
                Arc::new(Fallback::new(spaces)),
                Arc::new(ikigai_vocab::TurtleRenderer),
            )
            .with_clock(Arc::new(SystemClock)),
        );
        Host {
            _config: config,
            _state: state,
            _layers: layers,
            kernel,
            seen: Arc::new(AtomicUsize::new(0)),
            targets: Arc::new(Mutex::new(Vec::new())),
            feed,
        }
    }

    /// The door as `slug`, counted in [`Host::seen`].
    pub fn door(&self, slug: &str) -> Arc<dyn Door> {
        Arc::new(As {
            kernel: Arc::clone(&self.kernel),
            capability: grant(slug, self.feed),
            seen: Arc::clone(&self.seen),
            targets: Arc::clone(&self.targets),
        })
    }

    /// The door as `slug`, NOT counted: the tests' own seeding and checks.
    fn quiet(&self, slug: &str) -> As {
        As {
            kernel: Arc::clone(&self.kernel),
            capability: grant(slug, self.feed),
            seen: Arc::new(AtomicUsize::new(0)),
            targets: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// How many requests reached the host through [`Host::door`].
    pub fn seen(&self) -> usize {
        self.seen.load(Ordering::SeqCst)
    }

    /// What reached it, `{verb} {target}` each.
    pub fn targets(&self) -> Vec<String> {
        self.targets.lock().unwrap().clone()
    }

    /// What the edge would drop: one inquiry `id` from `site`, into `layer`.
    pub fn arrive(&self, layer: &str, id: &str, site: &str, text: &str, received: &str) {
        self.drop_as(
            "edge",
            layer,
            &format!("inquiry:id:{id}"),
            id,
            site,
            text,
            received,
        );
    }

    /// What Confirm as spam leaves in the spam layer, put there by Brian himself: a kept copy of
    /// inquiry `id` (ledger #5401).
    pub fn confirmed_copy(&self, id: &str) {
        self.drop_as(
            OWNER,
            SPAM,
            &format!("inquiry:id:{id}:confirmed:1"),
            id,
            "a.example",
            "Invented spam.",
            "2026-11-13T09:00:00.000Z",
        );
    }

    /// Brian's own `out` of inquiry `id` into `layer` (ledger #5401).
    pub fn out_as_brian(&self, layer: &str, id: &str) {
        self.drop_as(
            OWNER,
            layer,
            &format!("inquiry:id:{id}"),
            id,
            "a.example",
            "Invented.",
            "2026-11-13T09:00:00.000Z",
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn drop_as(
        &self,
        slug: &str,
        layer: &str,
        local: &str,
        id: &str,
        site: &str,
        text: &str,
        received: &str,
    ) {
        let inq = vocab::INQ;
        let node = json!({
            "@id": format!("urn:layer:{layer}:{local}"),
            "@type": format!("{inq}Inquiry"),
            format!("{inq}inquiry"): id,
            format!("{inq}site"): site,
            format!("{inq}text"): text,
            format!("{inq}name"): "Ada Example",
            format!("{inq}replyTo"): "ada@example.org",
            // The edge's keyed hash: 64 lowercase hex digits, which the shapes require since
            // ikigai-inquiry 0.1.2 (ledger #3850). A stand-in derived from the id, so each
            // inquiry has its own.
            format!("{inq}sender"): sender_of(id),
            format!("{inq}reason"): "score",
            format!("{inq}received"): {
                "@value": received,
                "@type": "http://www.w3.org/2001/XMLSchema#dateTime"
            },
        });
        let request = Request::new(
            Verb::Sink,
            Iri::parse(format!("urn:layer:{layer}:tuples")).unwrap(),
        )
        .with_arg("content", ArgRef::Inline(node.to_string().into_bytes()));
        self.quiet(slug)
            .call(request)
            .expect("the shipped shapes admit what the edge drops");
    }

    /// The pending tuples of `layer`, as the auditor reads them (JSON-LD nodes).
    pub fn pending(&self, layer: &str) -> Vec<Value> {
        let request = Request::new(
            Verb::Source,
            Iri::parse(format!("urn:layer:{layer}:tuples")).unwrap(),
        )
        .with_arg("as", ArgRef::Inline(b"application/ld+json".to_vec()));
        let answer = self.quiet("auditor").call(request).unwrap();
        let doc: Value = serde_json::from_slice(&answer.bytes).unwrap();
        doc["@graph"].as_array().cloned().unwrap_or_default()
    }

    /// The saved examples (JSON-LD nodes) as the auditor reads them.
    pub fn examples(&self) -> Vec<Value> {
        let request = Request::new(
            Verb::Source,
            Iri::parse(format!("urn:layer:{EXAMPLE}:entries")).unwrap(),
        )
        .with_arg("as", ArgRef::Inline(b"application/ld+json".to_vec()));
        let answer = self.quiet("auditor").call(request).unwrap();
        let doc: Value = serde_json::from_slice(&answer.bytes).unwrap();
        doc["@graph"].as_array().unwrap().clone()
    }

    /// The inquiry ids pending in `layer`.
    pub fn ids(&self, layer: &str) -> Vec<String> {
        self.pending(layer)
            .iter()
            .filter_map(|n| n["inquiry"].as_str().map(str::to_string))
            .collect()
    }
}

impl Host {
    /// `slug` takes inquiry `id`'s tuple from `layer` (what a server's own stage does).
    pub fn take_as(&self, slug: &str, layer: &str, id: &str) {
        let request = Request::new(
            Verb::Delete,
            Iri::parse(format!("urn:layer:{layer}:tuples")).unwrap(),
        )
        .with_arg(
            "tuple",
            ArgRef::Inline(format!("urn:layer:{layer}:inquiry:id:{id}").into_bytes()),
        )
        .with_arg("as", ArgRef::Inline(b"application/ld+json".to_vec()));
        self.quiet(slug).call(request).expect("the take");
    }
}
