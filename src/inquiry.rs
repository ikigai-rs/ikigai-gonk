//! The inquiry layers client: `ikigai-inquiry`'s views and actions, mounted behind inquiry tokens
//! (ledger [#3695](http://localhost:1062/l/default/item/3695)).
//!
//! ```toml
//! gonk.inquiry.owner = "brian"
//! ```
//!
//! One line names the OWNER whose layers the client works on (`inquiry-brian`,
//! `inquiry-spam-brian`, …, as [`ikigai_inquiry::Layers::for_owner`] names them). It reaches them
//! through the Layers page's door and as the Layers page's identity (`gonk.layers.view`,
//! [`crate::layers_view`]), so a line without that one is refused at start, as is an owner the
//! crate refuses. Without the line nothing is mounted, and the pages say how to configure it.
//!
//! A host whose layers were named explicitly, not after the owner, names them on a second line
//! (ledger [#3980](http://localhost:1062/l/default/item/3980)), all five keys required:
//!
//! ```toml
//! gonk.inquiry.layers = "inquiry=inquiry spam=inquiry-spam holding=inquiry-hold examples=inquiry-example intents=inquiry-intent"
//! ```
//!
//! An unknown key, a missing one, one given twice, a name the crate refuses
//! ([`Layers::checked`]) or the line without [`KEY`] stops gonk at start. Without it the
//! names are [`Layers::for_owner`]'s.
//!
//! ```text
//! /inquiry/view/name/{view}                       urn:iki:gonk:page:inquiry:view:name:{view}                     Source  the client's view, in gonk's chrome
//! /inquiry/view/name/{view}/action/name/{action}  urn:iki:gonk:inquiry:view:name:{view}:action:name:{action}  Sink    one action on `inquiry=<id>`, then the view again
//! ```
//!
//! `{view}` is `pending`, `spam` (`day=YYYY-MM-DD`, today by default) or `confirmed` (what a
//! person confirmed as spam, `before=N` or `after=N` to page; ledger #5306), and `{action}` one
//! of the crate's [`Action`]s. The spam and confirmed views link to each other. Each view's buttons post under that view's own action base, which is
//! how an action knows the page to return to.
//!
//! # ★ gonk is only the host
//!
//! There is no inquiry logic here. The views, the actions, the moves and the intents are the
//! crate's ([`ikigai_inquiry::space`]); gonk routes a page to a view, a POST to an action, and
//! gates both with its own tokens. Inquiry text is a stranger's text: it reaches a page only
//! through the crate's escaping, and gonk keeps no copy of it (no cache, no file, no log line
//! with text, no ledger write).
//!
//! # ★ The client's door is the Layers page's, and nothing else in gonk can use it
//!
//! The client holds no authority of its own: each view and action works by sub-requests to
//! `urn:layer:{layer}:…`. Those resolve in a kernel of this module's own, whose layer space
//! is `DoorSpace` over the Layers page's confined door ([`crate::layers_view::confined`]), so
//! they reach the configured identity's door and nowhere else. That kernel is mounted into
//! nothing: no `urn:layer:` name resolves through gonk's hub from the socket, QUIC, a script or
//! the model, and neither do the client's `urn:iki:inquiry:` names. A write leaves only when
//! `urn:layers:me` says the identity is a PERSON (`PersonWrites`), so what an action writes is
//! stamped as that person, never as this server. An optional Ollama source is bound only
//! in the private kernel for Confirm as spam and Spam on a held inquiry.
//!
//! # ★ Who may use it: a signed-in passkey holding the owner's inquiry tokens
//!
//! | use | token |
//! |---|---|
//! | every view (pending, spam, confirmed) | `urn:cap:inquiry:read:{owner}` |
//! | remove | `urn:cap:inquiry:triage:{owner}` |
//! | confirmed-remove (Remove on the confirmed page) | `urn:cap:inquiry:triage:{owner}` |
//! | confirmed-not-spam (Not spam on the confirmed page) | `urn:cap:inquiry:triage:{owner}` and `urn:cap:inquiry:curate:{owner}` |
//! | not-spam and flag-spam | `urn:cap:inquiry:triage:{owner}` and `urn:cap:inquiry:curate:{owner}` |
//! | confirm-spam | `urn:cap:inquiry:curate:{owner}` |
//! | held-not-spam (Not spam on a held inquiry) | `urn:cap:inquiry:triage:{owner}` and `urn:cap:inquiry:curate:{owner}` |
//! | held-spam (Spam on a held inquiry) | `urn:cap:inquiry:curate:{owner}` |
//! | block and unblock | `urn:cap:inquiry:block:{owner}` |
//! | respond | `urn:cap:inquiry:respond:{owner}` |
//!
//! An action this server does not know (the crate's [`Action`] is `#[non_exhaustive]`, so a later
//! minor version may add one) needs no token: it is refused, whatever the grant ([`needs`]).
//!
//! This server mints them for NO anonymous caller and no role: a passkey's grant carries them
//! (`grants.json`), the way `urn:cap:annotate` carries the Queue. A caller without one is
//! Denied before anything reaches the layer host. An action is a `POST` and passes the door's
//! same-origin rule (`crate::doors::http_refusal`) like every other write, and another page's
//! navigation keeps none of these tokens (`crate::admit::FOREIGN_PAGE_KEEPS`).

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, PoisonError};

use async_trait::async_trait;
use ikigai_core::{
    ArgRef, Bindings, Capability, Description, Endpoint, EndpointSpace, Error, Exact, Expiry,
    Fallback, Invocation, Iri, Kernel, Representation, Request, Resolution, Resolved, Result,
    Scope, Space, SystemClock, UriTemplate, Verb,
};
use ikigai_inquiry::{Action, Layers, Mount, View};

use crate::layer::Door;
use crate::render::{self, envelope};
use crate::web::{self, Web};

mod embed;
pub use embed::{EmbedConfig, Embedder, EMBED_ENDPOINT_KEY, EMBED_MODEL_KEY};

/// The config key.
pub const KEY: &str = "gonk.inquiry.owner";
/// The optional key naming the owner's five layers explicitly (ledger #3980).
pub const LAYERS_KEY: &str = "gonk.inquiry.layers";
/// [`LAYERS_KEY`]'s keys, in the order [`Layers`] holds them.
pub const LAYER_KEYS: [&str; 5] = ["inquiry", "spam", "holding", "examples", "intents"];

