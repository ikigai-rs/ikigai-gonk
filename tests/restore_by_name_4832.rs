//! Ledger #4832: a single-file backup past the 64 MiB wire frame restores BY NAME.
//!
//! The documented piped restore (`source urn:iki:gonk:backup:archive:<name> | sink
//! urn:iki:gonk:restore`) carries the archive as one collected answer, and a collected answer is
//! refused past `ikigai_wire::MAX_FRAME`. So a backup whose gzipped archive is past that could
//! not be restored the documented way. Here, over a real socket door:
//!
//! - a backup whose archive is past `MAX_FRAME` says so in its answer and its status;
//! - it restores by name (`archive=<name>`) into a fresh directory, and the restored dataset
//!   has the source's graph set and per-graph counts;
//! - the piped form of the same archive is refused with the wire's own sentence — so this test
//!   FAILS the day the pipe starts to work, and the README can change;
//! - the by-name restore is held to the narrow published grants, to the archive resource's name
//!   check, and to exactly one of `content` and `archive`;
//! - archives in the older formats (the pre-ledger #1699 sorted dump, a scripts archive) restore by name.
//!
//! It runs in CI on every push. Its cost is one ~90 MB dataset loaded, dumped, gzipped and
//! restored once (see the PR's "Choices for the hub").

mod ready;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Error, Iri, Kernel, Request, Verb};
use ikigai_gonk::backup::{self, Backups};
use ikigai_gonk::system::{self, System};
use ikigai_gonk::{compose_with, doors};
use ikigai_resolve::Resolver;
use ikigai_store::{DurableStore, SharerWrites};

fn hub(dir: &Path, scripts: Option<PathBuf>) -> Arc<Kernel> {
    let (store, handle) =
        DurableStore::in_memory_shared_declaring(SharerWrites::only_the_default_graph())
            .expect("an in-memory store");
    let dataset = backup::Dataset::new(&store, handle);
    Arc::new(compose_with(
        store,
        None,
        Vec::new(),
        Vec::new(),
        Some(Backups {
            settings: Arc::new(backup::Settings {
                dir: dir.to_path_buf(),
                keep: 5,
                every: None,
                store_path: PathBuf::from("/nonexistent/live/store"),
                workspaces: None,
                scripts,
            }),
            jobs: None,
            next: Default::default(),
            dataset,
        }),
        None,
        None,
    ))
}

/// The hub served on a real Unix socket, and a client connected to it.
fn socket(hub: &Arc<Kernel>) -> (ikigai_ipc::IpcResolver, tempfile::TempDir) {
    let dir = tempfile::Builder::new()
        .prefix("i4832")
        .tempdir_in("/tmp")
        .unwrap();
    let path = dir.path().join("g.sock");
    let door = doors::door_kernel(Arc::clone(hub));
    let serve = path.clone();
    std::thread::spawn(move || ikigai_ipc::serve(door, &serve));
    (ready::socket(&path), dir)
}

fn request(verb: Verb, iri: &str, args: &[(&str, &[u8])]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).unwrap()),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.to_vec())),
    )
}

fn text(
    answer: Result<(ikigai_core::Representation, ikigai_resolve::CacheStatus), Error>,
) -> String {
    String::from_utf8(answer.unwrap_or_else(|e| panic!("{e}")).0.bytes).unwrap()
}

/// Random base64 text, so gzip cannot shrink the dump below the frame.
fn noise(state: &mut u64, len: usize) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    (0..len)
        .map(|_| {
            *state ^= *state << 13;
            *state ^= *state >> 7;
            *state ^= *state << 17;
            ALPHABET[(*state % 64) as usize] as char
        })
        .collect()
}

