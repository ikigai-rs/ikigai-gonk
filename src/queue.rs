//! The **Queue** — the review pipeline's state, and the one place a human publishes.
//!
//! ```text
//! /queue          urn:iki:gonk:page:queue      Source  the page
//! /queue/rows     urn:iki:gonk:fragment:queue  Source  the same section, for htmx
//! /queue/decide   urn:iki:gonk:queue:decide    Sink    one human decision
//! ```
//!
//! `?group=<kind>` on either Source is the BATCH view instead of the rows — see
//! [`crate::batch`] (ledger [#506](http://localhost:1060/l/default/item/506)).
//!
//! Ledger [#444](http://localhost:1060/l/default/item/444). `ikigai-browse` 0.5.0 stopped a
//! review pass from minting annotations: a pass produces **pending findings**, and
//! `Sink urn:iki:finding:{id} decision=publish` is the only path into the
//! `urn:iki:annotation:` family. This is the face for that act.
//!
//! # ★ The rule, and the thing that enforces it
//!
//! Brian, 2026-09-19: *"Nothing gets published to Gonk except by the human."* The enforcement
//! is the capability layer, not this page: publishing requires `urn:cap:annotate`, and a
//! review pass no longer declares it, so a trigger can run complete and be unable to publish
//! anything. **This page's job is to not lie about that** — it renders a decision form only
//! to a caller who could actually submit it, because an offer you refuse is a worse UI than
//! no offer and teaches people to ignore refusals.
//!
//! ⚠ **What an anonymous loopback caller can do to a finding: nothing, in either direction.**
//! Measured rather than assumed — `tests/queue.rs::an_anonymous_loopback_caller_can_neither
//! _read_nor_decide_a_finding`. The anonymous grant is `grants_for_all(gonk.http.ledger,
//! Write)` ([`crate::doors::HttpDoor`]), which is four ledger tokens per ledger and nothing
//! else. Reading `urn:repo:{repo}:findings` needs `urn:cap:browse:read:*` and deciding needs
//! that plus `urn:cap:annotate`; the anonymous capability holds neither, so both are typed
//! `Denied`. The `can-write = true` an earlier arc measured for an anonymous caller is the
//! LEDGER's write, which is a different authority over a different graph.
//!
//! # ★★ The menu is rendered FROM THE CONTRACT
//!
//! The severity words, the decision words and the state words are never written down here.
//! They are read from the resources' own descriptions ([`one_of`]) — the same `one_of`
//! `ikigai-browse` serves to the Sink's ArgSpec, to the review prompt, and to its own menu,
//! from one constant. A fourth hard-coded copy in this crate would re-introduce exactly the
//! drift that design prevents, and it would drift silently: the page would go on offering
//! a word the resource had stopped accepting, and the refusal would arrive at the click.
//! ⚠ `tests/queue.rs::no_severity_word_is_written_down_in_this_crate` holds this file and the
//! stylesheet to it, with the CONTRACT as the oracle — so the assertion cannot go stale
//! either.
//!
//! ⚠ **Only the WORDING is ours.** `publish` gets the label "Publish to Gonk" and `decline`
//! gets "Decline"; a value this table does not know renders under its own word rather than
//! being dropped, so a new outcome is offered the day it exists.
//!
//! ★ **The decline reason is the same kind of menu** (browse 0.10.0): a `reason` picker beside
//! the Decline button, its words the finding Sink's own `one_of` in contract order, each
//! word's meaning read out of the input's summary as the option's `title`, and an empty first
//! option for "no reason". None of the words is written here —
//! `tests/queue.rs::no_reason_word_is_written_down_in_this_crate` holds this file, the
//! stylesheet and the script to that, again with the contract as the oracle. The one decision
//! word the picker hangs off is the wording table's, and [`Decide`] forwards a word ONLY with
//! that decision: browse refuses a reason beside a publish, and one form with two buttons is
//! exactly how a person picks a word and then presses Publish.
//!
//! ⚠ **And when the contract cannot be read, no form is rendered at all** — not a fallback
//! list. A page that invents a menu when the manifold is silent is the failure this whole
//! approach exists to prevent, one layer up.
//!
//! # ★ What the page asks about, and what it only counts
//!
//! Ledger [#496](http://localhost:1060/l/default/item/496). Brian, 2026-09-21: *"the preference
//! is to highlight issues that need addressing, so narrowing the squishy stuff is the
//! priority"* — and, the same day, on the kind words a review leaves: *"positive signal is
//! still signal and tells us something about the code."* Both hold; they are about different
//! places. **Minting** keeps
//! every severity. **Triage** asks a human only about the SERIOUS set — `gonk.queue.serious`
//! ([`crate::config::QueuePolicy`]), validated at start against the finding contract's own
//! `severity` set ([`check_serious`]), never spelled in this file. Everything else is still
//! minted, stored, anchored, counted in the badge's second number and listed under
//! `?severity=all` ([`SCOPE_ARG`]); it just does not ask for a decision. On 2026-09-21 the
//! default hid 185 of 319 pending rows and asked about 134 (133 serious, 1 unrated).
//!
//! ⚠ **The trap.** Severity is self-reported by the model, and
//! [#449](http://localhost:1060/l/default/item/449) measured a prompt asking only for the
//! serious tier moving the serious share 27% → 62% by RE-LABELING. Gating on the word makes the
//! word load-bearing. Two defences: nothing this page renders or sends reaches a pass (the
//! prompt is browse's, and this crate adds no hint, banner or form copy a pass could see), and
//! `urn:iki:gonk:review:depth` reports the serious share of what this run has minted
//! ([`crate::trigger::Status::serious_share_percent`]) so a jump with no model or prompt
//! change is a number a person sees.
//!
//! # The asymmetry the page has to make legible
//!
//! A decision is **kept**: an identical repeat is a no-op, and anything that would change
//! the record without naming it is refused naming what is on file. There is **no Delete on a
//! finding** — declining is how a human removes one, and the decline is the record. Undoing a
//! publication is `delete urn:iki:annotation:{id}`, a separate visible act under the same
//! capability, reached through the annotation itself in the browse face. The cards say so.
//!
//! ★ **Since browse 0.14.0 a decision can be REVISED** (ledger
//! [#653](http://localhost:1060/l/default/item/653)): a later decision names the current one
//! with `revises=` and both are kept. The pending form draws only the words that can START an
//! answer (`decision_words`); the walk ([`crate::walk`]) is where a decline nobody evidently
//! meant is confirmed, withdrawn or reversed. Every decision this module forwards is stamped
//! `made=single` at the door, and a form that names `made` or `batch` is refused.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use ikigai_core::{
    ArgRef, ArgSpec, Capability, Description, Endpoint, Error, InputSource, Invocation, Iri,
    Kernel, Representation, Request, Result, Verb,
};
use serde_json::Value;

use crate::render::{self, element, envelope, wrap};
use crate::web::{self, Web};

/// `urn:iki:gonk:page:queue` — the whole page.
pub const QUEUE_IRI: &str = "urn:iki:gonk:page:queue";
/// Where that page is served, for the header link.
pub const QUEUE_PATH: &str = "/queue";
/// `urn:iki:gonk:fragment:queue` — the queue section alone, for an htmx swap.
pub const ROWS_IRI: &str = "urn:iki:gonk:fragment:queue";
/// Where the fragment is served.
pub const ROWS_PATH: &str = "/queue/rows";
/// `urn:iki:gonk:queue:decide` — one human decision, from a form.
pub const DECIDE_IRI: &str = "urn:iki:gonk:queue:decide";
/// Where the form posts.
pub const DECIDE_PATH: &str = "/queue/decide";
/// `urn:iki:gonk:fragment:queue-depth` — the nav badge, one number and one state word.
pub const BADGE_IRI: &str = "urn:iki:gonk:fragment:queue-depth";
/// Where the badge polls.
pub const BADGE_PATH: &str = "/queue/depth";

/// How often the badge asks, as htmx spells an interval. See [`Badge`] for why it is not
/// one second.
pub const BADGE_EVERY: &str = "10s";

/// The same cadence as arithmetic — the number [`BADGE_RECENT_MS`] is derived from.
///
/// ⚠ Two spellings of one number, because htmx wants `"10s"` and a window wants
/// milliseconds. `tests/queue.rs::the_badge_cadence_has_one_number_in_two_spellings` is what
/// keeps them the same number; nothing else can.
pub const BADGE_EVERY_MS: u64 = 10_000;

/// How long after a pass ENDS the badge still reports that something happened.
///
/// ★ **The window is the poll interval, and that is the whole of the fix for
/// [#469](http://localhost:1060/l/default/item/469).** A depth gauge can only report what is
/// true at the instant it is asked, so a pass that starts and finishes between two polls is
/// invisible to it — which is exactly what happened on the first live run: three seconds of
/// work between two ten-second polls, and the badge read 0 then 0. A window at least as long
/// as the interval makes *"anything since the last poll"* the unit, and then nothing can
/// happen entirely unseen: whatever the phase, at least one poll lands inside the window.
///
/// Twice the interval rather than exactly one, so the afterglow lasts one or two polls and a
/// person who looks up a moment late still sees it.
pub const BADGE_RECENT_MS: u64 = 2 * BADGE_EVERY_MS;

/// ⚠ The guarantee the fix rests on, checked by the COMPILER rather than believed: a window
/// shorter than the interval would let a pass begin and end between two polls and be seen by
/// neither, which is the bug itself.
const _: () = assert!(BADGE_RECENT_MS >= BADGE_EVERY_MS);

/// The event the header's badge asks the Queue page's list to refresh on, when its
/// `depth_rev` has changed — `web/gonk.js` relays it, `web/gonk.xsl` listens for it.
///
/// ★ **One cadence, not two.** The badge already polls; a second `every Ns` on the list
/// would double the server's clock and let the two drift. So the list has no clock of its
/// own: it refreshes when the poll that is already happening brings news, and never
/// otherwise.
pub const NEWS_EVENT: &str = "gonk:news";

/// The finding family's own name — the Sink a decision reaches, and the description the
/// menu is rendered from. Taken one id at a time (`{prefix}{id}`), never guessed.
pub(crate) const FINDING_PREFIX: &str = "urn:iki:finding:";

/// The finding Sink's one-word decline reason (browse 0.10.0). Its WORDS are the contract's
/// ([`one_of_with_meanings`]); only the argument's name is ours.
pub const REASON_ARG: &str = "reason";

/// The one decision a reason word travels with. ⚠ A decision WORD, like the two in
/// [`decision_label`] — the wording table's, not a copy of a set: `ikigai-browse` states the
/// rule in the `reason` summary ("only with decision=decline") and REFUSES a word beside any
/// other decision, so this is what the adapter checks before forwarding one and what the form
/// hangs the picker beside.
pub(crate) const REASONED_DECISION: &str = "decline";

/// The picker's empty first option: "no reason", which browse reads as omitted.
const NO_REASON_LABEL: &str = "why? (optional)";

/// The finding Sink's "real, reproduced" mark (browse 0.16.0, ledger
/// [#696](http://localhost:1060/l/default/item/696)): a human SHOWED the defect happen, and the
/// note says how. An argument NAME; its one word is the contract's `one_of`, never spelled here.
/// ⚠ It travels only with a publish — browse refuses it beside any other decision — so the
/// adapter drops it from any other, as it drops a reason word from a publish.
pub const REPRODUCED_ARG: &str = "reproduced";

/// The decision a reproduction travels with — the wording table's word, like
/// [`REASONED_DECISION`]. Checked against the contract's `decision` set before a form is drawn.
pub(crate) const PUBLISH_DECISION: &str = "publish";

/// The finding Sink's revision argument (browse 0.14.0, ledger
/// [#653](http://localhost:1060/l/default/item/653)): the IRI of the CURRENT decision a new one
/// revises. An argument NAME, like [`REASON_ARG`]; its value is always read off the row's own
/// `decision.iri`, never built here.
pub const REVISES_ARG: &str = "revises";

/// The finding Sink's provenance argument: how a decision was made. ★ **A door stamps it and
/// a form may not send it** — the rule that already governs the ledger's `author`: the single
/// decide stamps [`MADE_SINGLE`], the batch fan-out [`MADE_BATCH`] with the group's key, and
/// `crate::k`'s Sink stamps [`MADE_SINGLE`] on a revision posted from browse's own cards.
pub const MADE_ARG: &str = "made";
/// The batch's group key, beside `made=batch` — the other half of the stamp.
pub const BATCH_ARG: &str = "batch";
/// One finding, one decision. ⚠ Stamped only when the contract's own `made` set declares it
/// (`made_word`): a browse that renamed the word gets NO stamp — a decision whose provenance
/// is not recorded — rather than a word the Sink refuses.
pub const MADE_SINGLE: &str = "single";
/// One of many decided together, under the same rule as [`MADE_SINGLE`].
pub const MADE_BATCH: &str = "batch";

