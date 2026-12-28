//! A whole ledger as one file: every graph of it the caller may read, each quad with its graph
//! name (ledger [#5367](http://localhost:1062/l/default/item/5367)).
//!
//! A complete copy of a ledger is three graphs: the ledger's own, its session graph and its
//! graveyard of deleted items. Before this it was three downloads through
//! [`super::EXPORT_GRAPH`], and nothing said there were three. [`EXPORT_LEDGER`] reads all three
//! through that export's machinery (its windows, its time budget, its slot limit), and takes ONE
//! slot for the whole.
//!
//! - **Authority**: the ledger's read grant (`urn:cap:ledger:read:{ledger}`) and the store read
//!   token of its own graph. Anything less is refused with ONE sentence, whatever the name, so
//!   a ledger that does not exist and one the caller may not read are told apart by nothing.
//! - **A missing graph is said, not skipped**: the session graph and the graveyard each need
//!   their own store read token, and the graveyard's comes only with `audit` or `purge`. A graph
//!   the caller cannot read is left out and NAMED, with the token that would add it: in the
//!   `Content-Type` (`complete="no"`, `omitted=…`, `needs=…`, the one header a streamed answer
//!   carries at every door) and in the first line, a comment, of the N-Quads and TriG faces.
//! - **Faces** (`format=`): `nquads`, the default and the complete one, streamed; `trig`, the
//!   same quads streamed as TriG (one graph block per quad, so the blocks concatenate into one
//!   document); `jsonld`, which cannot be streamed by the serializer in the graph and so is
//!   held whole, at most [`JSON_LD_MAX_QUADS`] quads and [`JSON_LD_MAX_BYTES`] bytes of
//!   N-Quads, and refused past either with a sentence that points at the N-Quads face.
//! - **Snapshots**: the store offers no snapshot across several reads, so each graph is read
//!   from its own, the three taken one after another when the export is asked for, before
//!   the first byte is written. A write landing between them may show in one graph and not
//!   another.

use super::export::{Export, Quads, Slot};
use super::*;
use std::sync::atomic::AtomicUsize;

use ikigai_ledger::Ledger;
use oxigraph::model::{GraphNameRef, NamedNodeRef};

/// A whole ledger: `Source urn:iki:gonk:export:ledger:{ledger}`, with an optional `format`
/// (`nquads`, `trig` or `jsonld`).
pub const EXPORT_LEDGER: &str = "urn:iki:gonk:export:ledger:{ledger}";

/// The most quads the JSON-LD face holds: the store's base answer, as one export window.
pub const JSON_LD_MAX_QUADS: u64 = super::export::WINDOW_ROWS;

/// The most N-Quads bytes the JSON-LD face reads: the store's base answer, as one window.
pub const JSON_LD_MAX_BYTES: u64 = super::export::WINDOW_BYTES;

const N_QUADS: &str = "application/n-quads";
const TRIG: &str = "application/trig";
const JSON_LD: &str = "application/ld+json";

pub(super) struct ExportLedger {
    pub(super) dataset: Dataset,
    pub(super) in_flight: Arc<AtomicUsize>,
    /// The JSON-LD face's limits: [`JsonLdLimit::STATED`] when served, lowered by a test.
    pub(super) json_ld: JsonLdLimit,
}

/// How much the JSON-LD face holds before it refuses and points at N-Quads.
#[derive(Clone, Copy, Debug)]
pub(super) struct JsonLdLimit {
    pub(super) quads: u64,
    pub(super) bytes: u64,
}

impl JsonLdLimit {
    /// The stated limits, [`JSON_LD_MAX_QUADS`] and [`JSON_LD_MAX_BYTES`].
    pub(super) const STATED: JsonLdLimit = JsonLdLimit {
        quads: JSON_LD_MAX_QUADS,
        bytes: JSON_LD_MAX_BYTES,
    };
}

/// What this caller's whole-ledger export would leave out, in words for the ledger page
/// ("deleted items"), or `None` when the copy is complete or the caller may not export the
/// ledger at all. The page takes it from the export's own rule ([`Plan`]), not a second one.
///
/// ```
/// use ikigai_core::Capability;
/// use ikigai_gonk::backup::export_leaves_out;
/// use ikigai_gonk::grants::{grants_for, Authority};
/// let reader = Capability::scoped(grants_for("acme", Authority::Read).unwrap());
/// assert_eq!(export_leaves_out("acme", &reader).as_deref(), Some("deleted items"));
/// let auditor = Capability::scoped(grants_for("acme", Authority::Audit).unwrap());
/// assert_eq!(export_leaves_out("acme", &auditor), None);
/// ```
pub fn export_leaves_out(ledger: &str, capability: &Capability) -> Option<String> {
    Plan::for_caller(ledger, capability).ok()?.left_out()
}

