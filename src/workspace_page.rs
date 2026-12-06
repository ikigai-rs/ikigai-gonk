//! A workspace as a page, in gonk's door (ledger #4577; ikigai-ui `docs/design/workspace.md`
//! section 7, proposal 16): gonk's pages composed over ikigai-ui's [`ikigai_ui::Pages`] with
//! workspaces on, beside gonk's own XSLT pages, which this changes in no way.
//!
//! | Route | Name | What it is |
//! |---|---|---|
//! | `GET /workspace/{+iri}` | `urn:iki:gonk:ui:page:workspace:{+iri}` | the workspace at `iri`, in ikigai-ui's shell: its atom read from [`crate::workspace_store`] under the CALLER's capability, its panes drawn as lenses. A navigation that carries only the session cookie gets the shell with a note where the workspace goes |
//! | `GET /workspace-region/resource/{+iri}` | `urn:iki:gonk:ui:region:workspace:resource:{+iri}` | the workspace's screen alone, which `web/workspace.js` asks for with the session's proof of possession and puts where the note was |
//! | `POST /workspace-sink/resource/{+resource}` | `urn:iki:gonk:ui:sink:workspace:resource:{+resource}` | the screen's forms (layout `:edit`, `:revert`, `:copy`), forwarded to the store's Sink under the caller's capability |
//! | `GET /lens/name/{lens}/resource/{+iri}` | `urn:iki:gonk:ui:shell:page:lens:{lens}:resource:{+iri}` | one lensed view as a page in the shell (ikigai-ui `Pages::lenses`), where a pane's "Open alone" goes |
//! | `/ui/{tokens.css,shell.js,htmx,scene-renderer.js,base.css}` | `urn:iki:ui:…` | the shell's artifacts, which its template links by these paths |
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
//! ★ **Where gonk's own lenses go.** The panes are lenses. This ships ikigai-ui's own example
//! lenses ([`EXAMPLE_LENSES`]); gonk's item and Dashboard lenses are separate items (proposals 14
//! and 15). Their place is the layer marked in [`spaces`]: a lens bound there by the name
//! `urn:iki:ui:lens:name:{lens}` is drawn in a pane with no change elsewhere.
//!
//! ★ **Only the names the page needs are served** ([`UI_SERVED`], [`EXAMPLE_SERVED`]), narrowed
//! the way `doors::UiShared` narrows the rest of ikigai-ui's space, and listed in the door's
//! entries and topology. This door maps a path to any name it can resolve, so a name served here
//! is a name an anonymous caller can ask for; `tests/workspace_page_4577.rs` pins which.
//!
//! The family is `gonk-workspace` over `urn:iki:gonk:ui:shell:`, a base of its own: it shares no
//! name with gonk's `urn:iki:gonk:page:…`, so those pages are untouched.

use std::sync::Arc;

use ikigai_core::{
    ArgSpec, AsyncFnEndpoint, Capability, Description, EndpointSpace, Error, Exact, FnEndpoint,
    Invocation, InvokeFuture, Iri, Kernel, ReprType, Representation, Request, Resolution, Scope,
    Space, SpaceEntry, SpaceKind, Topology, UriTemplate, Verb,
};

/// The family's name, as the shell's template names it.
pub const FAMILY: &str = "gonk-workspace";
/// The base of gonk's own names for the page.
pub const BASE: &str = "urn:iki:gonk:ui:";
/// The base of the family: ikigai-ui's `Pages` names, which the page's endpoint forwards to.
pub const SHELL: &str = "urn:iki:gonk:ui:shell:";
/// The page's path.
pub const PAGE_PATH: &str = "/workspace/{+iri}";
/// What the page's route expands to.
pub const PAGE_TEMPLATE: &str = "urn:iki:gonk:ui:page:workspace:{+iri}";
/// The workspace's screen alone, for the signed fetch of a cookie-only navigation.
pub const REGION_PATH: &str = "/workspace-region/resource/{+iri}";
/// What the region's route expands to.
pub const REGION_TEMPLATE: &str = "urn:iki:gonk:ui:region:workspace:resource:{+iri}";
/// The screen forms' submit path (the `html` target's `submit` rule is set to it).
pub const SINK_PATH: &str = "/workspace-sink/resource/{+resource}";
/// What the Sink route expands to.
pub const SINK_TEMPLATE: &str = "urn:iki:gonk:ui:sink:workspace:resource:{+resource}";
const SINK_PREFIX: &str = "urn:iki:gonk:ui:sink:workspace:resource:";
const REGION_PREFIX: &str = "urn:iki:gonk:ui:region:workspace:resource:";
const PAGE_PREFIX: &str = "urn:iki:gonk:ui:page:workspace:";
/// A lensed view as a page: `Pages::lenses`' name under [`SHELL`].
pub const LENS_PATH: &str = "/lens/name/{lens}/resource/{+iri}";
/// A resource's own view, where the screen's links to a resource go (`ikigai_ui::view::href`).
pub const VIEW_PATH: &str = "/ui/view/resource/{+iri}";
/// What [`VIEW_PATH`] expands to.
pub const VIEW_TEMPLATE: &str = "urn:iki:ui:view:resource:{+iri}";
/// What [`LENS_PATH`] expands to.
pub const LENS_TEMPLATE: &str = "urn:iki:gonk:ui:shell:page:lens:{lens}:resource:{+iri}";