/// `word`, when the finding contract's `made` set declares it — the guard on every stamp.
pub(crate) fn made_word(hub: &Kernel, word: &'static str) -> Option<&'static str> {
    one_of(hub, &finding_iri(PROBE_ID), Verb::Sink, MADE_ARG)
        .filter(|declared| declared.iter().any(|w| w == word))
        .map(|_| word)
}

/// The refusal a form or command gets for naming the provenance itself.
pub(crate) fn provenance_refused(name: &str) -> Error {
    Error::InvalidArgument {
        name: name.to_string(),
        detail: "the door says how a decision was made; a form may not".to_string(),
    }
}

/// ★ **The contract's decision words, split by whether they can START an answer.**
///
/// browse 0.14.0's `decision` set holds the answers a person gives an undecided finding and a
/// word that only WITHDRAWS an answer already on record, refused on an undecided finding. A
/// pending row's form draws one button per word, so offering the second there is offering a
/// click the Sink will refuse. Which word is which is read from the contract — the input's
/// summary defines every word as `word: meaning`, and a word whose meaning names the revision
/// argument (`revises=`) is a revision-only word — never from a list here, so no decision word
/// beyond the wording table's two is spelled in this crate.
///
/// ⚠ When the summary defines no word that way, every word is an answer: the pre-0.14 shape,
/// where a wrong guess costs one refused click (rendered, with the form kept — ledger #657)
/// while a word wrongly withheld would be an answer nobody could give from this page.
pub(crate) struct DecisionWords {
    /// The words a first decision may carry, in contract order.
    pub(crate) answers: Vec<String>,
    /// The words that only revise a decision on record, in contract order.
    pub(crate) revision_only: Vec<String>,
}

/// [`DecisionWords`] for one finding's Sink — `None` exactly when the `decision` menu is.
pub(crate) fn decision_words(hub: &Kernel, iri: &str) -> Option<DecisionWords> {
    let spec = input_spec(hub, iri, Verb::Sink, "decision")?;
    if spec.one_of.is_empty() {
        return None;
    }
    Some(split_decision_words(&spec.summary, &spec.one_of))
}

/// The split itself, over a summary and its set — see [`DecisionWords`].
fn split_decision_words(summary: &str, words: &[String]) -> DecisionWords {
    let needs_revision = format!("{REVISES_ARG}=");
    let mut split = DecisionWords {
        answers: Vec::new(),
        revision_only: Vec::new(),
    };
    for (word, meaning) in words.iter().zip(meanings_by_marker(summary, words)) {
        match meaning {
            Some(text) if text.contains(&needs_revision) => split.revision_only.push(word.clone()),
            _ => split.answers.push(word.clone()),
        }
    }
    split
}

/// What `summary` says each of `words` means, when it defines them as `word: meaning` — the
/// meaning running to the next word's marker, so a summary written as sentences (`a: …. b: …`)
/// reads as well as one separated by `; ` ([`meaning`]'s shape). ⚠ A marker must start a token
/// (the summary's start, or after a space), as in [`meaning`].
fn meanings_by_marker(summary: &str, words: &[String]) -> Vec<Option<String>> {
    let at: Vec<Option<(usize, usize)>> = words
        .iter()
        .map(|word| {
            let marker = format!("{word}: ");
            summary
                .match_indices(&marker)
                .find(|(at, _)| *at == 0 || summary[..*at].ends_with(' '))
                .map(|(at, _)| (at, at + marker.len()))
        })
        .collect();
    at.iter()
        .map(|found| {
            let (_, body) = (*found)?;
            let end = at
                .iter()
                .flatten()
                .map(|(start, _)| *start)
                .filter(|start| *start >= body)
                .min()
                .unwrap_or(summary.len());
            let text = summary[body..end].trim();
            (!text.is_empty()).then(|| text.to_string())
        })
        .collect()
}

/// The machine face this module asks every resource it reads for.
pub(crate) const JSON: &str = "application/json";

/// The shell's slot for the rows — see [`render::chunk`].
const ROWS_SLOT: &str = "rows";

// The row bound — `ROWS`, `MAX_ROWS`, `rows_wanted` — is `crate::rows`, shared with the
// ledger listing so one `?limit` means one thing on both pages (ledger #480).

/// The argument that widens the page: `?severity=all`. ⚠ Its VALUES are not severity words
/// — they name a scope — so the contract's own set is never retyped here.
pub const SCOPE_ARG: &str = "severity";
/// The default scope: the rows whose word is in `gonk.queue.serious`, plus the unrated.
pub const SCOPE_SERIOUS: &str = "serious";
/// Every row, whatever its word.
pub const SCOPE_ALL: &str = "all";

/// An id to read the finding family's CONTRACT through. The id is a position hash in
/// `ikigai-browse` and the description is the template's, identical for every id, so this
/// names no finding and reads nothing from the store — the same trick
/// [`crate::trigger::review_probe_iri`] uses on the review.
pub(crate) const PROBE_ID: &str = "000000000000000000000000";

/// The finding contract's severity set, with every word of the policy checked against it.
///
/// ★ Run by `main` before a door opens, so a `gonk.queue.serious` word the contract does not
/// declare — or a DEFAULT that a browse release has quietly outgrown — is a refusal at start
/// that names both lists, never a queue that silently asks about nothing. The words are never
/// retyped in this crate: `ikigai-browse` owns them, the config default is the one place gonk
/// spells them, and this check is what keeps that spelling honest.
///
/// # Errors
///
/// When the contract cannot be read (this server composes browse itself, so that is a bug or
/// a changed contract), or a word is not in it.
pub fn check_serious(
    hub: &Kernel,
    policy: &crate::config::QueuePolicy,
) -> std::result::Result<Vec<String>, String> {
    let iri = finding_iri(PROBE_ID);
    let Some(declared) = one_of(hub, &iri, Verb::Sink, "severity") else {
        return Err(format!(
            "`{iri}` does not declare a closed `severity` set for Sink, so gonk.queue.serious \
             (`{}`) cannot be checked against it and the Queue page could render no decision \
             form. This server composes ikigai-browse itself, so this is a changed contract \
             or a bug, not a configuration to fix",
            policy.serious.join(",")
        ));
    };
    for word in &policy.serious {
        if !declared.contains(word) {
            return Err(format!(
                "gonk.queue.serious names `{word}`, which the finding contract does not \
                 declare: its severities are {}. The set lives in ikigai-browse and is read \
                 from the contract{}",
                declared.join(", "),
                if policy.configured {
                    "; spell one of those".to_string()
                } else {
                    format!(
                        ". No line is written, so the DEFAULT this build ships \
                         (`{}`) is what has gone stale — report it, and set the line to \
                         run meanwhile",
                        crate::config::DEFAULT_QUEUE_SERIOUS
                    )
                }
            ));
        }
    }
    Ok(declared)
}

/// The declared severities the policy leaves out — what the gate does not ask about, and the
/// complement the browse arc's file-page `proposals=` argument will take (see
/// [`crate::k`]'s seam).
pub fn other_severities(declared: &[String], policy: &crate::config::QueuePolicy) -> Vec<String> {
    declared
        .iter()
        .filter(|word| !policy.is_serious(word))
        .cloned()
        .collect()
}

/// The words gonk sends browse as `proposals=`: the contract's own severity set less the
/// configured serious words — read from the contract at call time, so a browse release that
/// renames a word changes what is sent without anything here being edited. `None` when the
/// contract cannot be read, and the caller sends nothing rather than a guess (ledger #496).
pub fn proposal_words(hub: &Kernel, policy: &crate::config::QueuePolicy) -> Option<Vec<String>> {
    one_of(hub, &finding_iri(PROBE_ID), Verb::Sink, "severity")
        .map(|declared| other_severities(&declared, policy))
}

// ------------------------------------------------------------------ the contract

/// The closed set a resource's own contract declares for one argument of one verb — the
/// ONLY source of a menu's options in this module.
///
/// `None` for five reasons, in the order the body rules them out. Every caller treats
/// `None` the same way — "do not render a menu", never "use the usual list" — so the code
/// cannot act on the difference, and the list is for the person holding a card that has no
/// form and wanting to know which thing is missing.
///
/// 1. `iri` is not a well-formed IRI. A bug on this side; it says nothing about the
///    resource, which was never asked.
/// 2. **It does not resolve.** Nothing is bound there, or what is bound does not answer
///    `Meta` — either way the kernel has no description to hand back at all. The resource
///    is ABSENT.
/// 3. **It resolves and does not answer that verb.** The endpoint is present and describes
///    itself; `verb` is simply not among the verbs it lists. The resource is PRESENT and
///    answers a different question. ⚠ This is not "declares no [`ikigai_core::ActionSpec`]" — an
///    endpoint that answers the verb but authors flat gets a spec synthesized from its own
///    `inputs`, so a missing per-verb spec never reaches here. ⚠ And `Verb::Meta` is
///    filtered out of `action_specs()` upstream, so asking for it is `None` whatever the
///    contract says.
/// 4. It answers the verb and names no such input.
/// 5. It names the input and leaves it open-valued. A contract saying "any string" — a
///    decision, not an omission, and the reason this collapses to `None` with the rest is
///    that an open-valued input has no menu to draw either.
pub fn one_of(hub: &Kernel, iri: &str, verb: Verb, argument: &str) -> Option<Vec<String>> {
    let values = input_spec(hub, iri, verb, argument)?.one_of;
    (!values.is_empty()).then_some(values)
}

/// One declared input of one verb, whole — [`one_of`]'s first four `None`s, and the
/// summary beside the set for a caller that wants what the words MEAN.
fn input_spec(hub: &Kernel, iri: &str, verb: Verb, argument: &str) -> Option<ArgSpec> {
    let target = Iri::parse(iri).ok()?;
    hub.describe(&target)?
        .action_specs()
        .into_iter()
        .find(|spec| spec.verb == verb)?
        .inputs
        .into_iter()
        .find(|input| input.name == argument)
}

/// The contract's closed set for `argument`, each word paired with what the input's own
/// summary says it means — `None` exactly when [`one_of`] is.
///
/// ★ The meanings are READ, not held: `ikigai-browse` builds the `reason` summary as
/// `…. word: meaning; word: meaning; ….` from the same constant as the set, so a word it adds
/// arrives here with its definition. A summary that does not follow that shape costs only the
/// hint — each word keeps its place in the menu with no meaning attached (`meaning`).
pub fn one_of_with_meanings(
    hub: &Kernel,
    iri: &str,
    verb: Verb,
    argument: &str,
) -> Option<Vec<(String, Option<String>)>> {
    let spec = input_spec(hub, iri, verb, argument)?;
    let words: Vec<(String, Option<String>)> = spec
        .one_of
        .iter()
        .map(|word| (word.clone(), meaning(&spec.summary, word)))
        .collect();
    (!words.is_empty()).then_some(words)
}

/// What `summary` says `word` means, when it says so as `word: meaning` ended by `; ` or by
/// the summary's own end. ⚠ The word must start a token (the start, or after a space), so a
/// word that ends another — or the prose before the list — is not read as a definition.
fn meaning(summary: &str, word: &str) -> Option<String> {
    let marker = format!("{word}: ");
    let (at, _) = summary
        .match_indices(&marker)
        .find(|(at, _)| *at == 0 || summary[..*at].ends_with(' '))?;
    let rest = &summary[at + marker.len()..];
    let text = rest[..rest.find("; ").unwrap_or(rest.len())]
        .trim()
        .trim_end_matches('.')
        .trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// The findings resource for one root.
pub(crate) fn findings_iri(root: &str) -> String {
    format!("urn:repo:{root}:findings")
}

/// One finding's own resource.
pub(crate) fn finding_iri(id: &str) -> String {
    format!("{FINDING_PREFIX}{id}")
}

/// Whether this capability may decide — the token `urn:iki:finding:{id}`'s Sink declares.
///
/// Presentation only: the Sink enforces it whatever this page shows, and
/// [`Decide`] declares it too, so the kernel refuses before dispatch. A wrong answer here
/// costs a misdrawn page, never an unauthorized decision.
///
/// It is still worth asking, and for two things rather than one: whether a decision form is
/// drawn on a card at all, and — when it is not — whether the list carries the `read-only`
/// posture that NAMES the grant a caller is missing. Without the second, a reader holding
/// only a read grant gets a queue of findings, no buttons, and nothing on the page saying
/// why; the layers that actually enforce this refuse at submit time, which is too late to
/// be an explanation.
pub(crate) fn can_decide(capability: &Capability) -> bool {
    crate::admit::offers(capability, ikigai_browse::CAP_ANNOTATE)
}

/// Whether the header should carry a Queue link for this caller.
///
/// ★ Both halves, and the second is easy to forget: a caller must be able to DECIDE
/// (ledger #444 settled that — "a link to a page of things you cannot decide is worse than no
/// link") **and** there must be a repository it may read, or the page behind the link is a
/// refusal with a nav entry pointing at it.
pub(crate) fn offers_queue(web: &Web, capability: &Capability) -> bool {
    can_decide(capability) && !crate::k::readable_roots(web, capability).is_empty()
}

// ---------------------------------------------------------------------- the page

/// `urn:iki:gonk:page:queue` and `urn:iki:gonk:fragment:queue`.
pub struct QueuePage {
    pub web: Arc<Web>,
    /// `false` renders the whole page; `true` renders the queue section alone.
    pub fragment: bool,
}

/// What one root's read answered.
enum Rows {
    /// The rows, in the order the resource returned them (already triage order).
    Got(Vec<Value>),
    /// The read was refused or failed, with the reason as the resource stated it.
    Failed(String),
}

/// ★ **What a refused form carried, drawn back into the page** (ledger
/// [#657](http://localhost:1060/l/default/item/657)). A refusal re-renders the section, and a
/// section re-rendered from the source alone replaces the form the person was filling in —
/// every choice made on it, gone, with nothing stored to bring it back. So the refusing
/// adapter hands its submission to the render, which draws it into the one form it came
/// from. `Nothing` on every read and on every write that was applied: those render from the
/// source, so the page never shows a decision the store did not record.
#[derive(Clone, Copy, Default)]
pub(crate) enum Echo<'a> {
    #[default]
    Nothing,
    /// A refused batch ([`crate::batch::Submitted`]).
    Batch(&'a crate::batch::Submitted),
    /// A refused single decision ([`Kept`]).
    Decide(&'a Kept),
}

/// What a refused single decision carried — the finding's form drawn back with it.
pub(crate) struct Kept {
    pub(crate) id: String,
    pub(crate) severity: Option<String>,
    pub(crate) reason: Option<String>,
    pub(crate) note: Option<String>,
    /// Whether the "reproduced" box was ticked (ledger #696).
    pub(crate) reproduced: bool,
    /// Whether the refused form was the reproduction form on a PUBLISHED finding — it comes
    /// back open, with the note, rather than as an undecided row's decision form.
    pub(crate) revising: bool,
    /// The refusal, marked on the finding's own row as well as in the flash.
    pub(crate) problem: String,
}

/// What narrows a rendering: the three values both entrances agree on.
#[derive(Default)]
pub(crate) struct Params {
    /// Which part of the pipeline — validated against the findings contract, not here.
    pub(crate) state: Option<String>,
    /// One configured root, or every readable one.
    pub(crate) repo: Option<String>,
    /// How many rows to draw.
    pub(crate) limit: Option<String>,
    /// [`SCOPE_SERIOUS`] (the default) or [`SCOPE_ALL`] — the `severity` argument.
    pub(crate) scope: Option<String>,
    /// A group kind (ledger #506): the batch view instead of the rows — validated against
    /// the findings contract's own `group` set, never against a list here.
    pub(crate) group: Option<String>,
    /// [`crate::walk::WALK`] (ledger #653): the walk over unconfirmed declines instead of the
    /// rows — validated against the findings contract's own `summary` set.
    pub(crate) summary: Option<String>,
    /// [`crate::verdict::SHOW`] lists the undecided rows the judge refuted, which the Queue and
    /// the batch views leave out by default (ledger #704) — [`crate::verdict::refuted_arg`].
    pub(crate) refuted: Option<String>,
}

impl Params {
    /// From a Source's query arguments.
    fn from(inv: &Invocation<'_>) -> Result<Params> {
        let arg = |name: &str| -> Result<Option<String>> {
            Ok(inv.optional_str(name)?.map(str::to_string))
        };
        Ok(Params {
            state: arg("state")?,
            repo: arg("repo")?,
            limit: arg("limit")?,
            scope: arg(SCOPE_ARG)?,
            group: arg(crate::batch::GROUP_ARG)?,
            summary: arg(crate::walk::SUMMARY_ARG)?,
            refuted: crate::verdict::refuted_arg()
                .map(arg)
                .transpose()?
                .flatten(),
        })
    }
}

/// Which rows the page asks about: `?severity=serious` (the default, the configured set) or
/// `?severity=all`.
pub(crate) fn scope_wanted(asked: Option<&str>) -> Result<&'static str> {
    match asked.map(str::trim) {
        None | Some("") | Some(SCOPE_SERIOUS) => Ok(SCOPE_SERIOUS),
        Some(SCOPE_ALL) => Ok(SCOPE_ALL),
        Some(other) => Err(Error::InvalidArgument {
            name: SCOPE_ARG.to_string(),
            detail: format!(
                "`{other}`: `{SCOPE_SERIOUS}` (the set `gonk.queue.serious` names — what the \
                 page asks a human about) or `{SCOPE_ALL}` (every severity)"
            ),
        }),
    }
}

/// The request for one root's findings with one narrowing argument (`state=…`, `group=…`,
/// `summary=…`), in the machine face.
fn findings_request(
    root: &str,
    (name, value): (&str, &str),
) -> std::result::Result<Request, String> {
    let iri = findings_iri(root);
    let target = Iri::parse(&iri).map_err(|_| format!("`{iri}` is not an IRI"))?;
    Ok(Request::new(Verb::Source, target)
        .with_arg("as", ArgRef::Inline(JSON.as_bytes().to_vec()))
        .with_arg(name, ArgRef::Inline(value.as_bytes().to_vec())))
}

// ------------------------------------------------------------------ the shared reads

/// How many roots' findings are read AT ONCE when several must be read (ledger
/// [#947](http://localhost:1060/l/default/item/947)).
///
/// ⚠ Each read is CPU work in the store, not waiting: `ikigai-browse` 0.18.0's findings listing
/// loads every finding in the archive and keeps one repository's (`list_findings`), so on the
/// live dataset a read cost ~0.85 s whether the root had 855 findings or none, and 48 roots
/// read one after another took 41 s. Eight at a time took a cold read of all 48 to 13 s; the
/// reads share the store, so more workers buy less each.
pub const PARALLEL_READS: usize = 8;

/// One memo slot: `(root, the capability's scopes, the narrowing argument as name=value)`.
type Slot = (String, String, String);

/// What a slot holds: the root's epoch when the read started, what it answered, and the
/// wall-clock time the read started — the age the badge states when it answers from a slot
/// whose epoch has moved (ledger [#4138](http://localhost:1060/l/default/item/4138)).
type Held = (u64, Arc<Value>, std::time::SystemTime);

/// What one root's read answered: the parsed JSON, shared with [`Reads`], or why not.
pub(crate) type Answer = std::result::Result<Arc<Value>, String>;

/// ★ **The Queue's findings reads, shared by every view of it and the header badge** (ledger
/// [#947](http://localhost:1060/l/default/item/947)) — held in [`crate::watch::Epochs`], so it
/// exists exactly where something says when a root moved.
///
/// Per root, capability and narrowing argument, what the last read answered and the root's
/// epoch when it STARTED. A read is answered from here while that epoch has not moved — no
/// file change the watch cut, no write through the browse family or the store's door that could
/// reach browse's graph (ledger [#667](http://localhost:1060/l/default/item/667), which this
/// generalizes from the badge's counts to the answers themselves). So the page, its batch and
/// walk views and the badge are views of one memo: a page opened after a poll reads nothing
/// that has not moved.
///
/// ★ **Why a memo and not the kernel's cache.** A findings read reads a graph the browse
/// family writes, so the store answers it `Expiry::Always` and that propagates into anything
/// composed over it ([`crate::watch`]'s header): the kernel cannot hold it under a golden
/// thread without this crate re-declaring a dependency's freshness. The epochs ARE this
/// server's thread for these answers — moved by every event that cuts what a findings listing
/// depends on — and the memo is what hangs from them.
///
/// ★ **One read per slot at a time.** A request that needs a slot another request is reading
/// waits for that read and takes its answer, so a poll arriving during a page render — or two
/// tabs, or a page left loading after the person navigated away — never starts a second copy
/// of the same read.
///
/// ⚠ What it cannot see, stated: a write to the dataset by something that is none of this
/// server's doors (there is none in production — gonk is the one process holding the store),
/// and a PR finding's supersession, which `ikigai-browse` decides from `gh pr diff` on every
/// read: that is a network fact no watch reports, so a PR finding's state is as fresh as its
/// root's last epoch move. Both were already true of the badge's counts.
#[derive(Default)]
pub struct Reads {
    memo: Mutex<HashMap<Slot, Held>>,
    flights: Mutex<HashMap<Slot, Arc<tokio::sync::Mutex<()>>>>,
    /// The slots a background recount is reading now ([`read_answers_or_last`]), so a poll
    /// that arrives during one starts no second.
    refreshing: Mutex<HashSet<Slot>>,
    /// The decision page's own background reads ([`decision_input`], ledger #5269).
    decision: Mutex<DecisionReads>,
    /// What bounds those reads to [`PARALLEL_READS`] at once, however many loads ask.
    decision_permits: std::sync::OnceLock<Arc<tokio::sync::Semaphore>>,
}

/// The decision page's reads of roots the memo cannot answer: a root never read under a grant,
/// a root the platform watch refused (no epoch), and a root whose last read failed.
#[derive(Default)]
struct DecisionReads {
    /// Each slot being read now, and where its answer lands: one read per slot at a time,
    /// whichever load started it.
    running: HashMap<Slot, tokio::sync::watch::Receiver<Option<Answer>>>,
    /// What a read the memo does not keep ended with (a failure, or any answer for a root with
    /// no epoch).
    ///
    /// ★ What bounds it: an entry older than [`DECISION_SETTLED_FOR`] is dropped when any read
    /// ends ([`DecisionReads::prune`]) unless its slot is being read now or the memo still holds
    /// the slot's last answer (a root counted once whose later read failed: the entry is what
    /// says that count is old). So it never holds more slots than the memo holds, plus those
    /// whose read ended within the last [`DECISION_SETTLED_FOR`], plus those running (at most
    /// one per slot); slots of sessions and grants that are gone leave with time.
    ended: HashMap<Slot, Ended>,
    /// Moves every time a read ends.
    generation: u64,
}

/// How the decision page's last read of a slot ended, when the memo does not keep it.
#[derive(Clone)]
struct Ended {
    at: std::time::Instant,
    answer: Answer,
    /// Moves each time a read ends: what the change token says of it.
    generation: u64,
    /// The root's epoch when that read started: a read that failed is tried again once the
    /// epoch has moved past it.
    epoch: Option<u64>,
}

impl Ended {
    /// Whether this ending still answers for the root, now at `epoch`: younger than
    /// [`DECISION_SETTLED_FOR`], and read at the epoch the root still has.
    fn settles(&self, epoch: Option<u64>) -> bool {
        self.at.elapsed() < DECISION_SETTLED_FOR && self.epoch == epoch
    }
}

impl DecisionReads {
    /// Drop the endings that no longer matter (see [`DecisionReads::ended`]).
    fn prune(&mut self, memo: &Reads) {
        let running = &self.running;
        self.ended.retain(|slot, ended| {
            ended.at.elapsed() < DECISION_SETTLED_FOR
                || running.contains_key(slot)
                || memo.last(slot).is_some()
        });
    }
}

impl std::fmt::Debug for Reads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let held = self.memo.lock().map(|m| m.len()).unwrap_or(0);
        f.debug_struct("Reads").field("held", &held).finish()
    }
}