/// About 96 MB of N-Quads in three graphs, the unnamed one included, gzipping to about 72 MB.
fn large_nquads() -> (Vec<u8>, BTreeMap<String, u64>) {
    let mut state = 0x4832_u64;
    let mut out = String::new();
    let mut counts = BTreeMap::new();
    for n in 0..24_000u64 {
        let (graph, key) = match n % 3 {
            0 => (
                " <urn:iki:ledger:graph:default>",
                "urn:iki:ledger:graph:default",
            ),
            1 => (" <urn:iki:ledger:graph:acme>", "urn:iki:ledger:graph:acme"),
            _ => ("", ""),
        };
        *counts.entry(key.to_string()).or_insert(0) += 1;
        out.push_str(&format!(
            "<urn:item:{n}> <urn:ik:body> \"{}\"{graph} .\n",
            noise(&mut state, 4000)
        ));
    }
    (out.into_bytes(), counts)
}

/// The per-graph counts of a store directory, read by opening it, not through the restore.
fn counts_on_disk(dir: &Path) -> BTreeMap<String, u64> {
    let store = DurableStore::open(dir).expect("the restored store opens");
    let kernel = Kernel::new(Arc::new(ikigai_store::space(store)));
    let answer = block_on(Kernel::issue(
        &kernel,
        request(
            Verb::Source,
            "urn:iki:store:select",
            &[
                (
                    "query",
                    b"SELECT ?g (COUNT(*) AS ?n) WHERE { { GRAPH ?g { ?s ?p ?o } } \
                      UNION { ?s ?p ?o } } GROUP BY ?g",
                ),
                ("as", b"application/sparql-results+json"),
            ],
        ),
        &Capability::root(),
    ))
    .expect("the restored store answers");
    let value: serde_json::Value = serde_json::from_slice(&answer.bytes).unwrap();
    value["results"]["bindings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            (
                b.get("g")
                    .and_then(|g| g["value"].as_str())
                    .unwrap_or("")
                    .to_string(),
                b["n"]["value"].as_str().unwrap().parse().unwrap(),
            )
        })
        .collect()
}

/// The archive name a backup's answer starts with.
fn taken(report: &str) -> String {
    report
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("backup "))
        .expect("a backup line")
        .to_string()
}

#[test]
fn a_backup_past_the_frame_restores_by_name_over_the_socket_and_the_pipe_is_refused() {
    let rotation = tempfile::tempdir().unwrap();
    let hub = hub(rotation.path(), None);
    let (client, _socket) = socket(&hub);
    let (nquads, expected) = large_nquads();
    // Loaded in process: the load's own request would not fit a frame either.
    block_on(Kernel::issue(
        &hub,
        request(
            Verb::Sink,
            "urn:iki:store:load",
            &[("content", &nquads), ("format", b"application/n-quads")],
        ),
        &Capability::root(),
    ))
    .expect("the dataset loads");
    drop(nquads);

    let report = text(client.issue(request(Verb::Source, backup::BACKUP, &[])));
    let name = taken(&report);
    let bytes = std::fs::metadata(rotation.path().join(&name))
        .unwrap()
        .len();
    assert!(
        bytes > ikigai_wire::MAX_FRAME as u64,
        "the archive must be past the frame for this test to mean anything: {bytes} bytes"
    );

    // The backup, its status, and the system readout's JSON say it, in one pinned sentence.
    let sentence = format!(
        "{name} is {bytes} bytes, past the 67108864-byte frame a piped restore carries, so the \
         piped restore cannot carry it; restore it by name through your gonk socket: ikigai \
         --connect <your gonk socket> -c 'sink urn:iki:gonk:restore archive={name} into=<dir>'"
    );
    assert_eq!(
        backup::past_the_pipe(&name, bytes).as_deref(),
        Some(sentence.as_str())
    );
    assert!(report.contains(&format!("  ⚠ {sentence}\n")), "{report}");
    let status = text(client.issue(request(Verb::Source, backup::STATUS, &[])));
    assert!(status.contains(&format!("    ⚠ {sentence}\n")), "{status}");
    let json: serde_json::Value = serde_json::from_str(&text(client.issue(request(
        Verb::Source,
        backup::STATUS,
        &[("as", b"application/json")],
    ))))
    .unwrap();
    assert_eq!(json["pipe"], sentence.as_str());

    // The piped form: the source half is refused with the wire's sentence. The day this
    // passes, the pipe carries big archives and the README's restore section can change.
    let archive_iri = format!("urn:iki:gonk:backup:archive:{name}");
    match client.issue(request(Verb::Source, &archive_iri, &[])) {
        Err(Error::OverBudget { detail }) => assert!(
            detail.contains(&format!(
                "past the {}-byte frame a collected answer travels in",
                ikigai_wire::MAX_FRAME
            )),
            "{detail}"
        ),
        other => panic!(
            "the piped restore's source half crossed the socket ({:?}): the pipe now carries \
             an archive past MAX_FRAME, so the README's restore section can change",
            other.map(|(r, _)| r.bytes.len())
        ),
    }

    // By name: the archive never crosses the socket.
    let scratch = tempfile::tempdir().unwrap();
    let into = scratch.path().join("restored");
    let restored = text(client.issue(request(
        Verb::Sink,
        backup::RESTORE,
        &[
            ("archive", name.as_bytes()),
            ("into", into.to_str().unwrap().as_bytes()),
        ],
    )));
    assert!(
        restored.contains("graph set and per-graph counts match the archive exactly"),
        "{restored}"
    );
    assert!(restored.contains("restored 24000 quads"), "{restored}");
    assert_eq!(counts_on_disk(&into), expected);
}

