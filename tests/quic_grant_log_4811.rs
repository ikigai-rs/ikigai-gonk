//! The QUIC minter reports a client's grant only when it changes.
use ikigai_gonk::{
    grants::{grants_for, Authority},
    quic,
};
use ikigai_quic::PeerIdentity;
use std::process::Command;

#[test]
#[ignore]
fn grant_log_child() {
    let home = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(home.path());
    std::fs::create_dir_all(home.path().join("gonk")).unwrap();
    let fp = "a".repeat(64);
    quic::enrol(
        &layout,
        "reader",
        &fp,
        &grants_for("default", Authority::Read).unwrap(),
        false,
    )
    .unwrap();
    let mint = quic::minter(layout.clone());
    let peer = PeerIdentity {
        fingerprint: fp,
        segment_id: "test".into(),
        source_address: None,
    };
    assert!(mint(&peer).is_some());
    assert!(mint(&peer).is_some());
    let other = PeerIdentity {
        fingerprint: "b".repeat(64),
        segment_id: "other".into(),
        source_address: None,
    };
    assert!(mint(&other).is_none());
    quic::enrol(
        &layout,
        "reader",
        &other.fingerprint,
        &grants_for("default", Authority::Read).unwrap(),
        false,
    )
    .unwrap();
    assert!(mint(&other).is_some());
    quic::enrol(
        &layout,
        "writer",
        &peer.fingerprint,
        &grants_for("default", Authority::Write).unwrap(),
        true,
    )
    .unwrap();
    assert!(mint(&peer).is_some());
    assert!(mint(&peer).is_some());
    quic::enrol(
        &layout,
        "reader",
        &peer.fingerprint,
        &grants_for("default", Authority::Read).unwrap(),
        true,
    )
    .unwrap();
    assert!(mint(&peer).is_some());
    quic::unenrol(&layout, &peer.fingerprint).unwrap();
    assert!(mint(&peer).is_none());
    quic::enrol(
        &layout,
        "reader",
        &peer.fingerprint,
        &grants_for("default", Authority::Read).unwrap(),
        false,
    )
    .unwrap();
    assert!(mint(&peer).is_some());
}

#[test]
fn repeated_connections_report_the_grant_once() {
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["grant_log_child", "--exact", "--ignored", "--nocapture"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8(out.stderr).unwrap();
    let lines: Vec<_> = stderr
        .lines()
        .filter(|line| line.contains("quic client "))
        .collect();
    assert_eq!(lines.len(), 5, "{stderr}");
    assert!(lines[0].contains("grant \"reader\""));
    assert!(lines[1].contains(&"b".repeat(64)));
    assert!(lines[2].contains("grant \"writer\""));
    assert!(lines[3].contains("grant \"reader\""));
    assert!(lines[4].contains("grant \"reader\""));
    assert_eq!(
        stderr
            .matches("REFUSED a trusted client certificate")
            .count(),
        2
    );
    assert_eq!(
        stderr
            .matches("enroll it with `ikigai-gonk client add")
            .count(),
        2
    );
}