/// A view's page.
pub const VIEW_TEMPLATE: &str = "urn:iki:gonk:page:inquiry:view:name:{view}";
/// Its path.
pub const VIEW_PATH: &str = "/inquiry/view/name/{view}";
/// An action, posted from a view's button.
pub const ACTION_TEMPLATE: &str = "urn:iki:gonk:inquiry:view:name:{view}:action:name:{action}";
/// Its path: the view's action base, then the action's name.
pub const ACTION_PATH: &str = "/inquiry/view/name/{view}/action/name/{action}";
/// Everything this module serves lies under it.
pub const PATH: &str = "/inquiry";
/// The pending view, where the header's link goes.
pub const PENDING_PATH: &str = "/inquiry/view/name/pending";
/// The day's spam.
pub const SPAM_PATH: &str = "/inquiry/view/name/spam";
/// What a person confirmed as spam (ledger #5306).
pub const CONFIRMED_PATH: &str = "/inquiry/view/name/confirmed";

/// The slot a view's body goes into.
const BODY_SLOT: &str = "inquiry";

/// One of the owner's inquiry tokens, `urn:cap:inquiry:{word}:{owner}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    /// Every view.
    Read,
    /// Taking an inquiry out of spam, or moving one between spam and inquiry.
    Triage,
    /// What trains the filter or keeps an example: moving one, or confirming spam.
    Curate,
    /// Asking the edge to block or unblock a sender.
    Block,
    /// Marking an inquiry handled.
    Respond,
}

impl Token {
    /// The token's word.
    pub fn word(self) -> &'static str {
        match self {
            Token::Read => "read",
            Token::Triage => "triage",
            Token::Curate => "curate",
            Token::Block => "block",
            Token::Respond => "respond",
        }
    }

    /// `urn:cap:inquiry:{word}:{owner}`.
    ///
    /// ```
    /// use ikigai_gonk::inquiry::Token;
    /// assert_eq!(Token::Read.iri("brian"), "urn:cap:inquiry:read:brian");
    /// ```
    pub fn iri(self, owner: &str) -> String {
        format!("urn:cap:inquiry:{}:{owner}", self.word())
    }

    fn purpose(self) -> &'static str {
        match self {
            Token::Read => "to read the pending inquiries, the day's spam and confirmed spam",
            Token::Triage => "to take an inquiry out of spam, or move one between spam and inquiry",
            Token::Curate => "to decide what trains the filter: a move, or confirming spam",
            Token::Block => "to ask the edge to block or unblock a sender",
            Token::Respond => "to mark an inquiry handled",
        }
    }
}

/// The tokens `action` needs, every one of them, or `None` for an action this server does not
/// know, which is refused whatever the caller holds (ledger #4909).
///
/// [`Action`] is `#[non_exhaustive]`: a later ikigai-inquiry minor version may add one, and gonk
/// must not let it through on no token, nor on tokens chosen for some other action. `None` is
/// the requirement no grant satisfies, not even the root authority, which holds every token.
///
/// ```
/// use ikigai_gonk::inquiry::{needs, Token};
/// use ikigai_inquiry::Action;
/// assert_eq!(needs(Action::NotSpam), Some(&[Token::Triage, Token::Curate][..]));
/// assert_eq!(needs(Action::HeldNotSpam), Some(&[Token::Triage, Token::Curate][..]));
/// assert_eq!(needs(Action::HeldSpam), Some(&[Token::Curate][..]));
/// assert_eq!(needs(Action::Unblock), Some(&[Token::Block][..]));
/// assert_eq!(needs(Action::ConfirmedNotSpam), needs(Action::NotSpam));
/// assert_eq!(needs(Action::ConfirmedRemove), needs(Action::Remove));
/// ```
pub fn needs(action: Action) -> Option<&'static [Token]> {
    Some(match action {
        // Remove, on the spam page or the confirmed one: a take, no training. The confirmed
        // copy's example stays (ledger #5306).
        Action::Remove | Action::ConfirmedRemove => &[Token::Triage],
        // Not spam, from spam, from holding or from confirmed spam: a move that trains the
        // filter as ham (and, from confirmed spam, withdraws the example).
        Action::NotSpam | Action::FlagSpam | Action::HeldNotSpam | Action::ConfirmedNotSpam => {
            &[Token::Triage, Token::Curate]
        }
        // Spam on a held inquiry IS a confirmation: it keeps an example and trains as spam.
        Action::ConfirmSpam | Action::HeldSpam => &[Token::Curate],
        Action::Block | Action::Unblock => &[Token::Block],
        Action::Respond => &[Token::Respond],
        // An action this server does not know: refused, never an empty list.
        _ => return None,
    })
}

/// A view's name in the paths: the last segment of `urn:iki:inquiry:view:name:{name}`. `None`
/// for a view this server does not know ([`View`] is `#[non_exhaustive]`): it has no path, so
/// [`view_of`] never yields it and it is never served.
fn view_name(view: View) -> Option<&'static str> {
    match view {
        View::Pending => Some("pending"),
        View::Spam => Some("spam"),
        View::Confirmed => Some("confirmed"),
        _ => None,
    }
}

/// The crate's IRI for `view`; a view this server does not know is refused, like [`view_name`].
fn view_iri(view: View) -> Result<&'static str> {
    match view {
        View::Pending => Ok(ikigai_inquiry::PENDING_VIEW),
        View::Spam => Ok(ikigai_inquiry::SPAM_VIEW),
        View::Confirmed => Ok(ikigai_inquiry::CONFIRMED_VIEW),
        _ => Err(unknown_view(view)),
    }
}

fn unknown_view(view: View) -> Error {
    Error::NotFound(format!(
        "this server does not serve the inquiry view {view:?}: the views are pending, spam and confirmed"
    ))
}

fn view_of(name: &str) -> Option<View> {
    View::ALL
        .into_iter()
        .find(|v| view_name(*v).is_some_and(|n| n == name))
}

fn action_of(name: &str) -> Option<Action> {
    Action::ALL.into_iter().find(|a| a.name() == name)
}

/// Where `view`'s buttons post: its page's path, then `action/name/`.
fn action_base(view: View) -> Result<String> {
    let name = view_name(view).ok_or_else(|| unknown_view(view))?;
    Ok(format!("{PATH}/view/name/{name}/action/name/"))
}

// ------------------------------------------------------------------------------ config