/// A small backup, its archive's name, and the hub it was taken on.
fn small_backup(rotation: &Path) -> (Arc<Kernel>, String) {
    let hub = hub(rotation, None);
    block_on(Kernel::issue(
        &hub,
        request(
            Verb::Sink,
            "urn:iki:store:load",
            &[
                (
                    "content",
                    b"<urn:a> <urn:p> \"one\" <urn:iki:ledger:graph:default> .\n\
                      <urn:b> <urn:p> \"two\" .\n",
                ),
                ("format", b"application/n-quads"),
            ],
        ),
        &Capability::root(),
    ))
    .unwrap();
    let report = block_on(Kernel::issue(
        &hub,
        request(Verb::Source, backup::BACKUP, &[]),
        &Capability::root(),
    ))
    .unwrap();
    let name = taken(&String::from_utf8(report.bytes).unwrap());
    assert_eq!(backup::past_the_pipe(&name, 100), None);
    (hub, name)
}

fn restore_as(
    hub: &Kernel,
    endpoint: &str,
    args: &[(&str, &[u8])],
    capability: &Capability,
) -> Result<String, Error> {
    block_on(Kernel::issue(
        hub,
        request(Verb::Sink, endpoint, args),
        capability,
    ))
    .map(|r| String::from_utf8(r.bytes).unwrap())
}

#[test]
fn a_restore_by_name_needs_the_restore_grant_and_the_backup_read_grant() {
    let rotation = tempfile::tempdir().unwrap();
    let (hub, name) = small_backup(rotation.path());
    let scratch = tempfile::tempdir().unwrap();
    let into = scratch.path().join("restored");
    let args: [(&str, &[u8]); 2] = [
        ("archive", name.as_bytes()),
        ("into", into.to_str().unwrap().as_bytes()),
    ];
    let restore_only = Capability::scoped([backup::CAP_RESTORE]);
    assert!(
        matches!(
            restore_as(&hub, backup::RESTORE, &args, &restore_only),
            Err(Error::Denied(_))
        ),
        "the restore grant alone does not read the backup directory"
    );
    assert!(!into.exists(), "a denied restore writes nothing");
    let both = Capability::scoped([backup::CAP_RESTORE, backup::CAP_BACKUP]);
    let restored = restore_as(&hub, backup::RESTORE, &args, &both).unwrap();
    assert!(restored.contains("restored 2 quads"), "{restored}");
}