impl Reads {
    /// What `slot` holds when it was read at `epoch`.
    fn hit(&self, slot: &Slot, epoch: u64) -> Option<Arc<Value>> {
        let memo = self.memo.lock().ok()?;
        memo.get(slot)
            .filter(|(read_at, _, _)| *read_at == epoch)
            .map(|(_, answer, _)| Arc::clone(answer))
    }

    /// What `slot` last answered, whatever epoch it was read at, and when that read started.
    fn last(&self, slot: &Slot) -> Option<(Arc<Value>, std::time::SystemTime)> {
        let memo = self.memo.lock().ok()?;
        memo.get(slot)
            .map(|(_, answer, at)| (Arc::clone(answer), *at))
    }

    fn keep(&self, slot: Slot, epoch: u64, answer: Arc<Value>, at: std::time::SystemTime) {
        if let Ok(mut memo) = self.memo.lock() {
            memo.insert(slot, (epoch, answer, at));
        }
    }

    /// Mark the slots in `slots` that no recount is reading yet as being read, and return
    /// them; the caller must [`Self::refreshed`] them when its recount ends.
    fn start_refresh(&self, slots: Vec<Slot>) -> Vec<Slot> {
        let mut refreshing = self.refreshing.lock().unwrap_or_else(|e| e.into_inner());
        slots
            .into_iter()
            .filter(|slot| refreshing.insert(slot.clone()))
            .collect()
    }

    fn refreshed(&self, slots: &[Slot]) {
        let mut refreshing = self.refreshing.lock().unwrap_or_else(|e| e.into_inner());
        for slot in slots {
            refreshing.remove(slot);
        }
    }

    /// The lock one slot's read holds.
    fn flight(&self, slot: &Slot) -> Arc<tokio::sync::Mutex<()>> {
        let mut flights = self.flights.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(flights.entry(slot.clone()).or_default())
    }
}

/// The capability as a memo key: its scopes in order, or `*` for an unscoped one.
///
/// ★ Keyed on the capability's SCOPES as well as the root, as the kernel's own cache is keyed
/// on its fingerprint: a root one caller may read and another may not must never answer the
/// second from the first's read. Bounded in practice by the grants this server mints.
fn scopes_key(inv: &Invocation<'_>) -> String {
    match inv.capability.scopes() {
        Some(scopes) => scopes.iter().cloned().collect::<Vec<_>>().join("\n"),
        None => "*".to_string(),
    }
}

/// Read `roots`' findings narrowed by `arg` under the CALLER's capability — every view of the
/// Queue and the badge read through here. In `roots`' order.
///
/// A root whose epoch has not moved since this capability last read it with this argument is
/// answered from [`Reads`]; the rest are read [`PARALLEL_READS`] at a time, each under its
/// slot's lock. With no [`crate::watch::Epochs`] (an unwatched server) nothing is held and
/// every root is read, as before — the only honest thing when nothing would say a root moved.
///
/// ⚠ The reads go to the hub directly — `web.hub.issue(…, inv.capability)`, which is exactly
/// what the HTTP door's forwarding space does with a page's sub-request — so that each can run
/// on a runtime worker of its own. What that costs: they are not recorded as dependencies of
/// the page's invocation, and they do not appear under it in a trace. No Queue view caches
/// (the door admits nothing to a cache), so the first costs nothing today.
pub(crate) async fn read_answers(
    web: &Web,
    inv: &Invocation<'_>,
    roots: &[String],
    arg: (&str, &str),
) -> Vec<(String, Answer)> {
    let key = scopes_key(inv);
    let narrowed = format!("{}={}", arg.0, arg.1);
    let slot = |root: &str| (root.to_string(), key.clone(), narrowed.clone());
    let epochs = web.epochs.clone();
    let mut out: Vec<Option<Answer>> = roots
        .iter()
        .map(|root| {
            let epochs = epochs.as_deref()?;
            epochs.reads.hit(&slot(root), epochs.stamp(root)?).map(Ok)
        })
        .collect();
    let missing: Vec<usize> = (0..roots.len()).filter(|&i| out[i].is_none()).collect();
    let jobs = missing
        .iter()
        .map(|&i| (slot(&roots[i]), findings_request(&roots[i], arg)))
        .collect();
    let read = read_slots(Arc::clone(&web.hub), inv.capability.clone(), epochs, jobs).await;
    for (i, answer) in missing.into_iter().zip(read) {
        out[i] = Some(answer);
    }
    roots
        .iter()
        .cloned()
        .zip(
            out.into_iter()
                .map(|answer| answer.expect("every root read or held")),
        )
        .collect()
}

/// Read each job's slot through [`read_through`], [`PARALLEL_READS`] at a time, in order.
///
/// Every argument is owned, so a background recount ([`read_answers_or_last`]) can run it on a
/// task of its own after the poll that started it has answered.
async fn read_slots(
    hub: Arc<Kernel>,
    capability: Capability,
    epochs: Option<Arc<crate::watch::Epochs>>,
    jobs: Vec<(Slot, std::result::Result<Request, String>)>,
) -> Vec<Answer> {
    let mut out = Vec::with_capacity(jobs.len());
    let runtime = tokio::runtime::Handle::try_current().ok();
    let mut jobs = jobs.into_iter().peekable();
    while jobs.peek().is_some() {
        let reads: Vec<_> = jobs
            .by_ref()
            .take(PARALLEL_READS)
            .map(|(slot, request)| {
                read_through(
                    Arc::clone(&hub),
                    capability.clone(),
                    epochs.clone(),
                    slot,
                    request,
                )
            })
            .collect();
        match &runtime {
            // ★ Spawned, so the reads run on different workers at once: each is synchronous
            // CPU work inside the store, and futures joined on one task would take turns.
            Some(runtime) => {
                let spawned: Vec<_> = reads.into_iter().map(|read| runtime.spawn(read)).collect();
                for handle in spawned {
                    out.push(
                        handle.await.unwrap_or_else(|e| {
                            Err(format!("the findings read did not finish: {e}"))
                        }),
                    );
                }
            }
            // No runtime (an embedding that drives the kernel with its own executor, and the
            // in-process tests): one at a time, the same reads.
            None => {
                for read in reads {
                    out.push(read.await);
                }
            }
        }
    }
    out
}

/// ★★ **[`read_answers`] for the badge: a root whose epoch has moved is answered from what it
/// last answered while a recount runs in the background** (ledger
/// [#4138](http://localhost:1060/l/default/item/4138)) — stale-while-revalidate. Also returns
/// when the OLDEST answer given that way was read, which the badge states as its age; `None`
/// when every answer is current.
///
/// Several events move every root's epoch at once — a write through the store's door that
/// can reach browse's graph, a browse write naming no root, a decision on a finding id no
/// listing has taught the epochs, a change to the set of roots — and with [`read_answers`]
/// the next poll then re-read every readable root before it answered: ~0.85 s a root on the
/// live dataset, [`PARALLEL_READS`] at a time, the 19 s outliers in the door log. Now that poll
/// answers at once from the last count and says how old it is; the recount lands in
/// [`Reads`] for the next poll, the Queue page and every other caller of the memo.
///
/// ⚠ What it still reads before answering, stated:
///
/// - a root it has NEVER read under this capability and argument (a cold badge): there is no
///   last count to answer from, and a count that left the root out would be a wrong number
///   rather than an old one;
/// - every moved root when there is no tokio runtime to recount on (the in-process tests and
///   an embedding with its own executor): nothing would run a background recount, so it reads
///   now, exactly as [`read_answers`] does.
///
/// A recount that fails is not kept ([`read_through`]), so the last answer goes on being
/// served — older each poll, and saying so — and the next poll starts another recount.
async fn read_answers_or_last(
    web: &Web,
    inv: &Invocation<'_>,
    roots: &[String],
    arg: (&str, &str),
) -> (Vec<(String, Answer)>, Option<std::time::SystemTime>) {
    let (Some(epochs), Ok(runtime)) = (web.epochs.clone(), tokio::runtime::Handle::try_current())
    else {
        return (read_answers(web, inv, roots, arg).await, None);
    };
    let key = scopes_key(inv);
    let narrowed = format!("{}={}", arg.0, arg.1);
    let slot = |root: &str| (root.to_string(), key.clone(), narrowed.clone());
    let mut oldest: Option<std::time::SystemTime> = None;
    let mut stale = Vec::new();
    let mut out: Vec<Option<Answer>> = Vec::with_capacity(roots.len());
    for root in roots {
        let slot = slot(root);
        let Some(stamp) = epochs.stamp(root) else {
            out.push(None);
            continue;
        };
        if let Some(answer) = epochs.reads.hit(&slot, stamp) {
            out.push(Some(Ok(answer)));
        } else if let Some((answer, at)) = epochs.reads.last(&slot) {
            oldest = Some(oldest.map_or(at, |o| o.min(at)));
            stale.push((slot, findings_request(root, arg)));
            out.push(Some(Ok(answer)));
        } else {
            out.push(None);
        }
    }
    // The recount, on a task of its own: the poll does not wait for it.
    let starting = epochs
        .reads
        .start_refresh(stale.iter().map(|(slot, _)| slot.clone()).collect());
    if !starting.is_empty() {
        let jobs: Vec<_> = stale
            .into_iter()
            .filter(|(slot, _)| starting.contains(slot))
            .collect();
        let (hub, capability, held) = (
            Arc::clone(&web.hub),
            inv.capability.clone(),
            Arc::clone(&epochs),
        );
        runtime.spawn(async move {
            // Released however the recount ends, a panic included.
            struct Refreshed(Arc<crate::watch::Epochs>, Vec<Slot>);
            impl Drop for Refreshed {
                fn drop(&mut self) {
                    self.0.reads.refreshed(&self.1);
                }
            }
            let _refreshed = Refreshed(Arc::clone(&held), starting);
            read_slots(hub, capability, Some(held), jobs).await;
        });
    }
    // What has no last answer (a cold root, or one the epochs do not hold) is read now.
    let cold: Vec<String> = roots
        .iter()
        .zip(&out)
        .filter(|(_, answer)| answer.is_none())
        .map(|(root, _)| root.clone())
        .collect();
    let mut read = read_answers(web, inv, &cold, arg).await.into_iter();
    let answers = roots
        .iter()
        .cloned()
        .zip(out)
        .map(|(root, answer)| {
            let answer = answer.unwrap_or_else(|| {
                read.next()
                    .map(|(_, answer)| answer)
                    .expect("every cold root read")
            });
            (root, answer)
        })
        .collect();
    (answers, oldest)
}

/// [`read_answers`] for one root.
pub(crate) async fn read_answer(
    web: &Web,
    inv: &Invocation<'_>,
    root: &str,
    arg: (&str, &str),
) -> Answer {
    let roots = [root.to_string()];
    let mut answers = read_answers(web, inv, &roots, arg).await;
    answers
        .pop()
        .map(|(_, answer)| answer)
        .expect("one root, one answer")
}

/// The rows of `roots`' findings at `state` — the page's listing.
async fn read_rows(
    web: &Web,
    inv: &Invocation<'_>,
    roots: &[String],
    state: &str,
) -> Vec<(String, Rows)> {
    read_answers(web, inv, roots, ("state", state))
        .await
        .into_iter()
        .map(|(root, answer)| {
            let rows = match answer.as_deref() {
                // A copy the page may narrow; the memo keeps what the resource answered.
                Ok(Value::Array(rows)) => Rows::Got(rows.clone()),
                Ok(_) => Rows::Failed(format!(
                    "`{}` answered something that is not a JSON array of findings",
                    findings_iri(&root)
                )),
                Err(why) => Rows::Failed(why.clone()),
            };
            (root, rows)
        })
        .collect()
}

/// One slot's read: under the slot's lock, answered from the memo if the read another request
/// was making when this one arrived is still current, else read from the hub and kept.
///
/// ★ The epoch is taken BEFORE the read, so a write that lands during it leaves the answer
/// stamped stale and the next request reads again. A refused or failed read is never kept:
/// refusal is a fact about the caller, and it is cheap.
async fn read_through(
    hub: Arc<Kernel>,
    capability: Capability,
    epochs: Option<Arc<crate::watch::Epochs>>,
    slot: Slot,
    request: std::result::Result<Request, String>,
) -> Answer {
    let request = request?;
    let root = slot.0.clone();
    // Group and walk summaries have their own envelopes and cannot be paged.
    let read = || async {
        if request.args.contains_key("state") {
            let mut rows = crate::findings_pages::read(&hub, &capability, request.clone()).await?;
            crate::findings_pages::triage(&hub, &mut rows)?;
            Ok(Arc::new(Value::Array(rows)))
        } else {
            let answer = hub
                .issue(request.clone(), &capability)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::from_slice::<Value>(&answer.bytes)
                .map(Arc::new)
                .map_err(|_| {
                    format!(
                        "`{}` answered something that is not JSON",
                        findings_iri(&root)
                    )
                })
        }
    };
    let Some(epochs) = epochs.filter(|e| e.stamp(&root).is_some()) else {
        return read().await;
    };
    let flight = epochs.reads.flight(&slot);
    let _reading = flight.lock().await;
    let stamp = epochs.stamp(&root).expect("a root the epochs hold");
    if let Some(answer) = epochs.reads.hit(&slot, stamp) {
        return Ok(answer);
    }
    let started = std::time::SystemTime::now();
    let answer = read().await?;
    // A listing teaches the epochs which root a finding id belongs to, so a decision that
    // names only the id moves only its root.
    if let Value::Array(rows) = answer.as_ref() {
        epochs.learn(
            &root,
            rows.iter()
                .filter_map(|row| row.get("id").and_then(Value::as_str)),
        );
    }
    epochs.reads.keep(slot, stamp, Arc::clone(&answer), started);
    Ok(answer)
}

/// Whether a human has already answered this row — a published or declined finding carries
/// its decision, and the gate does not apply to it.
pub(crate) fn decided(row: &Value) -> bool {
    row.get("decision").is_some_and(|d| !d.is_null())
}

/// The severity word the gate reads for one row: the human's override when a decision set
/// one, else the model's proposal, else nothing.
///
/// ⚠ `effective_severity` already falls back to `severity` on browse's side, so the second
/// arm is belt-and-braces for a row that omits the derived field — and the comment is the
/// point: the gate reads the EFFECTIVE word, so a human re-rating is what decides once one
/// exists. Today none does (0 of 371 pending rows differed on 2026-09-21).
pub(crate) fn rated(row: &Value) -> Option<&str> {
    row.get("effective_severity")
        .and_then(Value::as_str)
        .or_else(|| row.get("severity").and_then(Value::as_str))
}

/// What is waiting for a human across the readable roots, split the way the page splits it.
struct Counts {
    /// Rows the default page asks about AND shows: serious or unrated, and not hidden by the
    /// judge's verdict (ledger #704).
    serious: usize,
    /// Rows the serious gate admits and the verdict hides — waiting, not counted in
    /// `serious`, and NAMED in the tooltip so the number never drops in silence.
    judged_out: usize,
    /// Rows it only counts.
    other: usize,
    /// Judge verdicts on file across every pending row — what tells the list a verdict has
    /// ARRIVED (ledger #702 item 5). A verdict that refutes nothing moves none of the counts
    /// above and still reorders the list and labels its row. Never drawn; only the revision
    /// carries it.
    verdicts: usize,
    /// Roots whose findings could not be read under this caller.
    refused: usize,
    /// When the oldest of the answers counted was read, when one was a root's LAST answer
    /// given while a recount runs (ledger #4138, [`read_answers_or_last`]); `None` when every
    /// answer counted is current.
    counted_at: Option<std::time::SystemTime>,
}

impl Counts {
    /// The badge's half of the tooltip.
    fn sentence(&self) -> String {
        let mut out = format!(
            "{} serious finding{} waiting for a decision, {} other{} minted and not queued.",
            self.serious,
            if self.serious == 1 { "" } else { "s" },
            self.other,
            if self.other == 1 { "" } else { "s" },
        );
        if self.judged_out > 0 {
            out.push_str(&crate::verdict::badge_clause(self.judged_out));
        }
        if self.refused > 0 {
            out.push_str(&format!(
                " ({} repositor{} could not be read.)",
                self.refused,
                if self.refused == 1 { "y" } else { "ies" }
            ));
        }
        if let Some(at) = self.counted_at {
            let age = std::time::SystemTime::now()
                .duration_since(at)
                .unwrap_or_default();
            out.push_str(&format!(
                " Counted {} ago; a recount is running.",
                age_words(age)
            ));
        }
        out
    }
}

/// An age in the badge's words: `under a second`, `12 s`, `3 min`, `2 h`.
fn age_words(age: std::time::Duration) -> String {
    match age.as_secs() {
        0 => "under a second".to_string(),
        s @ 1..=59 => format!("{s} s"),
        s @ 60..=3599 => format!("{} min", s / 60),
        s => format!("{} h", s / 3600),
    }
}

