//! The hub's consulted-prefix shadow, as a resource (ledger
//! [#4986](http://localhost:1062/l/default/item/4986)).
//!
//! ```text
//! urn:iki:gonk:kernel:shadow:prefix   Source  what core's consulted-prefix shadow has counted in the hub
//! ```
//!
//! Core 0.5.15 can record, for every answer a kernel keeps, the prefix of its resolution chain the
//! answer was a function of, and count what a cache key on that prefix would have shared (ledger
//! #4984, ikigai-core `docs/design/consulted-prefix-key.md`). It is a measurement only: no lookup,
//! no store and no answer changes. `gonk.kernel.prefix_shadow = true` turns it on in the HUB, the
//! one kernel every door issues into ([`crate::compose_serving_with_shadow`]); off, the default,
//! the hub is built exactly as before. The door kernels store nothing (`crate::doors`), so a shadow
//! there would count nothing.
//!
//! This resource reads the hub's own counters, so it says what the kernel is doing, not what the
//! config file asked for: with the switch off it answers that, plainly, and it is never an error.
//! It is live (uncacheable), and it requires [`crate::system::CAP_READ`], the token of the
//! operator's other readouts about this server, declared and enforced.
//!
//! The name is the type first, then a named partition: the `kernel`'s `shadow` of kind `prefix`.
//! A Turtle face would need vocabulary terms, so there is none.

use std::sync::{Arc, OnceLock, Weak};
use std::time::Instant;

use async_trait::async_trait;
use ikigai_core::{
    ArgSpec, Description, Endpoint, EndpointSpace, Error, Exact, Expiry, Invocation, Kernel,
    PrefixShadowCounts, ReprType, Representation, Result, Verb, SHADOW_KEYS,
};
use serde_json::{json, Value};

/// The config key that turns the shadow on in the hub.
pub const KEY: &str = "gonk.kernel.prefix_shadow";

/// The counts, as a resource.
pub const COUNTS: &str = "urn:iki:gonk:kernel:shadow:prefix";

const JSON: &str = "application/json";
const TEXT: &str = "text/plain";

/// The family: built before the hub, given to it as one of its spaces, then
/// [attached](Shadow::attach) to it once it exists.
#[derive(Default)]
pub struct Shadow {
    hub: OnceLock<Weak<Kernel>>,
    built: OnceLock<Instant>,
}

impl Shadow {
    /// A family attached to nothing yet.
    pub fn new() -> Arc<Shadow> {
        Arc::new(Shadow::default())
    }

    /// Hand the family the hub it reads, right after the hub is built: the time since the kernel
    /// was built counts from here. A second call is a no-op.
    pub fn attach(&self, hub: &Arc<Kernel>) {
        if self.hub.set(Arc::downgrade(hub)).is_ok() {
            let _ = self.built.set(Instant::now());
        }
    }

    /// The one resource, [`COUNTS`].
    pub fn space(self: &Arc<Self>) -> EndpointSpace {
        EndpointSpace::new().bind(Exact::new(COUNTS), CountsEndpoint(Arc::clone(self)))
    }

    /// The hub's counts, `None` when its shadow is off.
    fn counts(&self) -> Result<Reading> {
        let hub = self
            .hub
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| Error::Unavailable("the hub is not attached yet".to_string()))?;
        Ok(Reading {
            counts: hub.prefix_shadow_counts(),
            since_built_seconds: self.built.get().map_or(0, |at| at.elapsed().as_secs()),
        })
    }
}

/// The startup line, printed only when the switch is on.
pub fn banner_line() -> String {
    format!(
        "ikigai-gonk: the consulted-prefix shadow is on in the hub ({KEY} = true): it counts what \
         a cache key on each kept answer's consulted prefix would have shared, at most \
         {SHADOW_KEYS} keys, and changes no answer. Read it at {COUNTS}."
    )
}

/// What one read found.
struct Reading {
    counts: Option<PrefixShadowCounts>,
    since_built_seconds: u64,
}

/// `numerator / kept`, or `None` before anything was kept.
fn per_kept(numerator: u64, kept: u64) -> Option<f64> {
    (kept > 0).then_some(numerator as f64 / kept as f64)
}

impl Reading {
    fn json(&self) -> Value {
        let Some(c) = self.counts else {
            return json!({ "on": false, "key": KEY });
        };
        json!({
            "on": true,
            "kept": c.kept,
            "exact": c.exact,
            "shared": c.shared,
            "consulted_members": c.consulted_members,
            "chain_members": c.chain_members,
            "whole_keys": c.whole_keys,
            "prefix_keys": c.prefix_keys,
            "untracked": c.untracked,
            "shared_per_kept": per_kept(c.shared, c.kept),
            "mean_consulted_members": per_kept(c.consulted_members, c.kept),
            "mean_chain_members": per_kept(c.chain_members, c.kept),
            "since_built_seconds": self.since_built_seconds,
            "table_keys": SHADOW_KEYS,
        })
    }

