//! What this server keeps, and for how long, and how its doors' sessions end: its published
//! practices (core `docs/design/host-practices.md`, ledger #4569), as
//! [`ikigai_vocab::practices::PracticeStatement`] values. ikigai-vocab added the `practices`
//! module in 0.5.3, so that is the lowest release this builds against.
//!
//! [`statements`] builds them from the effective configuration ([`Settings`]) and the
//! constants each door itself uses, never from numbers typed here, so a statement cannot
//! drift from what the door does:
//!
//! - **The passkey door** (HTTP): the idle bound ([`Settings::session_idle_seconds`]), the
//!   write bound ([`crate::identity::write_end_seconds`]) and the session's end
//!   ([`crate::identity::session_end_seconds`], 30 days at most). Each is proved on both sides
//!   by a test in `crate::identity` that moves the clock to just before the bound (the door
//!   answers) and to the bound (the door refuses, and neither memory nor `gonk/sessions.json`
//!   holds the session).
//! - **The QUIC door**: no session, a client certificate presented when a connection opens.
//!   A connection is closed [`crate::quic::MAX_CONNECTION_AGE`] after it opened, and after
//!   [`ikigai_quic::DEFAULT_IDLE_TIMEOUT`] with no traffic; a removed certificate is refused
//!   at its next call on a connection already open.
//! - **The ledger and its backups**: nothing in the ledger has a time limit. Items, comments,
//!   claim history and item history stay until a person deletes the item; a deleted item
//!   stays in its ledger's graveyard until a person purges it; a purge leaves a tombstone.
//!   Backups keep the newest `gonk.backup.keep` archives, each a full copy, so a purged item
//!   lives on in older archives until rotation deletes them.
//!
//! ⚠ ikigai-vocab has no claim for "kept with no time limit": [`Claim::KeptFor`] needs a
//! duration, and a made-up one would be a statement worded to pass. So an unbounded store is
//! stated with [`Claim::StoreKind`], naming where it is held and saying "no time limit" in
//! words, rather than with a term of this crate's own.
//!
//! Serving them is a later step: nothing here is bound to an endpoint, page or route.

use std::time::Duration;

use ikigai_vocab::practices::{
    CheckMethod, CheckResult, Claim, PracticeArea, PracticeCheck, PracticeStatement,
};

use crate::config::Settings;
use crate::identity::{session_end_seconds, write_end_seconds};

/// The day the checks below last ran or were reviewed, `YYYY-MM-DD`.
pub const CHECKED: &str = "2027-01-01";

/// The ikigai-ledger release whose code the ledger statements were reviewed against.
const LEDGER_REVIEWED: &str = "ikigai-ledger 0.28.6";

/// The statements this server makes under `settings`, in a stable order: the passkey door,
/// the QUIC door, then the ledger and its backups.
pub fn statements(settings: &Settings) -> Vec<PracticeStatement> {
    let mut out = passkey_door(settings);
    out.extend(quic_door());
    out.extend(ledger(settings));
    out
}

fn test(result: CheckResult, command: &str, summary: &str) -> PracticeCheck {
    PracticeCheck::new(CheckMethod::Test)
        .result(result)
        .command(command)
        .summary(summary)
        .date(CHECKED)
}

fn review(result: CheckResult, summary: &str) -> PracticeCheck {
    PracticeCheck::new(CheckMethod::Review)
        .result(result)
        .summary(summary)
        .date(CHECKED)
}

fn passkey_door(settings: &Settings) -> Vec<PracticeStatement> {
    let idle = settings.session_idle_seconds;
    let write = write_end_seconds(settings.session_max_seconds);
    let end = session_end_seconds(settings.session_max_seconds);
    vec![
        PracticeStatement::new(
            "passkey-session-idle",
            PracticeArea::Retention,
            "passkey sessions no request has carried",
            Claim::KeptFor(Duration::from_secs(idle)),
        )
        .config_key("gonk.http.session_idle_minutes")
        .check(test(
            CheckResult::Pass,
            "identity::tests::a_session_unused_for_the_idle_bound_is_refused_and_forgotten",
            "a session answers one second before the idle bound, and at it is refused and gone \
             from memory and from gonk/sessions.json",
        )),
        PracticeStatement::new(
            "passkey-session-write",
            PracticeArea::Revocation,
            "a passkey session's write, claim and comment scopes, counted from its sign-in",
            Claim::HonoredWithin(Duration::from_secs(write)),
        )
        .config_key("gonk.http.session_max_hours")
        .check(test(
            CheckResult::Pass,
            "identity::tests::a_session_past_the_write_bound_writes_no_more_and_by_default_is_forgotten",
            "a session writes one second before the write bound; at it, it only reads, and \
             under the default setting it is refused and gone from memory and the file",
        )),
        PracticeStatement::new(
            "passkey-session-end",
            PracticeArea::Retention,
            "passkey sessions, counted from their sign-in, 30 days at most",
            Claim::KeptFor(Duration::from_secs(end)),
        )
        .config_key("gonk.http.session_max_hours")
        .check(test(
            CheckResult::Pass,
            "identity::tests::a_session_past_its_end_is_refused_and_forgotten_even_at_thirty_days",
            "a session reads one second before its end, set to the 30-day most, and at it is \
             refused and gone from memory and from gonk/sessions.json",
        )),
    ]
}