/// Count the pending findings this caller may read, under the configured policy.
///
/// The rows come from [`read_answers`], so a poll after no change reads nothing and a root that
/// moved is re-read alone (ledger [#667](http://localhost:1060/l/default/item/667)) — and the
/// Queue page reads the same memo, so the badge and the page never read one root twice for
/// one change (ledger [#947](http://localhost:1060/l/default/item/947)). The counting itself
/// is a filter over rows already in hand: microseconds, so it is redone per poll rather than
/// held beside the rows as a second copy of the same fact.
async fn pending_counts(web: &Web, inv: &Invocation<'_>) -> Counts {
    let mut counts = Counts {
        serious: 0,
        judged_out: 0,
        other: 0,
        verdicts: 0,
        refused: 0,
        counted_at: None,
    };
    let roots = crate::k::readable_roots(web, inv.capability);
    // ★ The badge answers from each moved root's last rows while a recount runs (ledger
    // #4138); the Queue page still reads before it answers, so a list is never older than
    // what its reader asked for.
    let (answers, counted_at) = read_answers_or_last(web, inv, &roots, ("state", "pending")).await;
    counts.counted_at = counted_at;
    for (_, answer) in answers {
        let Some(rows) = answer.as_deref().ok().and_then(Value::as_array) else {
            counts.refused += 1;
            continue;
        };
        let queued: Vec<&Value> = rows
            .iter()
            .filter(|row| web.queue.queues(rated(row)))
            .collect();
        // ★ The verdict filter (ledger #704) on the rows this read already holds.
        let judged_out = queued
            .iter()
            .filter(|row| crate::verdict::hidden_by_default(row, decided(row)))
            .count();
        counts.serious += queued.len() - judged_out;
        counts.judged_out += judged_out;
        counts.other += rows.len() - queued.len();
        // Every pending row, not only the queued: `severity=all` lists the rest.
        counts.verdicts += rows.iter().map(crate::verdict::verdicts_on).sum::<usize>();
    }
    counts
}

// ------------------------------------------------ the decision page's Queue part (ledger #5269)

/// How long the decision page waits for a root the memo cannot answer yet.
pub(crate) const DECISION_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// How long the decision page answers a root from how its last read ended, when the memo does
/// not keep that answer (a failure, or a root with no epoch), before it reads the root again.
pub(crate) const DECISION_SETTLED_FOR: std::time::Duration = std::time::Duration::from_secs(60);

/// What one root gives the decision page.
enum RootState {
    /// An answer: the rows, or why they could not be read.
    Answered(Answer),
    /// Its first read is still running.
    Counting,
    /// It was counted once, and its later read failed: its last count, which is old.
    Stale(Arc<Value>),
}

/// Start the decision page's background read of `slot`, unless one is running; either way, the
/// receiver its answer lands in.
///
/// ★ **The read belongs to no load.** It runs on a task of its own, holding one of
/// [`PARALLEL_READS`] permits shared by every load, so a load that stops waiting stops nothing:
/// every root asked for is read, at most [`PARALLEL_READS`] at once, and once however many
/// loads ask.
fn decision_read(
    web: &Web,
    capability: &Capability,
    epochs: &Arc<crate::watch::Epochs>,
    runtime: &tokio::runtime::Handle,
    slot: &Slot,
    arg: (&str, &str),
) -> tokio::sync::watch::Receiver<Option<Answer>> {
    let mut reads = epochs
        .reads
        .decision
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some(running) = reads.running.get(slot) {
        return running.clone();
    }
    let (send, receive) = tokio::sync::watch::channel(None);
    reads.running.insert(slot.clone(), receive.clone());
    drop(reads);
    let permits = Arc::clone(
        epochs
            .reads
            .decision_permits
            .get_or_init(|| Arc::new(tokio::sync::Semaphore::new(PARALLEL_READS))),
    );
    let (hub, capability, held, slot, request) = (
        Arc::clone(&web.hub),
        capability.clone(),
        Arc::clone(epochs),
        slot.clone(),
        findings_request(&slot.0, arg),
    );
    runtime.spawn(async move {
        // ★ Released however the read ends, a panic included: the slot is never left running,
        // and a read that stopped before it answered is remembered as a failed read, so the
        // root reaches "could not be read" and is not read again by every load.
        struct Running {
            held: Arc<crate::watch::Epochs>,
            slot: Slot,
            send: tokio::sync::watch::Sender<Option<Answer>>,
            epoch: Option<u64>,
            answer: Option<Answer>,
        }
        impl Drop for Running {
            fn drop(&mut self) {
                let answer = self
                    .answer
                    .take()
                    .unwrap_or_else(|| Err("the read stopped before it answered".to_string()));
                let mut reads = self
                    .held
                    .reads
                    .decision
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                reads.running.remove(&self.slot);
                reads.generation += 1;
                let generation = reads.generation;
                // A good answer for a root with an epoch is in the memo now; anything else is
                // remembered here, for [`DECISION_SETTLED_FOR`].
                if answer.is_err() || self.held.stamp(&self.slot.0).is_none() {
                    reads.ended.insert(
                        self.slot.clone(),
                        Ended {
                            at: std::time::Instant::now(),
                            answer: answer.clone(),
                            generation,
                            epoch: self.epoch,
                        },
                    );
                } else {
                    reads.ended.remove(&self.slot);
                }
                reads.prune(&self.held.reads);
                drop(reads);
                let _ = self.send.send(Some(answer));
            }
        }
        let mut running = Running {
            held: Arc::clone(&held),
            slot: slot.clone(),
            send,
            epoch: None,
            answer: None,
        };
        let _permit = permits.acquire_owned().await;
        running.epoch = held.stamp(&slot.0);
        running.answer = Some(read_through(hub, capability, Some(held), slot, request).await);
    });
    receive
}

/// The Queue as the decision page reads it (ledger [#5269](http://localhost:1062/l/default/item/5269)):
/// the badge's counts, from the same memo ([`Reads`]), never waited for past [`DECISION_WAIT`],
/// and always reaching an answer.
///
/// Each root this capability may read is one of:
///
/// - **current or moved**: the memo holds an answer. A moved root is answered from its last
///   answer while a read runs in the background, as the badge does ([`read_answers_or_last`]).
///   If that read fails, the root is **stale**: the row still counts its last answer, and the
///   part names the gap ("could not be read again", by count), so no all-clear is given while
///   it holds. It is not read again until the failure is older than [`DECISION_SETTLED_FOR`] or
///   its epoch has moved since the failed read started, so the change token stands still in
///   between.
/// - **remembered**: its last read failed, or it has no epoch (the platform watch refused it),
///   so the memo keeps nothing. How that read ended is answered for [`DECISION_SETTLED_FOR`];
///   a failure counts as a root not read. Past that time a new read starts and the old ending
///   answers until it lands.
/// - **cold**: never read under this grant. Its read starts ([`decision_read`]) and the load
///   waits for it until the deadline.
///
/// ★ Past the deadline the page answers from the roots that are ready and counts the rest as
/// still being counted. Their reads go on (each on a task of its own, [`PARALLEL_READS`] at
/// once), so a root that keeps taking longer than the wait, or keeps failing, reaches an answer
/// on a later load: its count, or "could not be read". No load starts a second read of a root
/// while one is running.
///
/// With no [`crate::watch::Epochs`] at all (an unwatched server) or no runtime to read on,
/// nothing would keep or run a background read, so every root is read now and waited for, as
/// [`read_answers`] does.
///
/// The severity words are the finding contract's own, in its order ([`one_of`]); none is
/// written here. `ranks` holds the first two words (the most serious) with the number of the
/// rows the page asks about that carry each.
pub(crate) async fn decision_input(web: &Web, inv: &Invocation<'_>) -> crate::decision::QueueInput {
    let roots = crate::k::readable_roots(web, inv.capability);
    let arg = ("state", "pending");
    let states: Vec<RootState> = match (web.epochs.clone(), tokio::runtime::Handle::try_current()) {
        (Some(epochs), Ok(runtime)) => {
            decision_states(web, inv, &epochs, &runtime, &roots, arg).await
        }
        _ => read_answers(web, inv, &roots, arg)
            .await
            .into_iter()
            .map(|(_, answer)| RootState::Answered(answer))
            .collect(),
    };
    decision_counts(web, &states)
}

/// Each root's [`RootState`], waiting for cold ones until [`DECISION_WAIT`] has passed.
async fn decision_states(
    web: &Web,
    inv: &Invocation<'_>,
    epochs: &Arc<crate::watch::Epochs>,
    runtime: &tokio::runtime::Handle,
    roots: &[String],
    arg: (&str, &str),
) -> Vec<RootState> {
    let key = scopes_key(inv);
    let narrowed = format!("{}={}", arg.0, arg.1);
    let deadline = std::time::Instant::now() + DECISION_WAIT;
    let mut out: Vec<Option<RootState>> = Vec::with_capacity(roots.len());
    // A root with no answer in hand yet: the receiver its read lands in, and how its last
    // read ended, if anything says.
    let mut waits = Vec::new();
    for (at, root) in roots.iter().enumerate() {
        let slot = (root.clone(), key.clone(), narrowed.clone());
        let stamp = epochs.stamp(root);
        if let Some(stamp) = stamp {
            if let Some(answer) = epochs.reads.hit(&slot, stamp) {
                out.push(Some(RootState::Answered(Ok(answer))));
                continue;
            }
            if let Some((answer, _)) = epochs.reads.last(&slot) {
                // ★ Counted once: its last count answers. If a later read of it failed, that
                // count is old and the part says so; the root is not read again until the
                // failure is older than [`DECISION_SETTLED_FOR`] or its epoch has moved.
                let failed = epochs
                    .reads
                    .decision
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .ended
                    .get(&slot)
                    .filter(|ended| ended.answer.is_err())
                    .cloned();
                if !failed.as_ref().is_some_and(|f| f.settles(Some(stamp))) {
                    decision_read(web, inv.capability, epochs, runtime, &slot, arg);
                }
                out.push(Some(match failed {
                    Some(_) => RootState::Stale(answer),
                    None => RootState::Answered(Ok(answer)),
                }));
                continue;
            }
        }
        let ended = epochs
            .reads
            .decision
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .ended
            .get(&slot)
            .cloned();
        match ended {
            Some(ended) if ended.settles(stamp) => {
                out.push(Some(RootState::Answered(ended.answer)));
            }
            ended => {
                let receive = decision_read(web, inv.capability, epochs, runtime, &slot, arg);
                waits.push((at, receive, ended.map(|ended| ended.answer)));
                out.push(None);
            }
        }
    }
    for (at, mut receive, ended) in waits {
        let landed = crate::agents::within(deadline, receive.wait_for(Option::is_some))
            .await
            .and_then(|landed| landed.ok().and_then(|answer| answer.clone()));
        out[at] = landed.or(ended).map(RootState::Answered);
    }
    out.into_iter()
        .map(|state| state.unwrap_or(RootState::Counting))
        .collect()
}

/// When a finding row was found (`created`), if it says so readably.
fn found_at(row: &Value) -> Option<chrono::DateTime<chrono::Utc>> {
    let text = row.get("created").and_then(Value::as_str)?;
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|at| at.with_timezone(&chrono::Utc))
}

/// The Queue's counts from each root's state.
fn decision_counts(web: &Web, states: &[RootState]) -> crate::decision::QueueInput {
    let words =
        one_of(&web.hub, &finding_iri(PROBE_ID), Verb::Sink, "severity").unwrap_or_default();
    let mut input = crate::decision::QueueInput {
        ranks: words.into_iter().take(2).map(|w| (w, 0)).collect(),
        roots: states.len(),
        ..Default::default()
    };
    for state in states {
        let rows = match state {
            RootState::Counting => {
                input.counting += 1;
                continue;
            }
            RootState::Stale(rows) => {
                input.stale += 1;
                rows.as_array()
            }
            RootState::Answered(answer) => answer.as_deref().ok().and_then(Value::as_array),
        };
        let Some(rows) = rows else {
            input.refused += 1;
            continue;
        };
        for row in rows {
            if !web.queue.queues(rated(row)) || crate::verdict::hidden_by_default(row, decided(row))
            {
                continue;
            }
            input.findings += 1;
            match found_at(row) {
                Some(at) => input.oldest = Some(input.oldest.map_or(at, |o| o.min(at))),
                None => input.undated += 1,
            }
            if let Some((_, n)) = input
                .ranks
                .iter_mut()
                .find(|(w, _)| Some(w.as_str()) == rated(row))
            {
                *n += 1;
            }
        }
    }
    input
}

/// The Queue's half of the decision page's change token (`/rev/decision`): per root this
/// caller may read, its epoch and whether the memo holds an answer read at that epoch, and
/// whether the decision page's own read of it is running or how its last one ended. Memory
/// only: it asks the store nothing. A root's epoch moves on every event that can change its
/// findings, and a read landing moves the rest, so "still counting" turns into the row (or
/// "could not be read") on the next poll. Empty for a caller the Queue is not offered to.
pub(crate) fn decision_token(web: &Web, inv: &Invocation<'_>) -> String {
    if !offers_queue(web, inv.capability) {
        return String::new();
    }
    let Some(epochs) = web.epochs.as_deref() else {
        return "queue=unwatched".to_string();
    };
    let key = scopes_key(inv);
    let reads = epochs
        .reads
        .decision
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let mut out = String::from("queue=");
    for root in crate::k::readable_roots(web, inv.capability) {
        let slot = (root.clone(), key.clone(), "state=pending".to_string());
        match epochs.stamp(&root) {
            Some(stamp) => {
                let held = if epochs.reads.hit(&slot, stamp).is_some() {
                    "+"
                } else if epochs.reads.last(&slot).is_some() {
                    "~"
                } else {
                    "-"
                };
                out.push_str(&format!("{root}:{stamp}{held}"));
            }
            None => out.push_str(&format!("{root}:?")),
        }
        if reads.running.contains_key(&slot) {
            out.push('r');
        }
        if let Some(ended) = reads.ended.get(&slot) {
            out.push_str(&format!("e{}", ended.generation));
        }
        out.push(',');
    }
    out
}

/// `a`, `a or b`, `a, b or c`.
pub fn join_or(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} or {last}", init.join(", ")),
    }
}

