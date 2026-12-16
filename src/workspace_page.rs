//! A workspace as a page, in gonk's door (ledger #4577; ikigai-ui `docs/design/workspace.md`
//! section 7, proposal 16): gonk's pages composed over ikigai-ui's [`ikigai_ui::Pages`] with
//! workspaces and lenses on, beside gonk's own XSLT pages, which this changes in no way.
//!
//! | Route | Name | What it is |
//! |---|---|---|
//! | `GET /workspace/{+iri}` | `urn:iki:gonk:ui:door:page:workspace:{+iri}` | the workspace at `iri`, in ikigai-ui's shell: its atom read from [`crate::workspace_store`] under the CALLER's capability, its panes drawn as lenses. A navigation that carries only the session cookie gets the shell with a note where the workspace goes |
//! | `GET /workspace-region/resource/{+iri}` | `urn:iki:gonk:ui:door:region:workspace:resource:{+iri}` | the workspace's screen alone, which `web/workspace.js` asks for with the session's proof of possession and puts where the note was |
//! | `POST /workspace-sink/resource/{+resource}` | `urn:iki:gonk:ui:door:sink:workspace:resource:{+resource}` | the screen's forms (layout `:edit`, `:revert`, `:copy`), forwarded to the store's Sink under the caller's capability |
//! | `GET /lens/name/{lens}/resource/{+iri}` | `urn:iki:gonk:ui:door:lens:{lens}:resource:{+iri}` | one lensed view as a page in the shell (ikigai-ui `Pages::lenses`), where a pane's "Open alone" goes; a lens this door does not serve ([`LENSES`]) is 404, in the path or in a `lens=` argument (on every route here) |
//! | `GET /ui/view/resource/{+iri}` | `urn:iki:gonk:ui:door:view:resource:{+iri}` | where the screen links a resource (`ikigai_ui::view::href`): the resource through the default lens, `graph`, as a page in the shell |
//! | `/ui/{base.css,scene-renderer.js}` | `urn:iki:gonk:ui:door:artifact:{…}` | the two artifacts the shell links beyond gonk's shared ones (`/ui/{tokens.css,shell.js,htmx}`, [`crate::doors::UI_SERVED`]) |
//!
//! ★ **Only the routed names are public.** Everything the page draws with (gonk's header,
//! ikigai-ui's `Pages` family, the names of ikigai-ui's space in [`UI_SERVED`] and the example
//! lenses in [`EXAMPLE_SERVED`]) sits inside an `ikigai_core::Level`, behind a `Mount` on
//! [`DOOR`]. A name inside resolves for an endpoint found inside it, and for no one else: the
//! door maps a path to a name and resolves it from the root, where only the names under
//! [`DOOR`] are. `tests/workspace_page_4577.rs`
//! (`an_anonymous_caller_is_served_no_name_inside_the_level`) asks for every one of them by
//! name, anonymously and signed in, and is answered by none.
//!
//! ★ **Saving from the page waits on ikigai-ui's host fetch hook (ledger #4771).** A save needs
//! the session's proof of possession (`Gonk-Proof`, ledger #4543) like every other browser write,
//! and ikigai-ui's shell sends its own `fetch`, which carries only the cookie. Until gonk pins
//! the ikigai-ui release whose shell sends its requests through a fetch the host supplies, a
//! save posted from the page is refused with 403 (`tests/workspace_page_4577.rs` pins it).
//!
//! ★ **Reads and writes are the caller's.** The page asks the store for the atom as the person
//! asking, so a person who does not hold `urn:cap:ui:workspace:read:person:{their IRI}` for the
//! workspace's owner gets the store's `Denied`, in words, and not the page
//! (`tests/workspace_page_4577.rs`). The forms post to the store's Sink with `if-version`.
//!
//! ★ **A session that can only read is told so in plain words, and offered no Save** (ledger
//! #4769). Saved workspaces are for writers only (ledger #3960), so a read-only session
//! ([`read_only_session`]) that opens a workspace it cannot read gets the shell with
//! [`READ_ONLY_WORDS`] where the workspace goes, and a save it posts through [`SINK_PATH`] is
//! refused in those words, never in the kernel's sentence naming a `urn:cap:` token. One that
//! still reads its own (a writer since downgraded, ledger #4768) gets the workspace with that
//! sentence first and no form that posts to [`SINK_PATH`] ([`without_saves`]). `web/workspace.js`
//! says the sentence in the shell's `#status` region, which announces it.
//! (`tests/workspace_page_4577.rs`, `a_read_only_session_is_told_in_plain_words_and_offered_no_save`.)
//!
//! ★ **A pane names only a served lens, and one that does not still opens.** A save through
//! [`SINK_PATH`] carries the store's `served-lenses` argument set to [`LENSES`], so the store
//! refuses in words, writing nothing, any atom whose pane names another lens. The store has
//! other writers (its own name keeps any lens), so a workspace may already hold such a pane:
//! the level's first space (`Unserved`) answers that pane's screen with a sentence saying the
//! lens is not served here, so the lens is never drawn and the other panes still draw.
//!
//! ★ **Where gonk's own lenses go.** The panes are lenses. This ships ikigai-ui's own contact
//! example lenses ([`EXAMPLE_SERVED`]) and its default lens, `graph`; gonk's item and Dashboard
//! lenses are separate items (proposals 14 and 15). Their place is the layer marked in
//! [`spaces`]: a lens bound there by the name `urn:iki:ui:lens:name:{lens}`, and named in
//! [`LENSES`], is drawn in a pane and offered by the chooser with no change elsewhere.
//!
//! The family is `gonk-workspace` over `urn:iki:gonk:ui:shell:`, a base of its own: it shares no
//! name with gonk's `urn:iki:gonk:page:…`, so those pages are untouched.

use std::sync::Arc;

