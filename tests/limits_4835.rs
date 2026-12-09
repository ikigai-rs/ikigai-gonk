//! Reproductions for the limit orderings that do not hold (ledger #4835, `docs/design/limits.md`).
//!
//! Each test states one ordering as the inequality that must hold and is marked
//! `#[should_panic]` with the finding's title: CI passes while the defect stands, and the
//! test fails the day it is fixed, which is the cue to delete the attribute. Nothing here
//! changes behavior; the constants are the ones the binary is built with.

#![allow(clippy::assertions_on_constants)]

use std::io::Write as _;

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