impl QueuePage {
    /// The whole body: the state nav, the intray line, the rows, and the refusals.
    ///
    /// ⚠ `params` is passed rather than read from `inv`, because [`Decide`] renders this same
    /// section after a write and its invocation carries the FORM, not a query string — and
    /// `Invocation` has no reborrow that swaps the request (only `with_bindings`). Threading
    /// the values is what keeps one renderer serving both entrances.
    pub(crate) async fn body(
        &self,
        inv: &Invocation<'_>,
        params: &Params,
        flash: Option<(&str, &str)>,
        echo: Echo<'_>,
    ) -> Result<Representation> {
        let roots = crate::k::readable_roots(&self.web, inv.capability);
        let wanted = crate::rows::rows_wanted(params.limit.as_deref())?;
        let scope = scope_wanted(params.scope.as_deref())?;
        // ★ Whether the undecided rows the judge refuted are listed (ledger #704): hidden by
        // default, one click away. Checked here, before any branch, so a bad value is refused
        // on every view rather than ignored on some.
        let shown = crate::verdict::shown_wanted(params.refuted.as_deref())?;
        let only = params
            .repo
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .map(str::to_string);
        if let Some(repo) = &only {
            if !roots.iter().any(|r| r == repo) {
                return Err(Error::Denied(
                    format!(
                        "`{repo}` is not a repository this grant may read. A grant names one root \
                     as `{}{repo}`, or every root as `{}`.",
                        ikigai_browse::CAP_PREFIX,
                        ikigai_browse::CAP_WILDCARD
                    )
                    .into(),
                ));
            }
        }
        let chosen: Vec<String> = match &only {
            Some(repo) => vec![repo.clone()],
            None => roots.clone(),
        };

        // ★ The states come from the findings resource's own contract, like every other menu
        // here. With no readable root there is no contract to read and no rows to filter, so
        // the nav is absent rather than invented.
        let states = roots
            .first()
            .and_then(|root| one_of(&self.web.hub, &findings_iri(root), Verb::Source, "state"));
        let state = match params.state.as_deref().map(str::trim) {
            None | Some("") => "pending".to_string(),
            Some(asked) => match &states {
                Some(known) if !known.iter().any(|s| s == asked) => {
                    return Err(Error::InvalidArgument {
                        name: "state".to_string(),
                        detail: format!("`{asked}` is not one of {}", known.join(", ")),
                    })
                }
                _ => asked.to_string(),
            },
        };

        // ★ The batch view (ledger #506): the same page, one group kind at a time, instead of
        // the rows. The kinds are the findings resource's own `group` set, read from its
        // contract like the states above — this crate spells none of them.
        let kinds = roots.first().and_then(|root| {
            one_of(
                &self.web.hub,
                &findings_iri(root),
                Verb::Source,
                crate::batch::GROUP_ARG,
            )
        });
        // ★ The walk (ledger #653): the unconfirmed declines that still steer, oldest first —
        // the same page again, in place of the rows. The word is checked against the findings
        // contract's own `summary` set, like the kinds above.
        let walk = roots
            .first()
            .is_some_and(|root| crate::walk::offered(&self.web.hub, &findings_iri(root)));
        if crate::walk::wanted(params.summary.as_deref(), walk, params.group.as_deref())? {
            return crate::walk::section(
                self,
                inv,
                crate::walk::Frame {
                    kinds: kinds.as_deref(),
                    states: states.as_deref(),
                    only: only.as_deref(),
                    scope,
                    chosen: &chosen,
                    no_roots: roots.is_empty(),
                    flash,
                    kept: match echo {
                        Echo::Decide(kept) => Some(kept),
                        _ => None,
                    },
                },
            )
            .await;
        }
        if let Some(kind) =
            crate::batch::kind_wanted(params.group.as_deref(), kinds.as_deref(), &state)?
        {
            return crate::batch::section(
                self,
                inv,
                crate::batch::Frame {
                    kind: &kind,
                    kinds: kinds.as_deref().unwrap_or_default(),
                    states: states.as_deref(),
                    only: only.as_deref(),
                    scope,
                    shown,
                    chosen: &chosen,
                    no_roots: roots.is_empty(),
                    walk,
                    flash,
                    submitted: match echo {
                        Echo::Batch(submitted) => Some(submitted),
                        _ => None,
                    },
                },
            )
            .await;
        }

        // ★ Through the memo the header badge polls (ledger #947): a root nothing has moved
        // since its last read is not read again, and the rest are read several at once.
        let mut read: Vec<(String, Rows)> = read_rows(&self.web, inv, &chosen, &state).await;

        // ★★ THE GATE (ledger #496): by default the page asks a human only about the SERIOUS
        // rows. Every other row was still minted, stored and anchored, and it is still
        // counted here — it is simply not offered for a decision, and `severity=all` lists
        // it. The word the gate reads is the human's override when there is one and the
        // model's proposal otherwise (`effective_severity`, falling back to `severity`, see
        // [`rated`]); an unrated row is never hidden ([`crate::config::QueuePolicy::queues`]).
        //
        // ★ It gates UNDECIDED rows only. A published or declined row asks nothing of anyone
        // — it is the record of an answer — so it is listed whatever its word, under every
        // state filter. (A human who publishes a finding as the mildest word the contract
        // offers must still find it on the published tab.)
        //
        // ⚠ Nothing about this gate is visible to a review pass — no argument, no banner, no
        // form copy reaches the prompt — and that is a defense, not an omission: severity is
        // self-reported, and a model that learned only serious words get read would rate
        // everything serious. The tripwire for that is the depth's serious share.
        let policy = &self.web.queue;
        let mut hidden = 0usize;
        let mut undecided = 0usize;
        // ★★ AND THE VERDICT (ledger #704, Brian 2026-10-02): an undecided row the judge
        // refuted is left out by default, under every severity scope, AFTER the severity gate
        // — so a row is counted once, by the first gate that left it out. Nothing is written:
        // the row is still pending and decidable, `?refuted=show` lists it folded last, and a
        // later verdict that does not refute brings it back. `judged_out` counts them in BOTH
        // modes, so the page can say how many it hides, or how many it is showing.
        let mut judged_out = 0usize;
        for (_, rows) in &mut read {
            if let Rows::Got(rows) = rows {
                undecided += rows.iter().filter(|row| !decided(row)).count();
                if scope == SCOPE_SERIOUS {
                    let before = rows.len();
                    rows.retain(|row| decided(row) || policy.queues(rated(row)));
                    hidden += before - rows.len();
                }
                let out = |row: &Value| crate::verdict::hidden_by_default(row, decided(row));
                judged_out += rows.iter().filter(|row| out(row)).count();
                if !shown {
                    rows.retain(|row| !out(row));
                }
            }
        }
        // Where the sentences point: the one root asked for, or how many were read.
        let where_ = match chosen.as_slice() {
            [one] => one.clone(),
            many => format!("{} repositories", many.len()),
        };
        // The words the gate leaves out, from the CONTRACT rather than a list: the finding
        // Sink's own severity set less the configured serious words. `None` when the contract
        // cannot be read, in which case the sentence says "other" and names nothing.
        let others = proposal_words(&self.web.hub, policy);

        let matched: usize = read
            .iter()
            .map(|(_, r)| match r {
                Rows::Got(rows) => rows.len(),
                Rows::Failed(_) => 0,
            })
            .sum();
        let refused: Vec<&(String, Rows)> = read
            .iter()
            .filter(|(_, r)| matches!(r, Rows::Failed(_)))
            .collect();

        let decide = can_decide(inv.capability);
        let mut children = web::nav(
            &self.web,
            inv.capability,
            &web::readable_ledgers(&self.web, inv.capability),
            None,
        );
        if let Some((kind, text)) = flash {
            children.push_str(&element("flash", &[("kind", kind)], text));
        }
        children.push_str(&self.intray_element(inv).await);
        if let Some(known) = &states {
            for name in known {
                children.push_str(&element(
                    "state",
                    &[
                        ("name", name),
                        (
                            "href",
                            &page_url(&query(name, only.as_deref(), scope, shown)),
                        ),
                        (
                            "rows-url",
                            &rows_url(&query(name, only.as_deref(), scope, shown)),
                        ),
                        ("current", flag(name == &state)),
                    ],
                    "",
                ));
            }
            // The scope nav beside it: the serious set, spelled from the configuration so a
            // reader sees which words the page is asking about, and everything. Only where
            // the gate can apply — the pending tab, or any listing that has an undecided row
            // in it; on a tab of records it would be a control that does nothing.
            let serious_label = format!("serious: {}", policy.serious.join(", "));
            let gate_applies = state == "pending" || undecided > 0;
            for (name, label) in [
                (SCOPE_SERIOUS, serious_label.as_str()),
                (SCOPE_ALL, "all severities"),
            ] {
                if !gate_applies {
                    break;
                }
                children.push_str(&element(
                    "scope",
                    &[
                        ("name", name),
                        ("label", label),
                        (
                            "href",
                            &page_url(&query(&state, only.as_deref(), name, shown)),
                        ),
                        (
                            "rows-url",
                            &rows_url(&query(&state, only.as_deref(), name, shown)),
                        ),
                        ("current", flag(name == scope)),
                    ],
                    "",
                ));
            }
        }
        if let Some(kinds) = &kinds {
            children.push_str(&crate::batch::kind_nav(
                kinds,
                None,
                only.as_deref(),
                scope,
                shown,
            ));
        }
        if walk {
            children.push_str(&crate::walk::nav(only.as_deref(), false));
        }
        for (root, rows) in &read {
            if let Rows::Failed(why) = rows {
                children.push_str(&element("denied", &[("repo", root)], why));
            }
        }
        if hidden > 0 {
            // ★ The rows the gate left out are SAID, with their words and a way to them: a
            // page that quietly showed fewer findings than exist would read as a smaller
            // corpus, not a narrower question.
            let rated = match &others {
                Some(words) if !words.is_empty() => format!(" — rated {} —", join_or(words)),
                _ => String::new(),
            };
            children.push_str(&element(
                "hidden",
                &[
                    ("count", &hidden.to_string()),
                    (
                        "href",
                        &page_url(&query(&state, only.as_deref(), SCOPE_ALL, shown)),
                    ),
                    (
                        "rows-url",
                        &rows_url(&query(&state, only.as_deref(), SCOPE_ALL, shown)),
                    ),
                    ("label", "list all severities"),
                ],
                &format!(
                    "{hidden} other {state} finding{}{rated} {} minted, anchored and counted, \
                     not queued: nothing there asks for a decision.",
                    if hidden == 1 { "" } else { "s" },
                    if hidden == 1 { "is" } else { "are" },
                ),
            ));
        }
        if judged_out > 0 {
            // ★ The rows the verdict left out are SAID, with the one click that lists them —
            // and, once listed, the click that hides them again (ledger #704).
            children.push_str(&verdict_line(judged_out, shown, |show| {
                query(&state, only.as_deref(), scope, show)
            }));
        }

        // The rows, each repository's in the order its resource returned them — which is
        // already triage order (severity rank, then path, then position). ⚠ That order is NOT
        // re-derived across repositories: it is `ikigai-browse`'s, computed from a severity
        // rank this crate does not have and must not re-derive.
        //
        // ★★ ONE key goes in FRONT of it: the judge's verdict (ledger #696, Brian 2026-10-02 —
        // order, never hide). Confirmed first, then unjudged, then unsure, then could-not-judge,
        // then refuted, folded last and still decidable ([`crate::verdict`]). The sort is
        // STABLE over the repositories in reading order, so within one standing each
        // repository's rows keep browse's order and the repositories keep theirs: a verdict is
        // a fact this crate does have, so ordering by it across repositories claims nothing it
        // did not compute.
        //
        // ★ Rendered in CHUNKS of `render::CHUNK_ROWS`, apart from the shell (ledger #519):
        // the shell carries a slot where the list goes, each chunk document holds ten rows
        // and nothing else, and the HTML is spliced together — byte for byte what one
        // transform of the whole produced, at the linear cost instead of the superlinear
        // one (`render::chunk` has the numbers).
        //
        // ★ A chunk boundary falls wherever the FILE changes, and every `CHUNK_ROWS` rows
        // inside one file. The chunks are cached by content (`render::rendered_chunks`),
        // and a decision takes a row out of the pending list: with boundaries by count
        // alone every chunk after it would shift by one row and miss, while a boundary at
        // the file keeps the shift inside the one file the decision was about. Triage
        // order already groups a file's rows together, so this costs no re-ordering.
        // What a judge was asked about and could not judge: no verdict records a refusal, so
        // only a run that asked can say — the backfill, read through the kernel under this
        // caller's capability like the depth ([`crate::backfill::unjudgeable`]).
        let unjudgeable = crate::backfill::unjudgeable(inv).await;
        let cannot = |id: &str| unjudgeable.get(id).cloned();
        if let Some(sentence) = crate::backfill::page_sentence(inv).await {
            children.push_str(&element("backfill", &[], &sentence));
        }
        let mut ordered: Vec<(&String, &Value)> = read
            .iter()
            .filter_map(|(root, rows)| match rows {
                Rows::Got(rows) => Some(rows.iter().map(move |row| (root, row))),
                Rows::Failed(_) => None,
            })
            .flatten()
            .collect();
        crate::verdict::order(&mut ordered, |(_, row)| row, &cannot);
        let standings: Vec<crate::verdict::Standing> = ordered
            .iter()
            .map(|(_, row)| crate::verdict::Standing::of(row, &cannot))
            .collect();
        let hidden_by_verdict = if shown { 0 } else { judged_out };
        if let Some(sentence) = crate::verdict::order_sentence(&standings, hidden_by_verdict) {
            children.push_str(&element("order", &[], &sentence));
        }
        let mut drawn = 0usize;
        let mut chunks: Vec<String> = Vec::new();
        let mut open: Vec<String> = Vec::new();
        let mut open_file: Option<(String, String)> = None;
        for ((root, row), standing) in ordered.iter().zip(&standings) {
            if drawn == wanted {
                break;
            }
            let file = (
                (*root).clone(),
                row.get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            );
            if !open.is_empty()
                && (open.len() == render::CHUNK_ROWS || open_file.as_ref() != Some(&file))
            {
                chunks.push(render::chunk(&open.concat()));
                open.clear();
            }
            open_file = Some(file);
            let kept = match echo {
                Echo::Decide(kept)
                    if row.get("id").and_then(Value::as_str) == Some(kept.id.as_str()) =>
                {
                    Some(kept)
                }
                _ => None,
            };
            open.push(self.finding_element(
                row,
                root,
                decide,
                (&state, only.as_deref(), scope, shown),
                kept,
                standing,
            ));
            drawn += 1;
        }
        if !open.is_empty() {
            chunks.push(render::chunk(&open.concat()));
        }
        children.push_str(&render::slot(ROWS_SLOT));

        let mut attributes: Vec<(&str, String)> = vec![
            ("view", "queue".to_string()),
            ("full", flag(!self.fragment).to_string()),
            ("ui-theme", crate::render::theme_of(inv).to_string()),
            (
                "safe",
                crate::page_assets::flag(crate::page_assets::safe_of(inv)).to_string(),
            ),
            ("title", "Queue".to_string()),
            ("state", state.clone()),
            ("scope", scope.to_string()),
            (
                "page-url",
                page_url(&query(&state, only.as_deref(), scope, shown)),
            ),
            (
                "rows-url",
                rows_url(&query(&state, only.as_deref(), scope, shown)),
            ),
            // ★ How this section re-fetches ITSELF when the header's poll brings news
            // ([#469](http://localhost:1060/l/default/item/469)). It is the rows URL with
            // this request's own `limit` kept, because a human who asked to see all 300
            // findings must not be quietly cut back to the first 50 by a refresh nobody
            // asked for.
            (
                "refresh-url",
                rows_url(&refresh_query(
                    &state,
                    only.as_deref(),
                    scope,
                    shown,
                    params.limit.as_deref(),
                )),
            ),
            ("news", NEWS_EVENT.to_string()),
            // ⚠ Shown only when a refresh was HELD BACK — `web/gonk.js` unhides it. The
            // wording lives here with every other sentence this face speaks, so the
            // stylesheet stays a stylesheet and the script stays a relay.
            (
                "stale-text",
                "New findings arrived while you were deciding. They will appear when this \
                 decision is submitted or the selection is left as it was."
                    .to_string(),
            ),
            (
                "message",
                "The review pipeline. ⚠ A queue, not a gate: nothing here blocks a commit, a \
                 push or a merge, and nothing reaches Gonk until a person publishes it."
                    .to_string(),
            ),
        ];
        if let Some(repo) = &only {
            attributes.push(("repo", repo.clone()));
        }
        if roots.is_empty() && self.web.browse_roots.is_empty() {
            attributes.push(("empty", "true".to_string()));
            attributes.push((
                "empty-text",
                "This server has no browse root configured (`gonk.browse.root`), so no review \
                 pass can run and there is no queue to show."
                    .to_string(),
            ));
        } else if roots.is_empty() {
            // A caller short of a grant reads `web::Lacking`'s two sentences, the ones every
            // page that can say so shares (ledger #739) — never a list of capability IRIs.
            children.push_str(&web::Lacking::findings().element());
        } else if matched == 0 && refused.is_empty() {
            // ⚠ The affirmative sentence, and it is the point of writing it out: "no pending
            // findings" is a DIFFERENT statement from a page that failed to load, and the two
            // must not look alike (ledger #446). And "no serious findings, N others minted" is
            // a third statement, different again from "no findings at all".
            attributes.push(("empty", "true".to_string()));
            attributes.push((
                "empty-text",
                if hidden_by_verdict > 0 {
                    // ⚠ "Nothing is waiting" would be false: the hidden rows are waiting.
                    format!(
                        "No {state} findings to show in {where_}: {}.",
                        crate::verdict::empty_clause(hidden_by_verdict)
                    )
                } else if hidden > 0 {
                    format!(
                        "No serious {state} findings in {where_}. Nothing is waiting for a \
                         decision; {hidden} other finding{} minted and not queued.",
                        if hidden == 1 { " is" } else { "s are" }
                    )
                } else {
                    format!("No {state} findings in {where_}. Nothing is waiting for a decision.")
                },
            ));
        } else if matched > 0 {
            attributes.push((
                "count-text",
                count_sentence(matched, drawn, &state, &chosen, scope),
            ));
            if let Some(next) = crate::rows::more(drawn, matched) {
                attributes.push(("more", "true".to_string()));
                attributes.push((
                    "more-url",
                    page_url(&format!(
                        "{}&limit=all",
                        query(&state, only.as_deref(), scope, shown)
                    )),
                ));
                attributes.push((
                    "more-rows-url",
                    rows_url(&format!(
                        "{}&limit=all",
                        query(&state, only.as_deref(), scope, shown)
                    )),
                ));
                // ⚠ "show all" only when it is true: past the cap the link draws the cap
                // (`rows::more`), and a label promising more would be the silent clamp.
                attributes.push((
                    "more-label",
                    if next == matched {
                        format!("show all {matched}")
                    } else {
                        format!("show {next}")
                    },
                ));
            }
        }
        if !decide && !roots.is_empty() {
            attributes.push(("posture", "read-only".to_string()));
            attributes.push((
                "posture-text",
                format!(
                    "This grant may read findings and not publish them: that needs `{}`. \
                     Nothing gets published to Gonk except by a human who holds it.",
                    ikigai_browse::CAP_ANNOTATE
                ),
            ));
        }
        let attributes: Vec<(&str, &str)> =
            attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let doc = envelope("page", &attributes, &children);
        let shell = render::render(&doc, !self.fragment).map_err(web::render_err)?;
        let rows = render::rendered_chunks(inv, &chunks).await?;
        Ok(web::html(
            render::splice(shell, &[(ROWS_SLOT.to_string(), rows)]).map_err(web::render_err)?,
        ))
    }

    /// The intray's depth, as one affirmative sentence — see [`crate::trigger::depth`].
    ///
    /// ⚠ Since the trigger can be ARMED ([#466](http://localhost:1060/l/default/item/466))
    /// the count alone is no longer the statement: a queue with twelve waiting and a pass in
    /// flight is working, and a queue with twelve waiting and nothing in flight is a dead
    /// watcher. Both render as "12 waiting" if only the number is printed, and exactly one
    /// of them needs a person. So the trigger's own [`crate::trigger::Status`] writes the
    /// sentence and this only chooses the word the stylesheet colors it by.
    pub(crate) async fn intray_element(&self, inv: &Invocation<'_>) -> String {
        match read_depth(inv).await {
            Ok(status) => element(
                "intray",
                &[("kind", depth_kind(&status))],
                depth_sentence(&status),
            ),
            // ★ **An UNRESOLVED depth is "no queue configured", and it is the manifold
            // saying so rather than this page guessing.** `gonk.review.space` is the whole
            // switch: with no line, `trigger::space` binds nothing, so the absence of the
            // resource IS the absence of the queue. Reading it that way keeps
            // declared = enforced — an unconfigured gonk must not advertise a queue — and
            // leaves the page with one fewer fact of its own to get wrong.
            Err(Error::Unresolved(_) | Error::NotFound(_)) => element(
                "intray",
                &[("kind", "absent")],
                "No review queue is configured (`gonk.review.space`), so nothing is dropping \
                 review requests here.",
            ),
            // ⚠ Anything else is NOT "no queue". This page renders only for callers holding
            // the browse read the depth asks for, so a failure here is a real one rather
            // than a posture — and a depth that cannot be read is the one thing this line
            // must not render as a zero (ledger #446).
            Err(e) => element(
                "intray",
                &[("kind", "error")],
                &format!("The review queue's depth could not be read: {e}"),
            ),
        }
    }

