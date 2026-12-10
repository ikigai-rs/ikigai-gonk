//! Ledger #3960 (workspace proposal 17): a store for workspace atoms that keeps every version,
//! answers one by number and as of an instant, matches ikigai-ui's store contract and keeps the
//! read and write grants.

use std::sync::Arc;

use futures::executor::block_on;
use ikigai_core::{
    ArgRef, Capability, EndpointSpace, Error, Expiry, Iri, Kernel, Representation, Request, Verb,
};
use ikigai_gonk::grants::workspace_grants;
use ikigai_gonk::workspace_store::{bind, Versions};

const ALICE: &str = "urn:person:alice";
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

fn cap(person: &str) -> Capability {
    Capability::scoped(workspace_grants(person))
}

fn alice() -> Capability {
    cap(ALICE)
}

fn source(k: &Kernel, iri: &str, cap: &Capability) -> ikigai_core::Result<Representation> {
    block_on(k.issue(Request::new(Verb::Source, Iri::parse(iri).unwrap()), cap))
}

fn get(k: &Kernel, iri: &str, cap: &Capability) -> ikigai_core::Result<String> {
    source(k, iri, cap).map(|r| String::from_utf8(r.bytes.to_vec()).unwrap())
}

fn save_to(
    k: &Kernel,
    iri: &str,
    body: Vec<u8>,
    if_version: Option<&str>,
    cap: &Capability,
) -> ikigai_core::Result<String> {
    let mut req = Request::new(Verb::Sink, Iri::parse(iri).unwrap())
        .with_arg("content", ArgRef::Inline(body));
    if let Some(n) = if_version {
        req = req.with_arg("if-version", ArgRef::Inline(n.as_bytes().to_vec()));
    }
    block_on(k.issue(req, cap)).map(|r| String::from_utf8(r.bytes.to_vec()).unwrap())
}

fn save(
    k: &Kernel,
    body: Vec<u8>,
    if_version: Option<&str>,
    cap: &Capability,
) -> ikigai_core::Result<String> {
    save_to(k, WS, body, if_version, cap)
}

/// Every file and directory under `dir`, with its mode.
#[cfg(unix)]
fn modes(dir: &std::path::Path, out: &mut Vec<(std::path::PathBuf, u32)>) {
    use std::os::unix::fs::PermissionsExt;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        out.push((path.clone(), mode));
        if path.is_dir() {
            modes(&path, out);
        }
    }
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
fn the_answers_match_ikigai_uis_store_contract() {
    let dir = tempfile::tempdir().unwrap();
    let k = kernel(Versions::at(dir.path()));
    save(&k, atom("One"), None, &alice()).unwrap();
    save(&k, atom("Two"), Some("1"), &alice()).unwrap();

    let latest = source(&k, WS, &alice()).unwrap();
    assert_eq!(latest.repr_type.to_string(), "application/json;version=2");
    assert_eq!(
        latest.expiry,
        Expiry::Always,
        "the bare name is never cached"
    );

    let one = source(&k, &format!("{WS}:version:1"), &alice()).unwrap();
    assert_eq!(one.repr_type.to_string(), "application/json;version=1");
    assert_eq!(one.expiry, Expiry::Never, "a saved version is cacheable");

    let then = source(&k, &format!("{WS}:as-of:2999-01-01T00:00:00Z"), &alice()).unwrap();
    assert_eq!(then.repr_type.to_string(), "application/json;version=2");
    assert_eq!(then.expiry, Expiry::Always, "as-of is never cached");
}

#[test]
fn the_saved_record_says_its_schema_and_the_files_are_private() {
    let dir = tempfile::tempdir().unwrap();
    let k = kernel(Versions::at(dir.path()));
    save(&k, atom("One"), None, &alice()).unwrap();
    let mut found = Vec::new();
    #[cfg(unix)]
    modes(dir.path(), &mut found);
    #[cfg(unix)]
    {
        let files: Vec<_> = found.iter().filter(|(p, _)| p.is_file()).collect();
        assert_eq!(files.len(), 1, "one version, no temporary left: {found:?}");
        assert_eq!(files[0].0.file_name().unwrap(), "1.json");
        assert_eq!(files[0].1, 0o600, "{found:?}");
        let record: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&files[0].0).unwrap()).unwrap();
        assert_eq!(record["schema"], 1, "{record}");
        for (path, mode) in found.iter().filter(|(p, _)| p.is_dir()) {
            assert_eq!(*mode, 0o700, "{}", path.display());
            assert_eq!(path.file_name().unwrap().len(), 64, "{}", path.display());
        }
    }
}

