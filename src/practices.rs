//! What this server keeps, and for how long, and how its doors' sessions end: its published
//! practices (core `docs/design/host-practices.md`, ledger #4569), as
//! [`ikigai_vocab::practices::PracticeStatement`] values. ikigai-vocab added the `practices`
//! module in 0.5.3, so that is the lowest release this builds against.
//!
//! [`statements`] builds them from the effective configuration ([`Settings`]) and the
//! constants each door itself uses, never from numbers typed here, so a statement cannot
//! drift from what the door does:
//!
//! - **The passkey door** (HTTP): two facts with two times. A session is REFUSED at once at
//!   each bound: the idle bound ([`Settings::session_idle_seconds`]), the write bound
//!   ([`crate::identity::write_end_seconds`]) and the session's end
//!   ([`crate::identity::session_end_seconds`], 30 days at most). Each is proved on both sides
//!   by a test in `crate::identity` that moves the clock to just before the bound (the door
//!   answers) and to the bound (the door refuses, and neither memory nor `gonk/sessions.json`
//!   holds the session). Its RECORD is deleted within
//!   [`crate::identity::SESSION_SWEEP_SECONDS`] after it ended, by the timer that removes
//!   ended sessions nobody presents ([`crate::identity::Passkeys::sweep_ended`]).
//! - **The QUIC door**: no session, a client certificate presented when a connection opens.
//!   A connection is closed [`crate::quic::MAX_CONNECTION_AGE`] after it opened, and after
//!   [`ikigai_quic::DEFAULT_IDLE_TIMEOUT`] with no traffic; a removed certificate is refused
//!   at its next call on a connection already open.
//!
//! ⚠ **The ledger and its backups wait for a term.** How long items, comments, claims,
//! history, deleted items and backups are kept is not stated here yet: nothing in the ledger
//! has a time limit, and ikigai-vocab has no claim for "kept with no time limit"
//! ([`Claim::KeptFor`] needs a duration, and [`Claim::StoreKind`] is a key store's kind and
//! protection, not a retention). Core is adding the term; until it is published those facts
//! are in the README's "What this server keeps, and for how long", where they are right.
//!
//! Serving them is a later step: nothing here is bound to an endpoint, page or route.

use std::time::Duration;

use ikigai_vocab::practices::{
    CheckMethod, CheckResult, Claim, PracticeArea, PracticeCheck, PracticeStatement,
};

use crate::config::Settings;
use crate::identity::{session_end_seconds, write_end_seconds, SESSION_SWEEP_SECONDS};

/// The day the checks below last ran or were reviewed, `YYYY-MM-DD`.
pub const CHECKED: &str = "2027-01-01";

/// The statements this server makes under `settings`, in a stable order: the passkey door,
/// then the QUIC door. The ledger's statements wait for a term (see the module documentation).
pub fn statements(settings: &Settings) -> Vec<PracticeStatement> {
    let mut out = passkey_door(settings);
    out.extend(quic_door());
    out
}

fn test(result: CheckResult, command: &str, summary: &str) -> PracticeCheck {
    PracticeCheck::new(CheckMethod::Test)
        .result(result)
        .command(command)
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
            PracticeArea::Revocation,
            "a passkey session no request has carried, counted from its last request",
            Claim::HonoredWithin(Duration::from_secs(idle)),
        )
        .config_key("gonk.http.session_idle_minutes")
        .check(test(
            CheckResult::Pass,
            "identity::tests::a_session_unused_for_the_idle_bound_is_refused_and_forgotten",
            "a session answers one second before the idle bound, and at it is refused",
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
            PracticeArea::Revocation,
            "a passkey session, counted from its sign-in, 30 days at most",
            Claim::HonoredWithin(Duration::from_secs(end)),
        )
        .config_key("gonk.http.session_max_hours")
        .check(test(
            CheckResult::Pass,
            "identity::tests::a_session_past_its_end_is_refused_and_forgotten_even_at_thirty_days",
            "a session reads one second before its end, set to the 30-day most, and at it is \
             refused",
        )),
        PracticeStatement::new(
            "passkey-session-record",
            PracticeArea::Retention,
            "the record of an ended passkey session, in memory and in gonk/sessions.json, \
             counted from when it ended, whether or not anyone presents it again",
            Claim::KeptFor(Duration::from_secs(SESSION_SWEEP_SECONDS)),
        )
        .check(test(
            CheckResult::Pass,
            "identity::tests::an_ended_session_nobody_presents_is_deleted_by_the_sweep",
            "a session that ended at its idle bound or its end, and that nobody presents, is \
             still held until the sweep runs, and gone after the sweep at the stated bound",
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
        assert!(
            text.contains(
                "Revocation, a passkey session no request has carried, counted from its last \
             request: no longer honored 1 hour after revocation, at most"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "Retention, the record of an ended passkey session, in memory and in \
             gonk/sessions.json, counted from when it ended, whether or not anyone presents it \
             again: kept at most 5 minutes, then deleted"
            ),
            "{text}"
        );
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
        let hours = |h: u64| Claim::HonoredWithin(Duration::from_secs(h * 3_600));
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
            &Claim::HonoredWithin(Duration::from_secs(1_800))
        );
        assert_eq!(
            claim(&all, "passkey-session-record"),
            &Claim::KeptFor(Duration::from_secs(SESSION_SWEEP_SECONDS)),
            "the record's bound is the sweep's period, whatever the session's bounds"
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

    /// The ledger and backup statements wait for core's "no time limit" term: none is made,
    /// and none abuses `ik:storeKind`.
    #[test]
    fn the_ledger_waits_for_its_term() {
        let all = statements(&settings(""));
        assert!(all.iter().all(|s| !s.id.starts_with("ledger-")));
        assert!(all.iter().all(|s| !matches!(s.claim, Claim::StoreKind(_))));
    }
}