    /// One row.
    fn finding_element(
        &self,
        row: &Value,
        root: &str,
        decide: bool,
        (state, only, scope, shown): (&str, Option<&str>, &str, bool),
        kept: Option<&Kept>,
        standing: &crate::verdict::Standing,
    ) -> String {
        let text = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or("");
        let yes = |key: &str| row.get(key).and_then(Value::as_bool).unwrap_or(false);
        let id = text("id");
        let annotates = text("annotates");
        let path = text("path");
        let where_ = match row.get("line").and_then(Value::as_u64) {
            Some(line) => format!("{path}:{line}"),
            None => path.to_string(),
        };
        let proposal = row.get("severity").and_then(Value::as_str);
        let row_state = text("state");

        let mut attributes: Vec<(&str, String)> = vec![
            ("id", id.to_string()),
            ("iri", text("iri").to_string()),
            // The row's own `repo`, falling back to the root this read was ISSUED for — a
            // fact the page knows independently, so a row that omits the field is still
            // attributed rather than rendered under an empty name.
            (
                "repo",
                match text("repo") {
                    "" => root.to_string(),
                    named => named.to_string(),
                },
            ),
            ("where", where_),
            ("state", row_state.to_string()),
            ("severity", proposal.unwrap_or("unrated").to_string()),
            (
                "severity-label",
                match proposal {
                    Some(word) => format!("model: {word}"),
                    None => "model: unrated".to_string(),
                },
            ),
            ("orphaned", flag(yes("orphaned")).to_string()),
            ("reanchored", flag(yes("reanchored")).to_string()),
            ("provenance", provenance(row)),
            // ★ The judge's standing, in WORDS with its tag (ledger #696) — the order is never
            // said by position or color alone. A refuted row still waiting for a decision is
            // drawn folded, its answers inside, its form intact.
            ("verdict-label", standing.label()),
            ("verdict", standing.class().to_string()),
            ("fold", flag(standing.folds(decided(row))).to_string()),
        ];
        if !annotates.is_empty() {
            attributes.push(("browse-href", browse_url(annotates)));
        }
        // ⚠ **Only when a human actually rated it.** `effective_severity` FALLS BACK to the
        // model's proposal when there is no decision — which is right for a consumer that
        // wants one number, and wrong for a badge labeled "human": rendering it on a pending
        // row would show a rating nobody made, on the one page built to keep the two apart.
        if let (Some(effective), true) = (
            row.get("effective_severity").and_then(Value::as_str),
            row.get("decision").is_some_and(|d| !d.is_null()),
        ) {
            attributes.push(("effective", effective.to_string()));
        }

        let mut children = element("body", &[], text("body"));
        let quote = text("exact");
        if !quote.is_empty() {
            children.push_str(&element("quote", &[], quote));
        }
        children.push_str(&crate::verdict::answers_element(
            row,
            standing.folds(decided(row)),
        ));
        // ★ A like claim on this line was already declined (ledger #475; browse 0.9.0 mints
        // the link at mint time and answers it as `prior_decision`). Rendered BEFORE the
        // form, because it is the thing that makes the second decision one click — and
        // visibly a different claim when it is one, which withholding could never show.
        // Nothing here decides anything: the mark is information beside the same form.
        if let Some(prior) = row.get("prior_decision").filter(|p| !p.is_null()) {
            children.push_str(&prior_element(prior));
        }
        if let Some(decision) = row.get("decision").filter(|d| !d.is_null()) {
            children.push_str(&decision_element(decision));
            // ★ A published finding not yet marked reproduced offers the reproduction form
            // (ledger #696), folded; a refused one comes back open with its note.
            let reproduction = decide
                .then(|| self.reproduce_element(id, decision, (state, only, scope, shown), kept))
                .flatten();
            let drawn_back = reproduction.is_some() && kept.is_some_and(|k| k.revising);
            if let Some(form) = reproduction {
                children.push_str(&form);
            }
            // ★ Decided meanwhile, so there is no form to draw a refused note back into — the
            // note is still the person's, and it is SHOWN rather than dropped (ledger #657).
            if let (false, Some(note)) = (drawn_back, kept.and_then(|k| k.note.as_deref())) {
                children.push_str(&element(
                    "unsaved",
                    &[("label", "Your note was not recorded:")],
                    note,
                ));
            }
        } else if decide {
            children.push_str(&self.decide_element(
                id,
                proposal,
                (state, only, scope, shown),
                kept,
            ));
        }
        let attributes: Vec<(&str, &str)> =
            attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
        wrap("finding", &attributes, &children)
    }

    /// The decision form for one undecided finding — **built from the contract**.
    ///
    /// ⚠ When either menu is missing from the description, no form is rendered and the card
    /// says why. A hard-coded fallback here would be the fourth copy of the severity set and
    /// would go on offering words the resource had stopped accepting.
    ///
    /// ★ With `kept` — this finding's own refused decision (ledger #657) — the form comes back
    /// as it was sent: the rating, the word and the note the person chose, the refusal marked
    /// on the row, and the focus on its first control.
    fn decide_element(
        &self,
        id: &str,
        proposal: Option<&str>,
        (state, only, scope, shown): (&str, Option<&str>, &str, bool),
        kept: Option<&Kept>,
    ) -> String {
        let iri = finding_iri(id);
        // ★ Only the words that can START an answer (ledger #653): this row is undecided, and
        // a revision-only word is refused on it — so it is not drawn, rather than drawn and
        // refused at the click. Which words those are is the contract's ([`decision_words`]).
        let (Some(severities), Some(decisions)) = (
            one_of(&self.web.hub, &iri, Verb::Sink, "severity"),
            decision_words(&self.web.hub, &iri).map(|words| words.answers),
        ) else {
            return element(
                "no-form",
                &[],
                &format!(
                    "`{iri}` does not describe its `severity` and `decision` menus, so this \
                     page will not invent them. Nothing can be decided here until it does."
                ),
            );
        };
        let mut options = String::new();
        // The rating a refused form sent wins over the model's proposal — when the contract
        // still declares it.
        let chosen = kept
            .and_then(|k| k.severity.as_deref())
            .filter(|word| severities.iter().any(|s| s == word))
            .or(proposal);
        // ⚠ The model may have proposed NOTHING, and the contract says so: `severity` omitted
        // means "accept the proposal", which is an error when there is none. So an unrated
        // finding gets a placeholder that is selected and not submittable — the human must
        // choose, which is what the resource will insist on anyway.
        if proposal.is_none() {
            options.push_str(&element(
                "severity-option",
                &[
                    ("value", ""),
                    ("label", "choose a rating"),
                    ("selected", flag(chosen.is_none())),
                    ("placeholder", "true"),
                ],
                "",
            ));
        }
        for value in &severities {
            options.push_str(&element(
                "severity-option",
                &[
                    ("value", value),
                    ("label", value),
                    ("selected", flag(chosen == Some(value.as_str()))),
                    ("placeholder", "false"),
                ],
                "",
            ));
        }
        // ★ The decline reason picker (browse 0.10.0): the contract's words, in its order,
        // after an EMPTY option that means "no reason" — browse reads an empty `reason=` as
        // omitted. It hangs off the Decline button, not the form, because a word is Decline's
        // alone; the adapter drops it from any other decision ([`Decide`]). An older browse
        // that declares no `reason` simply gets no picker — the form still decides.
        let reasons = one_of_with_meanings(&self.web.hub, &iri, Verb::Sink, REASON_ARG);
        // ★ The reproduced box (browse 0.16.0, ledger #696): the contract's one word, beside
        // Publish only — an older browse that declares no `reproduced` gets no box.
        let reproduced = one_of(&self.web.hub, &iri, Verb::Sink, REPRODUCED_ARG)
            .and_then(|words| words.into_iter().next());
        for value in &decisions {
            let mut picker = String::new();
            if let (Some(word), PUBLISH_DECISION) = (&reproduced, value.as_str()) {
                picker.push_str(&element(
                    "reproduced-option",
                    &[
                        ("value", word),
                        (
                            "label",
                            "reproduced — I showed the defect happen; the note says how",
                        ),
                        ("checked", flag(kept.is_some_and(|k| k.reproduced))),
                    ],
                    "",
                ));
            }
            if let (Some(reasons), REASONED_DECISION) = (&reasons, value.as_str()) {
                let picked = kept.and_then(|k| k.reason.as_deref());
                picker.push_str(&element(
                    "reason-option",
                    &[("value", ""), ("label", NO_REASON_LABEL), ("title", "")],
                    "",
                ));
                for (word, meaning) in reasons {
                    picker.push_str(&element(
                        "reason-option",
                        &[
                            ("value", word),
                            ("label", word),
                            ("title", meaning.as_deref().unwrap_or("")),
                            ("selected", flag(picked == Some(word.as_str()))),
                        ],
                        "",
                    ));
                }
            }
            options.push_str(&wrap(
                "decision-option",
                &[
                    ("value", value),
                    ("label", decision_label(value)),
                    ("action", DECIDE_PATH),
                ],
                &picker,
            ));
        }
        // ★ The FORM carries the htmx post (ledger #657), so the browser's own constraint
        // check — the rating `required` on an unrated finding — runs before anything is
        // sent; a post on the button skipped it. The pressed button's `name`/`value` is the
        // decision on both entrances: htmx sends the button that submitted the form.
        if let Some(note) = kept.and_then(|k| k.note.as_deref()) {
            options.push_str(&element("note", &[], note));
        }
        let rows_url = rows_url(&query(state, only, scope, shown));
        let shown_field = crate::verdict::form_field();
        let mut attributes: Vec<(&str, &str)> = vec![
            ("action", DECIDE_PATH),
            ("id", id),
            ("state", state),
            ("repo", only.unwrap_or("")),
            ("scope", scope),
            ("rows-url", &rows_url),
            ("required", flag(proposal.is_none())),
        ];
        // The shown mode rides the form, so the re-render after a decision keeps it.
        shown_attributes(&mut attributes, &shown_field, shown);
        if let Some(kept) = kept {
            attributes.push(("refused", "true"));
            attributes.push(("problem", &kept.problem));
        }
        wrap("decide", &attributes, &options)
    }
}

impl QueuePage {
    /// The folded "record a reproduction" form on a PUBLISHED finding not yet marked
    /// reproduced (ledger #696): `decision=publish reproduced=<the contract's word>
    /// revises=<the decision's IRI>`, the note saying how — a revision that keeps the outcome
    /// and the rating, stamped `made=single` at the door like every decision this page sends.
    /// `None` on any other row, or when the contract declares no mark or no publish.
    fn reproduce_element(
        &self,
        id: &str,
        decision: &Value,
        (state, only, scope, shown): (&str, Option<&str>, &str, bool),
        kept: Option<&Kept>,
    ) -> Option<String> {
        let text = |key: &str| decision.get(key).and_then(Value::as_str).unwrap_or("");
        if text("outcome") != "published"
            || decision.get(REPRODUCED_ARG).and_then(Value::as_bool) == Some(true)
            || text("iri").is_empty()
        {
            return None;
        }
        let iri = finding_iri(id);
        let word = one_of(&self.web.hub, &iri, Verb::Sink, REPRODUCED_ARG)?
            .into_iter()
            .next()?;
        let publish = decision_words(&self.web.hub, &iri)?
            .answers
            .into_iter()
            .find(|w| w == PUBLISH_DECISION)?;
        let kept = kept.filter(|k| k.revising);
        let shown_field = crate::verdict::form_field();
        let mut attributes: Vec<(&str, &str)> = vec![
            ("action", DECIDE_PATH),
            ("id", id),
            ("state", state),
            ("repo", only.unwrap_or("")),
            ("scope", scope),
            ("decision", &publish),
            ("reproduced", &word),
            ("revises", text("iri")),
            ("summary-label", "record a reproduction"),
            ("open", flag(kept.is_some())),
        ];
        shown_attributes(&mut attributes, &shown_field, shown);
        if let Some(kept) = kept {
            attributes.push(("problem", &kept.problem));
        }
        let note = kept
            .and_then(|k| k.note.as_deref())
            .map(|note| element("note", &[], note))
            .unwrap_or_default();
        Some(wrap("reproduce", &attributes, &note))
    }
}

/// The record of a decision already taken, and the asymmetry that follows it.
/// The prior decision on a like claim, as browse 0.9.0 answers it on the row: the declined
/// twin, when, at what rating, the one-word reason (browse 0.10.0) and the human's note if
/// one was typed. ⚠ Both are empty on most rows today (14 of 458 declines carried a note when
/// 0.9.0 shipped, and none can carry a word from before 0.10.0), so the line is built to stand
/// without them: the date and the twin are what make the repeat recognizable.
pub(crate) fn prior_element(prior: &Value) -> String {
    let text = |key: &str| prior.get(key).and_then(Value::as_str).unwrap_or("");
    let twin = text("finding");
    let mut attributes: Vec<(&str, String)> = vec![
        ("twin", twin.to_string()),
        ("twin-id", twin.rsplit(':').next().unwrap_or("").to_string()),
        ("outcome", text("outcome").to_string()),
        ("severity", text("severity").to_string()),
        ("at", web::when(text("decided_at"))),
    ];
    // The one-word reason (browse 0.10.0), when the twin's decline stated one — `null` on
    // every decline made before the word existed, so the line is built to stand without it.
    let reason = text(REASON_ARG);
    if !reason.is_empty() {
        attributes.push((REASON_ARG, reason.to_string()));
    }
    // ★ An UNCONFIRMED decline (browse 0.14.0, ledger #653) is SAID, in words — never by a
    // color alone — with the way to the walk where it can be confirmed, retracted or reversed.
    if let Some(why) = unconfirmed_sentence(prior) {
        attributes.push(("unconfirmed", why));
        attributes.push(("walk-href", crate::walk::href(None)));
        attributes.push(("walk-label", crate::walk::REVISIT_LABEL.to_string()));
    }
    let note = text("note");
    let children = if note.is_empty() {
        String::new()
    } else {
        element("note", &[], note)
    };
    let attributes: Vec<(&str, &str)> = attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
    wrap("prior", &attributes, &children)
}

/// ★ **Whether a decision counts as EVIDENCE** (Brian, 2026-10-01, amending the 2026-09-25
/// rule): browse 0.14.0's computed `confirmed`, read strictly — only an explicit `true`. A
/// wordless decline made in a batch or a burst reads `false`, and is information to show,
/// never a reason to pre-tick anything.
pub(crate) fn confirmed(decision: &Value) -> bool {
    decision.get("confirmed").and_then(Value::as_bool) == Some(true)
}

/// The words for an UNCONFIRMED decision — `None` for any other. How it was made, when the
/// record says (a batch, by its key), else the burst it fell in, by its first instant.
pub(crate) fn unconfirmed_sentence(decision: &Value) -> Option<String> {
    if decision.get("confirmed").and_then(Value::as_bool) != Some(false) {
        return None;
    }
    let text = |key: &str| decision.get(key).and_then(Value::as_str).unwrap_or("");
    let made = match (text(BATCH_ARG), text("burst")) {
        (key, _) if !key.is_empty() => format!("made in batch {key}"),
        (_, burst) if !burst.is_empty() => format!(
            "made in a burst of declines at {} (several inside one second)",
            web::when(burst)
        ),
        _ => "made in a batch or a burst".to_string(),
    };
    Some(format!(
        "unconfirmed: no word, {made}, so it counts as no evidence"
    ))
}

pub(crate) fn decision_element(decision: &Value) -> String {
    decision_element_linking(decision, true)
}

/// [`decision_element`], with the walk link only when `walk_link` — the walk itself draws its
/// declines without a link back to the page they are already on.
pub(crate) fn decision_element_linking(decision: &Value, walk_link: bool) -> String {
    let text = |key: &str| decision.get(key).and_then(Value::as_str).unwrap_or("");
    let outcome = text("outcome");
    let minted = text("minted");
    let mut attributes: Vec<(&str, String)> = vec![
        ("outcome", outcome.to_string()),
        ("severity", text("severity").to_string()),
        ("at", web::when(text("decided_at"))),
        (
            "undo",
            // ★ The asymmetry, said rather than hidden: a publication is undone by deleting
            // the annotation it minted (a separate, visible act under the same capability);
            // a decline is REVISED (browse 0.14.0, ledger #653) — a later decision that names
            // it, with both kept, because the decline is the record.
            match outcome {
                "published" => format!(
                    "Published. Undoing this is a separate act: `delete {minted}` — the \
                     annotation, not the finding."
                ),
                _ => "Declined. The decline is the record: a finding is never deleted, and a \
                      re-run knows a person looked and said no. It can be revised — \
                      confirmed with a word, withdrawn, or reversed — by a later decision \
                      that names it, and both are kept."
                    .to_string(),
            },
        ),
    ];
    let reason = text(REASON_ARG);
    if !reason.is_empty() {
        attributes.push((REASON_ARG, reason.to_string()));
    }
    // ★ The "real, reproduced" mark (ledger #696), in words.
    if decision.get(REPRODUCED_ARG).and_then(Value::as_bool) == Some(true) {
        attributes.push((
            REPRODUCED_ARG,
            "reproduced — a human showed the defect happen; the note says how".to_string(),
        ));
    }
    if let Some(why) = unconfirmed_sentence(decision) {
        attributes.push(("unconfirmed", why));
        if walk_link {
            attributes.push(("walk-href", crate::walk::href(None)));
            attributes.push(("walk-label", crate::walk::REVISIT_LABEL.to_string()));
        }
    }
    if !minted.is_empty() {
        attributes.push(("minted", minted.to_string()));
        attributes.push(("minted-href", browse_url(minted)));
    }
    let note = text("note");
    let attributes: Vec<(&str, &str)> = attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
    wrap("decision", &attributes, &element("note", &[], note))
}

/// The wording for one decision value. ⚠ The SET is the contract's; only these words are
/// ours, and a value this table does not know keeps its own word rather than disappearing.
pub(crate) fn decision_label(value: &str) -> &str {
    match value {
        PUBLISH_DECISION => "Publish to Gonk",
        REASONED_DECISION => "Decline",
        other => other,
    }
}

/// Where a finding came from, in one line.
pub(crate) fn provenance(row: &Value) -> String {
    let text = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or("");
    let mut parts: Vec<String> = Vec::new();
    match text("creator") {
        "" => parts.push("an unnamed reviewer".to_string()),
        who => parts.push(format!("found by {who}")),
    }
    if !text("generated_by").is_empty() {
        parts.push(format!("in pass {}", text("generated_by")));
    }
    if !text("created").is_empty() {
        parts.push(web::when(text("created")));
    }
    if !text("content_hash").is_empty() {
        parts.push(format!("against {}", text("content_hash")));
    }
    parts.join(" · ")
}

// ------------------------------------------------------------------ the live badge

