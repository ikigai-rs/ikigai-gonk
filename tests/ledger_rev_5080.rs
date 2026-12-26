//! Ledger [#5080](http://localhost:1062/l/default/item/5080): `/l/{L}/rev` is a per-ledger
//! counter in memory under a random process epoch (option A of `docs/design/ledger-revision.md`).
//!
//! - a write moves only its ledger's counter; a store-wide update or load moves all
//! - a restart (a new epoch) changes every token, `/rev/feed` included
//! - a comment and a lease renewal move it; a session summary does not
//! - a listener that dropped events moves every counter

use std::sync::Arc;

use futures::executor::block_on;
use ikigai_core::{ArgRef, Capability, Iri, Kernel, Request, Verb};
use ikigai_gonk::grants::{grants_for_all, Authority};
use ikigai_gonk::identity::Passkeys;
use ikigai_gonk::layer::Door;
use ikigai_gonk::layers_view::{self, LayersView, Waits, CAP_READ};
use ikigai_gonk::web::rev::Revs;
use ikigai_gonk::{compose, doors, quic, web};
use ikigai_store::DurableStore;

fn request(verb: Verb, iri: &str, args: &[(&str, &str)]) -> Request {
    args.iter().fold(
        Request::new(verb, Iri::parse(iri).expect("a test IRI")),
        |request, (name, value)| request.with_arg(*name, ArgRef::Inline(value.as_bytes().to_vec())),
    )
}

fn face(hub: &Arc<Kernel>, epoch: u64, config: &std::path::Path) -> Arc<web::Web> {
    Arc::new(web::Web {
        hub: Arc::clone(hub),
        ledgers: vec!["default".to_string(), "other".to_string()],
        browse_roots: Vec::new().into(),
        passkeys: Arc::new(Passkeys::new(quic::Layout::in_config_home(config), 1)),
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
        revs: Revs::with_epoch(epoch),
        decision: Default::default(),
    })
}

struct Served {
    hub: Arc<Kernel>,
    http: Kernel,
    _config: tempfile::TempDir,
}

fn served(epoch: u64) -> Served {
    let config = tempfile::tempdir().unwrap();
    let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
    let http = doors::http_kernel(
        Arc::clone(&hub),
        web::space(face(&hub, epoch, config.path())),
    );
    Served {
        hub,
        http,
        _config: config,
    }
}

impl Served {
    fn write(&self, iri: &str, args: &[(&str, &str)]) {
        block_on(
            self.hub
                .issue(request(Verb::Sink, iri, args), &Capability::root()),
        )
        .expect("a write through the hub");
    }

    fn token(&self, iri: &str) -> String {
        let cap = Capability::scoped(
            grants_for_all(
                &["default".to_string(), "other".to_string()],
                Authority::Read,
            )
            .unwrap(),
        );
        let answer = block_on(self.http.issue(request(Verb::Source, iri, &[]), &cap))
            .expect("the token answers");
        let html = String::from_utf8(answer.bytes).unwrap();
        let start = html.find("data-rev=\"").expect("a data-rev") + "data-rev=\"".len();
        let end = start + html[start..].find('"').unwrap();
        html[start..end].to_string()
    }

    fn rev(&self, ledger: &str) -> String {
        self.token(&format!("urn:iki:gonk:fragment:rev:ledger:{ledger}"))
    }
}

#[test]
fn a_write_moves_only_its_ledgers_counter() {
    let s = served(7);
    s.write("urn:iki:ledger:default:append", &[("content", "a")]);
    s.write("urn:iki:ledger:other:append", &[("content", "b")]);
    let (default, other) = (s.rev("default"), s.rev("other"));
    assert!(default.starts_with("0000000000000007."), "{default}");
    assert_eq!(default, s.rev("default"), "no write, no news");
    s.write("urn:iki:ledger:default:append", &[("content", "c")]);
    assert_ne!(default, s.rev("default"), "its own write is news");
    assert_eq!(other, s.rev("other"), "another ledger's write is not");
}