fn quic_door() -> Vec<PracticeStatement> {
    vec![
        PracticeStatement::new(
            "quic-connection-age",
            PracticeArea::Retention,
            "QUIC client connections, counted from when they opened",
            Claim::KeptFor(crate::quic::MAX_CONNECTION_AGE),
        )
        .check(test(
            CheckResult::Pass,
            "grant_edit_1710::a_widened_grant_takes_effect_when_the_connection_ages_out",
            "scaled down to one second: inside the bound the connection holds, past it the \
             door closes it and the client opens a new one",
        )),
        PracticeStatement::new(
            "quic-connection-idle",
            PracticeArea::Retention,
            "QUIC client connections that carry no traffic, keep-alives included",
            Claim::KeptFor(ikigai_quic::DEFAULT_IDLE_TIMEOUT),
        )
        .check(
            PracticeCheck::new(CheckMethod::Test)
                .result(CheckResult::Blocked)
                .summary(
                    "no test in this repository lets a connection idle out; the timeout is \
                     ikigai-quic's DEFAULT_IDLE_TIMEOUT, which the door is served with",
                ),
        ),
        PracticeStatement::new(
            "quic-removed-certificate",
            PracticeArea::Revocation,
            "a client certificate removed from clients.json, on a connection already open",
            Claim::HonoredWithin(Duration::ZERO),
        )
        .check(test(
            CheckResult::Pass,
            "grant_edit_1710::a_removed_enrollment_refuses_the_next_call_on_the_same_connection",
            "the call after the removal is refused on the same connection: clients.json and \
             grants.json are read again on every call",
        )),
    ]
}

fn ledger(settings: &Settings) -> Vec<PracticeStatement> {
    let backup = &settings.backup;
    let cadence = match backup.every {
        Some(every) => format!(
            "one taken every {} (gonk.backup.every), so an archive is deleted about {} \
             after it is taken while the server runs",
            span(every.as_secs()),
            span(every.as_secs().saturating_mul(backup.keep as u64))
        ),
        None => "with the timer off (gonk.backup.every), only backups taken by hand, so no \
                 archive is deleted until the next one"
            .to_string(),
    };
    vec![
        PracticeStatement::new(
            "ledger-items",
            PracticeArea::Retention,
            "ledger items and their comments",
            Claim::StoreKind(
                "the server's durable RDF store, with no time limit: nothing deletes an item \
                 or a comment on its own, only a person's Delete"
                    .to_string(),
            ),
        )
        .check(review(
            CheckResult::Pass,
            &format!(
                "{LEDGER_REVIEWED}: only Delete and Purge remove an item; its two sweeps \
                 remove request receipts and a closed item's wait places, never an item or a \
                 comment"
            ),
        )),
        PracticeStatement::new(
            "ledger-claims",
            PracticeArea::Retention,
            "claims and their leases",
            Claim::StoreKind(
                "the claimed item, with no time limit: a release removes the claim's fields \
                 from the item and keeps a release event in its history; an expired lease \
                 frees nothing and deletes nothing, it is taken over only on request"
                    .to_string(),
            ),
        )
        .check(review(
            CheckResult::Pass,
            &format!(
                "{LEDGER_REVIEWED}: release deletes the claim fields after writing a release \
                 event; a lease's length is the claim's own lease argument; \
                 gonk.ledger.lapse.every only records a lapse event \
                 (lapse_3790::a_lapsed_lease_is_recorded_once_by_the_job_in_every_ledger)"
            ),
        )),
        PracticeStatement::new(
            "ledger-history",
            PracticeArea::Retention,
            "an item's history (its events)",
            Claim::StoreKind(
                "the item itself, with no time limit: nothing prunes it; it moves with the \
                 item when it is deleted, and a purge destroys it"
                    .to_string(),
            ),
        )
        .check(review(
            CheckResult::Pass,
            &format!("{LEDGER_REVIEWED}: history is the events stored on the item, never pruned"),
        )),
        PracticeStatement::new(
            "ledger-deleted",
            PracticeArea::Retention,
            "deleted items",
            Claim::StoreKind(
                "their ledger's graveyard graph, with no time limit, until a person purges \
                 them; a purge destroys the item and leaves a tombstone, kept with no time \
                 limit, holding its number, when and why it was deleted and purged, by whom, \
                 its size and hash"
                    .to_string(),
            ),
        )
        .check(review(
            CheckResult::Pass,
            &format!(
                "{LEDGER_REVIEWED}: Delete moves the item's quads to the graveyard and writes \
                 a tombstone; Purge destroys the graveyard copy and marks the tombstone; \
                 nothing purges on a timer"
            ),
        )),
        PracticeStatement::new(
            "ledger-backups",
            PracticeArea::Retention,
            "backup archives, each a full copy of the store",
            Claim::StoreKind(format!(
                "the backup directory: the newest {} archives (gonk.backup.keep), {cadence}; \
                 a deleted or purged item stays in every archive taken before, until that \
                 archive is deleted",
                backup.keep
            )),
        )
        .config_key("gonk.backup.keep")
        .check(test(
            CheckResult::Pass,
            "backup::the_rotation_keeps_the_last_five_and_prunes_the_oldest",
            "the rotation keeps the newest archives and deletes the oldest; that a purged \
             item stays in older archives is by review: a backup is a full dump with no scrub",
        )),
    ]
}