/// Parse the [`KEY`] lines: none, or one naming an owner. `has_view` is whether a
/// `gonk.layers.view` line gives the door and identity the client reaches the layers through.
///
/// ```
/// use ikigai_gonk::inquiry::parse_config;
/// assert_eq!(parse_config(&[], false).unwrap(), None);
/// assert_eq!(parse_config(&["brian".into()], true).unwrap(), Some("brian".to_string()));
/// assert!(parse_config(&["Brian".into()], true).is_err());
/// assert!(parse_config(&["brian".into()], false).is_err());
/// assert!(parse_config(&["a".into(), "b".into()], true).is_err());
/// ```
///
/// # Errors
///
/// The key given twice, an owner the crate refuses, or no `gonk.layers.view` to reach it by.
pub fn parse_config(
    lines: &[String],
    has_view: bool,
) -> std::result::Result<Option<String>, String> {
    let line = match lines {
        [] => return Ok(None),
        [line] => line.trim(),
        _ => {
            return Err(format!(
                "{KEY} is given {} times: this server mounts ONE owner's inquiry client",
                lines.len()
            ))
        }
    };
    if let Err(e) = Layers::for_owner(line) {
        let detail = match e {
            Error::InvalidArgument { detail, .. } => detail,
            other => other.to_string(),
        };
        return Err(format!("{KEY} `{line}`: {detail}"));
    }
    if !has_view {
        return Err(format!(
            "{KEY} is set and no {} line is: the inquiry client reaches the owner's layers \
             through the Layers page's door, as the identity that line names",
            crate::layers_view::KEY
        ));
    }
    Ok(Some(line.to_string()))
}

/// Parse the [`LAYERS_KEY`] lines: none, or one naming all five layers as
/// `inquiry=… spam=… holding=… examples=… intents=…`. `has_owner` is whether a [`KEY`] line
/// names the owner they belong to.
///
/// ```
/// use ikigai_gonk::inquiry::parse_layers;
/// assert_eq!(parse_layers(&[], false).unwrap(), None);
/// let line = "inquiry=inquiry spam=inquiry-spam holding=inquiry-hold \
///             examples=inquiry-example intents=inquiry-intent";
/// let layers = parse_layers(&[line.into()], true).unwrap().unwrap();
/// assert_eq!(layers.holding, "inquiry-hold");
/// assert!(parse_layers(&[line.into()], false).is_err());
/// ```
///
/// # Errors
///
/// The key given twice, a word that is not `key=name`, an unknown key, a key missing or given
/// twice, a name [`Layers::checked`] refuses, or no [`KEY`] line: each sentence names the key.
pub fn parse_layers(
    lines: &[String],
    has_owner: bool,
) -> std::result::Result<Option<Layers>, String> {
    let line = match lines {
        [] => return Ok(None),
        [line] => line.trim(),
        _ => {
            return Err(format!(
                "{LAYERS_KEY} is given {} times: one line names the owner's five layers",
                lines.len()
            ))
        }
    };
    if !has_owner {
        return Err(format!(
            "{LAYERS_KEY} is set and no {KEY} line is: the layers belong to the owner that line \
             names"
        ));
    }
    let mut names: [Option<String>; 5] = Default::default();
    for word in line.split_whitespace() {
        let Some((key, name)) = word.split_once('=') else {
            return Err(format!(
                "{LAYERS_KEY}: `{word}` is not key=name (the keys are {})",
                LAYER_KEYS.join(", ")
            ));
        };
        let Some(at) = LAYER_KEYS.iter().position(|k| *k == key) else {
            return Err(format!(
                "{LAYERS_KEY}: `{key}` is not a key (the keys are {})",
                LAYER_KEYS.join(", ")
            ));
        };
        if names[at].is_some() {
            return Err(format!("{LAYERS_KEY}: `{key}` is given twice"));
        }
        // The crate's own rule, asked of this one name, so the sentence can name its key.
        let one = name.to_string();
        let alone = Layers {
            inquiry: one.clone(),
            spam: one.clone(),
            holding: one.clone(),
            examples: one.clone(),
            intents: one,
        };
        if let Err(e) = alone.checked() {
            let detail = match e {
                Error::InvalidArgument { detail, .. } => detail,
                other => other.to_string(),
            };
            return Err(format!("{LAYERS_KEY}: `{key}`: {detail}"));
        }
        names[at] = Some(name.to_string());
    }
    let missing: Vec<&str> = LAYER_KEYS
        .iter()
        .zip(&names)
        .filter(|(_, name)| name.is_none())
        .map(|(key, _)| *key)
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "{LAYERS_KEY}: `{}` is missing: the line names all five layers",
            missing.join("`, `")
        ));
    }
    let [inquiry, spam, holding, examples, intents] = names.map(Option::unwrap_or_default);
    Layers {
        inquiry,
        spam,
        holding,
        examples,
        intents,
    }
    .checked()
    .map(Some)
    .map_err(|e| format!("{LAYERS_KEY}: {e}"))
}

// ------------------------------------------------------------------------------ the door

/// The client's `urn:layer:`, `urn:layers:` and `urn:collab:` sub-requests, sent to the door and
/// nowhere else. Every other name misses here.
struct DoorSpace(Arc<dyn Door>);

impl Space for DoorSpace {
    fn resolve(&self, request: &Request, _scope: &Scope) -> Resolution {
        let target = request.target.as_str();
        if !crate::layers_view::PREFIXES
            .iter()
            .any(|p| target.starts_with(p))
        {
            return Resolution::Miss;
        }
        Resolution::Hit(Resolved::new(
            Arc::new(DoorCall(Arc::clone(&self.0))),
            Bindings::default(),
        ))
    }
}

/// One sub-request at the door, off the async thread (a door call blocks).
struct DoorCall(Arc<dyn Door>);

#[async_trait]
impl Endpoint for DoorCall {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        let door = Arc::clone(&self.0);
        let request = inv.request.clone();
        let answer = crate::layers_view::off_thread(move || door.call(request))
            .await?
            .map_err(|error| {
                // A layer reply must never impersonate the local pre-write fallback signal.
                if embed::is_failure(&error) {
                    Error::Endpoint(error.to_string())
                } else {
                    error
                }
            })?;
        // A layer changes under every action: nothing it answers is kept, here or upstream.
        Ok(answer.with_expiry(Expiry::Always))
    }

    fn name(&self) -> &str {
        "gonk-inquiry-door"
    }
}

/// A door that writes only once `urn:layers:me` says the identity is a person.
struct PersonWrites {
    door: Arc<dyn Door>,
    /// Set once the door said `person`; the identity is the certificate's, fixed while gonk runs.
    person: OnceLock<()>,
}

impl PersonWrites {
    fn check(&self) -> std::result::Result<(), Error> {
        if self.person.get().is_some() {
            return Ok(());
        }
        let me = self.door.call(
            Request::new(
                Verb::Source,
                Iri::parse("urn:layers:me").expect("a fixed IRI"),
            )
            .with_arg("as", ArgRef::Inline(b"application/json".to_vec())),
        )?;
        let me = crate::layers_view::json(&me)
            .map_err(|e| Error::Endpoint(format!("urn:layers:me: {e}")))?;
        match me["kind"].as_str() {
            Some("person") => {
                let _ = self.person.set(());
                Ok(())
            }
            kind => Err(Error::Denied(
                format!(
                "the door says the identity the inquiry client is configured with is {}, not a \
                 person; the client writes only as a person",
                kind.unwrap_or("of no kind it names")
            )
                .into(),
            )),
        }
    }
}