#[test]
fn a_long_iri_is_still_one_short_directory_name() {
    let dir = tempfile::tempdir().unwrap();
    let k = kernel(Versions::at(dir.path()));
    let person = format!("urn:person:{}", "p".repeat(300));
    let long = format!(
        "urn:iki:ui:workspace:person:{person}:name:{}",
        "n".repeat(32)
    );
    // Its hex alone (the old directory name) would be more than 255 bytes, too long for one.
    assert!(long.len() * 2 > 255, "{}", long.len());
    save_to(&k, &long, atom("Long"), None, &cap(&person)).unwrap();
    assert!(get(&k, &long, &cap(&person)).unwrap().contains("\"Long\""));
}

#[test]
fn a_version_another_save_already_wrote_is_a_conflict_and_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let k = kernel(Versions::at(dir.path()));
    save(&k, atom("One"), None, &alice()).unwrap();
    // Another process lands version 2 between this one's read of the latest and its link: the
    // directory holds `2.json` that this store's lock never saw.
    let mut found = Vec::new();
    #[cfg(unix)]
    modes(dir.path(), &mut found);
    let one = found
        .iter()
        .find(|(p, _)| p.file_name().is_some_and(|n| n == "1.json"))
        .expect("version 1 on disk")
        .0
        .clone();
    let theirs = one.with_file_name("2.json");
    let mut record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&one).unwrap()).unwrap();
    record["n"] = 2.into();
    record["atom"] = String::from_utf8(atom("Theirs")).unwrap().into();
    std::fs::write(&theirs, serde_json::to_vec(&record).unwrap()).unwrap();

    // A store that still believes version 1 is the latest: write version 2 directly.
    let stale = Versions::at(dir.path());
    std::fs::rename(&theirs, theirs.with_file_name("hold")).unwrap();
    let n = stale.latest_number(WS).unwrap();
    assert_eq!(n, 1);
    std::fs::rename(theirs.with_file_name("hold"), &theirs).unwrap();
    // Its save asks for version 1 as the latest, and the name `2.json` is taken.
    let err = stale
        .save(WS, &atom("Mine"), chrono::Utc::now(), Some(1))
        .unwrap_err();
    assert!(matches!(err, Error::Conflict(_)), "{err:?}");
    assert!(get(&k, &format!("{WS}:version:2"), &alice())
        .unwrap()
        .contains("\"Theirs\""));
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
    assert!(get(&k, &format!("{WS}:as-of:2026-10-01T00:00:00Z"), &alice()).is_err());
}