/// Which graphs one caller's export holds and which it leaves out.
#[derive(Debug)]
pub(super) struct Plan {
    ledger: Ledger,
    held: Vec<String>,
    /// Each graph left out: the graph, the token that would add it, the grant that carries
    /// it, and what it holds in a person's words.
    omitted: Vec<(String, String, &'static str, &'static str)>,
}

impl Plan {
    /// The caller's plan, or the one refusal every caller without the read gets.
    fn for_caller(name: &str, capability: &Capability) -> Result<Plan> {
        // ★ The same words for every name: whether it is a ledger, exists, or is readable.
        let refused = || {
            Error::Denied(
                format!(
                    "exporting the ledger `{name}` needs that ledger's read grant \
                     (`urn:cap:ledger:read:{name}`)"
                )
                .into(),
            )
        };
        let ledger = Ledger::parse(name).map_err(|_| refused())?;
        let reads = |graph: &str| {
            capability.allows(&ikigai_store::cap_read_graph(graph))
                || capability.allows(ikigai_store::CAP_READ)
        };
        let graph = ledger.graph();
        if !((capability.allows(&ledger.cap_read()) || capability.allows(ikigai_store::CAP_READ))
            && reads(&graph))
        {
            return Err(refused());
        }
        let mut held = vec![graph];
        let mut omitted = Vec::new();
        for (graph, grant, words) in [
            (ledger.session_graph(), "`read`", "sessions"),
            (
                ledger.deleted_graph(),
                "`audit` or `purge`",
                "deleted items",
            ),
        ] {
            if reads(&graph) {
                held.push(graph);
            } else {
                let token = ikigai_store::cap_read_graph(&graph);
                omitted.push((graph, token, grant, words));
            }
        }
        Ok(Plan {
            ledger,
            held,
            omitted,
        })
    }

    /// What the copy leaves out in a person's words ("deleted items", "sessions and deleted
    /// items"), or `None` when it is complete.
    fn left_out(&self) -> Option<String> {
        let words: Vec<&str> = self.omitted.iter().map(|o| o.3).collect();
        (!words.is_empty()).then(|| words.join(" and "))
    }

    /// The first line of a face with comments: what the file holds, and what it leaves out.
    fn comment(&self) -> String {
        let name = self.ledger.name();
        let held = self
            .held
            .iter()
            .map(|g| format!("<{g}>"))
            .collect::<Vec<_>>()
            .join(" ");
        if self.omitted.is_empty() {
            return format!(
                "# gonk export of the ledger {name}, complete: every graph of it, {held}\n"
            );
        }
        let omitted = self
            .omitted
            .iter()
            .map(|(graph, token, grant, _)| {
                format!("<{graph}> (needs {token}, which a ledger {grant} grant carries)")
            })
            .collect::<Vec<_>>()
            .join("; ");
        format!(
            "# gonk export of the ledger {name}, NOT complete: it holds {held} and leaves out \
             {omitted}\n"
        )
    }

    fn repr_type(&self, media: &str) -> ReprType {
        let mut repr = ReprType::new(media)
            .with_param("charset", "utf-8")
            .with_param(
                "complete",
                if self.omitted.is_empty() { "yes" } else { "no" },
            );
        if !self.omitted.is_empty() {
            let graphs: Vec<&str> = self.omitted.iter().map(|o| o.0.as_str()).collect();
            let tokens: Vec<&str> = self.omitted.iter().map(|o| o.1.as_str()).collect();
            repr = repr
                .with_param("omitted", graphs.join(" "))
                .with_param("needs", tokens.join(" "));
        }
        repr
    }
}

/// The face asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Face {
    NQuads,
    TriG,
    JsonLd,
}

impl Face {
    fn of(inv: &Invocation<'_>) -> Result<Face> {
        Ok(match inv.optional_str("format")?.map(str::trim) {
            None | Some("") | Some("nquads") | Some(N_QUADS) => Face::NQuads,
            Some("trig") | Some(TRIG) => Face::TriG,
            Some("jsonld") | Some(JSON_LD) => Face::JsonLd,
            Some(other) => {
                return Err(Error::InvalidArgument {
                    name: "format".into(),
                    detail: format!("`{other}` is not one of nquads, trig, jsonld"),
                })
            }
        })
    }
}