/// `seconds` in words, in the largest whole unit.
fn span(seconds: u64) -> String {
    let (n, unit) = match seconds {
        s if s > 0 && s % 86_400 == 0 => (s / 86_400, "day"),
        s if s > 0 && s % 3_600 == 0 => (s / 3_600, "hour"),
        s if s > 0 && s % 60 == 0 => (s / 60, "minute"),
        s => (s, "second"),
    };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ikigai_vocab::practices::{to_text, PracticeSet};

    fn settings(text: &str) -> Settings {
        let dir = tempfile::tempdir().unwrap();
        let homes = crate::config::Homes {
            home: dir.path().to_path_buf(),
            config: dir.path().join("config"),
            data: dir.path().join("data"),
        };
        crate::config::settings(&crate::config::Flags::default(), text, &homes).unwrap()
    }

    fn claim<'a>(all: &'a [PracticeStatement], id: &str) -> &'a Claim {
        &all.iter().find(|s| s.id == id).unwrap().claim
    }

    /// Every statement has a check with a result, and all of them render: what a later step
    /// serves is refused by ikigai-vocab if any is not so.
    #[test]
    fn every_statement_renders_with_its_check() {
        let all = statements(&settings(""));
        let set = all
            .iter()
            .cloned()
            .fold(PracticeSet::new("gonk", 1).effective(CHECKED), |set, s| {
                set.statement(s)
            });
        let text = to_text(&set).unwrap();
        assert_eq!(text.lines().count(), 1 + all.len(), "{text}");
        assert!(text.contains(
            "Retention, passkey sessions no request has carried: kept at most 1 hour, then deleted"
        ), "{text}");
        assert!(
            text.contains(
                "QUIC client connections, counted from when they opened: kept at most 10 minutes"
            ),
            "{text}"
        );
    }

    /// The passkey bounds are read from the configuration the door is built from: the
    /// defaults, and a setting at the most it accepts.
    #[test]
    fn the_passkey_bounds_follow_the_configuration() {
        let all = statements(&settings(""));
        let hours = |h: u64| Claim::KeptFor(Duration::from_secs(h * 3_600));
        assert_eq!(claim(&all, "passkey-session-idle"), &hours(1));
        assert_eq!(
            claim(&all, "passkey-session-write"),
            &Claim::HonoredWithin(Duration::from_secs(12 * 3_600))
        );
        assert_eq!(claim(&all, "passkey-session-end"), &hours(12));

        let all = statements(&settings(
            "gonk.http.session_max_hours = 720\ngonk.http.session_idle_minutes = 30\n",
        ));
        assert_eq!(
            claim(&all, "passkey-session-idle"),
            &Claim::KeptFor(Duration::from_secs(1_800))
        );
        assert_eq!(
            claim(&all, "passkey-session-write"),
            &Claim::HonoredWithin(Duration::from_secs(12 * 3_600)),
            "write never outlives 12 hours"
        );
        assert_eq!(claim(&all, "passkey-session-end"), &hours(720));
    }

    /// The QUIC bounds are the constants the door is served with.
    #[test]
    fn the_quic_bounds_are_the_doors_own() {
        let all = statements(&settings(""));
        assert_eq!(
            claim(&all, "quic-connection-age"),
            &Claim::KeptFor(crate::quic::MAX_CONNECTION_AGE)
        );
        assert_eq!(
            claim(&all, "quic-connection-idle"),
            &Claim::KeptFor(ikigai_quic::DEFAULT_IDLE_TIMEOUT)
        );
    }

    /// The backup statement names the configured rotation.
    #[test]
    fn the_backup_statement_names_the_rotation() {
        let all = statements(&settings("gonk.backup.keep = 3\n"));
        let Claim::StoreKind(words) = claim(&all, "ledger-backups") else {
            panic!("a store kind");
        };
        assert!(words.contains("the newest 3 archives"), "{words}");
        assert!(words.contains("every 1 day"), "{words}");
        assert!(words.contains("about 3 days after"), "{words}");
        let all = statements(&settings("gonk.backup.every = \"off\"\n"));
        let Claim::StoreKind(words) = claim(&all, "ledger-backups") else {
            panic!("a store kind");
        };
        assert!(words.contains("with the timer off"), "{words}");
    }
}
