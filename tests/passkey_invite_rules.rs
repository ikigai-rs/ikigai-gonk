//! What an outstanding passkey invite and a passkey's label may do.
//!
//! An invite made for a person ends with that person's last passkey; the owner lists and
//! cancels invites by a short id; an invite past its expiry is answered as one never issued,
//! at every step; a new passkey takes no other person's label; and a label holds no control
//! character.
//!
//! - [`an_invite_for_a_person_ends_with_that_persons_last_passkey`]
//! - [`an_invite_stays_while_the_person_has_another_passkey_and_the_answer_says_so`]
//! - [`an_invite_made_after_the_last_passkey_was_revoked_enrolls`]
//! - [`an_invite_does_not_enroll_once_its_persons_passkeys_are_gone_from_the_file`]
//! - [`a_passkey_is_revoked_when_the_invites_file_cannot_be_read`]
//! - [`invites_are_listed_by_a_short_id_and_one_is_canceled_by_it`]
//! - [`an_invites_file_from_an_older_release_lists_cancels_and_enrolls`]
//! - [`an_expired_invite_answers_as_an_unknown_one_at_every_step`]
//! - [`an_expired_invite_adds_no_grant_and_answers_as_an_unknown_one`]
//! - [`a_new_passkey_takes_no_other_persons_label`]
//! - [`a_persons_own_label_is_free_for_its_next_passkey`]
//! - [`a_persons_label_is_not_told_without_a_live_invite`]
//! - [`a_label_with_a_control_character_is_refused_and_the_invite_stays_good`]
//! - [`a_stored_label_with_control_characters_signs_in_and_prints_escaped`]
//!
//! The commands run as the real binary against a scratch config home; the HTTP steps against a
//! scratch server.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;

mod common;
mod scratch_gonk;

use common::Authenticator;
use ikigai_gonk::grants::{grants_for, Authority};
use ikigai_gonk::identity::{self, Passkeys, Purpose};
use ikigai_gonk::quic;
use scratch_gonk::Gonk;
use serde_json::{json, Value};

/// The one sentence for an invite that enrolls nobody: unknown, used, canceled or expired.
const NOT_VALID: &str = "this invite is not valid";

/// A scratch config home, the server's own passkey half over it, and the binary beside it.
struct Home {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    layout: quic::Layout,
    rp: Passkeys,
}

impl Home {
    fn new() -> Home {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("cfg/gonk")).unwrap();
        std::fs::create_dir_all(root.join("home")).unwrap();
        let layout = quic::Layout::in_config_home(&root.join("cfg"));
        let rp = Passkeys::new(layout.clone(), 1062);
        Home {
            _tmp: tmp,
            root,
            layout,
            rp,
        }
    }

    /// `ikigai-gonk <args>`: whether it succeeded, its stdout and its stderr.
    fn run(&self, args: &[&str]) -> (bool, String, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_ikigai-gonk"))
            .args(args)
            .arg("--config-home")
            .arg(self.root.join("cfg"))
            .env("HOME", self.root.join("home"))
            .output()
            .expect("run ikigai-gonk");
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    /// [`Home::run`], which must succeed: its stdout.
    fn ok(&self, args: &[&str]) -> String {
        let (ok, stdout, stderr) = self.run(args);
        assert!(ok, "{args:?}: {stdout}{stderr}");
        stdout
    }

    fn invite(&self, grant: &str) -> String {
        invite(&self.layout, grant)
    }

    fn invite_person(&self, person: &str) -> String {
        identity::invite_person(&self.layout, person, 30, now())
            .unwrap()
            .0
    }

    fn enroll(&self, name: &str, code: &str, label: &str) -> Result<identity::Enrolled, String> {
        let challenge = self.rp.challenge(Purpose::Register, now()).unwrap();
        self.rp.register(
            Authenticator::named(name)
                .register_body_labeled(&challenge, code, self.rp.origin(), label)
                .as_bytes(),
            now(),
        )
    }

    fn sign_in(&self, name: &str) -> Result<(String, identity::Identity), String> {
        let challenge = self.rp.challenge(Purpose::Login, now()).unwrap();
        self.rp.login(
            Authenticator::named(name)
                .login_body(&challenge, self.rp.origin(), 1)
                .as_bytes(),
            now(),
        )
    }

    fn json(&self, path: PathBuf) -> Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(identity::audit_log(&self.layout)).unwrap_or_default()
    }
}