use ikigai_core::{
    ArgSpec, AsyncFnEndpoint, Capability, Denial, Description, EndpointSpace, Error, Exact,
    Fallback, FnEndpoint, Invocation, InvokeFuture, Iri, Kernel, Level, Mount, ReprType,
    Representation, Request, Resolution, Scope, Space, SpaceEntry, SpaceKind, Topology,
    UriTemplate, Verb,
};

/// The family's name, as the shell's template names it.
pub const FAMILY: &str = "gonk-workspace";
/// The public prefix: the only names of the workspace page the door resolves from outside.
pub const DOOR: &str = "urn:iki:gonk:ui:door:";
/// The base of the family: ikigai-ui's `Pages` names, which the door's endpoints forward to.
pub const SHELL: &str = "urn:iki:gonk:ui:shell:";
/// The page's path.
pub const PAGE_PATH: &str = "/workspace/{+iri}";
/// What the page's route expands to.
pub const PAGE_TEMPLATE: &str = "urn:iki:gonk:ui:door:page:workspace:{+iri}";
/// The workspace's screen alone, for the signed fetch of a cookie-only navigation.
pub const REGION_PATH: &str = "/workspace-region/resource/{+iri}";
/// What the region's route expands to.
pub const REGION_TEMPLATE: &str = "urn:iki:gonk:ui:door:region:workspace:resource:{+iri}";
/// The screen forms' submit path (the `html` target's `submit` rule is set to it).
pub const SINK_PATH: &str = "/workspace-sink/resource/{+resource}";
/// What the Sink route expands to.
pub const SINK_TEMPLATE: &str = "urn:iki:gonk:ui:door:sink:workspace:resource:{+resource}";
const SINK_PREFIX: &str = "urn:iki:gonk:ui:door:sink:workspace:resource:";
const REGION_PREFIX: &str = "urn:iki:gonk:ui:door:region:workspace:resource:";
const PAGE_PREFIX: &str = "urn:iki:gonk:ui:door:page:workspace:";
const LENS_PREFIX: &str = "urn:iki:gonk:ui:door:lens:";
const VIEW_PREFIX: &str = "urn:iki:gonk:ui:door:view:resource:";
const ARTIFACT_PREFIX: &str = "urn:iki:gonk:ui:door:artifact:";
/// A lensed view as a page: `Pages::lenses`' page, through gonk's door.
pub const LENS_PATH: &str = "/lens/name/{lens}/resource/{+iri}";
/// What [`LENS_PATH`] expands to.
pub const LENS_TEMPLATE: &str = "urn:iki:gonk:ui:door:lens:{lens}:resource:{+iri}";
/// A resource's own view, where the screen's links to a resource go (`ikigai_ui::view::href`).
pub const VIEW_PATH: &str = "/ui/view/resource/{+iri}";
/// What [`VIEW_PATH`] expands to.
pub const VIEW_TEMPLATE: &str = "urn:iki:gonk:ui:door:view:resource:{+iri}";
/// The lens a resource's own view is drawn with: ikigai-ui's default lens.
pub const VIEW_LENS: &str = "graph";

/// The shell's artifacts this module routes, and the names inside the level they forward to;
/// the template links them by these paths.
/// Each is `(path, file, name inside, media type)`.
pub const ARTIFACTS: [(&str, &str, &str, &str); 2] = [
    (
        "/ui/base.css",
        "base.css",
        "urn:iki:ui:base.css",
        "text/css",
    ),
    (
        "/ui/scene-renderer.js",
        "scene-renderer.js",
        "urn:iki:ui:scene-renderer.js",
        "text/javascript",
    ),
];

/// The lenses this door serves, in the order the chooser offers them: ikigai-ui's contact
/// examples and its default lens. The chooser lists the contact graph's lenses from
/// gonk's own list ([`spaces`]), so it offers exactly these; `graph` is the one every resource
/// gets ([`ikigai_ui::lens::precedence`]).
pub const LENSES: [&str; 4] = ["contact-graph", "contact-table", "contact-list", VIEW_LENS];

/// The endpoints of `ikigai_ui::space()` the workspace page draws with, beyond
/// [`crate::doors::UI_SERVED`]: the screen of a workspace and of a lens, and what draws them.
/// Inside the level only: `tests/workspace_page_4577.rs` pins that no caller is served any of
/// these by name, and that from inside the level no other name of `ikigai_ui::space()` resolves;
/// `tests/topology.rs` (`the_workspace_page_names_every_space_and_lists_only_what_it_serves`)
/// pins that `urn:kernel:topology` lists exactly these.
pub const UI_SERVED: [&str; 25] = [
    "ui-base-css",
    "ui-scene-renderer-js",
    "ui-workspace-face",
    "ui-workspace-screen",
    "ui-workspace-title",
    "ui-screen-lens",
    "ui-lens-title",
    "ui-lens-prepare",
    "ui-lens-prepared",
    "ui-lens-result",
    "ui-lens-graph",
    "ui-lens-graph-query",
    "ui-renderer",
    "ui-example-graph",
    "ui-html-screen",
    "ui-html-model",
    "ui-html-node",
    "ui-html-child",
    "ui-html-property",
    "ui-html-empty",
    "ui-setting-name",
    "ui-view-resource",
    "ui-target-name",
    "ui-template-hint",
    "ui-template-kind",
];

/// The lenses of `ikigai_ui::lens::examples()` the page draws with, each with its query.
pub const EXAMPLE_SERVED: [&str; 6] = [
    "ui-lens-contact-graph",
    "ui-lens-contact-graph-query",
    "ui-lens-contact-list",
    "ui-lens-contact-list-query",
    "ui-lens-contact-table",
    "ui-lens-contact-table-query",
];

