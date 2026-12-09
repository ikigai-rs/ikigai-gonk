//! Reproductions for the limit orderings that do not hold (ledger #4835, `docs/design/limits.md`).
//!
//! Each test states one ordering as the inequality that must hold and is marked
//! `#[should_panic]` with the finding's title: CI passes while the defect stands, and the
//! test fails the day it is fixed, which is the cue to delete the attribute. Nothing here
//! changes behavior; the constants are the ones the binary is built with.

#![allow(clippy::assertions_on_constants)]

use std::io::Write as _;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use ikigai_core::{
    Description, Endpoint, EndpointSpace, Exact, Invocation, Kernel, ReprType, Representation, Verb,
};

use ikigai_gonk::backup::{ARCHIVE_MAX_BYTES, JOB_ANSWER_BYTES_MAX};
use ikigai_gonk::STREAM_MEMORY_CEILING;

/// gzip's worst case for `n` bytes of incompressible input, measured, not assumed: the
/// overhead per input byte on a 16 MiB random sample, scaled to `n` (stored-block framing is
/// linear in the input, plus a fixed header and trailer).
fn worst_case_gzip(n: u64) -> u64 {
    const SAMPLE: usize = 16 * 1024 * 1024;
    // A xorshift stream: incompressible without a dev-dependency.
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let sample: Vec<u8> = (0..SAMPLE)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
    gz.write_all(&sample).unwrap();
    let packed = gz.finish().unwrap().len() as u64;
    let overhead = packed.saturating_sub(SAMPLE as u64);
    n + overhead * (n / SAMPLE as u64) + overhead
}

/// Finding: "A backup the dump may write can be larger than its restore's byte budget".
/// THEORETICAL: it compresses random bytes, which N-Quads never do that badly; folded into F2.
/// Ordering: the gzip of the largest dump a backup may write (`JOB_ANSWER_BYTES_MAX` bytes of
/// N-Quads) must fit the byte budget the restore reads it under (`STREAM_MEMORY_CEILING`).
/// The compile-time assertions in `src/backup.rs` compare the dump's size with the
/// restore's EXPANDED bound; the archive is the other side of the gzip and is larger than
/// 1 GiB when the data does not compress.
#[test]
#[should_panic(expected = "an archive of an incompressible 1 GiB dump")]
fn the_largest_archive_a_backup_can_write_fits_the_restore_budget() {
    let archive = worst_case_gzip(JOB_ANSWER_BYTES_MAX);
    assert!(
        archive <= STREAM_MEMORY_CEILING,
        "an archive of an incompressible 1 GiB dump is {archive} bytes, the restore's byte \
         budget is {STREAM_MEMORY_CEILING}"
    );
}

/// Finding: "The archive bound admits files the restore's byte budget cannot carry".
/// Ordering: `ARCHIVE_MAX_BYTES` (the largest archive `urn:iki:gonk:restore` admits, and the
/// largest `urn:iki:gonk:backup:archive:{name}` serves) <= the byte budget a run collects
/// under (`STREAM_MEMORY_CEILING`, root's).
#[test]
#[should_panic(expected = "ARCHIVE_MAX_BYTES")]
fn the_archive_bound_is_within_the_byte_budget_the_restore_reads_under() {
    assert!(
        ARCHIVE_MAX_BYTES <= STREAM_MEMORY_CEILING,
        "ARCHIVE_MAX_BYTES is {ARCHIVE_MAX_BYTES}, STREAM_MEMORY_CEILING is {STREAM_MEMORY_CEILING}"
    );
}

/// A 65 MiB body as an endpoint answers it: one byte past `MAX_FRAME` plus a MiB of margin.
const BODY_BYTES: usize = 65 * 1024 * 1024;

/// `urn:test:archive` sources `BODY_BYTES` of text; `urn:test:restore` sinks whatever arrives as
/// `content` and answers how many bytes it held. Stand-ins for the backup archive and
/// `urn:iki:gonk:restore`: the line `source X | sink Y` crosses the same wire.
struct Archive;

#[async_trait]
impl Endpoint for Archive {
    async fn invoke(&self, _: &Invocation<'_>) -> ikigai_core::Result<Representation> {
        Ok(Representation::new(
            ReprType::new("application/gzip"),
            vec![b'a'; BODY_BYTES],
        ))
    }
    fn name(&self) -> &str {
        "archive"
    }
    fn describe(&self) -> Description {
        Description::new("archive").verb(Verb::Source)
    }
}

struct Restore;

#[async_trait]
impl Endpoint for Restore {
    async fn invoke(&self, inv: &Invocation<'_>) -> ikigai_core::Result<Representation> {
        let content = inv.inline_arg("content")?;
        Ok(Representation::new(
            ReprType::new("text/plain"),
            format!("held {} bytes", content.len()),
        ))
    }
    fn name(&self) -> &str {
        "restore"
    }
    fn describe(&self) -> Description {
        Description::new("restore").verb(Verb::Sink)
    }
}

/// Finding: "The documented restore is bounded by the 64 MiB wire frame on every peer version".
/// Ordering: an archive `urn:iki:gonk:restore` admits (`ARCHIVE_MAX_BYTES`, 2 GiB; 1 GiB of
/// budget) must cross the documented path, `ikigai --connect SOCKET -c 'source X | sink Y'`.
/// That binary is an `ikigai_engine::Engine` over an `ikigai_ipc::IpcResolver`, which
/// implements only the collected `issue*` methods; the `Resolver` defaults that carry a body
/// collect and send it by value, and nothing calls `issue_streamed`. So the body travels in
/// one frame of at most `MAX_FRAME` (64 MiB) whatever the peer's wire version.
///
/// The test serves a kernel on a real socket and runs the documented line with 65 MiB.
#[test]
#[should_panic(expected = "the documented restore pipe refused a 65 MiB body")]
fn the_documented_restore_pipe_is_bounded_by_the_wire_frame() {
    // The macOS socket path limit is 104 bytes; the private directory keeps the path short and
    // satisfies the door's rule that the socket's directory is the caller's alone.
    let dir = tempfile::Builder::new()
        .rand_bytes(8)
        .tempdir_in("/tmp")
        .expect("a private directory under /tmp");
    let path = dir.path().join("l.s");
    let listener = ikigai_ipc::bind(&path).expect("bind the socket");
    std::thread::spawn(move || {
        let kernel = Kernel::new(Arc::new(
            EndpointSpace::new()
                .bind(Exact::new("urn:test:archive"), Archive)
                .bind(Exact::new("urn:test:restore"), Restore),
        ));
        let _ = ikigai_ipc::serve_on(kernel, listener);
    });
    let mut client = None;
    for _ in 0..300 {
        if let Ok(c) = ikigai_ipc::connect(&path) {
            client = Some(c);
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let engine = ikigai_engine::Engine::new(client.expect("the test server came up"));
    let action = engine.eval("source urn:test:archive | sink urn:test:restore");
    let ikigai_engine::Action::Output(entry) = action else {
        panic!("the line produced no output");
    };
    if let Err(e) = &entry.result {
        assert!(
            e.contains("frame a collected answer travels in"),
            "the line failed, but not at the frame: {e}"
        );
    }
    assert!(
        entry.result.is_ok(),
        "the documented restore pipe refused a 65 MiB body: {:?}",
        entry.result
    );
}