impl Door for PersonWrites {
    fn call(&self, request: Request) -> std::result::Result<Representation, Error> {
        if request.verb != Verb::Source {
            self.check()?;
        }
        self.door.call(request)
    }
}

// ------------------------------------------------------------------------------ the client

/// One owner's client: a kernel per view, each binding the crate's client (that view, its
/// actions posting under that view's base) over the same confined door.
pub struct Inquiry {
    owner: String,
    layers: Layers,
    pending: Kernel,
    spam: Kernel,
    confirmed: Kernel,
    /// The kernel Confirm as spam and Spam on a held inquiry go through first, when an
    /// embedding endpoint is configured.
    with_embedding: Option<Kernel>,
    /// One action at a time on one inquiry ([`Turns`]).
    turns: Turns,
}

impl Inquiry {
    /// The client for `owner`, reaching its layers through `door`: the Layers page's door in
    /// production ([`crate::layers_view::dial`]), which is confined here again to
    /// [`crate::layers_view::PREFIXES`] and writes only as a person. The layers are `layers`
    /// when a [`LAYERS_KEY`] line names them ([`parse_layers`]), else [`Layers::for_owner`]'s.
    ///
    /// # Errors
    ///
    /// An owner the crate refuses, or a layer name [`Layers::checked`] refuses.
    pub fn new(
        owner: &str,
        layers: Option<Layers>,
        door: Arc<dyn Door>,
    ) -> std::result::Result<Arc<Inquiry>, String> {
        Self::new_with_embedder(owner, layers, door, None)
    }

    /// Like [`Self::new`], with an optional model and private embedding source for the spam
    /// examples that Confirm as spam and Spam on a held inquiry keep.
    ///
    /// # Errors
    ///
    /// The same owner and layer name errors as [`Self::new`].
    pub fn new_with_embedder(
        owner: &str,
        layers: Option<Layers>,
        door: Arc<dyn Door>,
        embedding: Option<(String, Arc<dyn Embedder>)>,
    ) -> std::result::Result<Arc<Inquiry>, String> {
        Layers::for_owner(owner).map_err(|e| format!("{KEY} `{owner}`: {e}"))?;
        let layers = match layers {
            Some(layers) => layers.checked().map_err(|e| format!("{LAYERS_KEY}: {e}"))?,
            None => Layers::for_owner(owner).map_err(|e| format!("{KEY} `{owner}`: {e}"))?,
        };
        let door = crate::layers_view::confined(Arc::new(PersonWrites {
            door,
            person: OnceLock::new(),
        }));
        let kernel = |mount, extra: Option<EndpointSpace>| {
            let mut spaces: Vec<Arc<dyn Space>> = vec![
                Arc::new(ikigai_inquiry::space(mount)),
                Arc::new(DoorSpace(Arc::clone(&door))),
            ];
            if let Some(extra) = extra {
                spaces.push(Arc::new(extra));
            }
            Kernel::new(Arc::new(Fallback::new(spaces))).with_clock(Arc::new(SystemClock))
        };
        let view_kernel = |view| -> std::result::Result<Kernel, String> {
            Ok(kernel(
                Mount::new(layers.clone())
                    .views([view])
                    .action_base(action_base(view).map_err(|e| e.to_string())?)
                    // The spam view's day links name the view's own path, so they work from the
                    // page an action's POST answers with, under the action path (ledger #4909).
                    // Both paths set: the spam and confirmed views link to each other, and the
                    // confirmed view's page links work from an action's answer (ledger #5306).
                    .spam_view_path(SPAM_PATH)
                    .confirmed_view_path(CONFIRMED_PATH),
                None,
            ))
        };
        let with_embedding = embedding.map(|(model, source)| {
            kernel(
                Mount::new(layers.clone())
                    .views([])
                    .embedder(Iri::parse(embed::SOURCE).expect("a fixed IRI"))
                    .embed_model(model),
                Some(EndpointSpace::new().bind(Exact::new(embed::SOURCE), embed::Source(source))),
            )
        });
        Ok(Arc::new(Inquiry {
            owner: owner.to_string(),
            pending: view_kernel(View::Pending)?,
            spam: view_kernel(View::Spam)?,
            confirmed: view_kernel(View::Confirmed)?,
            layers,
            with_embedding,
            turns: Turns::default(),
        }))
    }

    /// The owner whose layers this client works on.
    pub fn owner(&self) -> &str {
        &self.owner
    }

    /// The five layers this client works on, for gonk's own use only: the Layers page leaves
    /// them out for a viewer without the read token (ledger #5401), and says nothing of them.
    pub(crate) fn layers(&self) -> &Layers {
        &self.layers
    }

    /// Only a reader of this owner's views may see which layers belong to them.
    pub(crate) fn readable_layers(&self, capability: &Capability) -> Option<&Layers> {
        capability
            .allows(&Token::Read.iri(&self.owner))
            .then_some(&self.layers)
    }

    fn kernel(&self, view: View) -> Result<&Kernel> {
        match view {
            View::Pending => Ok(&self.pending),
            View::Spam => Ok(&self.spam),
            View::Confirmed => Ok(&self.confirmed),
            _ => Err(unknown_view(view)),
        }
    }

    /// [`require`] under this client's owner.
    fn require(&self, capability: &Capability, tokens: Option<&[Token]>, what: &str) -> Result<()> {
        require(&self.owner, capability, tokens, what)
    }

    /// The crate's view page, as the caller's authority reads it.
    async fn view(&self, view: View, at: &At, capability: &Capability) -> Result<String> {
        let mut request = Request::new(
            Verb::Source,
            Iri::parse(view_iri(view)?).expect("a fixed IRI"),
        );
        if let Some((name, value)) = at.arg() {
            request = request.with_arg(name, ArgRef::Inline(value.as_bytes().to_vec()));
        }
        let answer = self.kernel(view)?.issue(request, capability).await?;
        String::from_utf8(answer.bytes)
            .map_err(|_| Error::Endpoint("the inquiry view did not answer UTF-8".to_string()))
    }

