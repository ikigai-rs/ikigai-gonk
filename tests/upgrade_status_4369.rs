//! Ledger #4369: at startup gonk says what an upgraded install still needs to match a fresh
//! one, one line per plan that found something with the exact command that fixes it, and
//! `urn:iki:gonk:upgrade:status` says the same. A fresh install prints nothing.
//!
//! A REAL gonk (the binary, in a child process) over a scratch home: started on current state,
//! then given state in the old shapes (a grant as ikigai-ledger 0.22 minted it, a finding filed
//! about an old-form file IRI) and restarted.

mod scratch_gonk;

use ikigai_core::{ArgRef, Iri, Request, Verb};
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::upgrade;
use ikigai_resolve::Resolver;
use scratch_gonk::Gonk;
use serde_json::Value;

fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).unwrap()),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

fn issue(gonk: &Gonk, verb: Verb, iri: &str, args: &[(&str, &str)]) -> Vec<u8> {
    let client = ikigai_ipc::connect(&gonk.socket).expect("the owner socket");
    let (answer, _) = client
        .issue(request(verb, iri, args))
        .unwrap_or_else(|e| panic!("{iri}: {e}\n{}", gonk.log()));
    answer.bytes.to_vec()
}

fn status(gonk: &Gonk) -> Value {
    serde_json::from_slice(&issue(
        gonk,
        Verb::Source,
        upgrade::STATUS,
        &[("as", "application/json")],
    ))
    .expect("the status document")
}

fn upgrade_lines(gonk: &Gonk) -> Vec<String> {
    gonk.log()
        .lines()
        .filter(|l| l.starts_with("ikigai-gonk: upgrade:"))
        .map(str::to_string)
        .collect()
}

#[test]
fn an_old_install_is_told_what_it_needs_and_a_fresh_one_nothing() {
    let mut gonk = Gonk::start("");

    // ── Current state: nothing printed, and the status says so.
    assert!(upgrade_lines(&gonk).is_empty(), "{}", gonk.log());
    let fresh = status(&gonk);
    assert_eq!(fresh["grants"]["grants"], serde_json::json!([]), "{fresh}");
    assert_eq!(fresh["file_iris"], serde_json::json!([]), "{fresh}");
    let text = String::from_utf8(issue(&gonk, Verb::Source, upgrade::STATUS, &[])).unwrap();
    assert!(text.contains("nothing to do"), "{text}");

    // ── The old shapes: a finding about browse's own file IRI (before #3657) ...
    issue(
        &gonk,
        Verb::Sink,
        "urn:iki:ledger:default:append",
        &[
            ("content", "an old finding"),
            (
                "about",
                "urn:repo:demo:file:src/lib.rs urn:iki:finding:0123456789abcdef",
            ),
        ],
    );
    // ... and a worker grant as ikigai-ledger 0.22 minted it: no session graph.
    let old_worker: Vec<String> = grants_for("default", Authority::Worker)
        .unwrap()
        .into_iter()
        .filter(|t| !t.ends_with(":session"))
        .collect();
    let file = gonk.layout.grants_json();
    let mut doc: serde_json::Map<String, Value> =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    doc.insert("old-worker".into(), serde_json::json!(old_worker));
    std::fs::write(&file, Value::Object(doc).to_string()).unwrap();

    gonk.child.kill().unwrap();
    gonk.child.wait().unwrap();
    gonk.restart();

    // ── One line per plan, each naming the exact command.
    let lines = upgrade_lines(&gonk);
    assert_eq!(lines.len(), 2, "{}", gonk.log());
    assert!(
        lines[0].contains("1 grant(s) lack 2 token(s)")
            && lines[0].contains("(old-worker)")
            && lines[0].contains("client refresh --config-home")
            && lines[0].contains("--write`"),
        "{}",
        lines[0]
    );
    assert!(
        lines[1].contains("ledger `default` has 1 finding about(s)")
            && lines[1].contains("canonical-file-iris --ledger default --socket")
            && lines[1].contains("--apply`"),
        "{}",
        lines[1]
    );

    // ── The status says the same, and nothing was applied.
    let old = status(&gonk);
    assert_eq!(old["grants"]["grants"][0]["grant"], "old-worker", "{old}");
    assert_eq!(old["file_iris"][0]["ledger"], "default", "{old}");
    assert_eq!(old["file_iris"][0]["old_form"], 1, "{old}");
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(stored["old-worker"], serde_json::json!(old_worker));

    // ── Run the commands it names; the status reads empty again, with no restart.
    let config_home = gonk.layout.grants_json();
    let config_home = config_home.parent().unwrap().parent().unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_ikigai-gonk"))
        .args(["client", "refresh", "--config-home"])
        .arg(config_home)
        .arg("--write")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_ikigai-gonk"))
        .args([
            "ledger",
            "canonical-file-iris",
            "--ledger",
            "default",
            "--socket",
        ])
        .arg(&gonk.socket)
        .arg("--apply")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let after = status(&gonk);
    assert_eq!(after["grants"]["grants"], serde_json::json!([]), "{after}");
    assert_eq!(after["file_iris"], serde_json::json!([]), "{after}");
}

