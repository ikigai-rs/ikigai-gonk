//! A workspace as a page, in gonk's door (ledger #4577; ikigai-ui `docs/design/workspace.md`
//! section 7, proposal 16): gonk's pages composed over ikigai-ui's [`ikigai_ui::Pages`] with
//! workspaces on, beside gonk's own XSLT pages, which this changes in no way.
//!
//! | Route | Name | What it is |
//! |---|---|---|
//! | `GET /workspace/{+iri}` | `urn:iki:gonk:ui:page:workspace:{+iri}` | the workspace at `iri`, in ikigai-ui's shell: its atom read from [`crate::workspace_store`] under the CALLER's capability, its panes drawn as lenses |
//! | `POST /workspace-sink/{+resource}` | `urn:iki:gonk:ui:sink:workspace:{+resource}` | the screen's forms (layout `:edit`, `:revert`, `:copy`), forwarded to the store's Sink under the caller's capability |
//! | `/ui/{tokens.css,shell.js,htmx,scene-renderer.js,base.css}` | `urn:iki:ui:…` | the shell's artifacts, which its template links by these paths |
//!
//! ★ **Reads and writes are the caller's.** The page asks the store for the atom as the person
//! asking, so a person who does not hold `urn:cap:ui:workspace:read:person:{their IRI}` for the
//! workspace's owner gets the store's `Denied`, in words, and not the page
//! (`tests/workspace_page_4577.rs`). The forms post to the store's Sink with `if-version`.
//!
//! ★ **Where gonk's own lenses go.** The panes are lenses. [`crate::lenses`] binds gonk's item
//! and Dashboard lenses in the page space; the screen reads them there. A workspace whose
//! panes name `lens:gonk-item:…` or any lens ikigai-ui's own space holds ([`UI_PREFIXES`]
//! lists what this door serves of it) draws them with no change here.
//!
//! The family is `gonk-workspace` over `urn:iki:gonk:ui:`, a base of its own: it shares no name
//! with gonk's `urn:iki:gonk:page:…`, so those pages are untouched.

use std::sync::Arc;

use ikigai_core::{
    ArgSpec, AsyncFnEndpoint, Capability, Description, EndpointSpace, Error, Exact, FnEndpoint,
    Invocation, InvokeFuture, Iri, Kernel, ReprType, Representation, Request, Resolution, Scope,
    Space, SpaceEntry, UriTemplate, Verb,
};

/// The family's name, as the shell's template names it.
pub const FAMILY: &str = "gonk-workspace";
/// The base of the family's names.
pub const BASE: &str = "urn:iki:gonk:ui:";
/// The page's path.
pub const PAGE_PATH: &str = "/workspace/{+iri}";
/// What the page's route expands to.
pub const PAGE_TEMPLATE: &str = "urn:iki:gonk:ui:page:workspace:{+iri}";
/// The screen forms' submit path (the `html` target's `submit` rule is set to it).
pub const SINK_PATH: &str = "/workspace-sink/{+resource}";
/// What the Sink route expands to.
pub const SINK_TEMPLATE: &str = "urn:iki:gonk:ui:sink:workspace:{+resource}";
const SINK_PREFIX: &str = "urn:iki:gonk:ui:sink:workspace:";
const SUBMIT: &str = "/workspace-sink/{+resource}";

/// The shell's artifacts and their paths: the template links these four by `/ui/…`, and the
/// base stylesheet is linked by [`spaces`].
pub const ARTIFACTS: [(&str, &str); 5] = [
    ("/ui/tokens.css", ikigai_ui::TOKENS_CSS),
    ("/ui/shell.js", "urn:iki:ui:shell.js"),
    ("/ui/htmx", "urn:iki:ui:htmx"),
    ("/ui/scene-renderer.js", "urn:iki:ui:scene-renderer.js"),
    ("/ui/base.css", "urn:iki:ui:base.css"),
];