#[test]
fn a_comment_and_a_renewal_move_it_and_a_session_summary_does_not() {
    let s = served(7);
    s.write("urn:iki:ledger:default:append", &[("content", "a")]);
    s.write(
        "urn:iki:ledger:default:claim",
        &[("item", "1"), ("content", "worker-1"), ("lease", "10m")],
    );
    let before = s.rev("default");
    s.write(
        "urn:iki:ledger:default:comment",
        &[("item", "1"), ("content", "seen")],
    );
    let commented = s.rev("default");
    assert_ne!(before, commented, "a comment is news");
    s.write(
        "urn:iki:ledger:default:claim",
        &[
            ("item", "1"),
            ("content", "worker-1"),
            ("lease", "10m"),
            ("renew", "true"),
        ],
    );
    let renewed = s.rev("default");
    assert_ne!(commented, renewed, "a lease renewal is news");
    s.write(
        "urn:iki:ledger:default:comment",
        &[("item", "1"), ("content", "done"), ("handback", "true")],
    );
    let renewed = s.rev("default");
    s.write(
        "urn:iki:ledger:item:1:sessions",
        &[(
            "content",
            r#"{"session": "s1", "machineName": "m", "harness": "claude", "model": "x",
            "exitStatus": 0, "wallClockMs": 60000, "turns": 3, "toolCalls": 7, "inputTokens": 100,
            "cachedInputTokens": 1000, "cacheCreationTokens": 10, "outputTokens": 50}"#,
        )],
    );
    assert_eq!(renewed, s.rev("default"), "a session summary is not");
}

#[test]
fn a_store_wide_update_and_load_move_every_counter() {
    let s = served(7);
    s.write("urn:iki:ledger:default:append", &[("content", "a")]);
    let (default, other) = (s.rev("default"), s.rev("other"));
    s.write(
        "urn:iki:store:update",
        &[("content", "INSERT DATA { <urn:x:s> <urn:x:p> <urn:x:o> }")],
    );
    let (default2, other2) = (s.rev("default"), s.rev("other"));
    assert_ne!(default, default2, "an update moves default");
    assert_ne!(other, other2, "an update moves every ledger");
    s.write(
        "urn:iki:store:load",
        &[
            ("content", "<urn:x:a> <urn:x:p> <urn:x:o> ."),
            ("format", "text/turtle"),
        ],
    );
    assert_ne!(default2, s.rev("default"), "a load moves default");
    assert_ne!(other2, s.rev("other"), "a load moves every ledger");
}

#[test]
fn a_restart_changes_every_token() {
    let a = served(1);
    let b = served(2);
    for s in [&a, &b] {
        s.write("urn:iki:ledger:default:append", &[("content", "a")]);
    }
    for iri in [
        "urn:iki:gonk:fragment:rev:ledger:default",
        "urn:iki:gonk:fragment:rev:ledger:other",
        "urn:iki:gonk:fragment:rev:ledgers",
        "urn:iki:gonk:fragment:rev:stalled",
    ] {
        assert_ne!(a.token(iri), b.token(iri), "{iri}");
    }
    // Same counters, different epoch: the epoch alone is the difference.
    let (x, y) = (a.rev("default"), b.rev("default"));
    assert_eq!(x.split_once('.').unwrap().1, y.split_once('.').unwrap().1);
}

/// ★ `Kernel::listen` queues are bounded and count what they could not hold; a poll that finds
/// a drop moves every counter. The hub here is written 1,100 times between two polls, past
/// the queue, all to ONE ledger: the other ledger moves only because of the drop.
#[test]
fn a_listener_that_dropped_cuts_moves_every_counter() {
    let s = served(7);
    s.write("urn:iki:ledger:default:append", &[("content", "a")]);
    let other = s.rev("other");
    let default = s.rev("default");
    for n in 0..1100 {
        s.write(
            "urn:iki:ledger:default:comment",
            &[("item", "1"), ("content", &format!("c{n}"))],
        );
    }
    assert_ne!(default, s.rev("default"));
    assert_ne!(other, s.rev("other"), "a drop is 'everything changed'");
    // And it was a single drop: with nothing since, the next poll stands.
    assert_eq!(s.rev("other"), s.rev("other"));
}

