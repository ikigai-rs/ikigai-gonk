//! Ledger #3960 (workspace proposal 17): a store for workspace atoms that keeps every version,
//! answers one by number and as of an instant, and keeps the read and write grants.

use std::sync::Arc;

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, EndpointSpace, Iri, Kernel, Request, Verb};
use ikigai_gonk::workspace_store::{bind, Versions};

const WS: &str = "urn:iki:ui:workspace:person:urn:person:alice:name:item";

fn atom(label: &str) -> Vec<u8> {
    format!(
        r#"{{"label":"{label}","layout":{{"split":"row","children":[{{"share":300,"pane":"dashboard"}},{{"share":700,"pane":"item"}}]}},"panes":{{"dashboard":{{"label":"Dashboard","content":"lens:gonk-dashboard:resource:urn:iki:ledger:default","emits":"item"}},"item":{{"label":"Item","content":"lens:gonk-item:resource:{{item}}","follows":"item"}}}},"selection":{{"item":"urn:iki:ledger:default:item:1"}}}}"#
    )
    .into_bytes()
}

fn kernel(versions: Versions) -> Kernel {
    Kernel::new(Arc::new(bind(EndpointSpace::new(), versions)))
}

fn alice() -> Capability {
    Capability::scoped(["urn:cap:ui:workspace:write:person:urn:person:alice"])
}

fn get(k: &Kernel, iri: &str, cap: &Capability) -> ikigai_core::Result<String> {
    block_on(k.issue(Request::new(Verb::Source, Iri::parse(iri).unwrap()), cap))
        .map(|r| String::from_utf8(r.bytes.to_vec()).unwrap())
}

fn save(
    k: &Kernel,
    body: Vec<u8>,
    if_version: Option<&str>,
    cap: &Capability,
) -> ikigai_core::Result<String> {
    let mut req =
        Request::new(Verb::Sink, Iri::parse(WS).unwrap()).with_arg("as", ArgRef::Inline(body));
    if let Some(n) = if_version {
        req = req.with_arg("if-version", ArgRef::Inline(n.as_bytes().to_vec()));
    }
    block_on(k.issue(req, cap)).map(|r| String::from_utf8(r.bytes.to_vec()).unwrap())
}

#[test]
fn every_save_is_a_new_version_and_every_version_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let k = kernel(Versions::at(dir.path()));
    assert!(save(&k, atom("One"), None, &alice())
        .unwrap()
        .contains("\"version\":1"));
    assert!(save(&k, atom("Two"), Some("1"), &alice())
        .unwrap()
        .contains("\"version\":2"));
    assert!(get(&k, WS, &alice()).unwrap().contains("\"Two\""));
    assert!(get(&k, &format!("{WS}:version:1"), &alice())
        .unwrap()
        .contains("\"One\""));
    assert!(get(&k, &format!("{WS}:version:2"), &alice())
        .unwrap()
        .contains("\"Two\""));
    assert!(get(&k, &format!("{WS}:version:3"), &alice()).is_err());
    let list = get(&k, &format!("{WS}:versions"), &alice()).unwrap();
    assert!(
        list.contains(":version:1") && list.contains(":version:2"),
        "{list}"
    );

    // Kept on disk: a fresh store over the same directory answers both.
    let again = kernel(Versions::at(dir.path()));
    assert!(get(&again, &format!("{WS}:version:1"), &alice())
        .unwrap()
        .contains("\"One\""));
    assert!(get(&again, WS, &alice()).unwrap().contains("\"Two\""));
}

#[test]
fn as_of_answers_the_version_in_force_then() {
    let versions = Versions::in_memory();
    let at = |s: &str| {
        chrono::DateTime::parse_from_rfc3339(s)
            .unwrap()
            .with_timezone(&chrono::Utc)
    };
    versions
        .save(WS, &atom("One"), at("2026-11-01T10:00:00Z"), None)
        .unwrap();
    versions
        .save(WS, &atom("Two"), at("2026-11-02T10:00:00Z"), None)
        .unwrap();
    let k = kernel(versions);
    assert!(
        get(&k, &format!("{WS}:as-of:2026-11-01T12:00:00Z"), &alice())
            .unwrap()
            .contains("\"One\"")
    );
    assert!(
        get(&k, &format!("{WS}:as-of:2026-11-02T10:00:00Z"), &alice())
            .unwrap()
            .contains("\"Two\"")
    );
    assert!(get(
        &k,
        &format!("{WS}:as-of:2026-11-02T12:00:00+02:00"),
        &alice()
    )
    .unwrap()
    .contains("\"Two\""));
    assert!(get(&k, &format!("{WS}:as-of:2026-10-01T00:00:00Z"), &alice()).is_err());
}

#[test]
fn a_stale_if_version_and_an_invalid_atom_save_nothing() {
    let k = kernel(Versions::in_memory());
    save(&k, atom("One"), None, &alice()).unwrap();
    let stale = save(&k, atom("Two"), Some("0"), &alice()).unwrap_err();
    assert!(
        matches!(stale, ikigai_core::Error::Conflict(_)),
        "{stale:?}"
    );
    let invalid = save(&k, br#"{"label":"x","extra":1}"#.to_vec(), None, &alice()).unwrap_err();
    assert!(
        matches!(invalid, ikigai_core::Error::InvalidArgument { .. }),
        "{invalid:?}"
    );
    let list = get(&k, &format!("{WS}:versions"), &alice()).unwrap();
    assert!(!list.contains(":version:2"), "{list}");
}

#[test]
fn reads_and_saves_need_the_partitions_grants() {
    let k = kernel(Versions::in_memory());
    save(&k, atom("One"), None, &alice()).unwrap();
    let nobody = Capability::scoped(Vec::<String>::new());
    assert!(get(&k, WS, &nobody).is_err());
    assert!(save(&k, atom("Two"), None, &nobody).is_err());

    // A share is a read grant on one workspace: it reads, and cannot save.
    let bob = Capability::scoped(["urn:cap:ui:workspace:read:person:urn:person:alice:name:item"]);
    assert!(get(&k, WS, &bob).unwrap().contains("\"One\""));
    assert!(save(&k, atom("Bob's"), None, &bob).is_err());

    // Another person's write grant writes their own partition only.
    let carol = Capability::scoped(["urn:cap:ui:workspace:write:person:urn:person:carol"]);
    assert!(get(&k, WS, &carol).is_err());
    assert!(save(&k, atom("Carol's"), None, &carol).is_err());

    // A version is never rewritten.
    let req = Request::new(Verb::Sink, Iri::parse(format!("{WS}:version:1")).unwrap())
        .with_arg("as", ArgRef::Inline(atom("Over")));
    assert!(block_on(k.issue(req, &alice())).is_err());
    assert!(get(&k, &format!("{WS}:version:1"), &alice())
        .unwrap()
        .contains("\"One\""));
}
