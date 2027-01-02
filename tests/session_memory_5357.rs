//! Ledger [#5357](http://localhost:1062/l/default/item/5357), second round: the MEASURED
//! memory of one passkey session, the figure `identity::DEFAULT_MAX_SESSIONS` cites.
//!
//! A counting allocator (this test binary's global allocator) keeps, per thread, the bytes
//! allocated and not yet freed. A `gonk/sessions.json` of [`SESSIONS`] sessions, each as a
//! sign-in writes it (a real sign-in's entry, copied under new keys), is loaded by
//! `Passkeys::new_at` as a restarted gonk loads it; what the loaded relying party still holds,
//! less what it holds over a file of one session, divided by the sessions, is one session's
//! memory: the table's own slots and growth included, allocator rounding not.
//!
//! - [`one_session_holds_about_half_a_kilobyte`]

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use common::Authenticator;
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::{self, Passkeys, Purpose, DEFAULT_MAX_SESSIONS};
use ikigai_gonk::quic;
use serde_json::Value;

thread_local! {
    static LIVE: Cell<isize> = const { Cell::new(0) };
}

struct Counting;

// SAFETY: every call is passed to `System` unchanged; only a per-thread counter is kept.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = LIVE.try_with(|l| l.set(l.get() + layout.size() as isize));
        // SAFETY: the caller's contract, passed on.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let _ = LIVE.try_with(|l| l.set(l.get() - layout.size() as isize));
        // SAFETY: the caller's contract, passed on.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

fn live() -> isize {
    LIVE.with(Cell::get)
}

const NOW: u64 = 1_800_000_000;
const SESSIONS: usize = DEFAULT_MAX_SESSIONS;

/// What a relying party loaded over `sessions.json` holding `n` copies of `entry` still holds.
fn held(layout: &quic::Layout, file: &Value, entry: &Value, n: usize) -> isize {
    let mut file = file.clone();
    let sessions = file["sessions"].as_object_mut().unwrap();
    sessions.clear();
    for i in 0..n {
        sessions.insert(format!("{i:064x}"), entry.clone());
    }
    std::fs::write(layout.sessions_json(), file.to_string()).unwrap();
    drop(file);
    let before = live();
    let rp = Passkeys::new_at(layout.clone(), 1062, NOW + 1);
    let after = live();
    drop(rp);
    after - before
}

#[test]
fn one_session_holds_about_half_a_kilobyte() {
    let home = tempfile::tempdir().unwrap();
    let layout = quic::Layout::in_config_home(home.path());
    let rp = Passkeys::new_at(layout.clone(), 1062, NOW);
    let scopes = grants_for("default", Authority::Read).unwrap();
    let code = identity::invite(&layout, "reviewer", &scopes, false, 30, NOW).unwrap();
    let auth = Authenticator::named("laptop");
    let challenge = rp.challenge(Purpose::Register, NOW).unwrap();
    rp.register(
        auth.register_body(&challenge, &code, rp.origin())
            .as_bytes(),
        NOW,
    )
    .unwrap();
    let challenge = rp.challenge(Purpose::Login, NOW).unwrap();
    let mut body: Value =
        serde_json::from_str(&auth.login_body(&challenge, rp.origin(), 1)).unwrap();
    // A proof key as a page binds one: a P-256 point, 87 characters of base64url.
    body["proofKey"] = common::ProofKey::new().public().into();
    rp.login(body.to_string().as_bytes(), NOW).unwrap();
    drop(rp);
    let file: Value =
        serde_json::from_str(&std::fs::read_to_string(layout.sessions_json()).unwrap()).unwrap();
    let entry = file["sessions"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap()
        .clone();
    assert!(entry.to_string().contains("proof"), "{entry}");

    let one = held(&layout, &file, &entry, 1);
    let many = held(&layout, &file, &entry, SESSIONS + 1);
    let each = (many - one) / SESSIONS as isize;
    eprintln!(
        "one session, measured: {each} bytes held ({SESSIONS} sessions: {} bytes)",
        many - one
    );
    assert!(each > 0 && each <= 768, "{each}");
}
