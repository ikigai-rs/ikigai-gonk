//! What this server keeps, and for how long, and how its doors' sessions end: its published
//! practices (core `docs/design/host-practices.md`, ledger #4569), as
//! [`ikigai_vocab::practices::PracticeStatement`] values. ikigai-vocab added the `practices`
//! module in 0.5.3, so that is the lowest release this builds against.
//!
//! [`statements`] builds them from the effective configuration ([`Settings`]) and the
//! constants each door itself uses, never from numbers typed here, so a statement cannot
//! drift from what the door does:
//!
//! - **The passkey door** (HTTP): a session is REFUSED at once at its idle bound
//!   ([`Settings::session_idle_seconds`]) and at its end
//!   ([`crate::identity::session_end_seconds`], 30 days at most), and its RECORD is deleted
//!   within [`crate::identity::SESSION_SWEEP_SECONDS`] after that, by the timer that removes
//!   ended sessions nobody presents ([`crate::identity::Passkeys::sweep_ended`]). So what is
//!   stated as kept is the bound plus that time, and the check says when it is refused. Its
//!   permission to write ends at [`crate::identity::write_end_seconds`]. Tests in
//!   `crate::identity` move the clock to both sides of each bound. None of this is stated as a
//!   revocation ([`Claim::HonoredWithin`]): nobody revoked a session that ran out.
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
    // A session is refused at its bound and its record goes at the next removal.
    let kept = |bound: u64| Duration::from_secs(bound + SESSION_SWEEP_SECONDS);
    let sweep = span(SESSION_SWEEP_SECONDS);
    vec![
        PracticeStatement::new(
            "passkey-session-idle",
            PracticeArea::Retention,
            "a passkey session nobody uses, counted from its last request",
            Claim::KeptFor(kept(idle)),
        )
        .config_key("gonk.http.session_idle_minutes")
        .check(test(
            CheckResult::Pass,
            "identity::tests::a_session_unused_for_the_idle_bound_is_refused_and_forgotten, \
             identity::tests::an_ended_session_nobody_presents_is_deleted_by_the_sweep",
            &format!(
                "a session is refused {} after its last request, and its record is gone from \
                 memory and from gonk/sessions.json within {sweep} more, whether or not anyone \
                 presents it again",
                span(idle)
            ),
        )),
        PracticeStatement::new(
            "passkey-session-write",
            PracticeArea::Retention,
            "a passkey session's permission to write, claim and comment, counted from its sign-in",
            Claim::KeptFor(Duration::from_secs(write)),
        )
        .config_key("gonk.http.session_max_hours")
        .check(test(
            CheckResult::Pass,
            "identity::tests::a_session_past_the_write_bound_writes_no_more_and_by_default_is_forgotten",
            "a session writes one second before the write bound; at it, it only reads, and \
             under the default setting it is refused",
        )),
        PracticeStatement::new(
            "passkey-session-end",
            PracticeArea::Retention,
            "a passkey session, counted from its sign-in",
            Claim::KeptFor(kept(end)),
        )
        .config_key("gonk.http.session_max_hours")
        .check(test(
            CheckResult::Pass,
            "identity::tests::a_session_past_its_end_is_refused_and_forgotten_even_at_thirty_days, \
             identity::tests::an_ended_session_nobody_presents_is_deleted_by_the_sweep",
            &format!(
                "a session is refused {} after its sign-in (30 days is the most the setting \
                 accepts), and its record is gone from memory and from gonk/sessions.json \
                 within {sweep} more, whether or not anyone presents it again",
                span(end)
            ),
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
                "Retention, a passkey session nobody uses, counted from its last request: \
                 kept at most 65 minutes, then deleted"
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "a session is refused 1 hour after its last request, and its record is gone \
                 from memory and from gonk/sessions.json within 5 minutes more"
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
        let kept = |seconds: u64| Claim::KeptFor(Duration::from_secs(seconds));
        let all = statements(&settings(""));
        assert_eq!(
            claim(&all, "passkey-session-idle"),
            &kept(3_600 + SESSION_SWEEP_SECONDS)
        );
        assert_eq!(claim(&all, "passkey-session-write"), &kept(12 * 3_600));
        assert_eq!(
            claim(&all, "passkey-session-end"),
            &kept(12 * 3_600 + SESSION_SWEEP_SECONDS)
        );

        let all = statements(&settings(
            "gonk.http.session_max_hours = 720\ngonk.http.session_idle_minutes = 30\n",
        ));
        assert_eq!(
            claim(&all, "passkey-session-idle"),
            &kept(1_800 + SESSION_SWEEP_SECONDS)
        );
        assert_eq!(
            claim(&all, "passkey-session-write"),
            &kept(12 * 3_600),
            "write never outlives 12 hours"
        );
        assert_eq!(
            claim(&all, "passkey-session-end"),
            &kept(720 * 3_600 + SESSION_SWEEP_SECONDS)
        );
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