impl ExportLedger {
    fn open(&self, inv: &Invocation<'_>, plan: &Plan) -> Result<Export> {
        let bounds = Bounds::for_caller(&self.dataset, inv.capability);
        let slot = Slot::take(&self.in_flight)?;
        // Every graph's reader is opened now, before the first byte, one after another.
        let mut readers: Vec<Quads> = Vec::new();
        for graph in &plan.held {
            let node = NamedNodeRef::new_unchecked(graph);
            readers.push(Box::new(self.dataset.handle.quads_for_pattern(
                None,
                None,
                None,
                Some(GraphNameRef::NamedNode(node)),
            )));
        }
        let quads: Quads = Box::new(readers.into_iter().flatten());
        Ok(Export::new(quads, bounds, slot))
    }

    async fn body(&self, inv: &Invocation<'_>) -> Result<Representation<Body>> {
        if inv.request.verb != Verb::Source {
            return Err(unsupported("gonk-export-ledger", inv.request.verb));
        }
        let name = crate::web::binding(inv, "ledger")?;
        let plan = Plan::for_caller(&name, inv.capability)?;
        let face = Face::of(inv)?;
        let export = self.open(inv, &plan)?;
        match face {
            Face::NQuads => Ok(Representation::from_body(
                plan.repr_type(N_QUADS),
                Body::once(export.with_prelude(plan.comment())),
            )),
            Face::TriG => Ok(Representation::from_body(
                plan.repr_type(TRIG),
                Body::once(
                    export
                        .with_prelude(plan.comment())
                        .in_format(RdfFormat::TriG),
                ),
            )),
            Face::JsonLd => {
                let json = json_ld(export, self.json_ld)?;
                Ok(Representation::from_body(plan.repr_type(JSON_LD), json))
            }
        }
    }
}

/// The JSON-LD face: the export's N-Quads read whole, within `limit` (served as
/// [`JsonLdLimit::STATED`]), then written by the graph's JSON-LD serializer.
fn json_ld(mut export: Export, limit: JsonLdLimit) -> Result<Vec<u8>> {
    let too_large = || Error::OverBudget {
        detail: format!(
            "the JSON-LD face of a ledger export is written whole, so it holds at most {} \
             quads and {} bytes of N-Quads, and this ledger is larger. The N-Quads face \
             (`format=nquads`, the default) streams every quad",
            limit.quads, limit.bytes
        ),
    };
    let mut nquads = Vec::new();
    while let Some(chunk) = export.next_chunk()? {
        nquads.extend_from_slice(&chunk);
        if nquads.len() as u64 > limit.bytes {
            return Err(too_large());
        }
    }
    let mut writer = RdfSerializer::from_format(RdfFormat::JsonLd {
        profile: Default::default(),
    })
    .for_writer(Vec::new());
    let mut quads: u64 = 0;
    for quad in RdfParser::from_format(RdfFormat::NQuads).for_slice(&nquads) {
        let quad = quad.map_err(|e| Error::Endpoint(format!("re-reading the export: {e}")))?;
        quads += 1;
        if quads > limit.quads {
            return Err(too_large());
        }
        writer
            .serialize_quad(&quad)
            .map_err(|e| Error::Endpoint(format!("writing JSON-LD: {e}")))?;
    }
    writer
        .finish()
        .map_err(|e| Error::Endpoint(format!("writing JSON-LD: {e}")))
}