    fn text(&self) -> String {
        let Some(c) = self.counts else {
            return format!(
                "The consulted-prefix shadow is off in this hub, so there is nothing to count. To \
                 turn it on, set {KEY} = true in the config home's config.toml and restart gonk. \
                 It changes no answer.\n"
            );
        };
        let ratio = |numerator| match per_kept(numerator, c.kept) {
            Some(value) => format!("{value:.3}"),
            None => "not measured yet: nothing has been kept".to_string(),
        };
        let since =
            crate::backup::humanize(std::time::Duration::from_secs(self.since_built_seconds));
        format!(
            "The consulted-prefix shadow is on in this hub. It measures, and changes no answer.\n\
             Kept: {kept} answers kept in the hub's cache and recorded.\n\
             Exact: {exact} of them needed their whole resolution chain.\n\
             Shared: {shared} would have been shared by a key on the consulted prefix.\n\
             Consulted members: {consulted}, summed over the kept answers.\n\
             Chain members: {chain}, summed over the kept answers, the root counted.\n\
             Whole keys: {whole} distinct whole-chain keys.\n\
             Prefix keys: {prefix} distinct consulted-prefix keys.\n\
             Untracked: {untracked} kept answers not recorded because the table of {table} keys \
             was full.\n\
             Shared per kept answer: {shared_ratio}.\n\
             Mean R, the consulted members per kept answer: {mean_r}.\n\
             Mean chain length, the chain members per kept answer: {mean_chain}.\n\
             Since the hub was built: {since} ({seconds} seconds).\n",
            kept = c.kept,
            exact = c.exact,
            shared = c.shared,
            consulted = c.consulted_members,
            chain = c.chain_members,
            whole = c.whole_keys,
            prefix = c.prefix_keys,
            untracked = c.untracked,
            table = SHADOW_KEYS,
            shared_ratio = ratio(c.shared),
            mean_r = ratio(c.consulted_members),
            mean_chain = ratio(c.chain_members),
            seconds = self.since_built_seconds,
        )
    }
}

struct CountsEndpoint(Arc<Shadow>);

#[async_trait]
impl Endpoint for CountsEndpoint {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        crate::system::require(inv.capability)?;
        let as_json = crate::web::response_face(inv, TEXT, &[TEXT, JSON])? == JSON;
        let reading = self.0.counts()?;
        // Live counters: never cached, since every kept answer moves them.
        let (media, bytes) = if as_json {
            (JSON, reading.json().to_string().into_bytes())
        } else {
            (TEXT, reading.text().into_bytes())
        };
        Ok(
            Representation::new(ReprType::new(media).with_param("charset", "utf-8"), bytes)
                .with_expiry(Expiry::Always),
        )
    }

    fn name(&self) -> &str {
        "gonk-kernel-shadow-prefix"
    }

    fn describe(&self) -> Description {
        Description::new(self.name())
            .title("What the hub's consulted-prefix shadow has counted")
            .summary(
                "For every answer the hub kept since it was built: how many needed their whole \
                 resolution chain, how many a cache key on the consulted prefix would have \
                 shared, the members consulted and the chain members, the distinct keys, and \
                 what did not fit the table; with shared per kept answer, the mean R, the mean \
                 chain length and the time since the hub was built. Says plainly when the \
                 shadow is off (gonk.kernel.prefix_shadow).",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .requires(crate::system::CAP_READ)
            .input(
                ArgSpec::new("as")
                    .summary("the representation to answer in")
                    .class("http://www.w3.org/2001/XMLSchema#string")
                    .one_of([TEXT, JSON])
                    .default_value(TEXT)
                    .optional(),
            )
            .output(TEXT)
            .output(JSON)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_says_so_in_both_faces() {
        let off = Reading {
            counts: None,
            since_built_seconds: 5,
        };
        assert!(off.text().starts_with("The consulted-prefix shadow is off"));
        assert!(off.text().contains(KEY));
        assert_eq!(off.json(), json!({ "on": false, "key": KEY }));
    }

    #[test]
    fn the_derived_lines_wait_for_a_kept_answer() {
        let empty = Reading {
            counts: Some(PrefixShadowCounts::default()),
            since_built_seconds: 0,
        };
        assert!(empty
            .text()
            .contains("Mean R, the consulted members per kept answer: not measured yet"));
        assert_eq!(empty.json()["mean_consulted_members"], Value::Null);
    }
}