/// Read [`crate::trigger::DEPTH`]'s JSON face through the kernel, under the CALLER's
/// capability.
///
/// ★ **Through the kernel, although this very process holds the counters.** The depth is a
/// resource with a capability floor now
/// ([#464](http://localhost:1060/l/default/item/464) chose that over minting the space's read
/// token), and a page reaching past the floor into `crate::trigger`'s own functions would
/// make the floor decorative: the rendering caller would be shown a number the same caller is
/// refused at the door. It also means the badge and the socket answer from one place.
async fn read_depth(inv: &Invocation<'_>) -> Result<Value> {
    let answer = inv
        .issue(
            Request::new(
                Verb::Source,
                Iri::parse(crate::trigger::DEPTH)
                    .map_err(|e| Error::Endpoint(format!("{}: {e}", crate::trigger::DEPTH)))?,
            )
            .with_arg("as", ArgRef::Inline(JSON.as_bytes().to_vec())),
        )
        .await?;
    serde_json::from_slice(&answer.bytes).map_err(|e| {
        Error::Endpoint(format!(
            "{} did not answer JSON: {e}",
            crate::trigger::DEPTH
        ))
    })
}

/// The sentence that resource wrote — never re-derived here, so the badge, the page and the
/// socket cannot disagree about what a queue is doing.
fn depth_sentence(status: &Value) -> &str {
    status
        .get("sentence")
        .and_then(Value::as_str)
        .unwrap_or("The review queue's depth could not be read.")
}

/// The word the stylesheet colors by. The only thing this face adds to the resource's own
/// answer, because a color is presentation and a count is not.
///
/// ⚠ **`in_flight` is asked BEFORE the count, and that ordering is a bug fix.** It used to be
/// a guard on the `Some(_)` arm, so a pass running against an EMPTY inbox — which is the
/// ordinary case, because the reactor moves the tuple out of the inbox before it starts the
/// work — rendered as `empty`. The badge was showing "nothing is happening" during the one
/// interval when something was ([#469](http://localhost:1060/l/default/item/469)).
fn depth_kind(status: &Value) -> &'static str {
    let yes = |key: &str| status.get(key).and_then(Value::as_bool).unwrap_or(false);
    if !yes("configured") {
        return "absent";
    }
    if status.get("unreadable").is_some_and(|v| !v.is_null()) {
        return "error";
    }
    if yes("stuck") {
        return "stuck";
    }
    if yes("in_flight") {
        return "working";
    }
    match status.get("waiting").and_then(Value::as_u64) {
        // An empty queue that JUST finished something is a different statement from an empty
        // queue that has been idle for an hour, and only the first one answers "is anything
        // happening". See [`BADGE_RECENT_MS`].
        Some(0) | None => match depth_activity(status) {
            Some(_) => "recent",
            None => "empty",
        },
        Some(_) => "count",
    }
}

/// What the badge draws a spark for: a pass running now, or one that ended inside
/// [`BADGE_RECENT_MS`]. `None` = nothing to say.
///
/// ★ This is the ACTIVITY question, and it is not the depth question. "Is there a backlog"
/// and "is anything happening" have different answers on a fast queue, and the badge was
/// only ever answering the first ([#469](http://localhost:1060/l/default/item/469)). Both
/// answers come out of the same poll of the same resource — the numbers were already in
/// `urn:iki:gonk:review:depth` and were being discarded here.
fn depth_activity(status: &Value) -> Option<&'static str> {
    if status.get("in_flight").and_then(Value::as_bool) == Some(true) {
        return Some("running");
    }
    match status.get("since_last_pass_ms").and_then(Value::as_u64) {
        Some(ms) if ms <= BADGE_RECENT_MS => Some("recent"),
        _ => None,
    }
}

/// The queue's whole observable state as one opaque token: what a poll compares against the
/// poll before it to decide whether there is anything new to show.
///
/// ★ **It is a REVISION, not a timestamp**, so it is stable while nothing moves — which is
/// what makes "refresh the list only on news" possible at all. Every number here is one the
/// depth resource already publishes, and each one changing means a finding may have appeared,
/// been handed to a pass, or been given up on.
///
/// ⚠ **What it cannot see: a finding minted by ANOTHER process.** `passes_*` are this
/// server's own counters ([`crate::trigger::Passes`] — "what this process has spent"), and
/// `waiting`/`handled` are this server's queue. A review run from a second gonk, or by hand
/// through the CLI, writes findings into the same browse graph and moves none of these, so
/// this page will not learn of it until its own queue moves. A revision on the findings
/// resource itself is `ikigai-browse`'s to offer and is reported up rather than guessed at
/// here.
fn depth_rev(status: &Value) -> String {
    let n = |key: &str| match status.get(key).and_then(Value::as_u64) {
        Some(value) => value.to_string(),
        None => "-".to_string(),
    };
    format!(
        "{}.{}.{}.{}.{}",
        n("waiting"),
        n("handled"),
        n("dead_lettered"),
        n("passes_succeeded"),
        n("passes_failed")
    )
}

/// `urn:iki:gonk:fragment:queue-depth` — the nav badge, polled by htmx.
///
/// # ★ Why this exists at all: it is the liveness signal, not decoration
///
/// Brian asked for *"notifications so someone knows there are things in the queue (kind of
/// like the Live indicator in the Web demo)"*. ⚠ That indicator is a **static dot**; what is
/// actually live in web-demo is `hx-trigger="load, every 1s"` on the nav clock, and this is
/// that shape. But the reason is stronger than a nicety: `SpaceReactor::watch` catches up at
/// startup and then lives on a thread, and **a watcher thread that dies while gonk lives
/// drains nothing and says nothing until a restart**. gonk runs no log at all
/// ([#383](http://localhost:1060/l/default/item/383)), so a depth that stops falling is the
/// only symptom there is, and it has to be somewhere a person is already looking.
///
/// A stuck queue looks like this: the badge shows a number, it does not go down, and the
/// Queue page's own line says `NONE IN FLIGHT`. A slow one shows a number that falls and a
/// pass in flight. They are told apart by the second fact, never by the first.
///
/// ⚠ **[`BADGE_EVERY`] is ten seconds, not one.** The clock in web-demo is a clock and has to
/// tick; this is a queue whose entries take a model call each, and every poll here is an
/// XSLT render plus a directory listing. A second would cost this server more than the thing
/// it is watching.
///
/// # ★★ What one poll carries, after [#469](http://localhost:1060/l/default/item/469)
///
/// The first live end-to-end run showed the cadence was not the problem and the RENDERING
/// was: a pass ran in three seconds between two polls, and a badge that draws only a depth
/// had nothing to say about it either time. One poll now answers three questions from the
/// one read it was already doing:
///
/// - **how deep** — `count` and `kind`, as before;
/// - **is anything happening** — `depth_activity`, which survives a pass shorter than the
///   interval because its window IS the interval ([`BADGE_RECENT_MS`]);
/// - **is there anything new to show** — `depth_rev`, which `web/gonk.js` compares against
///   the previous poll's and turns into one [`NEWS_EVENT`] when it changes.
///
/// ★ So the Queue page's findings list refreshes off THIS poll and has no clock of its own:
/// one cadence, owned in Rust, and a list that is re-fetched when there is news rather than
/// every ten seconds regardless.
pub struct Badge {
    pub web: Arc<Web>,
}

impl Badge {
    /// The badge over `web`. What it remembers between polls lives in `web`'s epochs
    /// ([`Reads`]), shared with the Queue page.
    pub fn new(web: Arc<Web>) -> Badge {
        Badge { web }
    }
}

#[async_trait]
impl Endpoint for Badge {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(format!(
                "the queue badge answers Source, not {:?}",
                inv.request.verb
            )));
        }
        let (kind, mut title, activity, rev) = match read_depth(inv).await {
            Ok(status) => (
                depth_kind(&status),
                depth_sentence(&status).to_string(),
                depth_activity(&status),
                depth_rev(&status),
            ),
            // No `gonk.review.space`: nothing is bound, so there is nothing to show — and
            // nothing is the right answer rather than a zero, which would say "empty queue".
            // The host span collapses on `.queue-badge:empty`.
            Err(Error::Unresolved(_) | Error::NotFound(_)) => return Ok(web::html(String::new())),
            // ⚠ A badge that renders nothing when it cannot read is a badge that looks like
            // an empty queue. It says so instead, in the one character it has room for.
            // ⚠ And NO revision: a depth that cannot be read says nothing about whether the
            // findings list has changed, so the list is left alone. A stale list beside a red
            // badge is honest; a list that re-fetches every ten seconds because the badge is
            // broken is a second failure on top of the first.
            Err(e) => ("error", format!("{e}"), None, String::new()),
        };

        // ★★ THE TWO NUMBERS (ledger #496): how many findings are waiting for a HUMAN, split
        // the way the Queue page splits them — the serious ones it asks about, and the rest
        // it only counts. The request depth (tuples waiting for a PASS) stays in the sentence
        // and in the color; it is the liveness half and it is unchanged.
        //
        // ⚠ The cost, stated: one findings read per readable root per poll was ~40ms a root
        // (measured 2026-09-21), fine at seven roots and ~1.9 s a poll at 47 (ledger #667,
        // measured 2026-10-01: one core held near 100% by a page polling every two seconds).
        // By 2026-10-09 it was ~0.85 s a root whatever the root held (ledger #947: browse's
        // listing loads every finding in the archive to keep one repository's), so a cold
        // badge took 49 s. So a root is re-read only when its epoch has moved — a file change
        // the watch cut, or a write through the browse family — a poll after no change reads
        // nothing, the misses are read several at once, and the Queue page reads the same
        // memo ([`read_answers`]). And since ledger #4138 a poll after an event that moved
        // EVERY root's epoch no longer waits for them all: it answers from the last count,
        // says how old it is, and the recount runs behind it ([`read_answers_or_last`]).
        // A count face on the findings resource, and a listing that
        // reads one repository's findings, would still be cheaper per miss; both are
        // browse's to offer.
        let counts = pending_counts(&self.web, inv).await;
        // An idle, empty request queue with serious findings waiting is not `empty`: the
        // dim style says "nothing for anyone", and there is something for someone.
        let kind = if kind == "empty" && counts.serious > 0 {
            "count"
        } else {
            kind
        };
        title.push(' ');
        title.push_str(&counts.sentence());
        // ★ The two counts join the revision, and that closes a gap the old one had: a
        // finding minted by ANOTHER process, or decided from another tab, moved nothing in
        // this server's own counters and so never refreshed the list. A pending count is a
        // fact about the store, whoever wrote it.
        // The hidden count joins it too: a verdict landing (a backfill, a pass's judge) moves
        // a row out of the list, and that is news the list should refresh on.
        // ★ And so does the number of verdicts on file (ledger #702 item 5): a verdict that
        // confirms or is unsure hides nothing, so it moved none of the three counts and the
        // list never learned of it — yet it reorders the list (confirmed first) and labels its
        // row. Verdicts are archived once per finding and judge, so the number only grows
        // while the findings stay pending. ⚠ It is a count, not a digest: a decision that
        // takes a judged row out of pending lowers it, so a decision, a new finding and a new
        // verdict all landing between two polls could leave the whole key where it was. That
        // is three writes inside ten seconds against a list a person is reading, and the next
        // write moves it again.
        let rev = if rev.is_empty() {
            rev
        } else {
            format!(
                "{rev}.{}.{}.{}.{}",
                counts.serious, counts.other, counts.judged_out, counts.verdicts
            )
        };
        let (count, other) = (counts.serious.to_string(), counts.other.to_string());
        let mut attributes = vec![
            ("view", "queue-badge"),
            ("kind", kind),
            ("count", count.as_str()),
            ("other", other.as_str()),
            ("title", title.as_str()),
        ];
        if let Some(activity) = activity {
            attributes.push(("activity", activity));
        }
        if !rev.is_empty() {
            attributes.push(("rev", rev.as_str()));
        }
        let doc = envelope("page", &attributes, "");
        Ok(web::html(
            render::render(&doc, false).map_err(web::render_err)?,
        ))
    }

    fn name(&self) -> &str {
        "gonk-queue-badge"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-queue-badge")
            .title("The review queue's depth, for the header")
            .summary(
                "Two numbers, one state word and one revision, polled by the Queue link in \
                 the header. The numbers are what is waiting for a HUMAN: findings in the \
                 serious set `gonk.queue.serious` names (plus any unrated) that the Queue \
                 SHOWS — not the ones the judge's latest verdict refutes, which it hides by \
                 default and the tooltip counts by name (ledger #704) — and the rest, minted \
                 and counted, not queued. The color, the spark and the tooltip's \
                 first sentence render `urn:iki:gonk:review:depth` unchanged, and that half \
                 is a LIVENESS signal rather than a count: a queue that is armed and not \
                 empty with nothing in flight is a dead watcher, and a pass shorter than \
                 the poll interval still reports itself, because the window the activity is \
                 measured over is the interval itself. The revision is what the Queue \
                 page's findings list refreshes on, so there is one cadence on this server \
                 and not two.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(ikigai_browse::CAP_WILDCARD)
            .input(web::as_html_arg())
            .output(web::HTML)
    }
}

/// What the filter MATCHED and what the page DREW, which are different numbers.
fn count_sentence(
    matched: usize,
    drawn: usize,
    state: &str,
    chosen: &[String],
    scope: &str,
) -> String {
    let where_ = match chosen {
        [one] => one.clone(),
        many => format!("{} repositories", many.len()),
    };
    // ⚠ "serious" is the SCOPE's name on the count, not a claim about every row in it: an
    // unrated row and a decided row of any word are listed under it too.
    let serious = if scope == SCOPE_SERIOUS {
        "serious "
    } else {
        ""
    };
    if drawn < matched {
        let sentence =
            format!("showing the first {drawn} of {matched} {serious}{state} findings in {where_}");
        match crate::rows::cap_clause(drawn, matched) {
            Some(clause) => format!("{sentence} ({clause})"),
            None => sentence,
        }
    } else {
        format!(
            "{matched} {serious}{state} finding{} in {where_}",
            if matched == 1 { "" } else { "s" }
        )
    }
}

/// The two attributes a form carries so its re-render keeps the shown mode (ledger #704): the
/// field's NAME, built by [`crate::verdict::form_field`] so no stylesheet spells the verdict
/// word, and its value — [`crate::verdict::SHOW`] only when shown.
pub(crate) fn shown_attributes<'a>(
    attributes: &mut Vec<(&'a str, &'a str)>,
    field: &'a str,
    shown: bool,
) {
    attributes.push(("shown-field", field));
    attributes.push(("shown-value", if shown { crate::verdict::SHOW } else { "" }));
}

/// The line naming the undecided rows the judge refuted — hidden, or shown on request — with
/// the one link that flips the mode (ledger #704). `q` builds this view's query for a mode.
pub(crate) fn verdict_line(n: usize, shown: bool, q: impl Fn(bool) -> String) -> String {
    let (text, label) = if shown {
        crate::verdict::shown_sentence(n)
    } else {
        crate::verdict::hidden_sentence(n)
    };
    verdict_element(n, shown, &text, label, &q(!shown))
}

/// [`verdict_line`]'s element, for a view that words its own sentence (the batch view).
pub(crate) fn verdict_element(
    n: usize,
    shown: bool,
    text: &str,
    label: &str,
    query: &str,
) -> String {
    element(
        "hidden",
        &[
            ("kind", if shown { "judged-shown" } else { "judged-out" }),
            ("count", &n.to_string()),
            ("href", &page_url(query)),
            ("rows-url", &rows_url(query)),
            ("label", label),
        ],
        text,
    )
}

pub(crate) fn flag(yes: bool) -> &'static str {
    if yes {
        "true"
    } else {
        "false"
    }
}

/// `state=pending`, `state=pending&repo=x`, `state=pending&severity=all` — the query both
/// URLs carry. The default scope is left OUT, so a URL narrowed to the serious set is the
/// plain one and only the widened page says so.
pub(crate) fn query(state: &str, repo: Option<&str>, scope: &str, shown: bool) -> String {
    let mut out = format!("state={state}");
    if let Some(repo) = repo.filter(|r| !r.is_empty()) {
        out.push_str(&format!("&repo={repo}"));
    }
    if scope != SCOPE_SERIOUS {
        out.push_str(&format!("&{SCOPE_ARG}={scope}"));
    }
    out.push_str(&crate::verdict::query_part(shown));
    out
}

pub(crate) fn page_url(query: &str) -> String {
    format!("{QUEUE_PATH}?{query}")
}

pub(crate) fn rows_url(query: &str) -> String {
    format!("{ROWS_PATH}?{query}")
}

/// The query a self-refresh repeats: the filter AND the row bound this request was made
/// with, so a refresh shows what the human is already looking at rather than the default.
fn refresh_query(
    state: &str,
    repo: Option<&str>,
    scope: &str,
    shown: bool,
    limit: Option<&str>,
) -> String {
    match limit.map(str::trim).filter(|l| !l.is_empty()) {
        Some(limit) => format!("{}&limit={limit}", query(state, repo, scope, shown)),
        None => query(state, repo, scope, shown),
    }
}

/// A `urn:*` resource's page in gonk's own browse shell.
pub(crate) fn browse_url(iri: &str) -> String {
    format!("{}/{iri}", crate::k::ROOTS_PATH)
}