/// The ids of the layers of the workspace page, as `urn:kernel:topology` names them: the
/// door's public `Mount`, the `Level` behind it, the `Fallback` the level holds, then in it
/// gonk's own names, ikigai-ui's `Pages` family, gonk's lens lists, the narrowed ikigai-ui
/// space and example lenses, and last the endpoints the family's alias holds.
pub const SPACE_IDS: [&str; 10] = [
    "urn:iki:gonk:space:ui-workspace-door",
    "urn:iki:gonk:space:ui-workspace-level",
    "urn:iki:gonk:space:ui-workspace-inside",
    "urn:iki:gonk:space:ui-workspace-own",
    "urn:iki:gonk:space:ui-workspace-family",
    "urn:iki:gonk:space:ui-workspace-lens-lists",
    "urn:iki:gonk:space:ui-workspace",
    "urn:iki:gonk:space:ui-lenses",
    // The endpoints ikigai-ui's `Pages::build` wraps in the family's alias, which it leaves
    // unnamed: named here, in the topology, by [`Inner`].
    "urn:iki:gonk:space:ui-workspace-family-pages",
    // First in the level: a pane's screen whose lens is not one of [`LENSES`], answered in
    // words ([`Unserved`]).
    "urn:iki:gonk:space:ui-workspace-unserved-lenses",
];

/// `inner` narrowed to the endpoints named in `served`, under an id of its own. Its entries and
/// topology list the same names and nothing it does not serve (`doors::UiShared`'s reason).
struct Narrowed {
    inner: Box<dyn Space>,
    served: &'static [&'static str],
    id: &'static str,
}

impl Space for Narrowed {
    fn resolve(&self, request: &Request, scope: &Scope) -> Resolution {
        match self.inner.resolve(request, scope) {
            Resolution::Hit(hit) if self.served.contains(&hit.endpoint.name()) => {
                Resolution::Hit(hit)
            }
            _ => Resolution::Miss,
        }
    }

    fn entries(&self) -> Option<Vec<SpaceEntry>> {
        Some(
            self.inner
                .entries()?
                .into_iter()
                .filter(|entry| self.served.contains(&entry.endpoint.as_str()))
                .collect(),
        )
    }

    fn id(&self) -> Option<Iri> {
        Iri::parse(self.id).ok()
    }

    fn topology(&self) -> Topology {
        let mut topology = self.inner.topology();
        if let SpaceKind::EndpointSpace { doors } = &mut topology.kind {
            doors.retain(|door| self.served.contains(&door.endpoint.as_str()));
        }
        topology.id = self.id();
        topology
    }
}

/// The lensed screen names, `urn:iki:ui:screen:name:lens:{lens}:…`, whose lens is not one of
/// [`LENSES`]: a pane of a workspace saved through another door (the store has other writers)
/// may name one. Ahead of everything else in the level, so such a pane is never drawn by the
/// lens it names (ikigai-ui's space would draw `operations`) and never fails the whole page
/// (a lens nobody binds would be not found): it says in words that the lens is not served
/// here, and the other panes draw.
struct Unserved(EndpointSpace);

/// The lens a screen name asks for, when it is a lensed screen whose lens is not served.
fn unserved_lens(target: &str) -> Option<&str> {
    let rest = target.strip_prefix(UNSERVED_PREFIX)?;
    let lens = rest.split(':').next().unwrap_or(rest);
    (!LENSES.contains(&lens)).then_some(lens)
}

const UNSERVED_PREFIX: &str = "urn:iki:ui:screen:name:lens:";

impl Unserved {
    fn new() -> Unserved {
        let words = FnEndpoint::new("gonk-workspace-unserved-lens", |inv: &Invocation<'_>| {
            let lens = unserved_lens(inv.request.target.as_str()).unwrap_or_default();
            let node = serde_json::json!({
                "kind": "text",
                "properties": {"content": unserved_words(lens)},
            });
            Ok(Representation::new(
                ReprType::new(ikigai_ui::model::MEDIA_TYPE),
                node.to_string().into_bytes(),
            ))
        })
        .with_description(
            Description::new("gonk-workspace-unserved-lens")
                .title("A pane whose lens this page does not serve")
                .summary(
                    "In place of a pane's lensed screen whose lens is not one this page serves:                      a sentence that says so, and nothing the lens would draw.",
                )
                .verb(Verb::Source)
                .output(ikigai_ui::model::MEDIA_TYPE),
        );
        Unserved(
            EndpointSpace::new()
                .bind(
                    UriTemplate::parse(format!("{UNSERVED_PREFIX}{{rest}}")).expect("a template"),
                    words,
                )
                .named(space_id(SPACE_IDS[9])),
        )
    }
}

/// What a pane whose lens is not served says.
pub fn unserved_words(lens: &str) -> String {
    format!(
        "This pane names the lens \u{201c}{lens}\u{201d}, which this page does not serve, so \
         nothing of it is drawn here. This page serves {}.",
        LENSES.join(", ")
    )
}

impl Space for Unserved {
    fn resolve(&self, request: &Request, scope: &Scope) -> Resolution {
        match unserved_lens(request.target.as_str()) {
            Some(_) => self.0.resolve(request, scope),
            None => Resolution::Miss,
        }
    }

    fn entries(&self) -> Option<Vec<SpaceEntry>> {
        self.0.entries()
    }

    fn id(&self) -> Option<Iri> {
        self.0.id()
    }

    fn topology(&self) -> Topology {
        self.0.topology()
    }
}

/// `inner`, its topology naming the spaces it encloses that name themselves nothing
/// (`ikigai_ui::Pages::build` returns an alias over endpoints it does not name), so that
/// `urn:kernel:topology` gives every space of the workspace page an id of gonk's.
struct Inner {
    inner: Arc<dyn Space>,
    child: &'static str,
}

impl Space for Inner {
    fn resolve(&self, request: &Request, scope: &Scope) -> Resolution {
        self.inner.resolve(request, scope)
    }

    fn entries(&self) -> Option<Vec<SpaceEntry>> {
        self.inner.entries()
    }