/// A layer host that is never reached: the copy reads as down, which is all the token needs.
struct Unreached;

impl Door for Unreached {
    fn call(&self, _: Request) -> Result<ikigai_core::Representation, ikigai_core::Error> {
        Err(ikigai_core::Error::Endpoint("no layer host here".into()))
    }
}

/// `/rev/feed` carries the process epoch: the same hub and copy under two epochs differ.
#[test]
fn the_feed_token_differs_across_a_restart() {
    let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
    let view = LayersView::new(
        Arc::new(Unreached),
        "none".to_string(),
        None,
        Waits { feed_secs: 1 },
    );
    let config = tempfile::tempdir().unwrap();
    let cap = Capability::scoped([CAP_READ.to_string()]);
    let feed = |epoch| {
        let face = face(&hub, epoch, config.path());
        let pages = layers_view::bind(
            web::space(Arc::clone(&face)),
            &face,
            Some(Arc::clone(&view)),
        );
        let http = doors::http_kernel(Arc::clone(&hub), pages);
        let html = String::from_utf8(
            block_on(http.issue(
                request(Verb::Source, "urn:iki:gonk:fragment:rev:feed", &[]),
                &cap,
            ))
            .unwrap()
            .bytes,
        )
        .unwrap();
        let start = html.find("data-rev=\"").unwrap() + "data-rev=\"".len();
        html[start..start + html[start..].find('"').unwrap()].to_string()
    };
    let (first, again, restarted) = (feed(1), feed(1), feed(2));
    assert_eq!(first, again, "the same process, the same token");
    assert_ne!(
        first, restarted,
        "a restart reads as a change: {first} {restarted}"
    );
    assert!(first.starts_with("0000000000000001."), "{first}");
}

/// `/rev/feed` tells two copies of the layers apart: `feeds leave` then `feeds join` makes a
/// fresh copy whose own epoch counts from 0 again, so under one process epoch the copy's random
/// id is what makes the rejoined token differ.
#[test]
fn a_fresh_copy_of_the_layers_changes_the_feed_token() {
    let hub = Arc::new(compose(DurableStore::in_memory().unwrap()));
    let config = tempfile::tempdir().unwrap();
    let face = face(&hub, 1, config.path());
    let cap = Capability::scoped([CAP_READ.to_string()]);
    let feed = |view: &Arc<LayersView>| {
        let pages = layers_view::bind(web::space(Arc::clone(&face)), &face, Some(Arc::clone(view)));
        let http = doors::http_kernel(Arc::clone(&hub), pages);
        let html = String::from_utf8(
            block_on(http.issue(
                request(Verb::Source, "urn:iki:gonk:fragment:rev:feed", &[]),
                &cap,
            ))
            .unwrap()
            .bytes,
        )
        .unwrap();
        let start = html.find("data-rev=\"").unwrap() + "data-rev=\"".len();
        html[start..start + html[start..].find('"').unwrap()].to_string()
    };
    let copy = || {
        LayersView::new(
            Arc::new(Unreached),
            "none".to_string(),
            None,
            Waits { feed_secs: 1 },
        )
    };
    let (left, rejoined) = (copy(), copy());
    assert_eq!(
        left.mark(&[]),
        rejoined.mark(&[]),
        "both copies start alike"
    );
    let before = feed(&left);
    assert_eq!(before, feed(&left), "the same copy, the same token");
    let after = feed(&rejoined);
    assert_ne!(
        before, after,
        "a rejoined copy reads as a change: {before} {after}"
    );
}