    /// One action on `id`, through the view's own client; the crate's sentence.
    async fn act(
        &self,
        view: View,
        action: Action,
        id: &str,
        capability: &Capability,
    ) -> Result<String> {
        let request = Request::new(
            Verb::Sink,
            Iri::parse(action.iri()).expect("the crate's own IRI"),
        )
        .with_arg("inquiry", ArgRef::Inline(id.as_bytes().to_vec()));
        let plain = self.kernel(view)?;
        // The crate reads the inquiry, embeds, and only then writes: with a slow model that gap
        // is seconds long. Wait for any other action on the same id here (ledger #4944).
        let ticket = self.turns.ticket(id);
        let _turn = ticket.lock.lock().await;
        let answer = match (action, &self.with_embedding) {
            // Both actions that keep a spam example embed it (ledger #4862, ledger #4944).
            (Action::ConfirmSpam | Action::HeldSpam, Some(embedded)) => {
                match embedded.issue(request.clone(), capability).await {
                    // ikigai-inquiry embeds before any write. Only that local failure
                    // permits a second invocation, now through the mount without an embedder.
                    Err(e) if embed::is_failure(&e) => plain.issue(request, capability).await,
                    result => result,
                }
            }
            _ => plain.issue(request, capability).await,
        }?;
        Ok(String::from_utf8_lossy(&answer.bytes).trim().to_string())
    }

    /// How many actions on inquiry `id` are working or waiting their turn now. For tests.
    #[doc(hidden)]
    pub fn acting_on(&self, id: &str) -> usize {
        self.turns.acting_on(id)
    }

    /// How many inquiries the turn table holds now: only those with an action working or
    /// waiting. For tests.
    #[doc(hidden)]
    pub fn turns_held(&self) -> usize {
        self.turns.held()
    }
}

/// One action at a time on one inquiry, in this process (ledger #4944).
///
/// The crate's actions read the inquiry's copy, may embed it (seconds, with a slow model), and
/// only then write. Two presses on the same inquiry would both work on the same copy: Spam then
/// Not spam left the message in two layers. So every action, on every page, takes its
/// inquiry's turn first; a second press waits for the first and then gets the answer it would
/// get without an embedder (the inquiry was already taken). Actions on other inquiries do not
/// wait.
///
/// The table holds an entry only while an action on that id works or waits: the last
/// [`Ticket`] to go removes it, whether its request finished or was dropped while it worked or
/// waited. A dropped request releases its turn too (tokio's lock is released by dropping its
/// guard, and a dropped waiter leaves the queue).
///
/// Not covered: a second gonk process, or anything else, writing the same layers. The crate's
/// own conflict check on its write is all that stands between those.
#[derive(Default)]
struct Turns(std::sync::Mutex<HashMap<String, Turn>>);

/// One inquiry's entry in [`Turns`].
#[derive(Default)]
struct Turn {
    /// How many [`Ticket`]s are out. Counted here, under the table's lock, so the last one to go
    /// always sees that it is the last, also when two go at the same moment.
    tickets: usize,
    lock: Arc<tokio::sync::Mutex<()>>,
}

/// A hold on one id's entry in [`Turns`]; lock [`Ticket::lock`] to take the turn.
struct Ticket<'a> {
    turns: &'a Turns,
    id: String,
    lock: Arc<tokio::sync::Mutex<()>>,
}

impl Turns {
    fn table(&self) -> std::sync::MutexGuard<'_, HashMap<String, Turn>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn ticket(&self, id: &str) -> Ticket<'_> {
        let mut table = self.table();
        let turn = table.entry(id.to_string()).or_default();
        turn.tickets += 1;
        let lock = Arc::clone(&turn.lock);
        Ticket {
            turns: self,
            id: id.to_string(),
            lock,
        }
    }

    fn acting_on(&self, id: &str) -> usize {
        self.table().get(id).map_or(0, |turn| turn.tickets)
    }

    fn held(&self) -> usize {
        self.table().len()
    }
}

impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        let mut table = self.turns.table();
        if let Some(turn) = table.get_mut(&self.id) {
            turn.tickets -= 1;
            if turn.tickets == 0 {
                table.remove(&self.id);
            }
        }
    }
}

/// Refuse `capability` unless it holds every one of `tokens` under `owner`, naming the missing
/// ones. `None` ([`needs`] for an action this server does not know) refuses every caller, the
/// root authority too.
fn require(
    owner: &str,
    capability: &Capability,
    tokens: Option<&[Token]>,
    what: &str,
) -> Result<()> {
    let Some(tokens) = tokens else {
        return Err(Error::Denied(
            format!("This server does not know how to {what}, so nobody may.").into(),
        ));
    };
    let missing: Vec<Token> = tokens
        .iter()
        .copied()
        .filter(|t| !capability.allows(&t.iri(owner)))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let lacking = web::Lacking {
        signed_out: format!("Sign in to {what}."),
        signed_in: format!("Your passkey's grant doesn't let you {what}."),
        needs: missing
            .iter()
            .map(|t| (t.iri(owner), t.purpose().to_string()))
            .collect(),
    };
    Err(Error::Denied(
        lacking.plain(capability.principal().is_some()).into(),
    ))
}

// ------------------------------------------------------------------------------ the pages

/// The crate's page, taken apart: its `h1`'s words and what follows it inside `main`.
fn parts(page: &str) -> Result<(String, String)> {
    let malformed = || Error::Endpoint("the inquiry view answered no page this host reads".into());
    let open = page.find("<main>").ok_or_else(malformed)?;
    let rest = &page[open + "<main>".len()..];
    let h1 = rest.find("<h1>").ok_or_else(malformed)?;
    let h1_end = rest.find("</h1>").ok_or_else(malformed)?;
    let close = rest.rfind("</main>").ok_or_else(malformed)?;
    if !(h1 < h1_end && h1_end < close) {
        return Err(malformed());
    }
    let title = unescape(&rest[h1 + "<h1>".len()..h1_end]);
    let body = rest[h1_end + "</h1>".len()..close].trim().to_string();
    Ok((title, body))
}

/// The crate's own title back to words (it escapes with `ikigai_fn::html::html_text`); the
/// envelope escapes them again.
fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&amp;", "&")
}