#[test]
fn a_stale_if_version_an_invalid_atom_and_a_full_partition_save_nothing() {
    let k = kernel(Versions::in_memory().with_cap(2));
    save(&k, atom("One"), None, &alice()).unwrap();
    let stale = save(&k, atom("Two"), Some("0"), &alice()).unwrap_err();
    assert!(matches!(stale, Error::Conflict(_)), "{stale:?}");
    assert!(stale.to_string().contains("was not saved"), "{stale}");
    let invalid = save(&k, br#"{"label":"x","extra":1}"#.to_vec(), None, &alice()).unwrap_err();
    assert!(
        matches!(invalid, Error::InvalidArgument { .. }),
        "{invalid:?}"
    );
    // The cap counts the person's whole partition, across workspaces.
    let other = "urn:iki:ui:workspace:person:urn:person:alice:name:other";
    save_to(&k, other, atom("Other"), None, &alice()).unwrap();
    let full = save(&k, atom("Three"), None, &alice()).unwrap_err();
    assert!(matches!(full, Error::Refused(_)), "{full:?}");
    assert!(full.to_string().contains("nothing was saved"), "{full}");
    let list = get(&k, &format!("{WS}:versions"), &alice()).unwrap();
    assert!(!list.contains(":version:2"), "{list}");
}

#[test]
fn person_a_cannot_read_or_write_person_bs_partition() {
    let k = kernel(Versions::in_memory());
    save(&k, atom("Alice's"), None, &alice()).unwrap();
    let bob = cap("urn:person:bob");
    let bobs = "urn:iki:ui:workspace:person:urn:person:bob:name:item";
    save_to(&k, bobs, atom("Bob's"), None, &bob).unwrap();

    // Bob holds the declared floor (read:*, write:*), and the runtime check still refuses him
    // Alice's partition, and her his.
    let read = get(&k, WS, &bob).unwrap_err();
    assert!(matches!(read, Error::Denied(_)), "{read:?}");
    let write = save(&k, atom("Bob over Alice"), None, &bob).unwrap_err();
    assert!(matches!(write, Error::Denied(_)), "{write:?}");
    assert!(get(&k, bobs, &alice()).is_err());
    assert!(save_to(&k, bobs, atom("Alice over Bob"), None, &alice()).is_err());
    assert!(get(&k, WS, &alice()).unwrap().contains("\"Alice's\""));
    assert!(get(&k, bobs, &bob).unwrap().contains("\"Bob's\""));
}

#[test]
fn reads_and_saves_need_the_partitions_grants() {
    let k = kernel(Versions::in_memory());
    save(&k, atom("One"), None, &alice()).unwrap();
    let nobody = Capability::scoped(Vec::<String>::new());
    assert!(get(&k, WS, &nobody).is_err());
    assert!(save(&k, atom("Two"), None, &nobody).is_err());

    // A share is a read grant on one workspace: it reads, and cannot save.
    let shared =
        Capability::scoped(["urn:cap:ui:workspace:read:person:urn:person:alice:name:item"]);
    assert!(get(&k, WS, &shared).unwrap().contains("\"One\""));
    assert!(save(&k, atom("Shared"), None, &shared).is_err());

    // A version is never rewritten.
    let req = Request::new(Verb::Sink, Iri::parse(format!("{WS}:version:1")).unwrap())
        .with_arg("content", ArgRef::Inline(atom("Over")));
    assert!(block_on(k.issue(req, &alice())).is_err());
    assert!(get(&k, &format!("{WS}:version:1"), &alice())
        .unwrap()
        .contains("\"One\""));
}

/// ★ The cap on disk: one person's partition counts the version files of all of their
/// workspaces' directories, and nothing else (not another person's, not a stray file or a
/// temporary), and a save past it is refused and writes nothing.
#[test]
fn the_cap_counts_one_persons_versions_on_disk_across_their_workspaces() {
    let dir = tempfile::tempdir().unwrap();
    // A root two directories down that does not exist yet: the first save creates it.
    let root = dir.path().join("data").join("workspaces");
    let k = kernel(Versions::at(&root).with_cap(3));
    let other = "urn:iki:ui:workspace:person:urn:person:alice:name:other";
    save(&k, atom("One"), None, &alice()).unwrap();
    save_to(&k, other, atom("Other"), None, &alice()).unwrap();
    // Bob's versions are his own partition's, and never count against Alice's.
    let bob = cap("urn:person:bob");
    let bobs = "urn:iki:ui:workspace:person:urn:person:bob:name:item";
    for label in ["B1", "B2", "B3"] {
        save_to(&k, bobs, atom(label), None, &bob).unwrap();
    }
    // A stray file beside Alice's workspaces, and a temporary and a non-version file in one,
    // are not versions.
    let mut found = Vec::new();
    #[cfg(unix)]
    modes(&root, &mut found);
    let one = found
        .iter()
        .find(|(p, _)| {
            p.file_name().is_some_and(|n| n == "1.json")
                && String::from_utf8(std::fs::read(p).unwrap())
                    .unwrap()
                    .contains("One")
        })
        .expect("Alice's version 1 on disk")
        .0
        .clone();
    let workspace_dir = one.parent().unwrap();
    std::fs::write(workspace_dir.join(".3.123.456.tmp"), b"half").unwrap();
    std::fs::write(workspace_dir.join("notes.txt"), b"x").unwrap();
    std::fs::write(workspace_dir.parent().unwrap().join("7.json"), b"{}").unwrap();

    save(&k, atom("Two"), Some("1"), &alice()).expect("Alice's third version is in the cap");
    let full = save(&k, atom("Three"), Some("2"), &alice()).unwrap_err();
    assert!(matches!(full, Error::Refused(_)), "{full:?}");
    assert!(full.to_string().contains("nothing was saved"), "{full}");
    let full = save_to(&k, other, atom("Other two"), Some("1"), &alice()).unwrap_err();
    assert!(matches!(full, Error::Refused(_)), "{full:?}");
    assert!(get(&k, &format!("{WS}:version:3"), &alice()).is_err());
    assert!(get(&k, &format!("{other}:version:2"), &alice()).is_err());

    // A store opened afresh on the same root counts the same files.
    let reopened = kernel(Versions::at(&root).with_cap(3));
    let full = save(&reopened, atom("Three"), Some("2"), &alice()).unwrap_err();
    assert!(matches!(full, Error::Refused(_)), "{full:?}");
    assert!(save(&reopened, atom("Three"), Some("2"), &alice()).is_err());
    // With room to spare, the same save lands.
    let roomy = kernel(Versions::at(&root).with_cap(4));
    save(&roomy, atom("Three"), Some("2"), &alice()).expect("under a cap of 4");
}

// ---- The screen's write Sinks (ledger #4577, workspace.md section 5A) ----

fn sink(
    k: &Kernel,
    iri: &str,
    args: &[(&str, &str)],
    cap: &Capability,
) -> ikigai_core::Result<String> {
    let req = args.iter().fold(
        Request::new(Verb::Sink, Iri::parse(iri).unwrap()),
        |r, (n, v)| r.with_arg(*n, ArgRef::Inline(v.as_bytes().to_vec())),
    );
    block_on(k.issue(req, cap)).map(|r| String::from_utf8(r.bytes.to_vec()).unwrap())
}

#[test]
fn edit_saves_the_next_version_and_refuses_a_stale_or_missing_if_version() {
    let k = kernel(Versions::in_memory());
    save(&k, atom("One"), None, &alice()).unwrap();
    let edit = format!("{WS}:edit");
    let said = sink(
        &k,
        &edit,
        &[
            ("op", "collapse"),
            ("pane", "dashboard"),
            ("if-version", "1"),
        ],
        &alice(),
    )
    .expect("an edit against the latest version");
    assert!(said.contains("data-ui-said"), "{said}");
    assert!(get(&k, &format!("{WS}:version:2"), &alice())
        .unwrap()
        .contains("\"collapsed\""));
    assert!(!get(&k, &format!("{WS}:version:1"), &alice())
        .unwrap()
        .contains("\"collapsed\""));
    // Stale: made against 1, the latest is 2.
    let stale = sink(
        &k,
        &edit,
        &[("op", "expand"), ("pane", "dashboard"), ("if-version", "1")],
        &alice(),
    )
    .unwrap_err();
    assert!(matches!(stale, Error::Conflict(_)), "{stale:?}");
    assert!(
        stale.to_string().contains("changed in another window"),
        "{stale}"
    );
    // No if-version at all.
    let missing = sink(
        &k,
        &edit,
        &[("op", "expand"), ("pane", "dashboard")],
        &alice(),
    )
    .unwrap_err();
    assert!(
        matches!(missing, Error::InvalidArgument { .. }),
        "{missing:?}"
    );
    assert!(get(&k, &format!("{WS}:version:3"), &alice()).is_err());
}

#[test]
fn revert_writes_the_earlier_content_as_the_next_version() {
    let k = kernel(Versions::in_memory());
    save(&k, atom("One"), None, &alice()).unwrap();
    save(&k, atom("Two"), Some("1"), &alice()).unwrap();
    let revert = format!("{WS}:revert");
    let said = sink(
        &k,
        &revert,
        &[("to-version", "1"), ("if-version", "2")],
        &alice(),
    )
    .unwrap();
    assert!(
        said.contains("Reverted to version 1, saved as version 3."),
        "{said}"
    );
    assert!(get(&k, WS, &alice()).unwrap().contains("\"One\""));
    assert!(get(&k, &format!("{WS}:version:2"), &alice())
        .unwrap()
        .contains("\"Two\""));
    for (args, what) in [
        (vec![("to-version", "9")], "a version that does not exist"),
        (vec![("to-version", "0")], "version 0"),
        (vec![], "no to-version"),
        (
            vec![("to-version", "1"), ("if-version", "1")],
            "a stale if-version",
        ),
    ] {
        assert!(sink(&k, &revert, &args, &alice()).is_err(), "{what}");
    }
    assert!(get(&k, &format!("{WS}:version:4"), &alice()).is_err());
}

#[test]
fn copy_saves_version_one_in_the_callers_own_partition_and_never_the_owners() {
    let k = kernel(Versions::in_memory());
    save(&k, atom("One"), None, &alice()).unwrap();
    let bob = cap("urn:person:bob");
    // Bob holds no read of Alice's workspace: refused.
    let denied = sink(&k, &format!("{WS}:copy"), &[], &bob).unwrap_err();
    assert!(matches!(denied, Error::Denied(_)), "{denied:?}");
    // Alice copies her own.
    let said = sink(&k, &format!("{WS}:copy"), &[("label", "My Copy")], &alice()).unwrap();
    assert!(
        said.contains("urn:iki:ui:workspace:person:urn:person:alice:name:my-copy"),
        "{said}"
    );
    let copy = "urn:iki:ui:workspace:person:urn:person:alice:name:my-copy";
    assert!(get(&k, copy, &alice()).unwrap().contains("\"My Copy\""));
    // A name already taken gets -2.
    sink(&k, &format!("{WS}:copy"), &[("label", "My Copy")], &alice()).unwrap();
    assert!(get(&k, &format!("{copy}-2"), &alice()).is_ok());
    // A holder of a shared read copies into their OWN partition.
    let shared = Capability::scoped([
        format!("{}{}:name:item", ikigai_gonk::workspace_store::READ, ALICE),
        format!("{}urn:person:bob", ikigai_gonk::workspace_store::WRITE),
    ]);
    let said = sink(&k, &format!("{WS}:copy"), &[], &shared).unwrap();
    assert!(
        said.contains("person:urn:person:bob:name:one-copy"),
        "{said}"
    );
    assert!(get(&k, WS, &alice()).unwrap().contains("\"One\""));
    assert!(get(&k, &format!("{WS}:version:2"), &alice()).is_err());
}

#[test]
fn the_sinks_need_the_partitions_write() {
    let k = kernel(Versions::in_memory());
    save(&k, atom("One"), None, &alice()).unwrap();
    let bob = cap("urn:person:bob");
    for (suffix, args) in [
        (
            "edit",
            vec![
                ("op", "collapse"),
                ("pane", "dashboard"),
                ("if-version", "1"),
            ],
        ),
        ("revert", vec![("to-version", "1")]),
    ] {
        let e = sink(&k, &format!("{WS}:{suffix}"), &args, &bob).unwrap_err();
        assert!(matches!(e, Error::Denied(_)), "{suffix}: {e:?}");
    }
    // A workspace called `edit` is a workspace, not the Sink.
    let called_edit = "urn:iki:ui:workspace:person:urn:person:alice:name:edit";
    save_to(&k, called_edit, atom("E"), None, &alice()).unwrap();
    assert!(get(&k, called_edit, &alice()).unwrap().contains("\"E\""));
}

/// `copy_name` asks whether a name is taken; when that read fails, the copy answers the read's
/// error and saves nothing, never taking the name for "taken" (which would pick the next one).
#[cfg(unix)]
#[test]
fn a_copy_whose_name_check_cannot_be_read_answers_that_error_and_saves_nothing() {
    use sha2::{Digest, Sha256};
    let hex = |iri: &str| -> String {
        Sha256::digest(iri.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("workspaces");
    let k = kernel(Versions::at(&root));
    save(&k, atom("One"), None, &alice()).unwrap();
    // Where the copy's name keeps its versions is a FILE, so its versions cannot be listed.
    let copy = "urn:iki:ui:workspace:person:urn:person:alice:name:my-copy";
    std::fs::write(root.join(hex(ALICE)).join(hex(copy)), b"not a directory").unwrap();
    let said = sink(&k, &format!("{WS}:copy"), &[("label", "My Copy")], &alice());
    let err = said.expect_err("the name check failed, so the copy failed");
    // The read's own error: the store unavailable at the copy's directory. (That the copy then
    // tries no save is `workspace_store`'s unit test: a save into the same name fails alike.)
    assert!(
        matches!(&err, Error::Unavailable(said) if said.contains(&hex(copy))),
        "{err}"
    );
    assert!(
        get(&k, &format!("{copy}-2"), &alice()).is_err(),
        "no copy was saved under the next name"
    );
}

/// Ledger #4768: `has_saved` answers whether a person saved any version, on disk and in
/// memory, and only for that person.
#[test]
fn has_saved_answers_for_one_person_alone() {
    let dir = tempfile::tempdir().unwrap();
    for versions in [Versions::at(dir.path().join("w")), Versions::in_memory()] {
        assert!(!versions.has_saved(ALICE).unwrap(), "nothing yet");
        versions
            .save(WS, &atom("Mine"), chrono::Utc::now(), None)
            .unwrap();
        assert!(versions.has_saved(ALICE).unwrap());
        assert!(!versions.has_saved("urn:person:bob").unwrap(), "not bob");
    }
}