#[test]
fn a_restore_takes_exactly_one_of_content_and_archive() {
    let rotation = tempfile::tempdir().unwrap();
    let (hub, name) = small_backup(rotation.path());
    let scratch = tempfile::tempdir().unwrap();
    let into = scratch.path().join("restored");
    let into = into.to_str().unwrap().as_bytes();
    for endpoint in [backup::RESTORE, backup::RESTORE_SCRIPTS] {
        let both = restore_as(
            &hub,
            endpoint,
            &[
                ("content", b"x"),
                ("archive", name.as_bytes()),
                ("into", into),
            ],
            &Capability::root(),
        );
        match both {
            Err(Error::InvalidArgument { name, detail }) => {
                assert_eq!(name, "archive");
                assert_eq!(
                    detail,
                    "a restore takes exactly one of `content` (the archive itself, from the \
                     pipe) and `archive` (the name of an archive in this server's backup \
                     directory), and was given both"
                );
            }
            other => panic!("{other:?}"),
        }
        let neither = restore_as(&hub, endpoint, &[("into", into)], &Capability::root());
        match neither {
            Err(Error::InvalidArgument { name, detail }) => {
                assert_eq!(name, "content");
                assert_eq!(
                    detail,
                    "a restore takes exactly one of `content` (the archive itself, from the \
                     pipe) and `archive` (the name of an archive in this server's backup \
                     directory), and was given neither"
                );
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_name_is_checked_as_the_archive_resource_checks_it() {
    let rotation = tempfile::tempdir().unwrap();
    let (hub, _) = small_backup(rotation.path());
    std::fs::write(rotation.path().join("notes.txt"), b"not an archive").unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let into = scratch.path().join("restored");
    for bad in [
        "../etc/passwd.nq.gz",
        "sub/gonk-store-2026-01-01T000000Z.nq.gz",
        "..",
        "notes.txt",
    ] {
        let answer = restore_as(
            &hub,
            backup::RESTORE,
            &[
                ("archive", bad.as_bytes()),
                ("into", into.to_str().unwrap().as_bytes()),
            ],
            &Capability::root(),
        );
        match answer {
            Err(Error::InvalidArgument { name, detail }) => {
                assert_eq!(name, "name");
                assert_eq!(
                    detail,
                    format!(
                        "`{bad}` is not an archive in this server's backup directory — a bare \
                         file name ending `.nq.gz` or `.json.gz`, as \
                         `urn:iki:gonk:backup:status` lists them"
                    )
                );
            }
            other => panic!("{bad}: {other:?}"),
        }
        assert!(!into.exists());
    }
}

/// The formats older releases wrote: a store archive in the pre-ledger #1699 SORTED order (gzip of
/// N-Quads, as `urn:compress:gzip` wrote it), and a `gonk-scripts/1` scripts archive. Both
/// restore by name. The repository keeps no fixture archive files, so each is built here in
/// the format that release wrote.
#[test]
fn archives_in_older_formats_restore_by_name() {
    let rotation = tempfile::tempdir().unwrap();
    let hub = hub(rotation.path(), None);
    let sorted = b"<urn:a> <urn:p> \"one\" <urn:iki:ledger:graph:acme> .\n\
                   <urn:b> <urn:p> \"two\" <urn:iki:ledger:graph:default> .\n\
                   <urn:c> <urn:p> \"three\" .\n";
    let gz = block_on(Kernel::issue(
        &hub,
        request(Verb::Source, "urn:compress:gzip", &[("content", sorted)]),
        &Capability::root(),
    ))
    .unwrap()
    .bytes;
    let store_name = "gonk-store-2026-09-20T000000Z.nq.gz";
    std::fs::write(rotation.path().join(store_name), &gz).unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let into = scratch.path().join("store");
    let restored = restore_as(
        &hub,
        backup::RESTORE,
        &[
            ("archive", store_name.as_bytes()),
            ("into", into.to_str().unwrap().as_bytes()),
        ],
        &Capability::root(),
    )
    .unwrap();
    assert!(restored.contains("restored 3 quads"), "{restored}");
    assert_eq!(counts_on_disk(&into).len(), 3);

    // A scripts archive, as gonk-scripts/1 wrote it: one script with no versions or runs is
    // still a head the library must read back, so the document holds an empty map.
    let document = br#"{"format":"gonk-scripts/1","files":{}}"#;
    let gz = block_on(Kernel::issue(
        &hub,
        request(Verb::Source, "urn:compress:gzip", &[("content", document)]),
        &Capability::root(),
    ))
    .unwrap()
    .bytes;
    let scripts_name = "gonk-scripts-2026-09-20T000000Z.json.gz";
    std::fs::write(rotation.path().join(scripts_name), &gz).unwrap();
    let into = scratch.path().join("scripts");
    let restored = restore_as(
        &hub,
        backup::RESTORE_SCRIPTS,
        &[
            ("archive", scripts_name.as_bytes()),
            ("into", into.to_str().unwrap().as_bytes()),
        ],
        &Capability::root(),
    )
    .unwrap();
    assert!(restored.starts_with("restored 0 script(s)"), "{restored}");
}

/// The pinned sentence for an archive past the frame, as every face says it.
fn pinned(name: &str, bytes: u64, endpoint: &str) -> String {
    format!(
        "{name} is {bytes} bytes, past the 67108864-byte frame a piped restore carries, so the \
         piped restore cannot carry it; restore it by name through your gonk socket: ikigai \
         --connect <your gonk socket> -c 'sink {endpoint} archive={name} into=<dir>'"
    )
}

/// The contract declares `content` and `archive` optional, in one "exactly one" group, so
/// `urn:kernel:validate` (and through it the manifold and MCP schemas) passes the piped form
/// and the by-name form on both endpoints. Both, or neither, is refused at run time with the
/// sentences `a_restore_takes_exactly_one_of_content_and_archive` pins.
#[test]
fn validation_passes_the_piped_and_the_by_name_restore_on_both_endpoints() {
    let rotation = tempfile::tempdir().unwrap();
    let hub = hub(rotation.path(), None);
    let validate = |endpoint: &str, args: &str| {
        let answer = block_on(Kernel::issue(
            &hub,
            request(
                Verb::Source,
                "urn:kernel:validate",
                &[
                    ("endpoint", endpoint.as_bytes()),
                    ("verb", b"sink"),
                    ("args", args.as_bytes()),
                ],
            ),
            &Capability::root(),
        ))
        .unwrap_or_else(|e| panic!("{endpoint} {args}: {e}"));
        String::from_utf8(answer.bytes).unwrap()
    };
    for (endpoint, archive) in [
        (backup::RESTORE, "gonk-store-2026-09-16T172813Z.nq.gz"),
        (
            backup::RESTORE_SCRIPTS,
            "gonk-scripts-2026-10-10T120000Z.json.gz",
        ),
    ] {
        let piped = validate(endpoint, "content=x&into=/tmp/restored");
        assert!(piped.contains("sh:conforms true"), "{endpoint}: {piped}");
        let by_name = validate(endpoint, &format!("archive={archive}&into=/tmp/restored"));
        assert!(
            by_name.contains("sh:conforms true"),
            "{endpoint}: {by_name}"
        );
        let both = validate(
            endpoint,
            &format!("content=x&archive={archive}&into=/tmp/restored"),
        );
        assert!(both.contains("sh:conforms false"), "{endpoint}: {both}");
        let neither = validate(endpoint, "into=/tmp/restored");
        assert!(
            neither.contains("sh:conforms false"),
            "{endpoint}: {neither}"
        );
    }
}

/// A Sink's engine always sends `content`, empty when nothing is piped, so the cli's
/// `sink urn:iki:gonk:restore archive=<name> into=<dir>` arrives with `content` empty. That is
/// the by-name form, not "both".
#[test]
fn an_empty_content_beside_a_name_is_the_by_name_restore() {
    let rotation = tempfile::tempdir().unwrap();
    let (hub, name) = small_backup(rotation.path());
    let scratch = tempfile::tempdir().unwrap();
    let into = scratch.path().join("restored");
    let restored = restore_as(
        &hub,
        backup::RESTORE,
        &[
            ("content", b""),
            ("archive", name.as_bytes()),
            ("into", into.to_str().unwrap().as_bytes()),
        ],
        &Capability::root(),
    )
    .unwrap();
    assert!(restored.contains("restored 2 quads"), "{restored}");
}

/// A sparse file past the frame, named as the backup names an archive: enough for every face
/// that reads the rotation by name and size, with no 64 MiB written.
fn plant_past_the_frame(rotation: &Path, name: &str) -> u64 {
    let bytes = ikigai_wire::MAX_FRAME as u64 + 1;
    std::fs::File::create(rotation.join(name))
        .unwrap()
        .set_len(bytes)
        .unwrap();
    bytes
}

/// The status's text and JSON agree when the newest archive has NO sidecar: both say the
/// sentence. And both say nothing for an archive the pipe carries.
#[test]
fn the_status_text_and_json_agree_for_an_archive_with_no_sidecar() {
    let rotation = tempfile::tempdir().unwrap();
    let (hub, small) = small_backup(rotation.path());
    let status_text = || {
        let answer = block_on(Kernel::issue(
            &hub,
            request(Verb::Source, backup::STATUS, &[]),
            &Capability::root(),
        ))
        .unwrap();
        String::from_utf8(answer.bytes).unwrap()
    };
    let status_json = || -> serde_json::Value {
        let answer = block_on(Kernel::issue(
            &hub,
            request(Verb::Source, backup::STATUS, &[("as", b"application/json")]),
            &Capability::root(),
        ))
        .unwrap();
        serde_json::from_slice(&answer.bytes).unwrap()
    };
    // Under the frame: neither face says it.
    let before = status_text();
    assert!(
        before.contains(&format!("  newest    {small}\n")),
        "{before}"
    );
    assert!(!before.contains("piped restore"), "{before}");
    assert_eq!(status_json()["pipe"], serde_json::Value::Null);

    let name = "gonk-store-2099-01-01T000000Z.nq.gz";
    let bytes = plant_past_the_frame(rotation.path(), name);
    let sentence = pinned(name, bytes, backup::RESTORE);
    let after = status_text();
    assert!(after.contains(&format!("  newest    {name}\n")), "{after}");
    assert!(after.contains("no sidecar"), "{after}");
    assert!(after.contains(&format!("    ⚠ {sentence}\n")), "{after}");
    assert_eq!(status_json()["pipe"], sentence.as_str());
}

/// `urn:iki:gonk:system:store` carries the same sentence, to a holder of the system read grant,
/// under `backup.pipe` (and `null` when the pipe carries the newest archive).
#[test]
fn the_system_readout_carries_the_sentence() {
    let store_dir = tempfile::tempdir().unwrap();
    let rotation = tempfile::tempdir().unwrap();
    let (store, handle) =
        DurableStore::in_memory_shared_declaring(SharerWrites::only_the_default_graph()).unwrap();
    let dataset = backup::Dataset::new(&store, handle);
    let every = std::time::Duration::from_secs(86_400);
    let system = System::new(
        store_dir.path().to_path_buf(),
        rotation.path().to_path_buf(),
        Some(every),
        store.time_budget(),
    );
    let hub = Arc::new(compose_with(
        store,
        None,
        Vec::new(),
        vec![Arc::new(system.space())],
        Some(Backups {
            settings: Arc::new(backup::Settings {
                dir: rotation.path().to_path_buf(),
                keep: 5,
                every: Some(every),
                store_path: PathBuf::from("/nonexistent/live/store"),
                workspaces: None,
                scripts: None,
            }),
            jobs: None,
            next: Default::default(),
            dataset,
        }),
        None,
        None,
    ));
    system.attach(&hub);
    let readout = || -> serde_json::Value {
        let answer = block_on(Kernel::issue(
            &hub,
            request(Verb::Source, system::STORE, &[]),
            &Capability::scoped([system::CAP_READ]),
        ))
        .expect("the store readout");
        serde_json::from_slice(&answer.bytes).unwrap()
    };
    assert_eq!(readout()["backup"]["pipe"], serde_json::Value::Null);
    let name = "gonk-store-2099-01-01T000000Z.nq.gz";
    let bytes = plant_past_the_frame(rotation.path(), name);
    assert_eq!(
        readout()["backup"]["pipe"],
        pinned(name, bytes, backup::RESTORE).as_str()
    );
}