/// Whether `day` is `YYYY-MM-DD` in form (the crate checks it is one before it reads a layer).
fn is_day(day: &str) -> bool {
    let b = day.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

/// The day a spam view shows, read back from its title (`Spam for YYYY-MM-DD`).
fn day_of(title: &str) -> Option<&str> {
    title.strip_prefix("Spam for ").filter(|d| is_day(d))
}

/// The spam view's buttons, posting `day` along, so an action on another day's spam comes back
/// to that day: each `action="{base}{name}"` the crate drew gains `?day={day}`. Only the
/// attribute the crate writes from the mount's base matches; visitor text reaches the body
/// escaped, so none of it can.
fn with_day(body: String, day: &str) -> String {
    if !is_day(day) {
        return body;
    }
    with_query(body, View::Spam, &format!("day={day}"))
}

/// Each `action="{base}{name}"` the crate drew for `view` gains `?{query}`. `query` is one this
/// module built from a checked day or a whole number, never visitor text.
fn with_query(body: String, view: View, query: &str) -> String {
    let Ok(base) = action_base(view) else {
        return body;
    };
    Action::ALL.into_iter().fold(body, |body, action| {
        let target = format!("action=\"{base}{}\"", action.name());
        body.replace(
            &target,
            &format!("action=\"{base}{}?{query}\"", action.name()),
        )
    })
}

/// Where in a view a page is: the spam view's day, or the confirmed view's place in the
/// examples channel (ledger #5306). Checked in form before the crate sees it.
#[derive(Debug, Default, PartialEq, Eq)]
enum At {
    #[default]
    Start,
    Day(String),
    Before(u64),
    After(u64),
}

impl At {
    /// The view's argument, if any.
    fn arg(&self) -> Option<(&'static str, String)> {
        match self {
            At::Start => None,
            At::Day(day) => Some(("day", day.clone())),
            At::Before(n) => Some(("before", n.to_string())),
            At::After(n) => Some(("after", n.to_string())),
        }
    }

    /// The crate's body, its buttons posting where the page is so an action comes back there.
    /// The spam view's day is read back from its title, which names the day it showed.
    fn mark(&self, view: View, title: &str, body: String) -> String {
        match (view, self) {
            (View::Spam, _) => match day_of(title) {
                Some(day) => with_day(body, day),
                None => body,
            },
            (View::Confirmed, At::Before(_) | At::After(_)) => {
                let (name, value) = self.arg().expect("a place");
                with_query(body, view, &format!("{name}={value}"))
            }
            _ => body,
        }
    }
}

/// What a page says in its status region after an action.
struct Status {
    ok: bool,
    message: String,
}

/// A view in gonk's chrome: the header, the theme, the view's tabs, `status` in the page's
/// status region, and `body` (the crate's) spliced into the slot.
fn page(
    web: &Web,
    inv: &Invocation<'_>,
    view: View,
    title: &str,
    body: Option<String>,
    message: &str,
    status: Option<&Status>,
) -> Result<Representation> {
    let ledgers = web::readable_ledgers(web, inv.capability);
    // The header's link goes to the pending view, so it is the current page only there.
    let mut children = match view {
        View::Pending => web::nav_on_inquiry(web, inv.capability, &ledgers),
        _ => web::nav(web, inv.capability, &ledgers, None),
    };
    if body.is_some() {
        children.push_str(&render::slot(BODY_SLOT));
    }
    let mut attributes = vec![
        ("view", "inquiry".to_string()),
        ("full", "true".to_string()),
        ("ui-theme", render::theme_of(inv).to_string()),
        (
            "safe",
            crate::page_assets::flag(crate::page_assets::safe_of(inv)).to_string(),
        ),
        ("title", title.to_string()),
        (
            "inquiry-view",
            view_name(view)
                .ok_or_else(|| unknown_view(view))?
                .to_string(),
        ),
        ("pending-href", PENDING_PATH.to_string()),
        ("spam-href", SPAM_PATH.to_string()),
        ("confirmed-href", CONFIRMED_PATH.to_string()),
    ];
    if !message.is_empty() {
        attributes.push(("message", message.to_string()));
    }
    if body.is_some() {
        if let Some(day) = day_of(title) {
            attributes.push(("day", day.to_string()));
        }
    } else {
        attributes.push(("config", format!("{KEY} = \"<owner>\"")));
    }
    if let Some(status) = status {
        attributes.push(("status-message", status.message.clone()));
        attributes.push((
            "status-kind",
            if status.ok { "ok" } else { "error" }.to_string(),
        ));
    }
    let attributes: Vec<(&str, &str)> = attributes.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let doc = envelope("page", &attributes, &children);
    let shell = render::render(&doc, true).map_err(web::render_err)?;
    let html = render::splice(shell, &[(BODY_SLOT.to_string(), body.unwrap_or_default())])
        .map_err(web::render_err)?;
    Ok(web::html(html).with_expiry(Expiry::Always))
}

/// The page an unconfigured server answers at every view: what is missing and the line to add.
fn not_configured(web: &Web, inv: &Invocation<'_>, view: View) -> Result<Representation> {
    page(
        web,
        inv,
        view,
        "Inquiries",
        None,
        &format!(
            "The inquiry client is not configured on this server. Add one line to config.toml \
             and restart gonk: the owner whose inquiry layers it shows. It reaches them through \
             the Layers page's door, as the identity the {} line names.",
            crate::layers_view::KEY
        ),
        None,
    )
}

/// Both the view and the answer to its form read the same position in the list.
fn view_description(id: &str) -> Description {
    crate::web::page_description(id)
        .input(web::arg("day", "the spam view's day, YYYY-MM-DD; today by default").optional())
        .input(
            web::arg(
                "before",
                "the confirmed view: rows older than this place in the examples channel",
            )
            .optional(),
        )
        .input(
            web::arg(
                "after",
                "the confirmed view: rows newer than this place in the examples channel",
            )
            .optional(),
        )
}

/// Where in `view` the request asks for: `day` on the spam view, `before` or `after` on the
/// confirmed view, each checked in form; any of them elsewhere is ignored, as `day` always was.
fn place(inv: &Invocation<'_>, view: View) -> Result<At> {
    let day = crate::web::optional_nonblank(inv, "day")?;
    if let Some(day) = &day {
        if !is_day(day) {
            return Err(Error::InvalidArgument {
                name: "day".to_string(),
                detail: "expected a day in YYYY-MM-DD format".to_string(),
            });
        }
    }
    let number = |name: &str| -> Result<Option<u64>> {
        match crate::web::optional_nonblank(inv, name)? {
            None => Ok(None),
            Some(text) if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) => text
                .parse::<u64>()
                .map(Some)
                .map_err(|_| whole_number(name)),
            Some(_) => Err(whole_number(name)),
        }
    };
    let before = number("before")?;
    let after = number("after")?;
    Ok(match view {
        View::Spam => day.map(At::Day).unwrap_or_default(),
        View::Confirmed => match (before, after) {
            (Some(_), Some(_)) => {
                return Err(Error::InvalidArgument {
                    name: "after".to_string(),
                    detail: "give `before` or `after`, not both".to_string(),
                })
            }
            (Some(n), None) => At::Before(n),
            (None, Some(n)) => At::After(n),
            (None, None) => At::Start,
        },
        _ => At::Start,
    })
}

fn whole_number(name: &str) -> Error {
    Error::InvalidArgument {
        name: name.to_string(),
        detail: format!("`{name}` is a whole number: a link of the confirmed page gives it"),
    }
}

fn view_binding(inv: &Invocation<'_>) -> Result<View> {
    let name = web::binding(inv, "view")?;
    view_of(&name).ok_or_else(|| {
        Error::NotFound(format!(
            "no inquiry view `{name}`: the views are pending, spam and confirmed"
        ))
    })
}