#[async_trait]
impl Endpoint for QueuePage {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(
                "the queue page answers Source only".to_string(),
            ));
        }
        web::html_only(inv)?;
        self.body(inv, &Params::from(inv)?, None, Echo::Nothing)
            .await
    }

    fn name(&self) -> &str {
        if self.fragment {
            "gonk-fragment-queue"
        } else {
            "gonk-page-queue"
        }
    }

    fn describe(&self) -> Description {
        let id = self.name();
        let described = crate::web::page_description(id)
            .title(if self.fragment {
                "The review queue, as a fragment"
            } else {
                "The review queue"
            })
            .summary(
                "Every machine review finding this caller's grant may read, in the triage \
                 order `urn:repo:{repo}:findings` returns them, with the model's proposed \
                 severity, the human's rating once there is one, and — for a caller holding \
                 `urn:cap:annotate` — a publish/decline form whose menus are rendered from \
                 the finding resource's OWN contract rather than from any list held here. \
                 It also shows the git-event trigger's intray depth, which no other face \
                 has, so \"nothing has happened yet\" and \"39 still queued\" are different \
                 sentences. ⚠ A queue, not a gate: nothing in it blocks a commit, a push or \
                 a merge.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .input(
                ArgSpec::new("state")
                    .optional()
                    .class(XSD_STRING)
                    .summary(
                        "which part of the pipeline to show — the values \
                         `urn:repo:{repo}:findings` declares (pending, published, declined, \
                         all). Validated against that contract, never against a list here.",
                    )
                    .default_value("pending"),
            )
            .input(
                ArgSpec::new("repo")
                    .optional()
                    .class(XSD_STRING)
                    .summary("one configured browse root; omitted = every root this grant reads"),
            )
            .input(
                ArgSpec::new("limit")
                    .optional()
                    .class(XSD_STRING)
                    .summary(crate::rows::limit_summary()),
            )
            .input(
                ArgSpec::new(SCOPE_ARG)
                    .optional()
                    .class(XSD_STRING)
                    .one_of([SCOPE_SERIOUS, SCOPE_ALL])
                    .default_value(SCOPE_SERIOUS)
                    .summary(
                        "which rows ask for a decision: `serious` — the set \
                         `gonk.queue.serious` names, plus any unrated row — or `all`. The \
                         rest are minted, anchored and counted either way; they are just not \
                         queued.",
                    ),
            );
        // ★ Named by the findings contract's refuting verdict word (`crate::verdict`), so it is
        // declared only once a verdict set is adopted — a gonk with no browse has no rows to
        // hide and no word to name the argument by.
        let described = match crate::verdict::refuted_arg() {
            Some(arg) => described.input(
                ArgSpec::new(arg)
                    .optional()
                    .class(XSD_STRING)
                    .one_of([crate::verdict::HIDE, crate::verdict::SHOW])
                    .default_value(crate::verdict::HIDE)
                    .summary(
                        "the undecided findings the judge's LATEST verdict refutes (ledger \
                         #704): `hide` — left out of the rows and the batch groups, under every \
                         severity scope, and counted in a line above them with the link that \
                         shows them — or `show`, listed folded last with the judge's answers. \
                         Nothing is written either way: they stay pending and decidable, and a \
                         later verdict that does not refute brings one back. A decided finding \
                         is never hidden, and neither is an unjudged or uncertain one. The \
                         argument is named by the refuting word of the findings contract's \
                         `verdict` set.",
                    ),
            ),
            None => described,
        };
        described
            .input(
                ArgSpec::new(crate::walk::SUMMARY_ARG)
                    .optional()
                    .class(XSD_STRING)
                    .one_of([crate::walk::WALK])
                    .summary(
                        "`unconfirmed`: the WALK instead of the rows (ledger #653) — every \
                         unconfirmed decline that still steers a pending finding, grouped by \
                         the burst or batch it was made in, oldest first, each with the forms \
                         that confirm it with a word, withdraw it, or reverse it. Offered when \
                         `urn:repo:{repo}:findings` declares the same `summary` word.",
                    ),
            )
            // ★ Declared (ledger #682 item 2): the page answered `?group=` from ledger #506 on
            // and the manifold never listed it. No `one_of`, for the reason `state` has none:
            // the kinds are the findings contract's own `group` set, read on every request.
            .input(
                ArgSpec::new(crate::batch::GROUP_ARG)
                    .optional()
                    .class(XSD_STRING)
                    .summary(
                        "one group kind: the BATCH view instead of the rows (ledger #506) — \
                         the pending findings grouped by that kind, each group declinable in \
                         one decision. The kinds are the values `urn:repo:{repo}:findings` \
                         declares for its own `group` input, validated against that contract, \
                         never against a list here. Pending only, so a `state` other than \
                         pending is refused beside it, and so is `summary` (a different view).",
                    ),
            )
            .input(web::as_html_arg())
            .output("text/html")
    }
}

/// `xsd:string`, spelled once.
const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";

// -------------------------------------------------------------------- the decision

/// `urn:iki:gonk:queue:decide` — one human decision, from the queue page's form.
///
/// ★ **It declares `urn:cap:annotate`, and that is not decoration.** Every call it can make
/// is `Sink urn:iki:finding:{id}`, which requires exactly that token — so declaring it here
/// is true, the kernel refuses before dispatch, and `urn:kernel:actions` does not offer the
/// action to a caller who could not complete it. (`crate::k`'s adapter cannot declare a floor
/// because its target is not known until its command is read; this one has a single family.)
pub struct Decide {
    pub web: Arc<Web>,
}

#[async_trait]
impl Endpoint for Decide {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Sink {
            return Err(Error::Endpoint(format!("`{DECIDE_IRI}` answers Sink only")));
        }
        let mut fields = web::form(inv.inline_str("content")?);
        let mut take = |name: &str| fields.remove(name).filter(|v| !v.trim().is_empty());
        let id = take("id").ok_or_else(|| Error::InvalidArgument {
            name: "id".to_string(),
            detail: "the form names no finding".to_string(),
        })?;
        let state = take("_state").unwrap_or_else(|| "pending".to_string());
        let repo = take("_repo");
        let scope = take("_severity");
        // The walk a revision was posted from (ledger #653), so the re-render stays on it.
        let summary = take("_summary");
        // Whether the list it was posted from showed the rows the judge refuted (ledger #704).
        let refuted = take(&crate::verdict::form_field());
        // ★ The door says how a decision was made (ledger #653), as it names the author: a
        // form that tries to say it is refused, not quietly overruled.
        for name in [MADE_ARG, BATCH_ARG] {
            if fields.contains_key(name) {
                return Err(provenance_refused(name));
            }
        }
        // What the person chose, kept aside in case the decision is refused (ledger #657).
        let chose = |name: &str| fields.get(name).filter(|v| !v.trim().is_empty()).cloned();
        let (severity, reason, note) = (chose("severity"), chose(REASON_ARG), chose("content"));
        let reproduced = chose(REPRODUCED_ARG).is_some();
        let revising = chose(REVISES_ARG).is_some();
        // ⚠ **A reason word travels only with a decline.** The form is ONE form with one
        // picker and two buttons, so a person can pick a word and then press Publish — and
        // browse REFUSES a word beside a publish (a publish reason has no consumer). The word
        // was chosen for the other button; dropping it here is reading the form the way the
        // person used it, where refusing would punish a pick they had already abandoned.
        // An empty `reason=` (the "no reason" option) is dropped by the loop below either way.
        if fields.get("decision").map(|d| d.trim()) != Some(REASONED_DECISION) {
            fields.remove(REASON_ARG);
        }
        // ⚠ And the reproduced mark travels only with a PUBLISH, for the same reason: the box
        // sits beside Publish on a form that also has Decline, and browse refuses the mark
        // beside a decline. A tick followed by Decline is a tick the person abandoned.
        if fields.get("decision").map(|d| d.trim()) != Some(PUBLISH_DECISION) {
            fields.remove(REPRODUCED_ARG);
        }
        let target = finding_iri(&id);
        let target_iri = Iri::parse(&target).map_err(|e| Error::InvalidArgument {
            name: "id".to_string(),
            detail: format!("`{target}`: {e}"),
        })?;

        // ★ The manifold decides what the form may send — the rule `crate::web::Act` states,
        // for the same reason: a dropped `severity=` here would not fail, it would silently
        // record the model's proposal as a human's considered rating.
        let description = self
            .web
            .hub
            .describe(&target_iri)
            .ok_or_else(|| Error::NotFound(format!("nothing is bound at `{target}`")))?;
        let spec = description
            .action_specs()
            .into_iter()
            .find(|spec| spec.verb == Verb::Sink)
            .ok_or_else(|| Error::InvalidArgument {
                name: "id".to_string(),
                detail: format!("`{target}` declares no Sink, so nothing can be decided"),
            })?;
        let mut request = Request::new(Verb::Sink, target_iri);
        for (name, value) in fields {
            if name.starts_with('_') || value.trim().is_empty() {
                continue;
            }
            let declared = spec
                .inputs
                .iter()
                .any(|input| input.name == name && input.source != InputSource::Binding);
            if !declared {
                return Err(Error::InvalidArgument {
                    name,
                    detail: format!(
                        "`{target}` does not declare this input for Sink; a form may send only \
                         what the resource's own contract names"
                    ),
                });
            }
            request = request.with_arg(
                name,
                ArgRef::Inline(value.replace("\r\n", "\n").into_bytes()),
            );
        }
        // ★ Stamped at the door: this adapter decides ONE finding per post, so every decision
        // it forwards was made singly — a first answer and a revision from the walk alike.
        // Only when the contract declares the input and the word (see [`made_word`]).
        let declares_made = spec
            .inputs
            .iter()
            .any(|input| input.name == MADE_ARG && input.source != InputSource::Binding);
        if let (true, Some(word)) = (declares_made, made_word(&self.web.hub, MADE_SINGLE)) {
            request = request.with_arg(MADE_ARG, ArgRef::Inline(word.as_bytes().to_vec()));
        }

        // ⚠ A refusal is RENDERED, not returned as a status. The two refusals this resource
        // makes are the interesting ones — "a decision is not overwritten, here is what is on
        // file" and the capability denial — and htmx does not swap a non-2xx response, so
        // returning one would make the page silently ignore the most informative answer the
        // system can give. The capability layer has already refused; this decides how the
        // refusal is read.
        // ★ And rendered WITH WHAT WAS SENT (ledger #657): the finding's form comes back as
        // the person left it, so a refusal costs them nothing but the read.
        let mut kept = None;
        let flash = match inv.issue(request).await {
            Ok(answer) => (
                "ok",
                String::from_utf8_lossy(&answer.bytes).trim().to_string(),
            ),
            Err(e) => {
                let text = format!("{e}");
                kept = Some(Kept {
                    id: id.clone(),
                    severity,
                    reason,
                    note,
                    reproduced,
                    revising,
                    problem: format!(
                        "Not decided — your rating, word and note are kept here. The \
                         refusal: {text}"
                    ),
                });
                ("error", text)
            }
        };
        let rows = QueuePage {
            web: Arc::clone(&self.web),
            fragment: true,
        };
        let params = Params {
            state: Some(state),
            repo,
            limit: None,
            scope,
            group: None,
            summary,
            refuted,
        };
        let echo = match &kept {
            Some(kept) => Echo::Decide(kept),
            None => Echo::Nothing,
        };
        rows.body(inv, &params, Some((flash.0, flash.1.as_str())), echo)
            .await
    }

    fn name(&self) -> &str {
        "gonk-queue-decide"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-queue-decide")
            .title("Publish or decline one finding")
            .summary(
                "The Queue page's form adapter: an urlencoded body naming `id`, `decision` \
                 and optionally `severity`, `reason` (one word from the finding's own \
                 `one_of`, forwarded ONLY with decision=decline and dropped from any other), \
                 `reproduced` (the contract's word: a human showed the defect happen, the note \
                 says how — forwarded ONLY with decision=publish and dropped from any other), \
                 `revises` (the current decision's IRI, from the walk's revise forms and a \
                 published finding's reproduction form) and \
                 `content` (the human's free-text note), plus underscore fields for the \
                 re-render, forwarded to \
                 `urn:iki:finding:{id}`'s Sink under the caller's own capability and answered \
                 with the queue section re-rendered. The door stamps `made=single` on every \
                 decision it forwards (ledger #653); a form naming `made` or `batch` is \
                 refused. ⚠ A refusal — a capability denial, or a \
                 second decision that would CHANGE a recorded one — is rendered into that \
                 section rather than returned as a status, because the refusal is the most \
                 informative answer here and a page that drops it teaches people to ignore \
                 refusals. It declares `urn:cap:annotate` because every call it can make \
                 requires it: nothing gets published to Gonk except by a human who holds it.",
            )
            .action(
                crate::web::page_action(Verb::Sink)
                    .summary("forward one decision and re-render the queue")
                    .requires(ikigai_browse::CAP_ANNOTATE)
                    .input(ArgSpec::new("content").class(XSD_STRING).summary(format!(
                        "the form: `id`, `decision`, optional `severity`, `reason` (decline \
                         only), `reproduced` (publish only), `revises` and `content`, plus \
                         `_state`, `_repo`, `_severity`, `_summary` and `{}` for the re-render",
                        crate::verdict::form_field()
                    )))
                    .output("text/html"),
            )
            .verb(Verb::Meta)
    }
}

#[cfg(test)]
mod tests {
    use super::{age_words, count_sentence, meaning, split_decision_words, SCOPE_ALL};

    #[test]
    fn the_badge_states_an_age_in_words() {
        use std::time::Duration;
        assert_eq!(age_words(Duration::from_millis(400)), "under a second");
        assert_eq!(age_words(Duration::from_secs(12)), "12 s");
        assert_eq!(age_words(Duration::from_secs(185)), "3 min");
        assert_eq!(age_words(Duration::from_secs(7300)), "2 h");
    }

    #[test]
    fn paged_reads_keep_only_complete_answers_and_restore_triage_order() {
        use crate::findings_pages::tests::{hub, FIRST, LAST};
        use std::sync::Arc;
        let (hub, cap, calls) = hub(false);
        let epochs = Arc::new(crate::watch::Epochs::new(["demo".to_string()]));
        let slot = (
            "demo".to_string(),
            "scoped".to_string(),
            "state=pending".to_string(),
        );
        let read = || {
            super::read_through(
                Arc::clone(&hub),
                cap.clone(),
                Some(Arc::clone(&epochs)),
                slot.clone(),
                super::findings_request("demo", ("state", "pending")),
            )
        };
        let answer = futures::executor::block_on(read()).unwrap();
        assert_eq!(answer[0]["id"], LAST);
        assert_eq!(answer[1]["id"], FIRST);
        assert_eq!(*calls.lock().unwrap(), [None, Some(FIRST.to_string())]);
        assert!(Arc::ptr_eq(
            &answer,
            &futures::executor::block_on(read()).unwrap()
        ));
        assert_eq!(
            calls.lock().unwrap().len(),
            2,
            "all pages are memoized together"
        );

        let (hub, cap, calls) = crate::findings_pages::tests::hub(true);
        let epochs = Arc::new(crate::watch::Epochs::new(["demo".to_string()]));
        for _ in 0..2 {
            let answer = futures::executor::block_on(super::read_through(
                Arc::clone(&hub),
                cap.clone(),
                Some(Arc::clone(&epochs)),
                slot.clone(),
                super::findings_request("demo", ("state", "pending")),
            ));
            assert!(answer.unwrap_err().contains("later page failed"));
        }
        assert_eq!(
            *calls.lock().unwrap(),
            [None, Some(FIRST.to_string()), None, Some(FIRST.to_string())],
            "a failed read never memoizes its first page"
        );
    }

    /// ★ Ledger #480: the queue's count sentence names the cap when the cap is what stopped it.
    #[test]
    fn a_queue_the_cap_stopped_names_the_cap() {
        let max = crate::rows::MAX_ROWS;
        let roots = ["demo".to_string()];
        assert_eq!(
            count_sentence(700, max, "pending", &roots, SCOPE_ALL),
            format!(
                "showing the first {max} of 700 pending findings in demo (one page draws at \
                 most {max} rows)"
            )
        );
        assert_eq!(
            count_sentence(700, 50, "pending", &roots, SCOPE_ALL),
            "showing the first 50 of 700 pending findings in demo"
        );
    }

    /// ★ The decision split, over the summary SHAPE browse 0.14.0 writes — sentences, each
    /// `word: meaning.`, the revision-only one naming `revises=` inside its own meaning. Made-up
    /// words: the real ones are the contract's.
    #[test]
    fn a_word_whose_meaning_needs_revises_is_revision_only() {
        let words: Vec<String> = ["ayes", "nays", "unsay"].map(String::from).to_vec();
        let summary = "ayes: mint it (urn:cap:x). nays: record a no — kept, so a re-run \
                       knows. unsay: withdraw the current answer (with revises=, or a repeat) — \
                       undecided again.";
        let split = split_decision_words(summary, &words);
        assert_eq!(split.answers, ["ayes", "nays"]);
        assert_eq!(split.revision_only, ["unsay"]);

        // ⚠ A word that merely ENDS another (`say` in `unsay`) is not a marker, and a meaning
        // stops at the next word's marker, so `revises=` in a LATER meaning is not this one's.
        let words: Vec<String> = ["say", "unsay"].map(String::from).to_vec();
        let split = split_decision_words("say: answer. unsay: needs revises=.", &words);
        assert_eq!(split.answers, ["say"]);
        assert_eq!(split.revision_only, ["unsay"]);
    }

    /// A summary that defines no word reads as the pre-0.14 contract: every word an answer.
    #[test]
    fn a_summary_that_defines_no_word_makes_every_word_an_answer() {
        let words: Vec<String> = ["ayes", "nays"].map(String::from).to_vec();
        let split = split_decision_words("the human's answer; revises= exists", &words);
        assert_eq!(split.answers, ["ayes", "nays"]);
        assert!(split.revision_only.is_empty());
    }

    /// The summary shape `ikigai-browse` builds: prose, then `word: meaning; …` to the end.
    /// ⚠ Made-up words: the real ones are never spelled in this file.
    const SUMMARY: &str = "why, in one word — only with one decision. Omitted = none. \
                           alpha: the first — with a comma, and \"quotes\"; beta-gamma: a \
                           hyphenated word; delta: the last one.";

    #[test]
    fn a_meaning_is_read_from_word_colon_to_the_next_separator() {
        assert_eq!(
            meaning(SUMMARY, "alpha").as_deref(),
            Some("the first — with a comma, and \"quotes\"")
        );
        assert_eq!(
            meaning(SUMMARY, "beta-gamma").as_deref(),
            Some("a hyphenated word")
        );
        assert_eq!(meaning(SUMMARY, "delta").as_deref(), Some("the last one"));
    }

    #[test]
    fn a_word_the_summary_does_not_define_has_no_meaning() {
        assert_eq!(meaning(SUMMARY, "epsilon"), None);
        // `gamma` ends a defined word; it is not itself defined.
        assert_eq!(meaning(SUMMARY, "gamma"), None);
        assert_eq!(meaning("", "alpha"), None);
    }
}