#[test]
fn timing_resource_answers_on_a_fresh_install() {
    let gonk = Gonk::start("");
    let answer = issue(&gonk, Verb::Source, "urn:iki:gonk:upgrade:timing", &[]);
    assert!(String::from_utf8(answer).unwrap().contains("version"));
}

#[test]
fn timing_faces_use_catalog_templates_and_never_disclose_fixture_values() {
    let browse = tempfile::tempdir().unwrap();
    let gonk = Gonk::start(&format!(
        "gonk.browse.root = \"private-root-5470={}\"\n",
        browse.path().display()
    ));
    let stamp = chrono::Utc::now().to_rfc3339();
    let mut log = format!("{stamp} urn:iki:gonk:upgrade:BuildStart urn:iki:gonk:upgrade seq=1 version=0.0.0 commit=oldbuild\n");
    let read = |name: &str, duration: u64| {
        format!("{stamp} log:Access {name} seq=2 door=socket verb=source outcome=ok bytes=1 dur={duration} wait=0 client=private-client-5470 principal=private-principal-5470 address=private-address-5470 q=private-argument-5470\n")
    };
    for _ in 0..35 {
        log.push_str(&read(
            "urn:iki:gonk:dispatch:private-ledger-5470:item:123",
            20,
        ));
        log.push_str(&read("urn:iki:gonk:page:item:private-ledger-5470:123", 20));
        log.push_str(&read("urn:iki:gonk:github:private-root-5470:tree:src", 20));
    }
    log.push_str(&format!(
        "{stamp} urn:iki:gonk:upgrade:BuildStart urn:iki:gonk:upgrade seq=3 version={} commit={}\n",
        env!("CARGO_PKG_VERSION"),
        env!("GONK_BUILD_COMMIT")
    ));
    for _ in 0..35 {
        log.push_str(&read(
            "urn:iki:gonk:dispatch:private-ledger-5470:item:456",
            200,
        ));
        log.push_str(&read("urn:iki:gonk:page:item:private-ledger-5470:456", 200));
        log.push_str(&read("urn:iki:gonk:github:private-root-5470:tree:src", 200));
    }
    log.push_str(&read("urn:repo:private-root-5470:tree", 900));
    log.push_str(&read("urn:script:private-script-5470", 900));
    std::fs::write(
        gonk.layout.log_dir().join("gonk-9999-12-31T23-59-59Z.log"),
        log,
    )
    .unwrap();
    for args in [&[][..], &[("as", "application/json")][..]] {
        let face = String::from_utf8(issue(
            &gonk,
            Verb::Source,
            "urn:iki:gonk:upgrade:timing",
            args,
        ))
        .unwrap();
        assert!(
            face.contains("urn:iki:gonk:dispatch:{ledger}:item:{id}"),
            "{face}"
        );
        assert!(
            face.contains("urn:iki:gonk:page:item:{ledger}:{id}"),
            "{face}"
        );
        for secret in [
            "private-ledger-5470",
            "private-root-5470",
            "private-script-5470",
            "private-client-5470",
            "private-principal-5470",
            "private-address-5470",
            "private-argument-5470",
        ] {
            assert!(!face.contains(secret), "{secret} appeared in {face}");
        }
    }
    assert!(gonk.log().contains("ikigai-gonk: upgrade timing: ask `Source urn:iki:gonk:upgrade:timing` to compare logged reads after an upgrade."));
}