    fn id(&self) -> Option<Iri> {
        self.inner.id()
    }

    fn topology(&self) -> Topology {
        let mut topology = self.inner.topology();
        for child in &mut topology.children {
            if child.id.is_none() {
                child.id = Some(space_id(self.child));
            }
        }
        topology
    }
}

/// A fixed answer: `body` as `media`, under `title` and `summary`.
fn fixed(
    id: &'static str,
    (title, summary): (&'static str, &'static str),
    media: &'static str,
    body: String,
) -> FnEndpoint {
    FnEndpoint::new(id, move |_: &Invocation<'_>| {
        Ok(Representation::new(
            ReprType::new(media),
            body.clone().into_bytes(),
        ))
    })
    .with_description(
        Description::new(id)
            .title(title)
            .summary(summary)
            .verb(Verb::Source)
            .output(media),
    )
}

/// An endpoint of the door that answers what `to` names, issued from inside the level (so the
/// names it reaches are the level's), as the caller: `to` reads the request's bindings and
/// answers the name, or an error.
fn forward(
    id: &'static str,
    (title, summary): (&'static str, &'static str),
    binding: &'static str,
    media: &'static str,
    to: impl Fn(&Invocation<'_>) -> Result<String, Error> + Send + Sync + 'static,
) -> AsyncFnEndpoint {
    let to = Arc::new(to);
    AsyncFnEndpoint::new(id, move |inv: &Invocation<'_>| -> InvokeFuture<'_> {
        let to = Arc::clone(&to);
        Box::pin(async move {
            let name = to(inv)?;
            let mut request = Request::new(
                Verb::Source,
                Iri::parse(name.as_str()).map_err(|e| Error::Endpoint(format!("`{name}`: {e}")))?,
            );
            request.args = inv.request.args.clone();
            inv.issue(request).await
        })
    })
    .with_description({
        let d = Description::new(id)
            .title(title)
            .summary(summary)
            .verb(Verb::Source)
            .output(media);
        if binding.is_empty() {
            d
        } else {
            d.input(
                ArgSpec::new(binding)
                    .summary("the resource's IRI")
                    .class("http://www.w3.org/2001/XMLSchema#anyURI")
                    .binding()
                    .example(ikigai_ui::scene::EXAMPLE_GRAPH),
            )
            .open_arguments("the shell's own (`theme`, `select.{role}`), forwarded whole")
        }
    })
}

/// `lens` unless it is one of [`LENSES`]: not found, in words.
fn served(lens: &str) -> Result<(), Error> {
    if LENSES.contains(&lens) {
        Ok(())
    } else {
        Err(Error::NotFound(format!(
            "`{lens}` is not a lens this door serves; it serves {}",
            LENSES.join(", ")
        )))
    }
}

/// The request's `lens` argument, if it has one, checked against [`LENSES`]: ikigai-ui's
/// `lens::fold` lets a request's `lens=` replace the lens a screen names, so every route that
/// forwards its arguments checks it as the path's `{lens}` is checked.
fn served_lens_argument(inv: &Invocation<'_>) -> Result<(), Error> {
    if inv.request.args.contains_key("lens") {
        served(inv.inline_str("lens")?)?;
    }
    Ok(())
}

/// `GET /lens/name/{lens}/resource/{+iri}`: the family's lensed page, for a lens in [`LENSES`]
/// (the path's and any `lens=` argument's).
fn lens_page(inv: &Invocation<'_>) -> Result<String, Error> {
    served(inv.bindings.get("lens").unwrap_or_default())?;
    served_lens_argument(inv)?;
    let lens = inv.bindings.get("lens").unwrap_or_default();
    let iri = workspace_iri(inv, "iri")?;
    Ok(format!("{SHELL}page:lens:{lens}:resource:{iri}"))
}

/// `GET /ui/view/resource/{+iri}`: the resource through [`VIEW_LENS`], as a page.
fn view_page(inv: &Invocation<'_>) -> Result<String, Error> {
    served_lens_argument(inv)?;
    let iri = workspace_iri(inv, "iri")?;
    Ok(format!("{SHELL}page:lens:{VIEW_LENS}:resource:{iri}"))
}

/// The `html` target's descriptor with its `submit` rule set to [`SINK_PATH`]: the compiled-in
/// one, read from a private kernel over ikigai-ui's space (where nothing overrides it), so a
/// form that names a `resource` posts to gonk's own route.
fn descriptor() -> AsyncFnEndpoint {
    let ui = Arc::new(Kernel::new(Arc::new(ikigai_ui::space())));
    AsyncFnEndpoint::new(
        "gonk-workspace-html-target",
        move |_: &Invocation<'_>| -> InvokeFuture<'_> {
            let ui = Arc::clone(&ui);
            Box::pin(async move {
                let rep = ui
                    .issue(
                        Request::new(
                            Verb::Source,
                            Iri::parse("urn:iki:ui:target:name:html").expect("an IRI"),
                        ),
                        &Capability::root(),
                    )
                    .await?;
                let mut json: serde_json::Value = serde_json::from_slice(&rep.bytes)
                    .map_err(|e| Error::Endpoint(format!("the html target: {e}")))?;
                json["submit"] = SINK_PATH.replace("{+resource}", "{resource}").into();
                Ok(Representation::new(
                    ReprType::new("application/json"),
                    json.to_string().into_bytes(),
                ))
            })
        },
    )
    .with_description(
        Description::new("gonk-workspace-html-target")
            .title("The html target, submitting to gonk's workspace route")
            .summary("ikigai-ui's html target descriptor with `submit` set to gonk's route.")
            .verb(Verb::Source)
            .output("application/json"),
    )
}

/// The header: where else gonk's pages are.
const HEADER: &str = "<nav aria-label=\"gonk\"><a href=\"/\">Home</a> \
<a href=\"/dashboard\">Dashboard</a> <a href=\"/queue\">Queue</a></nav>";

/// A resource's name from the path, checked: the door decoded it once, so a `%` left is a second
/// encoding (or a literal one), and neither names a workspace or a resource this page draws.
fn workspace_iri<'a>(inv: &'a Invocation<'_>, binding: &str) -> Result<&'a str, Error> {
    let iri = inv.bindings.get(binding).unwrap_or_default();
    if iri.contains('%') {
        return Err(Error::InvalidArgument {
            name: binding.into(),
            detail: format!("`{iri}`: a name decoded once carries no %"),
        });
    }
    Ok(iri)
}

/// Whether this navigation holds the workspace's read only as the door's unproven marker: the
/// session is the person's, and the request carries no proof of possession.
fn waits_for_proof(capability: &Capability, iri: &str) -> bool {
    match crate::workspace_store::parse(iri) {
        Some((_, person, name, _)) => {
            !crate::workspace_store::may_read(capability, &person, &name)
                && crate::admit::offers(
                    capability,
                    &format!("{}{person}", crate::workspace_store::READ),
                )
        }
        None => false,
    }
}

/// Whether the caller is a signed-in session that cannot save a workspace (ledger #4769): it
/// names a person, and neither holds that person's workspace write nor would with a proof of
/// possession. Saved workspaces are for writers only (ledger #3960), so this is a read-only
/// grant, or a writer whose write has lapsed (the screen's own note tells them to sign in
/// again). Nobody signed in is not one: their refusal stays the sign-in page's.
pub fn read_only_session(capability: &Capability) -> bool {
    capability.principal().is_some_and(|person| {
        !crate::admit::offers(
            capability,
            &format!("{}{person}", crate::workspace_store::WRITE),
        )
    })
}

/// Whether a read-only session ([`read_only_session`]) asks for a workspace it cannot read
/// either, not even with a proof: what it gets is the plain sentence, never the store's or the
/// kernel's refusal naming a `urn:cap:` token.
fn refused_read_only(capability: &Capability, iri: &str) -> bool {
    if !read_only_session(capability) {
        return false;
    }
    match crate::workspace_store::parse(iri) {
        Some((_, person, name, _)) => {
            !crate::workspace_store::may_read(capability, &person, &name)
                && !waits_for_proof(capability, iri)
        }
        None => false,
    }
}

/// The refusal a read-only session gets for a save or a workspace it cannot read, as a fetch
/// reads it: [`READ_ONLY_WORDS`] alone. It carries the scope the person lacks, their own
/// workspace write (`urn:cap:ui:workspace:write:person:{person}`), as `Error::lacking`, so the
/// access log's `needs=` column names it (ledger #3830); a denial displays its message only,
/// so the person never reads the `urn:cap:` token.
fn read_only_refusal(capability: &Capability) -> Error {
    let lacking = capability
        .principal()
        .map(|person| vec![format!("{}{person}", crate::workspace_store::WRITE)])
        .unwrap_or_default();
    Error::Denied(Denial::lacking(READ_ONLY_WORDS, lacking))
}

/// `html` with every form that posts to [`SINK_PATH`] taken out: what a reader is offered of a
/// workspace screen (ledger #4769). Every form of the screen that writes posts there (ikigai-ui's
/// `html` target, whose `submit` this module sets); its links, panes and lens choosers stay.
pub fn without_saves(html: &str) -> String {
    let sink = SINK_PATH.split('{').next().unwrap_or(SINK_PATH);
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find("<form") {
        let open_end = rest[start..].find('>').map(|i| start + i + 1);
        let close = rest[start..]
            .find("</form>")
            .map(|i| start + i + "</form>".len());
        match (open_end, close) {
            (Some(open_end), Some(close)) if rest[start..open_end].contains(sink) => {
                out.push_str(&rest[..start]);
                rest = &rest[close..];
            }
            (Some(open_end), _) => {
                out.push_str(&rest[..open_end]);
                rest = &rest[open_end..];
            }
            _ => break,
        }
    }
    out.push_str(rest);
    out
}

/// `GET /workspace/{+iri}`: the shell over the workspace, read as the caller. A navigation
/// carries the session cookie and no proof of possession, which the store's read needs, so it
/// gets the shell with a note where the workspace goes, and `web/workspace.js` fetches
/// [`REGION_PATH`] signed.
fn page() -> AsyncFnEndpoint {
    AsyncFnEndpoint::new(
        "gonk-workspace-page",
        |inv: &Invocation<'_>| -> InvokeFuture<'_> {
            Box::pin(async move {
                served_lens_argument(inv)?;
                let iri = workspace_iri(inv, "iri")?;
                let name = if refused_read_only(inv.capability, iri) {
                    format!("{SHELL}page:read-only")
                } else if waits_for_proof(inv.capability, iri) {
                    format!("{SHELL}page:waiting")
                } else {
                    format!("{SHELL}page:workspace:{iri}")
                };
                let drawn = name.starts_with(&format!("{SHELL}page:workspace:"));
                let mut request = Request::new(
                    Verb::Source,
                    Iri::parse(name.as_str())
                        .map_err(|e| Error::Endpoint(format!("`{name}`: {e}")))?,
                );
                request.args = inv.request.args.clone();
                let page = inv.issue(request).await?;
                if !(drawn && read_only_session(inv.capability)) {
                    return Ok(page);
                }
                // A reader's workspace, drawn whole: no control that saves, and the plain
                // sentence first in `main`, as the region has them (ledger #4769).
                let html = without_saves(&String::from_utf8_lossy(&page.bytes));
                let main = "<main id=\"main\" tabindex=\"-1\">";
                let html = match html.find(main) {
                    Some(at) => {
                        let at = at + main.len();
                        format!("{}{READ_ONLY_NOTE}{}", &html[..at], &html[at..])
                    }
                    None => format!("{READ_ONLY_NOTE}{html}"),
                };
                Ok(Representation::new(
                    page.repr_type.clone(),
                    html.into_bytes(),
                ))
            })
        },
    )
    .with_description(
        Description::new("gonk-workspace-page")
            .title("A workspace as a page, in ikigai-ui's shell")
            .summary(
                "The shell over the workspace at `iri`, read under the caller's capability; a \
                 navigation with no proof of possession gets the shell and a note, and the \
                 page's script fetches the workspace signed.",
            )
            .verb(Verb::Source)
            .input(
                ArgSpec::new("iri")
                    .summary("the workspace's IRI")
                    .class("http://www.w3.org/2001/XMLSchema#anyURI")
                    .binding()
                    .example("urn:iki:ui:workspace:person:urn:person:probe:name:probe"),
            )
            .open_arguments("the shell's own (`theme`, `select.{role}`), forwarded whole")
            .output("text/html"),
    )
}

/// `GET /workspace-region/resource/{+iri}`: the workspace's screen alone, as the caller.
fn region() -> AsyncFnEndpoint {
    AsyncFnEndpoint::new(
        "gonk-workspace-region",
        |inv: &Invocation<'_>| -> InvokeFuture<'_> {
            Box::pin(async move {
                served_lens_argument(inv)?;
                let iri = workspace_iri(inv, "iri")?;
                if refused_read_only(inv.capability, iri) {
                    return Err(read_only_refusal(inv.capability));
                }
                let face = ikigai_ui::workspace::page_screen(inv, iri)?;
                let get = |name: String| {
                    Iri::parse(name.as_str())
                        .map(|at| Request::new(Verb::Source, at))
                        .map_err(|e| Error::Endpoint(format!("`{name}`: {e}")))
                };
                let screen = inv
                    .issue(get(format!("urn:iki:ui:html:screen:{face}"))?)
                    .await?;
                // The page's title, as the whole page's `<title>` says it: the atom's label,
                // which `web/workspace.js` sets as the document's title when the region arrives.
                let title = inv
                    .issue(get(format!(
                        "{}{}",
                        ikigai_ui::workspace::TITLE,
                        face.strip_prefix("workspace:").unwrap_or(&face)
                    ))?)
                    .await?;
                let mut html = format!(
                    "<template id=\"workspace-title\">{}</template>",
                    ikigai_fn::html::html_text(&String::from_utf8_lossy(&title.bytes))
                )
                .into_bytes();
                if read_only_session(inv.capability) {
                    // What a reader is offered: the screen without one control that saves, and
                    // the plain sentence first, which `web/workspace.js` says in `#status`.
                    html.extend_from_slice(READ_ONLY_NOTE.as_bytes());
                    html.extend_from_slice(
                        without_saves(&String::from_utf8_lossy(&screen.bytes)).as_bytes(),
                    );
                } else {
                    html.extend_from_slice(&screen.bytes);
                }
                Ok(Representation::new(ReprType::new("text/html"), html))
            })
        },
    )
    .with_description(
        Description::new("gonk-workspace-region")
            .title("A workspace's screen, as a fragment")
            .summary("The workspace screen at `iri`, read under the caller's capability.")
            .verb(Verb::Source)
            .input(
                ArgSpec::new("iri")
                    .summary("the workspace's IRI")
                    .class("http://www.w3.org/2001/XMLSchema#anyURI")
                    .binding()
                    .example("urn:iki:ui:workspace:person:urn:person:probe:name:probe"),
            )
            .open_arguments("`select.{role}`, forwarded to the screen")
            .output("text/html"),
    )
}

/// The Sink's arguments: the door hands a body over whole, as `content` beside its
/// `content-type`. The content type decides, never the body's shape: a form
/// (`application/x-www-form-urlencoded`, what the screen's forms and its shell post) becomes the
/// named fields the store's edit, revert and copy Sinks read; any other body (a whole atom as
/// JSON, what a save of the bare name reads) stays `content`.
fn form_args(
    inv: &Invocation<'_>,
) -> Result<std::collections::BTreeMap<String, ikigai_core::ArgRef>, Error> {
    use ikigai_core::ArgRef;
    let mut args = inv.request.args.clone();
    // What the door says of the request, which no Sink of the store reads.
    for door in ["as", "client", "principal", "received"] {
        args.remove(door);
    }
    let form = match args.get("content-type") {
        Some(ArgRef::Inline(b)) => String::from_utf8_lossy(b)
            .to_ascii_lowercase()
            .starts_with("application/x-www-form-urlencoded"),
        _ => false,
    };
    let Some(ArgRef::Inline(body)) = args.get("content").cloned().filter(|_| form) else {
        return Ok(args);
    };
    let bad = |detail: &str| Error::InvalidArgument {
        name: "content".into(),
        detail: detail.into(),
    };
    let text = std::str::from_utf8(&body).map_err(|_| bad("the form is not UTF-8"))?;
    let fields = ikigai_fn::html::form_pairs(text).map_err(|e| bad(&format!("the form: {e}")))?;
    args.remove("content");
    args.remove("content-type");
    for (k, v) in fields {
        args.insert(k, ArgRef::Inline(v.into_bytes()));
    }
    Ok(args)
}

/// The Sink route's endpoint: the screen's form posted to the store's Sink under the caller's
/// capability (what the kernel carries for this request), every argument forwarded. The door
/// has decoded the path once, so the binding is the Sink's IRI as it stands.
fn sink() -> AsyncFnEndpoint {
    AsyncFnEndpoint::new(
        "gonk-workspace-sink",
        |inv: &Invocation<'_>| -> InvokeFuture<'_> {
            Box::pin(async move {
                let resource = inv.bindings.get("resource").unwrap_or_default();
                if !resource.starts_with(ikigai_ui::workspace::PREFIX) {
                    return Err(Error::NotFound(format!("`{resource}` is not a workspace")));
                }
                // Every Sink of the store saves (a copy too, into the caller's own partition),
                // so a read-only session is refused here, in plain words, before the kernel's
                // floor would refuse it naming the `urn:cap:` token (ledger #4769).
                if read_only_session(inv.capability) {
                    return Err(read_only_refusal(inv.capability));
                }
                let mut request = Request::new(
                    Verb::Sink,
                    Iri::parse(resource)
                        .map_err(|e| Error::Endpoint(format!("`{resource}`: {e}")))?,
                );
                request.args = form_args(inv)?;
                // The page draws only `LENSES`, so a save through it names no other: the
                // store refuses it in words and writes nothing. The caller's own value, if
                // any, is replaced.
                request.args.insert(
                    crate::workspace_store::SERVED_LENSES.into(),
                    ikigai_core::ArgRef::Inline(LENSES.join(" ").into_bytes()),
                );
                inv.issue(request).await
            })
        },
    )
    .with_description(
        Description::new("gonk-workspace-sink")
            .title("A workspace screen's form, posted to the store's Sink")
            .summary(
                "Forwards a form the workspace screen drew (`:edit`, `:revert`, `:copy`) to the \
                 workspace store's Sink under the caller's capability.",
            )
            .verb(Verb::Sink)
            .input(
                ArgSpec::new("resource")
                    .summary("the Sink's IRI")
                    .class("http://www.w3.org/2001/XMLSchema#anyURI")
                    .binding()
                    .example("urn:iki:ui:workspace:person:urn:person:probe:name:probe:edit"),
            )
            .open_arguments("the Sink's own arguments, forwarded whole")
            .output("text/html"),
    )
}

/// What a read-only session is told, in plain words, where a workspace or its Save would be
/// (ledger #4769): saved workspaces are for writers only (ledger #3960).
pub const READ_ONLY_WORDS: &str = "Saving workspaces needs write access. Ask the person who \
invited you to give you write access.";

/// What the shell holds where the workspace goes, for a navigation with no proof.
const WAITING: &str = "<h1 id=\"workspace-waiting\">Workspace</h1>\
<p class=\"note\" data-workspace-pending=\"\">This workspace needs this browser's sign-in to open: \
it is read only for a request this browser signs, never for a session cookie alone. This page's \
script signs that request, so with scripts off the workspace cannot load here.</p>";

/// The plain sentence as the page shows it: a note `web/workspace.js` says in the shell's
/// `#status` region when it arrives, so it is announced (ledger #4769).
const READ_ONLY_NOTE: &str = concat!(
    "<p class=\"note\" data-workspace-read-only=\"\">",
    "Saving workspaces needs write access. Ask the person who invited you to give you write \
     access.",
    "</p>"
);

/// What the shell holds where the workspace goes, for a read-only session that cannot read it.
const READ_ONLY_PAGE: &str = concat!(
    "<h1 id=\"workspace-read-only\">Workspace</h1>",
    "<p class=\"note\" data-workspace-read-only=\"\">",
    "Saving workspaces needs write access. Ask the person who invited you to give you write \
     access.",
    "</p>"
);

/// gonk's own list of the contact graph's lenses, in place of ikigai-ui's (which names two
/// lenses this door does not serve): the chooser offers these and `graph`.
const CONTACT_LENSES: &str = r#"["contact-graph", "contact-table", "contact-list"]"#;

fn space_id(id: &str) -> Iri {
    Iri::parse(id).expect("a space IRI")
}

/// The layer the HTTP door adds for the workspace page: a `Mount` on [`DOOR`] over a `Level`
/// that holds, in order, gonk's own names (the routed endpoints, header, waiting note, the
/// `html` descriptor); ikigai-ui's `Pages` family; gonk's lens lists, where gonk's own lenses
/// go; the served names of ikigai-ui's space and of its example lenses. From outside, only the
/// names under [`DOOR`] resolve; an endpoint found inside resolves the rest.
pub fn spaces() -> Vec<Arc<dyn Space>> {
    vec![Arc::new(door())]
}

/// [`spaces`]' one layer: the `Mount` on [`DOOR`] over the `Level` that holds [`inside`].
fn door() -> Door {
    let level = Level::new(space_id(SPACE_IDS[1]), Arc::new(inside()));
    Door(Mount::new(DOOR, Arc::new(level)).named(space_id(SPACE_IDS[0])))
}

/// What the level holds, as an endpoint found inside the level resolves names: gonk's own
/// names, the `Pages` family, gonk's lens lists, and ikigai-ui's space and example lenses
/// narrowed to [`UI_SERVED`] and [`EXAMPLE_SERVED`]. Public so a test can ask it, as an
/// endpoint inside would, for a name of ikigai-ui's that is not served.
pub fn inside() -> Fallback {
    let door = |title, summary| (title, summary);
    let own = EndpointSpace::new()
        .bind(
            Exact::new(format!("{SHELL}header")),
            fixed(
                "gonk-workspace-header",
                door(
                    "gonk's header over a workspace page",
                    "Links to gonk's home, Dashboard and Queue, in a labeled nav.",
                ),
                "text/html",
                HEADER.to_string(),
            ),
        )
        .bind(
            Exact::new(format!("{SHELL}title:waiting")),
            fixed(
                "gonk-workspace-waiting-title",
                door(
                    "The waiting page's title",
                    "\"Workspace\": the title of a workspace page until its script loads it.",
                ),
                "text/plain",
                "Workspace".into(),
            ),
        )
        .bind(
            Exact::new(format!("{SHELL}fragment:waiting")),
            fixed(
                "gonk-workspace-waiting",
                door(
                    "Where a workspace goes until this browser signs for it",
                    "A note that the workspace needs this browser's signed request, which the \
                     page's script replaces with the workspace.",
                ),
                "text/html",
                WAITING.to_string(),
            ),
        )
        .bind(
            Exact::new(format!("{SHELL}title:read-only")),
            fixed(
                "gonk-workspace-read-only-title",
                door(
                    "The read-only page's title",
                    "\"Workspace\": the title of a workspace page a read-only session opens.",
                ),
                "text/plain",
                "Workspace".into(),
            ),
        )
        .bind(
            Exact::new(format!("{SHELL}fragment:read-only")),
            fixed(
                "gonk-workspace-read-only",
                door(
                    "Where a workspace goes for a session that can only read",
                    "The plain sentence that saving workspaces needs write access, and who can \
                     give it, where the workspace would be.",
                ),
                "text/html",
                READ_ONLY_PAGE.to_string(),
            ),
        )
        .bind(
            Exact::new(format!("{}target/html.json", ikigai_ui::DIR)),
            descriptor(),
        )
        .bind(
            UriTemplate::parse(format!("{PAGE_PREFIX}{{iri}}")).expect("a template"),
            page(),
        )
        .bind(
            UriTemplate::parse(format!("{REGION_PREFIX}{{iri}}")).expect("a template"),
            region(),
        )
        .bind(
            UriTemplate::parse(format!("{SINK_PREFIX}{{resource}}")).expect("a template"),
            sink(),
        )
        .bind(
            UriTemplate::parse(format!("{LENS_PREFIX}{{lens}}:resource:{{iri}}"))
                .expect("a template"),
            forward(
                "gonk-workspace-lens",
                door(
                    "One lensed view, as a page in ikigai-ui's shell",
                    "The resource at `iri` through the lens `lens`, read under the caller's \
                     capability; a lens this door does not serve is not found.",
                ),
                "iri",
                "text/html",
                lens_page,
            ),
        )
        .bind(
            UriTemplate::parse(format!("{VIEW_PREFIX}{{iri}}")).expect("a template"),
            forward(
                "gonk-workspace-view",
                door(
                    "A resource's own view, as a page in ikigai-ui's shell",
                    "The resource at `iri` through ikigai-ui's default lens, `graph`, read \
                     under the caller's capability.",
                ),
                "iri",
                "text/html",
                view_page,
            ),
        );
    // The shell's two artifacts, each under its own name and declared as what it is.
    let own = ARTIFACTS
        .iter()
        .fold(own, |own, &(_, file, inner, media)| {
            own.bind(
                Exact::new(format!("{ARTIFACT_PREFIX}{file}")),
                forward(
                    if media == "text/css" {
                        "gonk-workspace-artifact-css"
                    } else {
                        "gonk-workspace-artifact-js"
                    },
                    if media == "text/css" {
                        door(
                            "The shell's base stylesheet",
                            "ikigai-ui's `base.css`, which the shell links as `/ui/base.css`.",
                        )
                    } else {
                        door(
                            "The shell's scene renderer",
                            "ikigai-ui's `scene-renderer.js`, which the shell links as \
                             `/ui/scene-renderer.js`.",
                        )
                    },
                    "",
                    media,
                    move |_| Ok(inner.to_string()),
                ),
            )
        })
        .named(space_id(SPACE_IDS[3]));
    let family = ikigai_ui::Pages::new(FAMILY, SHELL)
        .workspaces(true)
        .lenses(true)
        .stylesheet("/ui/base.css")
        .script("/static/proof.js")
        .script("/static/workspace.js")
        .session("/auth/session")
        .build()
        .expect("a valid family")
        .named(space_id(SPACE_IDS[4]));
    // ★ Where gonk's lenses go (the item lens, proposal 14; the Dashboard lens, proposal 15):
    // bind `urn:iki:ui:lens:name:{lens}` (and its `:query`) here, and its name in `LENSES`.
    let lens_lists = EndpointSpace::new()
        .bind(
            Exact::new(format!(
                "{}{}",
                ikigai_ui::lens::INSTANCE,
                ikigai_ui::scene::EXAMPLE_GRAPH
            )),
            fixed(
                "gonk-workspace-contact-lenses",
                door(
                    "The contact graph's lenses this door serves",
                    "ikigai-ui's contact graph, offered through the three contact lenses gonk \
                     serves (and the default lens, `graph`).",
                ),
                "application/json",
                CONTACT_LENSES.to_string(),
            ),
        )
        .named(space_id(SPACE_IDS[5]));
    Fallback::new(vec![
        Arc::new(Unserved::new()),
        Arc::new(own),
        Arc::new(Inner {
            inner: Arc::new(family),
            child: SPACE_IDS[8],
        }),
        Arc::new(lens_lists),
        Arc::new(Narrowed {
            inner: Box::new(ikigai_ui::space()),
            served: &UI_SERVED,
            id: SPACE_IDS[6],
        }),
        Arc::new(Narrowed {
            inner: Box::new(ikigai_ui::lens::examples()),
            served: &EXAMPLE_SERVED,
            id: SPACE_IDS[7],
        }),
    ])
    .named(space_id(SPACE_IDS[2]))
}

/// Every name inside the level, public or not, with its endpoint: what the door lists of the
/// level beyond [`DOOR`], for the test that asks for each from outside.
pub fn inside_entries() -> Vec<SpaceEntry> {
    door().0.entries().unwrap_or_default()
}

/// The `Mount` on [`DOOR`]: it resolves and reports as the mount does, and lists among its
/// entries only the names a caller outside can reach, the ones under [`DOOR`].
struct Door(Mount);

impl Space for Door {
    fn resolve(&self, request: &Request, scope: &Scope) -> Resolution {
        self.0.resolve(request, scope)
    }

    fn entries(&self) -> Option<Vec<SpaceEntry>> {
        Some(
            self.0
                .entries()?
                .into_iter()
                .filter(|entry| entry.pattern.starts_with(DOOR))
                .collect(),
        )
    }

    fn id(&self) -> Option<Iri> {
        self.0.id()
    }

    fn topology(&self) -> Topology {
        self.0.topology()
    }
}