/// The shell's artifacts and their paths: the template links these four by `/ui/…`, and the
/// base stylesheet is linked by [`spaces`].
pub const ARTIFACTS: [(&str, &str); 5] = [
    ("/ui/tokens.css", ikigai_ui::TOKENS_CSS),
    ("/ui/shell.js", "urn:iki:ui:shell.js"),
    ("/ui/htmx", "urn:iki:ui:htmx"),
    ("/ui/scene-renderer.js", "urn:iki:ui:scene-renderer.js"),
    ("/ui/base.css", "urn:iki:ui:base.css"),
];

/// The endpoints of `ikigai_ui::space()` this door serves for a workspace page, beyond
/// [`crate::doors::UI_SERVED`]: the screen of a workspace and of a lens, and what draws them.
/// `tests/workspace_page_4577.rs` pins that an anonymous caller is served none of these by
/// name, and that `urn:kernel:topology` lists exactly these.
pub const UI_SERVED: [&str; 23] = [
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

/// The lenses of `ikigai_ui::lens::examples()` this door serves, each with its query.
pub const EXAMPLE_SERVED: [&str; 7] = [
    "ui-lens-contact-graph",
    "ui-lens-contact-graph-query",
    "ui-lens-contact-list",
    "ui-lens-contact-list-query",
    "ui-lens-contact-table",
    "ui-lens-contact-table-query",
    "ui-lens-instance-contact",
];

/// What `urn:iki:ui:…` names `tests/conformance.rs` lists for the layers of this page.
pub const SPACE_IDS: [&str; 2] = [
    "urn:iki:gonk:space:ui-workspace",
    "urn:iki:gonk:space:ui-lenses",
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

fn fixed(id: &'static str, media: &'static str, body: String) -> FnEndpoint {
    FnEndpoint::new(id, move |_: &Invocation<'_>| {
        Ok(Representation::new(
            ReprType::new(media),
            body.clone().into_bytes(),
        ))
    })
    .with_description(
        Description::new(id)
            .title(id)
            .summary(id)
            .verb(Verb::Source)
            .output(media),
    )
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

/// The workspace's name, checked: the door decoded it once, so a `%` left is a second encoding
/// (or a literal one), and neither names a workspace.
fn workspace_iri<'a>(inv: &'a Invocation<'_>, binding: &str) -> Result<&'a str, Error> {
    let iri = inv.bindings.get(binding).unwrap_or_default();
    if iri.contains('%') {
        return Err(Error::InvalidArgument {
            name: binding.into(),
            detail: format!("`{iri}`: a workspace's IRI carries no %"),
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

/// `GET /workspace/{+iri}`: the shell over the workspace, read as the caller. A navigation
/// carries the session cookie and no proof of possession, which the store's read needs, so it
/// gets the shell with a note where the workspace goes, and `web/workspace.js` fetches
/// [`REGION_PATH`] signed.
fn page() -> AsyncFnEndpoint {
    AsyncFnEndpoint::new(
        "gonk-workspace-page",
        |inv: &Invocation<'_>| -> InvokeFuture<'_> {
            Box::pin(async move {
                let iri = workspace_iri(inv, "iri")?;
                let name = if waits_for_proof(inv.capability, iri) {
                    format!("{SHELL}page:waiting")
                } else {
                    format!("{SHELL}page:workspace:{iri}")
                };
                let mut request = Request::new(
                    Verb::Source,
                    Iri::parse(name.as_str())
                        .map_err(|e| Error::Endpoint(format!("`{name}`: {e}")))?,
                );
                request.args = inv.request.args.clone();
                inv.issue(request).await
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
                let iri = workspace_iri(inv, "iri")?;
                let screen = format!(
                    "urn:iki:ui:html:screen:{}",
                    ikigai_ui::workspace::page_screen(inv, iri)?
                );
                inv.issue(Request::new(
                    Verb::Source,
                    Iri::parse(screen.as_str())
                        .map_err(|e| Error::Endpoint(format!("`{screen}`: {e}")))?,
                ))
                .await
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
/// `content-type`, and the store's edit, revert and copy Sinks read named fields, as the
/// screen's forms post them (`application/x-www-form-urlencoded`) or as JSON strings. Any other
/// body stays `content`, which is what a save of a whole atom reads.
fn form_args(
    inv: &Invocation<'_>,
) -> Result<std::collections::BTreeMap<String, ikigai_core::ArgRef>, Error> {
    use ikigai_core::ArgRef;
    let mut args = inv.request.args.clone();
    // What the door says of the request, which no Sink of the store reads.
    for door in ["as", "client", "principal", "received"] {
        args.remove(door);
    }
    let media = match args.get("content-type") {
        Some(ArgRef::Inline(b)) => String::from_utf8_lossy(b).to_ascii_lowercase(),
        _ => return Ok(args),
    };
    let Some(ArgRef::Inline(body)) = args.get("content").cloned() else {
        return Ok(args);
    };
    let bad = |detail: &str| Error::InvalidArgument {
        name: "content".into(),
        detail: detail.into(),
    };
    let fields: Vec<(String, String)> = if media.starts_with("application/x-www-form-urlencoded") {
        let text = std::str::from_utf8(&body).map_err(|_| bad("the form is not UTF-8"))?;
        text.split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                let one = |t: &str| {
                    ikigai_fn::html::percent_decode(t, true).map_err(|_| bad("a bad %-escape"))
                };
                Ok((one(k)?, one(v)?))
            })
            .collect::<Result<_, Error>>()?
    } else if media.starts_with("application/json") {
        match serde_json::from_slice::<serde_json::Value>(&body) {
            Ok(serde_json::Value::Object(map))
                if map.values().all(|v| v.is_string() || v.is_number()) =>
            {
                map.into_iter()
                    .map(|(k, v)| {
                        (
                            k,
                            v.as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| v.to_string()),
                        )
                    })
                    .collect()
            }
            _ => return Ok(args),
        }
    } else {
        return Ok(args);
    };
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
                let mut request = Request::new(
                    Verb::Sink,
                    Iri::parse(resource)
                        .map_err(|e| Error::Endpoint(format!("`{resource}`: {e}")))?,
                );
                request.args = form_args(inv)?;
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

/// What the shell holds where the workspace goes, for a navigation with no proof.
const WAITING: &str = "<h1 id=\"workspace-waiting\">Workspace</h1>\
<p class=\"note\" data-workspace-pending=\"\">This workspace needs this browser's sign-in to open: \
it is read only for a request this browser signs, never for a session cookie alone. This page's \
script signs that request, so with scripts off the workspace cannot load here.</p>";

/// The layers the HTTP door adds for the workspace page, in order: gonk's own names (header,
/// page, region, Sink, the `html` descriptor); ikigai-ui's `Pages` family; the served names of
/// ikigai-ui's space and its example lenses.
pub fn spaces() -> Vec<Arc<dyn Space>> {
    let own = EndpointSpace::new()
        .bind(
            Exact::new(format!("{SHELL}header")),
            fixed("gonk-workspace-header", "text/html", HEADER.to_string()),
        )
        .bind(
            Exact::new(format!("{SHELL}title:waiting")),
            fixed(
                "gonk-workspace-waiting-title",
                "text/plain",
                "Workspace".into(),
            ),
        )
        .bind(
            Exact::new(format!("{SHELL}fragment:waiting")),
            fixed("gonk-workspace-waiting", "text/html", WAITING.to_string()),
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
        );
    let family = ikigai_ui::Pages::new(FAMILY, SHELL)
        .workspaces(true)
        .lenses(true)
        .stylesheet("/ui/base.css")
        .script("/static/workspace.js")
        .session("/auth/session")
        .build()
        .expect("a valid family");
    vec![
        Arc::new(own),
        Arc::new(family),
        // ★ Where gonk's lenses go (the item lens, proposal 14; the Dashboard lens, proposal 15):
        // a layer here, before ikigai-ui's examples, binding `urn:iki:ui:lens:name:{lens}`.
        Arc::new(Narrowed {
            inner: Box::new(ikigai_ui::space()),
            served: &UI_SERVED,
            id: SPACE_IDS[0],
        }),
        Arc::new(Narrowed {
            inner: Box::new(ikigai_ui::lens::examples()),
            served: &EXAMPLE_SERVED,
            id: SPACE_IDS[1],
        }),
    ]
}