/// Bind the client's pages into the HTTP face's page space. `None` binds them all the same, and
/// they say the client is not configured.
///
/// `layers` is the Layers page's view: opening the pending view marks the inquiry and holding
/// layers seen there, and the spam view the spam layer (ledger #5401).
pub fn bind(
    space: EndpointSpace,
    web: &Arc<Web>,
    inquiry: Option<Arc<Inquiry>>,
    layers: crate::layers_view::Views,
) -> EndpointSpace {
    let template = |t: &str| UriTemplate::parse(t).expect("a constant template");
    space
        .bind(
            template(VIEW_TEMPLATE),
            ViewPage {
                web: Arc::clone(web),
                inquiry: inquiry.clone(),
                layers: layers.clone(),
            },
        )
        .bind(
            template(ACTION_TEMPLATE),
            ActionPost {
                web: Arc::clone(web),
                inquiry,
                layers,
            },
        )
}

/// The Layers page's copy, and the feed positions of the layers a view shows.
type Shown = (Arc<crate::layers_view::LayersView>, Vec<(String, u64)>);

/// What `view` shows, as the Layers page's copy holds it now: the feed positions to mark seen
/// once the view is drawn (ledger #5401). The pending view shows the inquiry and holding
/// layers, the spam view the spam layer; the confirmed view marks nothing.
fn shown_now(layers: &crate::layers_view::Views, inquiry: &Inquiry, view: View) -> Option<Shown> {
    let names: Vec<&str> = match view {
        View::Pending => vec![&inquiry.layers.inquiry, &inquiry.layers.holding],
        View::Spam => vec![&inquiry.layers.spam],
        _ => return None,
    }
    .into_iter()
    .map(String::as_str)
    .collect();
    let copy = layers.current()?;
    let lasts = copy.lasts(&names);
    Some((copy, lasts))
}

/// Mark what [`shown_now`] read as seen by the caller.
fn mark_seen(inv: &Invocation<'_>, shown: Option<Shown>) {
    if let Some((copy, lasts)) = shown {
        copy.seen_inquiries(&crate::layers_view::viewer(inv), &lasts);
    }
}

/// `urn:iki:gonk:page:inquiry:view:name:{view}`.
struct ViewPage {
    web: Arc<Web>,
    inquiry: Option<Arc<Inquiry>>,
    layers: crate::layers_view::Views,
}

#[async_trait]
impl Endpoint for ViewPage {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(
                "an inquiry view answers Source only".to_string(),
            ));
        }
        web::html_only(inv)?;
        let view = view_binding(inv)?;
        let Some(inquiry) = &self.inquiry else {
            return not_configured(&self.web, inv, view);
        };
        inquiry.require(inv.capability, Some(&[Token::Read]), "read the inquiries")?;
        let at = place(inv, view)?;
        let shown = shown_now(&self.layers, inquiry, view);
        let html = inquiry.view(view, &at, inv.capability).await?;
        let (title, body) = parts(&html)?;
        let body = at.mark(view, &title, body);
        let answer = page(&self.web, inv, view, &title, Some(body), "", None)?;
        mark_seen(inv, shown);
        Ok(answer)
    }

    fn name(&self) -> &str {
        "gonk-inquiry-view"
    }

    fn describe(&self) -> Description {
        view_description("gonk-inquiry-view")
            .title("Inquiries")
            .summary(
                "The inquiry client's view (`pending`, `spam` with an optional `day`, or \
                 `confirmed` with an optional `before` or `after`) in gonk's chrome, read through the Layers page's door. Needs \
                 urn:cap:inquiry:read:{owner}.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .input(web::arg("view", "pending, spam or confirmed").binding())
            .input(web::as_html_arg())
            .output("text/html")
    }
}

/// `urn:iki:gonk:inquiry:view:name:{view}:action:name:{action}`.
struct ActionPost {
    web: Arc<Web>,
    inquiry: Option<Arc<Inquiry>>,
    layers: crate::layers_view::Views,
}

#[async_trait]
impl Endpoint for ActionPost {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Sink {
            return Err(Error::Endpoint(
                "an inquiry action answers Sink only".to_string(),
            ));
        }
        let view = view_binding(inv)?;
        let name = web::binding(inv, "action")?;
        let action = action_of(&name)
            .ok_or_else(|| Error::NotFound(format!("no inquiry action `{name}`")))?;
        let Some(inquiry) = &self.inquiry else {
            return Err(Error::NotFound(format!(
                "the inquiry client is not configured on this server: add a {KEY} line"
            )));
        };
        inquiry.require(
            inv.capability,
            needs(action),
            &format!("{} an inquiry", action.name()),
        )?;
        let at = place(inv, view)?;
        let fields = web::form(inv.inline_str("content")?);
        let id = fields
            .get("inquiry")
            .map(String::as_str)
            .unwrap_or_default();
        let status = match inquiry.act(view, action, id, inv.capability).await {
            Ok(message) => Status { ok: true, message },
            // Another person, or another tab, took it first: the crate names who.
            Err(Error::Conflict(message)) | Err(Error::NotFound(message)) => {
                Status { ok: false, message }
            }
            Err(e) => return Err(e),
        };
        let shown = shown_now(&self.layers, inquiry, view);
        let html = inquiry.view(view, &at, inv.capability).await?;
        let (title, body) = parts(&html)?;
        let body = at.mark(view, &title, body);
        let answer = page(&self.web, inv, view, &title, Some(body), "", Some(&status))?;
        mark_seen(inv, shown);
        Ok(answer)
    }

    fn name(&self) -> &str {
        "gonk-inquiry-action"
    }

    fn describe(&self) -> Description {
        view_description("gonk-inquiry-action")
            .title("Act on an inquiry")
            .summary(
                "A view's button (the form's `inquiry` field) → the inquiry client's action, \
                 under the caller's inquiry tokens, then the view again with the action's \
                 sentence, or its Conflict, in the status region.",
            )
            .verb(Verb::Sink)
            .verb(Verb::Meta)
            .input(
                web::arg(
                    "view",
                    "the view the button was on: pending, spam or confirmed",
                )
                .binding(),
            )
            .input(web::arg("action", "the action's name").binding())
            .input(web::arg("content", "the form, url-encoded: inquiry"))
            .output("text/html")
    }
}

// ---------------------------------------------------------------- the pages' revision token

/// The inquiry pages' revision token (ledger #4682, group 6), routed at [`REV_PATH`].
pub const REV_IRI: &str = "urn:iki:gonk:fragment:rev:inquiry";
/// Where the HTTP door routes it.
pub const REV_PATH: &str = "/rev/inquiry";