#[async_trait]
impl Endpoint for ExportLedger {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        let body = self.body(inv).await?;
        match inv.memory_budget() {
            Some(budget) => body.collect_within(budget).await,
            None => Err(Error::Endpoint(
                "a ledger export is read as a body; this invocation has no byte budget to \
                 collect it under"
                    .into(),
            )),
        }
    }

    async fn invoke_body(&self, inv: &Invocation<'_>) -> Result<Representation<Body>> {
        self.body(inv).await
    }

    fn name(&self) -> &str {
        crate::admit::EXPORT_LEDGER_ID
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("A whole ledger, every graph of it the caller may read, as one file")
            .summary(
                "Every quad of the ledger's graph, its session graph and its graveyard of \
                 deleted items, each with its graph name, read through the graph export's \
                 windows, time budget and slot limit as ONE export. Needs the ledger's read \
                 grant; anything less is refused in the same words whether or not the ledger \
                 exists. A graph the caller may not read (the graveyard needs an `audit` or \
                 `purge` grant) is left out and NAMED: the Content-Type says `complete=\"no\"` \
                 with `omitted` and `needs`, and the first line of the N-Quads and TriG faces \
                 is a comment saying the same. Faces: `format=nquads` (the default, streamed, \
                 the complete one), `trig` (streamed) and `jsonld` (written whole, at most \
                 100,000 quads and 16 MiB of N-Quads, refused past either).",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(ikigai_store::CAP_READ_ANY)
            .input(
                ArgSpec::new("ledger")
                    .summary("the ledger's name")
                    .class(XSD_STRING)
                    .binding(),
            )
            .input(
                ArgSpec::new("format")
                    .summary("nquads (default), trig or jsonld")
                    .class(XSD_STRING)
                    .optional(),
            )
            .output(N_QUADS)
            .output(TRIG)
            .output(JSON_LD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grants::{grants_for, Authority};

    #[test]
    fn a_reader_is_told_the_graveyard_is_left_out_and_an_auditor_is_not() {
        let reader = Capability::scoped(grants_for("acme", Authority::Read).unwrap());
        let plan = Plan::for_caller("acme", &reader).unwrap();
        assert_eq!(plan.omitted.len(), 1);
        let line = plan.comment();
        assert!(line.starts_with("# gonk export of the ledger acme, NOT complete"));
        assert!(line.contains("urn:cap:store:read:graph:urn:iki:ledger:graph:acme:deleted"));
        let auditor = Capability::scoped(grants_for("acme", Authority::Audit).unwrap());
        let plan = Plan::for_caller("acme", &auditor).unwrap();
        assert!(plan.omitted.is_empty());
        assert!(plan.comment().contains(", complete: every graph"));
    }

    /// One ledger's export endpoint over a store holding `quads` quads in the ledger's graph,
    /// with the JSON-LD face's limits lowered to `limit`.
    fn kernel(quads: u64, limit: JsonLdLimit) -> ikigai_core::Kernel {
        use oxigraph::model::{GraphName, Literal, NamedNode, Quad};
        let (store, handle) = ikigai_store::DurableStore::in_memory_shared_declaring(
            ikigai_store::SharerWrites::only_the_default_graph(),
        )
        .expect("an in-memory store");
        let graph = GraphName::NamedNode(NamedNode::new("urn:iki:ledger:graph:acme").unwrap());
        for n in 0..quads {
            let quad = Quad::new(
                NamedNode::new(format!("urn:test:s{n}")).unwrap(),
                NamedNode::new("urn:test:p").unwrap(),
                Literal::new_simple_literal("o"),
                graph.clone(),
            );
            handle.insert(&quad).expect("a quad");
        }
        let space = EndpointSpace::new().bind(
            UriTemplate::parse(EXPORT_LEDGER).unwrap(),
            ExportLedger {
                dataset: Dataset::new(&store, handle),
                in_flight: Arc::new(AtomicUsize::new(0)),
                json_ld: limit,
            },
        );
        ikigai_core::Kernel::new(Arc::new(space))
    }

    fn json_ld_face(kernel: &ikigai_core::Kernel) -> Result<Representation<Body>> {
        let request = ikigai_core::Request::new(
            Verb::Source,
            ikigai_core::Iri::parse("urn:iki:gonk:export:ledger:acme").unwrap(),
        )
        .with_arg("format", ikigai_core::ArgRef::Inline(b"jsonld".to_vec()));
        futures::executor::block_on(kernel.issue_body(request, &Capability::root()))
    }

    /// ★ The JSON-LD face over its quad limit is refused, pointing at the N-Quads face; at the
    /// limit it is served. The limit is lowered to 3 here rather than writing 100,000 quads.
    #[test]
    fn the_json_ld_face_over_its_quad_limit_is_refused_pointing_at_n_quads() {
        let limit = JsonLdLimit {
            quads: 3,
            bytes: JSON_LD_MAX_BYTES,
        };
        assert!(json_ld_face(&kernel(3, limit)).is_ok(), "at the limit");
        match json_ld_face(&kernel(4, limit)) {
            Err(Error::OverBudget { detail }) => {
                assert!(detail.contains("at most 3 quads"), "{detail}");
                assert!(detail.contains("`format=nquads`"), "{detail}");
            }
            other => panic!("expected OverBudget, got {:?}", other.map(|_| ())),
        }
    }

    /// ★ The same past its byte limit.
    #[test]
    fn the_json_ld_face_over_its_byte_limit_is_refused_pointing_at_n_quads() {
        let limit = JsonLdLimit {
            quads: JSON_LD_MAX_QUADS,
            bytes: 64,
        };
        match json_ld_face(&kernel(4, limit)) {
            Err(Error::OverBudget { detail }) => {
                assert!(detail.contains("64 bytes of N-Quads"), "{detail}");
                assert!(detail.contains("`format=nquads`"), "{detail}");
            }
            other => panic!("expected OverBudget, got {:?}", other.map(|_| ())),
        }
    }
}
