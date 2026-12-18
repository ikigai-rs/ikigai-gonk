//! Ledger [#5080](http://localhost:1062/l/default/item/5080): a per-ledger revision counter in
//! memory under a random process epoch (option A of `docs/design/ledger-revision.md`).
//!
//! - [`a_write_moves_only_its_own_ledger`]: a filing in one ledger leaves another's token.
//! - [`a_store_wide_update_moves_every_ledger`]: `urn:iki:store:update` moves all of them.
//! - [`a_restart_changes_every_token`]: a new process (a new `Web`) is a new epoch.
//! - [`a_comment_and_a_renewal_move_it_and_a_session_summary_does_not`].
//! - [`the_feed_token_differs_across_a_restart`]: `/rev/feed` carries the same epoch.
//! - The drop rule ("a lag moves every counter") is pinned in `src/web/rev.rs`'s unit tests.

use std::sync::Arc;

use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Verb};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::{compose, doors, layers_view, quic, web};
use ikigai_store::DurableStore;

const SUMMARY: &str = r#"{"session": "5e55105e", "machineName": "lawnboy", "harness": "claude", "model": "claude-opus-5-5", "exitStatus": 0, "wallClockMs": 60000}"#;

fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).expect("a test IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

struct Served {
    runtime: tokio::runtime::Runtime,
    hub: Arc<Kernel>,
    _config: tempfile::TempDir,
}

/// One store with two ledgers, `default` and `other`, each with an item.
fn store() -> Served {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
    let served = Served {
        runtime,
        hub,
        _config: tempfile::tempdir().unwrap(),
    };
    served.write("urn:iki:ledger:append", &[("content", "one")]);
    served.write("urn:iki:ledger:other:append", &[("content", "one")]);
    served
}

impl Served {
    fn write(&self, iri: &str, args: &[(&str, &str)]) {
        self.runtime
            .block_on(
                self.hub
                    .issue(request(Verb::Sink, iri, args), &Capability::root()),
            )
            .unwrap_or_else(|e| panic!("{iri}: {e}"));
    }

    /// A gonk process over this store: a new `Web`, so a new epoch.
    fn start(&self) -> Kernel {
        let face = Arc::new(web::Web {
            hub: Arc::clone(&self.hub),
            ledgers: vec!["default".to_string(), "other".to_string()],
            browse_roots: Vec::new().into(),
            passkeys: Arc::new(Passkeys::new(
                quic::Layout::in_config_home(self._config.path()),
                1,
            )),
            rules: ikigai_gonk::rules::DEFAULT_RULES.into(),
            queue: ikigai_gonk::config::QueuePolicy::default(),
            epochs: None,
            holder_aliases: Default::default(),
            display: Default::default(),
            page_assets: Default::default(),
            projects: Default::default(),
            toolbox: false,
            faces: Vec::new(),
            inquiry: None,
            workspaces: None,
            revisions: Default::default(),
        });
        let pages = layers_view::bind(web::space(Arc::clone(&face)), &face, None);
        doors::http_kernel(Arc::clone(&self.hub), pages)
    }

    fn token(&self, http: &Kernel, iri: &str) -> String {
        let answer = self
            .runtime
            .block_on(http.issue(request(Verb::Source, iri, &[]), &Capability::root()))
            .unwrap_or_else(|e| panic!("{iri}: {e}"));
        let html = String::from_utf8(answer.bytes).unwrap();
        let start = html.find("data-rev=\"").expect("a data-rev") + "data-rev=\"".len();
        let end = start + html[start..].find('"').unwrap();
        html[start..end].to_string()
    }

    fn rev(&self, http: &Kernel, ledger: &str) -> String {
        self.token(http, &format!("urn:iki:gonk:fragment:rev:ledger:{ledger}"))
    }
}

#[test]
fn a_write_moves_only_its_own_ledger() {
    let s = store();
    let http = s.start();
    let (default, other) = (s.rev(&http, "default"), s.rev(&http, "other"));
    let index = s.token(&http, "urn:iki:gonk:fragment:rev:ledgers");
    assert_eq!(default, s.rev(&http, "default"), "no write, no news");
    let (epoch, counter) = default.split_once('.').expect("{epoch}.{counter}");
    assert_eq!(epoch.len(), 16, "a 64-bit epoch in hex: {default}");
    assert!(counter.parse::<u64>().is_ok(), "a counter: {default}");

    s.write("urn:iki:ledger:append", &[("content", "two")]);
    assert_ne!(default, s.rev(&http, "default"), "the written ledger moved");
    assert_eq!(other, s.rev(&http, "other"), "the other ledger did not");
    assert_ne!(
        index,
        s.token(&http, "urn:iki:gonk:fragment:rev:ledgers"),
        "/rev/ledgers joins it"
    );
}

#[test]
fn a_store_wide_update_moves_every_ledger() {
    let s = store();
    let http = s.start();
    let (default, other) = (s.rev(&http, "default"), s.rev(&http, "other"));
    s.write(
        "urn:iki:store:update",
        &[("content", "INSERT DATA { <urn:x> <urn:y> \"z\" }")],
    );
    assert_ne!(default, s.rev(&http, "default"));
    assert_ne!(other, s.rev(&http, "other"));
}

#[test]
fn a_restart_changes_every_token() {
    let s = store();
    let before = s.start();
    let (default, other) = (s.rev(&before, "default"), s.rev(&before, "other"));
    let after = s.start();
    assert_ne!(default, s.rev(&after, "default"));
    assert_ne!(other, s.rev(&after, "other"));
}

#[test]
fn a_comment_and_a_renewal_move_it_and_a_session_summary_does_not() {
    let s = store();
    let http = s.start();
    let first = s.rev(&http, "default");
    s.write(
        "urn:iki:ledger:comment",
        &[("item", "1"), ("content", "seen")],
    );
    let commented = s.rev(&http, "default");
    assert_ne!(first, commented, "a comment is news");

    s.write(
        "urn:iki:ledger:claim",
        &[("item", "1"), ("content", "w1"), ("lease", "1h")],
    );
    let claimed = s.rev(&http, "default");
    assert_ne!(commented, claimed, "a claim is news");
    s.write(
        "urn:iki:ledger:claim",
        &[
            ("item", "1"),
            ("content", "w1"),
            ("lease", "1h"),
            ("renew", "true"),
        ],
    );
    let renewed = s.rev(&http, "default");
    assert_ne!(claimed, renewed, "a lease renewal moves it too");

    s.write(
        "urn:iki:ledger:comment",
        &[("item", "1"), ("content", "done"), ("handback", "true")],
    );
    let handed_back = s.rev(&http, "default");
    s.write("urn:iki:ledger:item:1:sessions", &[("content", SUMMARY)]);
    assert_eq!(
        handed_back,
        s.rev(&http, "default"),
        "a session summary goes to the session graph, not the ledger's"
    );
}

#[test]
fn the_feed_token_differs_across_a_restart() {
    let s = store();
    let before = s.start();
    let feed = s.token(&before, "urn:iki:gonk:fragment:rev:feed");
    assert_eq!(feed, s.token(&before, "urn:iki:gonk:fragment:rev:feed"));
    let after = s.start();
    assert_ne!(feed, s.token(&after, "urn:iki:gonk:fragment:rev:feed"));
}