fn now() -> u64 {
    identity::now_seconds()
}

fn invite(layout: &quic::Layout, grant: &str) -> String {
    let scopes = grants_for("default", Authority::Read).unwrap();
    identity::invite(layout, grant, &scopes, false, 30, now()).unwrap()
}

/// `invites.json`'s key for `code`: its SHA-256, in hex.
fn hash(code: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(code.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Invites that end
// ---------------------------------------------------------------------------------------------

#[test]
fn an_invite_for_a_person_ends_with_that_persons_last_passkey() {
    let home = Home::new();
    let laptop = home
        .enroll("laptop", &home.invite("ada"), "laptop")
        .unwrap();
    home.enroll("desk", &home.invite("bob"), "desk").unwrap();
    let ended = home.invite_person("laptop");
    let others = home.invite_person("desk");
    let grant = home.invite("ada");

    let said = home.ok(&["passkey", "revoke", "laptop"]);
    let refused = home
        .enroll("phone", &ended, "phone")
        .expect_err("the person's invite ended with the last passkey");
    assert!(refused.contains(NOT_VALID), "{refused}");
    assert!(
        said.contains("canceled 1 outstanding invite")
            && said.contains(&format!("passkey invite --person {}", laptop.person)),
        "the answer counts them and names the command for a new one: {said}"
    );

    // One line per invite, by its hash and never the code, after the revocation's own.
    let log = home.log();
    let line = log
        .lines()
        .find(|l| l.contains(" gonk:PasskeyInviteCanceled "))
        .unwrap_or_else(|| panic!("no cancellation line: {log}"));
    for field in [
        format!(" {} ", identity::passkey_iri(&laptop.credential_id)),
        " label=laptop ".to_string(),
        " grant=ada ".to_string(),
        format!(" invite=sha256:{} ", hash(&ended)),
        " by=owner ".to_string(),
        format!(" person={}", laptop.person),
    ] {
        assert!(line.contains(&field), "{field}: {line}");
    }
    assert!(!log.contains(&ended), "never the code: {log}");
    assert_eq!(
        log.matches("gonk:PasskeyInviteCanceled").count(),
        1,
        "{log}"
    );

    // Another person's invite, and one that makes a person of its own, are untouched.
    home.enroll("tablet", &others, "tablet")
        .expect("bob's is good");
    home.enroll("new", &grant, "newcomer")
        .expect("a grant's is good");
}

#[test]
fn an_invite_stays_while_the_person_has_another_passkey_and_the_answer_says_so() {
    let home = Home::new();
    home.enroll("laptop", &home.invite("ada"), "laptop")
        .unwrap();
    home.enroll("phone", &home.invite_person("laptop"), "phone")
        .unwrap();
    let code = home.invite_person("laptop");

    let said = home.ok(&["passkey", "revoke", "laptop"]);
    let id = &hash(&code)[..12];
    assert!(
        said.contains("1 invite")
            && said.contains("outstanding")
            && said.contains(&format!("passkey invite --cancel {id}")),
        "the answer says one is outstanding and how to cancel it: {said}"
    );
    assert!(!home.log().contains("InviteCanceled"), "{}", home.log());
    home.enroll("tablet", &code, "tablet")
        .expect("nothing was canceled");
}

/// The way back for someone who lost their only passkey: it is revoked, then a new invite is
/// made for the same person.
#[test]
fn an_invite_made_after_the_last_passkey_was_revoked_enrolls() {
    let home = Home::new();
    let first = home
        .enroll("laptop", &home.invite("ada"), "laptop")
        .unwrap();
    home.ok(&["passkey", "revoke", "laptop"]);
    let printed = home.ok(&["passkey", "invite", "--person", &first.person]);
    let code = printed
        .split_once("#invite=")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .unwrap();
    let again = home.enroll("phone", code, "laptop").expect("enrolls");
    assert_eq!(again.person, first.person);
}

/// `clients.json` changed by hand, so no command canceled anything: the invite is still in
/// `invites.json`, and it was made for a person who had a passkey then and has none now.
#[test]
fn an_invite_does_not_enroll_once_its_persons_passkeys_are_gone_from_the_file() {
    for person_too in [false, true] {
        let home = Home::new();
        home.enroll("laptop", &home.invite("ada"), "laptop")
            .unwrap();
        let code = home.invite_person("laptop");
        let mut doc = home.json(home.layout.clients_json());
        doc["passkeys"] = json!({});
        if person_too {
            doc["people"] = json!({});
        }
        std::fs::write(home.layout.clients_json(), doc.to_string()).unwrap();
        let refused = home
            .enroll("phone", &code, "phone")
            .expect_err("nobody it was made for is left");
        assert!(refused.contains(NOT_VALID), "{person_too}: {refused}");
        assert!(identity::read_passkeys(&home.layout).unwrap().is_empty());
        // The list says why it enrolls nobody.
        let listed = home.ok(&["passkey", "invite", "--list"]);
        assert!(listed.contains("enrolls nobody"), "{listed}");
    }
}

/// Taking a passkey away never waits on the invites file; the command then fails, saying what
/// was done and what was not.
#[test]
fn a_passkey_is_revoked_when_the_invites_file_cannot_be_read() {
    let home = Home::new();
    home.enroll("laptop", &home.invite("ada"), "laptop")
        .unwrap();
    std::fs::write(home.layout.invites_json(), "{ not json").unwrap();
    let (ok, _, stderr) = home.run(&["passkey", "revoke", "laptop"]);
    assert!(identity::read_passkeys(&home.layout).unwrap().is_empty());
    assert!(home.log().contains("gonk:PasskeyRevoked"), "{}", home.log());
    assert!(
        !ok && stderr.contains("WAS revoked") && stderr.contains("invites.json"),
        "{stderr}"
    );
}

// ---------------------------------------------------------------------------------------------
// Listing and canceling
// ---------------------------------------------------------------------------------------------

#[test]
fn invites_are_listed_by_a_short_id_and_one_is_canceled_by_it() {
    let home = Home::new();
    let none = home.ok(&["passkey", "invite", "--list"]);
    assert!(none.contains("no outstanding invites"), "{none}");

    let laptop = home
        .enroll("laptop", &home.invite("ada"), "laptop")
        .unwrap();
    let (person, grant) = (home.invite_person("laptop"), home.invite("bob"));
    let listed = home.ok(&["passkey", "invite", "--list"]);
    let row = |code: &str| {
        listed
            .lines()
            .find(|l| l.starts_with(&hash(code)[..12]))
            .unwrap_or_else(|| panic!("no row for it: {listed}"))
            .to_string()
    };
    assert!(
        row(&person).contains("person `laptop`") && row(&person).contains(&laptop.person),
        "{listed}"
    );
    assert!(row(&grant).contains("grant `bob`"), "{listed}");
    for code in [&person, &grant] {
        assert!(row(code).contains("expires 20"), "{listed}");
        assert!(!listed.contains(code.as_str()), "never the code: {listed}");
    }

    // An id that names none, or too short to name one, changes nothing.
    let before = std::fs::read(home.layout.invites_json()).unwrap();
    for id in ["000000000000", "ab", "not-an-id"] {
        let (ok, _, stderr) = home.run(&["passkey", "invite", "--cancel", id]);
        assert!(!ok && stderr.contains("passkey invite --list"), "{stderr}");
    }
    assert_eq!(std::fs::read(home.layout.invites_json()).unwrap(), before);

    let said = home.ok(&["passkey", "invite", "--cancel", &hash(&grant)[..12]]);
    assert!(
        said.contains("canceled") && said.contains("grant `bob`"),
        "{said}"
    );
    let refused = home.enroll("two", &grant, "two").expect_err("canceled");
    assert!(refused.contains(NOT_VALID), "{refused}");
    let log = home.log();
    assert!(
        log.contains(&format!(
            " gonk:PasskeyInviteCanceled - label=- grant=bob invite=sha256:{} by=owner",
            hash(&grant)
        )),
        "{log}"
    );
    home.enroll("phone", &person, "phone")
        .expect("the other invite is still good");

    // The flags stand alone, and a grant may still be called `list`.
    for args in [
        &["passkey", "invite", "--list", "extra"][..],
        &["passkey", "invite", "--cancel"][..],
        &["passkey", "invite", "--cancel", "abcdefabcdef", "extra"][..],
    ] {
        assert!(!home.run(args).0, "{args:?}");
    }
    home.ok(&["passkey", "invite", "list", "--ledger", "default=write"]);
}

/// The two shapes older releases wrote: a grant's invite, and a person's with nothing more
/// than the person beside it.
#[test]
fn an_invites_file_from_an_older_release_lists_cancels_and_enrolls() {
    let home = Home::new();
    let laptop = home
        .enroll("laptop", &home.invite("ada"), "laptop")
        .unwrap();
    let expires = now() + 600;
    let old = json!({
        hash("old-grant"): { "grant": "ada", "expires": expires },
        hash("old-person"): { "grant": "ada", "person": laptop.person, "expires": expires },
        hash("old-stale"): { "grant": "ada", "expires": 5 },
    });
    std::fs::write(home.layout.invites_json(), old.to_string()).unwrap();
    let listed = home.ok(&["passkey", "invite", "--list"]);
    assert_eq!(
        listed.lines().filter(|l| l.contains("expires 20")).count(),
        2,
        "the live ones: {listed}"
    );
    home.enroll("phone", "old-person", "phone")
        .expect("enrolls");
    home.enroll("new", "old-grant", "new").expect("enrolls");
    std::fs::write(home.layout.invites_json(), old.to_string()).unwrap();
    home.ok(&["passkey", "revoke", "phone"]);
    let said = home.ok(&["passkey", "revoke", "laptop"]);
    assert!(said.contains("canceled 1 outstanding invite"), "{said}");
    assert!(home.enroll("tablet", "old-person", "tablet").is_err());
}

// ---------------------------------------------------------------------------------------------
// Expiry
// ---------------------------------------------------------------------------------------------

/// A browser's POST to `path` on `gonk`: the status and the body.
fn post(gonk: &Gonk, path: &str, body: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(gonk.http).expect("connect");
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: application/json\r\n\
         Content-Type: application/json\r\nOrigin: http://localhost:{port}\r\n\
         Sec-Fetch-Site: same-origin\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len(),
        port = gonk.http.port()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let (head, body) = response.split_once("\r\n\r\n").unwrap_or((&response, ""));
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, body.to_string())
}

/// `POST /auth/register` of the authenticator `name`, over a fresh challenge.
fn register(gonk: &Gonk, name: &str, code: &str, label: &str) -> (u16, String) {
    let (_, body) = post(gonk, "/auth/register-options", "{}");
    let options: Value = serde_json::from_str(&body).unwrap();
    let origin = format!("http://localhost:{}", gonk.http.port());
    post(
        gonk,
        "/auth/register",
        &Authenticator::named(name).register_body_labeled(
            options["challenge"].as_str().unwrap(),
            code,
            &origin,
            label,
        ),
    )
}

/// `POST /auth/register-options` naming an invite and a label.
fn options(gonk: &Gonk, code: &str, label: &str) -> (u16, String) {
    post(
        gonk,
        "/auth/register-options",
        &json!({ "invite": code, "label": label }).to_string(),
    )
}

#[test]
fn an_expired_invite_answers_as_an_unknown_one_at_every_step() {
    let gonk = Gonk::start("");
    let (status, body) = register(&gonk, "laptop", &invite(&gonk.layout, "ada"), "laptop");
    assert_eq!(status, 200, "{body}");

    // Seeded in the past, so nothing waits: a grant's invite and a person's.
    let scopes = grants_for("default", Authority::Read).unwrap();
    let expired = identity::invite(&gonk.layout, "ada", &scopes, false, 1, now() - 600).unwrap();
    let (expired_person, _, _) =
        identity::invite_person(&gonk.layout, "laptop", 11, now() - 600).unwrap();
    let mut doc: Value =
        serde_json::from_str(&std::fs::read_to_string(gonk.layout.invites_json()).unwrap())
            .unwrap();
    doc[hash(&expired_person)]["expires"] = json!(now() - 1);
    std::fs::write(gonk.layout.invites_json(), doc.to_string()).unwrap();
    let before = std::fs::read(gonk.layout.invites_json()).unwrap();

    for label in ["laptop", "phone"] {
        let unknown = options(&gonk, "never-issued", label);
        assert!(
            (400..500).contains(&unknown.0) && unknown.1.contains(NOT_VALID),
            "{unknown:?}"
        );
        let unknown_at_register = register(&gonk, "two", "never-issued", label);
        for code in [&expired, &expired_person] {
            assert_eq!(options(&gonk, code, label), unknown, "options, `{label}`");
            assert_eq!(
                register(&gonk, "two", code, label),
                unknown_at_register,
                "register, `{label}`"
            );
        }
    }
    // Refusing one is a read, as refusing an unknown one is.
    assert_eq!(
        std::fs::read(gonk.layout.invites_json()).unwrap(),
        before,
        "the invites file was not written"
    );
    assert_eq!(identity::read_passkeys(&gonk.layout).unwrap().len(), 1);
}

#[test]
fn an_expired_invite_adds_no_grant_and_answers_as_an_unknown_one() {
    let home = Home::new();
    home.enroll("laptop", &home.invite("ada"), "laptop")
        .unwrap();
    home.enroll("desk", &home.invite("bob"), "desk").unwrap();
    let (token, _) = home.sign_in("laptop").unwrap();
    // Each would be answered in words of its own while live: a grant already held, one that
    // would widen, and a person's invite.
    let codes = [
        home.invite("ada"),
        home.invite("bob"),
        home.invite_person("desk"),
    ];
    let mut doc = home.json(home.layout.invites_json());
    for entry in doc.as_object_mut().unwrap().values_mut() {
        entry["expires"] = json!(now() - 1);
    }
    std::fs::write(home.layout.invites_json(), doc.to_string()).unwrap();

    let preview = |code: &str| {
        home.rp
            .add_grant_preview(&token, code, now())
            .expect_err("refused")
    };
    let add = |code: &str, count: u32| {
        let challenge = home.rp.challenge(Purpose::AddGrant, now()).unwrap();
        let mut body: Value = serde_json::from_str(&Authenticator::named("laptop").login_body(
            &challenge,
            home.rp.origin(),
            count,
        ))
        .unwrap();
        body["session"] = json!(token);
        body["invite"] = json!(code);
        home.rp
            .add_grant(body.to_string().as_bytes(), now())
            .map(|(_, _, grant)| grant)
            .expect_err("refused")
    };
    let (unknown, unknown_add) = (preview("never-issued"), add("never-issued", 2));
    assert!(
        unknown.contains(NOT_VALID) && unknown_add == unknown,
        "{unknown} / {unknown_add}"
    );
    for (n, code) in codes.iter().enumerate() {
        assert_eq!(preview(code), unknown);
        assert_eq!(add(code, 3 + n as u32), unknown);
    }
    assert!(
        home.rp.identity(&token, now()).is_some(),
        "the session it was refused on is still open"
    );
}

// ---------------------------------------------------------------------------------------------
// Labels
// ---------------------------------------------------------------------------------------------

#[test]
fn a_new_passkey_takes_no_other_persons_label() {
    let gonk = Gonk::start("");
    let (status, body) = register(&gonk, "laptop", &invite(&gonk.layout, "ada"), "ada");
    assert_eq!(status, 200, "{body}");
    let (code, person, _) = identity::invite_person(&gonk.layout, "ada", 30, now()).unwrap();
    let (status, body) = register(&gonk, "phone", &code, "phone");
    assert_eq!(status, 200, "{body}");
    // The person keeps the label `ada`; the passkey that had it is gone.
    identity::revoke(&gonk.layout, identity::Which::Label("ada"), now() * 1000).unwrap();

    let code = invite(&gonk.layout, "bob");
    for (status, body) in [
        options(&gonk, &code, "ada"),
        register(&gonk, "stranger", &code, "ada"),
        register(&gonk, "stranger", &code, " ada "),
    ] {
        assert!(
            (400..500).contains(&status)
                && body.contains("`ada`")
                && body.contains("choose a different label")
                && body.contains("the invite is still good"),
            "{status} {body}"
        );
        assert!(!body.contains(&person), "it names no person's IRI: {body}");
    }
    let (status, body) = register(&gonk, "stranger", &code, "bob");
    assert_eq!(status, 200, "the invite is still good: {body}");
}

#[test]
fn a_persons_own_label_is_free_for_its_next_passkey() {
    let home = Home::new();
    let first = home.enroll("laptop", &home.invite("ada"), "ada").unwrap();
    home.enroll("phone", &home.invite_person("ada"), "phone")
        .unwrap();
    home.ok(&["passkey", "revoke", "ada"]);
    let again = home
        .enroll("desk", &home.invite_person("ada"), "ada")
        .expect("the person's own label");
    assert_eq!(
        (again.label.as_str(), &again.person),
        ("ada", &first.person)
    );
    // Another passkey of the same person has it now, so it is taken for the next one.
    let refused = home
        .enroll("tablet", &home.invite_person("ada"), "ada")
        .expect_err("two passkeys never share a label");
    assert!(refused.contains("choose a different label"), "{refused}");
}

#[test]
fn a_persons_label_is_not_told_without_a_live_invite() {
    let gonk = Gonk::start("");
    let (status, body) = register(&gonk, "laptop", &invite(&gonk.layout, "ada"), "ada");
    assert_eq!(status, 200, "{body}");
    identity::revoke(&gonk.layout, identity::Which::Label("ada"), now() * 1000).unwrap();
    let scopes = grants_for("default", Authority::Read).unwrap();
    let expired = identity::invite(&gonk.layout, "ada", &scopes, false, 1, now() - 600).unwrap();
    for code in ["never-issued", &expired] {
        assert_eq!(options(&gonk, code, "ada"), options(&gonk, code, "free"));
        assert_eq!(
            register(&gonk, "two", code, "ada"),
            register(&gonk, "two", code, "free")
        );
    }
    let no_invite = |label: &str| {
        let (status, body) = post(
            &gonk,
            "/auth/register-options",
            &json!({ "label": label }).to_string(),
        );
        let mut body: Value = serde_json::from_str(&body).unwrap();
        body["challenge"] = Value::Null;
        (status, body)
    };
    assert_eq!(no_invite("ada"), no_invite("free"));
}

/// Every kind the rule names: C0, DEL, C1, and the twelve bidirectional controls.
const CONTROLS: [char; 19] = [
    '\u{0}', '\u{1b}', '\u{7}', '\n', '\t', '\u{7f}', '\u{9b}', '\u{61c}', '\u{200e}', '\u{200f}',
    '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}', '\u{2068}',
    '\u{2069}',
];

#[test]
fn a_label_with_a_control_character_is_refused_and_the_invite_stays_good() {
    let gonk = Gonk::start("");
    let code = invite(&gonk.layout, "ada");
    for bad in CONTROLS {
        let label = format!("lap{bad}top");
        for (status, body) in [
            options(&gonk, &code, &label),
            register(&gonk, "laptop", &code, &label),
        ] {
            assert!(
                (400..500).contains(&status)
                    && body.contains("control character")
                    && body.contains("the invite is still good"),
                "{bad:?}: {status} {body}"
            );
            assert!(
                !body.contains(bad) || bad == '\n',
                "{bad:?} is not echoed: {body:?}"
            );
        }
    }
    // Letters of a right-to-left script are not controls, and neither is a space or an emoji
    // built with a joiner.
    for (n, label) in ["מחשב נייד", "حاسوب", "Ada's 👩‍💻 laptop"].iter().enumerate()
    {
        let code = invite(&gonk.layout, "ada");
        let (status, body) = register(&gonk, &format!("device-{n}"), &code, label);
        assert_eq!(status, 200, "{label}: {body}");
    }
    let (status, body) = register(&gonk, "laptop", &code, "laptop");
    assert_eq!(status, 200, "the invite is still good: {body}");
}

/// A label stored before the rule: kept, never refused at load, never in the way of a sign-in,
/// and printed with each control character spelled out, by every command that prints a label.
#[test]
fn a_stored_label_with_control_characters_signs_in_and_prints_escaped() {
    let home = Home::new();
    let one = home
        .enroll("laptop", &home.invite("ada"), "laptop")
        .unwrap();
    let two = home.enroll("desk", &home.invite("bob"), "desk").unwrap();
    home.ok(&["passkey", "invite", "extra", "--ledger", "default=write"]);
    let odd = "lap\u{1b}[2Jtop\u{202e}\u{9b}";
    let mut doc = home.json(home.layout.clients_json());
    let pid = identity::person_id(&one.person).unwrap();
    doc["passkeys"][&one.credential_id]["label"] = json!(odd);
    doc["people"][pid]["label"] = json!(odd);
    std::fs::write(home.layout.clients_json(), doc.to_string()).unwrap();

    home.sign_in("laptop").expect("signs in");
    let shown = r"lap\u{1b}[2Jtop\u{202e}\u{9b}";
    let (c1, c2) = (one.credential_id.as_str(), two.credential_id.as_str());
    let person = one.person.as_str();
    // (the command, whether it succeeds)
    let steps: &[(&[&str], bool)] = &[
        (&["passkey", "list"], true),
        (
            &["passkey", "grant", "add", "--credential", c1, "ada"],
            false,
        ),
        (
            &["passkey", "grant", "add", "--credential", c1, "extra"],
            true,
        ),
        (
            &["passkey", "grant", "remove", "--credential", c1, "bob"],
            false,
        ),
        (
            &["passkey", "grant", "remove", "--credential", c1, "extra"],
            true,
        ),
        (
            &["passkey", "grant", "remove", "--credential", c1, "ada"],
            false,
        ),
        (&["passkey", "logout", "--all", "--credential", c1], true),
        (
            &["passkey", "attach", "--credential", c1, "--person", person],
            false,
        ),
        (&["passkey", "invite", "--person", person], true),
        (&["passkey", "invite", "--list"], true),
        (
            &["passkey", "attach", "--credential", c2, "--person", person],
            true,
        ),
        (&["passkey", "revoke", "--credential", c2], true),
        (&["passkey", "revoke", "--credential", c1], true),
        (&["passkey", "revoke", odd], false),
        (&["passkey", "invite", "--person", "no\u{1b}body"], false),
    ];
    for (args, succeeds) in steps {
        let (ok, stdout, stderr) = home.run(args);
        let all = format!("{stdout}{stderr}");
        assert_eq!(ok, *succeeds, "{args:?}: {all}");
        assert!(
            !all.chars()
                .any(|c| CONTROLS.contains(&c) && c != '\n' && c != '\t'),
            "{args:?} prints no control character: {all:?}"
        );
        let names_it = !args.contains(&c2) || args.contains(&"attach");
        if names_it && !args.contains(&"no\u{1b}body") {
            assert!(all.contains(shown), "{args:?} spells it out: {all}");
        }
    }
    // The file kept it as it was until the passkey was revoked: the person still has it.
    let doc = home.json(home.layout.clients_json());
    assert_eq!(doc["people"][pid]["label"], json!(odd));
}