/// `/rev/inquiry`: the layers' token for `/inquiry` and its two views. The client reads its five
/// layers through the Layers page's door, and that page's follower keeps this process's copy of
/// the same layers ([`crate::layers_view::LayersView::mark`]), so the token is each of the five
/// layers' last feed position there, read from memory under one lock: no door call, nothing
/// rendered. A layer that copy does not follow contributes `-` and never moves; that page then
/// catches up on a reload. A caller without [`Token::Read`] is answered `-`.
pub(crate) struct InquiryRev {
    /// The Layers pages' view, whose copy is read.
    pub(crate) views: crate::layers_view::Views,
}

#[async_trait]
impl Endpoint for InquiryRev {
    async fn invoke(&self, inv: &Invocation<'_>) -> Result<Representation> {
        if inv.request.verb != Verb::Source {
            return Err(Error::Endpoint(
                "a revision answers Source only".to_string(),
            ));
        }
        let rev = match (self.views.inquiry_layers(inv), self.views.current()) {
            (Some(layers), Some(view)) => view.mark(&[
                &layers.inquiry,
                &layers.spam,
                &layers.holding,
                &layers.examples,
                &layers.intents,
            ]),
            _ => "-".to_string(),
        };
        Ok(crate::web::rev::token(&rev))
    }

    fn name(&self) -> &str {
        "gonk-fragment-rev-inquiry"
    }

    fn describe(&self) -> Description {
        Description::new("gonk-fragment-rev-inquiry")
            .title("The inquiry pages' revision token")
            .summary(
                "One token over the inquiry layers' last feed positions in this server's copy, \
                 and how often a page should ask. A page redraws only when it changes.",
            )
            .verb(Verb::Source)
            .output("text/html")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_taken_apart_at_its_main() {
        let page =
            "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<title>Spam for 2026-11-16</title>\n\
                    </head>\n<body>\n<main>\n<h1>Spam for 2026-11-16</h1>\n<p>x &amp; y</p>\n\
                    </main>\n</body>\n</html>\n";
        let (title, body) = parts(page).unwrap();
        assert_eq!(title, "Spam for 2026-11-16");
        assert_eq!(body, "<p>x &amp; y</p>");
        assert_eq!(day_of(&title), Some("2026-11-16"));
        assert!(parts("<p>no main</p>").is_err());
        assert_eq!(day_of("Spam for 2026/11/16"), None);
    }

    #[test]
    fn the_spam_buttons_carry_their_day_and_nothing_else_changes() {
        let body = "<form method=\"post\" action=\"/inquiry/view/name/spam/action/name/remove\">\
                    <p>action=&quot;/inquiry/view/name/spam/action/name/remove&quot;</p>"
            .to_string();
        let got = with_day(body.clone(), "2026-11-14");
        assert!(
            got.contains("action=\"/inquiry/view/name/spam/action/name/remove?day=2026-11-14\"")
        );
        assert!(
            got.contains("<p>action=&quot;/inquiry/view/name/spam/action/name/remove&quot;</p>")
        );
        assert_eq!(with_day(body.clone(), "x\" onclick=\"y"), body);
    }

    #[test]
    fn every_action_needs_a_token_and_every_view_has_a_base() {
        for action in Action::ALL {
            let tokens = needs(action).unwrap_or_else(|| panic!("{action:?} is unknown here"));
            assert!(!tokens.is_empty(), "{action:?}");
            assert!(action_of(action.name()) == Some(action));
        }
        assert_eq!(
            action_base(View::Spam).unwrap(),
            "/inquiry/view/name/spam/action/name/"
        );
        for view in View::ALL {
            let name = view_name(view).unwrap_or_else(|| panic!("{view:?} has no path"));
            assert_eq!(view_of(name), Some(view));
            assert!(view_iri(view).is_ok(), "{view:?}");
        }
    }

    /// Ledger #4909: the held actions' tokens are Not spam's and Confirm as spam's.
    #[test]
    fn the_held_actions_need_what_their_spam_layer_twins_need() {
        assert_eq!(needs(Action::HeldNotSpam), needs(Action::NotSpam));
        assert_eq!(
            needs(Action::HeldNotSpam),
            Some(&[Token::Triage, Token::Curate][..])
        );
        assert_eq!(needs(Action::HeldSpam), needs(Action::ConfirmSpam));
        assert_eq!(needs(Action::HeldSpam), Some(&[Token::Curate][..]));
    }

    /// Ledger #4909: what `needs`' wildcard arm answers (an action this server does not know)
    /// is refused for every caller, the root authority and a holder of every token included,
    /// and is never the empty list that would let it through on no token.
    #[test]
    fn an_unknown_action_is_refused_whatever_the_grant() {
        let every: Vec<String> = [
            Token::Read,
            Token::Triage,
            Token::Curate,
            Token::Block,
            Token::Respond,
        ]
        .iter()
        .map(|t| t.iri("brian"))
        .collect();
        for capability in [
            Capability::root(),
            Capability::scoped(every.clone()),
            Capability::scoped(Vec::<String>::new()),
        ] {
            let refused = require("brian", &capability, None, "do-something-new an inquiry");
            assert!(
                matches!(&refused, Err(Error::Denied(_))),
                "{capability:?}: {refused:?}"
            );
        }
        // An empty list, by contrast, lets anyone through: the wildcard must never answer it.
        assert!(require(
            "brian",
            &Capability::scoped(Vec::<String>::new()),
            Some(&[]),
            "x"
        )
        .is_ok());
        // And a known action is refused only for a missing token, which the refusal names.
        let curate = Token::Curate.iri("brian");
        let refused = require(
            "brian",
            &Capability::scoped([Token::Triage.iri("brian")]),
            needs(Action::HeldNotSpam),
            "held-not-spam an inquiry",
        )
        .unwrap_err();
        assert!(refused.to_string().contains(&curate), "{refused}");
        assert!(require(
            "brian",
            &Capability::scoped(every),
            needs(Action::HeldSpam),
            "x"
        )
        .is_ok());
    }

    /// Ledger #4909: [`with_day`] still marks every action's button on the spam view, the held
    /// ones too, and leaves the crate's day links (already at the view's path) alone.
    #[test]
    fn with_day_leaves_the_day_links_at_the_view_path() {
        let body = "<nav aria-label=\"Days\">\n<ul>\n<li><a href=\"/inquiry/view/name/spam?day=2026-11-13\">\
                    Previous day, 2026-11-13</a></li>\n</ul>\n</nav>\n\
                    <form method=\"post\" action=\"/inquiry/view/name/spam/action/name/held-spam\">"
            .to_string();
        let got = with_day(body, "2026-11-14");
        assert!(
            got.contains("href=\"/inquiry/view/name/spam?day=2026-11-13\""),
            "{got}"
        );
        assert!(
            got.contains("action=\"/inquiry/view/name/spam/action/name/held-spam?day=2026-11-14\""),
            "{got}"
        );
    }
}