/// The names this door serves of `ikigai_ui::space()` for a workspace page, beyond
/// [`crate::doors::UI_SERVED`]: by prefix of the target. Nothing else of it is opened to the
/// door (`doors::UiShared`'s reason).
pub const UI_PREFIXES: [&str; 20] = [
    "urn:iki:ui:html:screen:workspace:",
    "urn:iki:ui:html:screen:lens:",
    "urn:iki:ui:screen:",
    "urn:iki:ui:workspace:title:",
    "urn:iki:ui:shape:workspace",
    "urn:iki:ui:lens:",
    "urn:iki:ui:view:lens:",
    "urn:iki:ui:renderer:",
    "urn:iki:ui:html:",
    "urn:iki:ui:target:",
    "urn:iki:ui:support",
    "urn:iki:ui:scene-renderer.js",
    "urn:iki:ui:base.css",
    "urn:iki:ui:face:",
    "urn:iki:ui:setting:",
    "urn:iki:ui:structure:",
    "urn:iki:ui:example:",
    "urn:iki:ui:template:",
    "urn:iki:ui:element:",
    "urn:iki:ui:kind",
];

/// `ikigai_ui::space()` narrowed to [`UI_PREFIXES`] (and what [`crate::doors::UiShared`] serves).
struct UiWorkspace(EndpointSpace);

impl Space for UiWorkspace {
    fn resolve(&self, request: &Request, scope: &Scope) -> Resolution {
        let target = request.target.as_str();
        if UI_PREFIXES.iter().any(|p| target.starts_with(p)) {
            self.0.resolve(request, scope)
        } else {
            Resolution::Miss
        }
    }

    fn entries(&self) -> Option<Vec<SpaceEntry>> {
        Some(Vec::new())
    }

    fn id(&self) -> Option<Iri> {
        self.0.id()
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

/// The `html` target's descriptor with its `submit` rule set to [`SUBMIT`]: the compiled-in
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
                json["submit"] = SUBMIT.into();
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

/// The Sink route's endpoint: the screen's form posted to the store's Sink under the caller's
/// capability (what the kernel carries for this request), every argument forwarded.
fn sink() -> AsyncFnEndpoint {
    AsyncFnEndpoint::new(
        "gonk-workspace-sink",
        |inv: &Invocation<'_>| -> InvokeFuture<'_> {
            Box::pin(async move {
                let raw = inv.bindings.get("resource").unwrap_or_default();
                let resource = percent_decode(raw);
                if !resource.starts_with(ikigai_ui::workspace::PREFIX) {
                    return Err(Error::NotFound(format!("`{resource}` is not a workspace")));
                }
                let mut request = Request::new(
                    Verb::Sink,
                    Iri::parse(resource.as_str())
                        .map_err(|e| Error::Endpoint(format!("`{resource}`: {e}")))?,
                );
                request.args = inv.request.args.clone();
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

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The layers the HTTP door adds for the workspace page, in order: gonk's header, the Sink and
/// the `html` descriptor; ikigai-ui's `Pages` family; the narrowed ikigai-ui space.
pub fn spaces() -> Vec<Arc<dyn Space>> {
    let own = EndpointSpace::new()
        .bind(
            Exact::new(format!("{BASE}header")),
            fixed("gonk-workspace-header", "text/html", HEADER.to_string()),
        )
        .bind(
            Exact::new(format!("{}target/html.json", ikigai_ui::DIR)),
            descriptor(),
        )
        .bind(
            UriTemplate::parse(format!("{SINK_PREFIX}{{resource}}")).expect("a template"),
            sink(),
        );
    let family = ikigai_ui::Pages::new(FAMILY, BASE)
        .workspaces(true)
        .stylesheet("/ui/base.css")
        .session("/auth/session")
        .build()
        .expect("a valid family");
    vec![
        Arc::new(own),
        Arc::new(family),
        Arc::new(UiWorkspace(ikigai_ui::space())),
        // ikigai-ui's own example lenses, AFTER gonk's (`crate::lenses`, in the page space), so a
        // lens of gonk's by the same name wins: the place where gonk's lenses go on this page.
        Arc::new(UiWorkspace(ikigai_ui::lens::examples())),
        // Placed last, as ikigai-ui asks: a screen compiled from its outline, which the
        // workspace's panes name (`urn:iki:ui:screen:name:lens:{lens}:resource:{iri}`).
        Arc::new(UiWorkspace(ikigai_ui::screen::screens())),
    ]
}
