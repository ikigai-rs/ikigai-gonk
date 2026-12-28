//! A deployment's own pages, served from gonk's origin (ledger
//! [#3199](http://localhost:1062/l/default/item/3199), part of #3189): a **face** is a directory
//! of HTML, scripts and styles the deployment writes, and gonk serves it read-only, jailed to
//! that directory, under the door's default policy.
//!
//! ```toml
//! gonk.face = "ops ~/.local/share/ops-face"
//! gonk.face = "intake /srv/intake-face"
//! gonk.face = "graph ~/.local/share/graph-face library"
//! ```
//!
//! One line per face, `<name> <directory>`, repeatable. No line, no face: nothing is bound, no
//! route is added, no grant is minted. A line naming something that is not a directory stops the
//! server at start, naming the key ([`Face::at`]), as does a name given twice.
//!
//! A third word, `library`, makes a **library face** (ledger
//! [#3778](http://localhost:1062/l/default/item/3778)): one that holds shared code other faces
//! import (`import … from "/face/name/graph/graph.js"`), so two faces share one copy without
//! depending on each other. It is served exactly like any face (the same spaces, jail, media
//! types, read grant and route, and its own HTML pages are still framed), but it is listed in no
//! "Add-ons" row: not in a face's frame ([`listed`]) and not under gonk's own header. Any other
//! third word, or a fourth, stops the server at start.
//!
//! ```text
//! /face/name/{name}/                urn:face:name:{name}:index.html   the face's front page
//! /face/name/{name}/{a}/…/{file}    urn:face:name:{name}:{a}:…:{file} one file, {a}/…/{file} on disk
//! ```
//!
//! The bare `/face/name/{name}` answers `308` to `/face/name/{name}/`, its query kept ([`route`],
//! ledger [#3231](http://localhost:1062/l/default/item/3231)): a face's relative assets resolve
//! against its front page's URL, so only the slash form loads them.
//!
//! The second row is the door's mechanical mapping (path segments joined by `:`), so a face
//! may have subdirectories; [`FaceFile`] turns the `:`s back into `/`s. That is unambiguous
//! because ikigai-fs refuses a `:` in a file name.
//!
//! # ★ Why it is served from gonk's origin, and what it can reach
//!
//! A face's scripts read and write through gonk's existing routes (`/l/…`, `/sparql`, `/k`, …)
//! with the viewer's own passkey session, which a page on another origin cannot do (ledger
//! #880 refuses a read another origin's page loads). Everything they do runs under the
//! VIEWER's capability, exactly as if the viewer had typed the request: a face reaches nothing
//! its viewer could not reach by hand. There is no collaborator Rust in gonk and no plugin API:
//! a face is files.
//!
//! # ★ Jailed, read-only, and refused anything else
//!
//! Each directory is bound at `urn:iki:face:name:{name}:dir:{path}` with ikigai-fs's
//! `FileEndpoint`, a jail at that directory: it refuses `..`, an absolute path, any
//! non-canonical spelling and a symbolic link anywhere in the path, in the jail or out of it.
//! The door's anonymous loopback caller and every live passkey session, from any peer, hold
//! `urn:cap:fs:read:{directory}` and nothing else there ([`Face::grants`], one of the door's
//! public reads, [`crate::doors::HttpDoor::public`], ledger #3202): nobody holds an `fs` write or delete token, so a face is read-only
//! at every name. On top of that, [`FaceFile`] serves only names whose extension is in
//! [`MEDIA_TYPES`] (which fixes the media type) and refuses every hidden name (a segment that
//! starts with `.`, such as `.git` or `.env`), each as `404` with no sub-request.
//!
//! The rows carry no [`Route::csp`]: a face gets the door's default policy
//! (`script-src 'self'`, no inline script or style, no framing), which is what lets its scripts
//! run at all and nothing more.
//!
//! # gonk's frame
//!
//! Every `text/html` file a face serves gets gonk's slim bar and the theme script
//! ([`crate::face_frame`], ledger #3279); a page with no `<body>` tag and every other type are
//! served as written.
//!
//! Like the toolbox ([`crate::toolbox`]), a face is bound in the HTTP door's kernel only, never
//! in the hub: the socket and QUIC doors serve exactly what they served before.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use ikigai_core::{
    ArgRef, ArgSpec, Body, Description, Endpoint, EndpointSpace, Error, Invocation, Iri, ReprType,
    Representation, Request, Space, UriTemplate, Verb,
};
use ikigai_web::{EdgeConfig, ReadRedirect, Route};

use crate::face_frame::Frame;
use crate::page_assets::PageAssets;

/// The config key: one `<name> <directory>` (or `<name> <directory> library`) line per face.
pub const KEY: &str = "gonk.face";

/// Where faces are served: `/face/name/{name}/…`.
pub const PATH: &str = "/face/name";

/// The IRI prefix a face's files answer under: `urn:face:name:{name}:{path}`.
pub const IRI: &str = "urn:face:name:";

/// The file `/face/name/{name}/` answers.
pub const INDEX: &str = "index.html";

/// The media type gonk frames ([`crate::face_frame`]).
const HTML: &str = "text/html";

/// The extensions a face may serve, and the media type each one is served with. Anything else
/// is `404`: a fixed allowlist, so a face never serves a file under a type nobody chose.
pub const MEDIA_TYPES: [(&str, &str); 14] = [
    ("html", "text/html"),
    ("css", "text/css"),
    ("js", "text/javascript"),
    ("mjs", "text/javascript"),
    ("json", "application/json"),
    ("jsonld", "application/ld+json"),
    ("ttl", "text/turtle"),
    ("txt", "text/plain"),
    ("svg", "image/svg+xml"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("webp", "image/webp"),
    ("ico", "image/x-icon"),
    ("woff2", "font/woff2"),
];

/// The media type a face serves `path` with, or `None` when its extension is not in
/// [`MEDIA_TYPES`].
///
/// ```
/// use ikigai_gonk::face::media_type;
/// assert_eq!(media_type("index.html"), Some("text/html"));
/// assert_eq!(media_type("js/app.js"), Some("text/javascript"));
/// assert_eq!(media_type("secret.key"), None);
/// assert_eq!(media_type("Makefile"), None);
/// ```
pub fn media_type(path: &str) -> Option<&'static str> {
    let leaf = path.rsplit('/').next()?;
    let (_, extension) = leaf.rsplit_once('.')?;
    MEDIA_TYPES
        .iter()
        .find(|(known, _)| *known == extension)
        .map(|(_, media)| *media)
}

/// The third word that makes a face a library: served, but listed in no Add-ons row.
pub const LIBRARY: &str = "library";

/// A configured face: its name and its directory, checked to exist, and whether it is a library
/// (served like any face, listed nowhere).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Face {
    name: String,
    dir: PathBuf,
    library: bool,
}

impl Face {
    /// The face `name` over the directory `dir` (already `~/`-expanded).
    ///
    /// # Errors
    ///
    /// When `name` is not a name (lowercase ASCII letters, digits and `-`, starting with a letter
    /// or digit), when `dir` is not a directory, or when it is not UTF-8 (a capability scope is
    /// a string, and a lossy one would name another path).
    pub fn at(name: &str, dir: PathBuf) -> Result<Face, String> {
        let well_formed = name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !well_formed {
            return Err(format!(
                "{KEY}: `{name}` is not a face name: lowercase letters, digits and `-`, \
                 starting with a letter or digit"
            ));
        }
        if !dir.is_dir() {
            return Err(format!(
                "{KEY}: face `{name}`: {} is not a directory. Create it, or remove the line",
                dir.display()
            ));
        }
        if dir.to_str().is_none() {
            return Err(format!(
                "{KEY}: face `{name}`: {} is not UTF-8, so no capability can name it",
                dir.display()
            ));
        }
        Ok(Face {
            name: name.to_string(),
            dir,
            library: false,
        })
    }

    /// This face as a library face: served exactly as before, listed in no Add-ons row.
    ///
    /// ```
    /// let face = ikigai_gonk::face::Face::at("graph", std::env::temp_dir()).unwrap();
    /// assert!(!face.is_library());
    /// assert!(face.as_library().is_library());
    /// ```
    pub fn as_library(mut self) -> Face {
        self.library = true;
        self
    }

    /// Whether the face is a library (`gonk.face = "<name> <directory> library"`): one that
    /// holds code other faces import and is listed in no Add-ons row.
    pub fn is_library(&self) -> bool {
        self.library
    }

    /// The face's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The face's directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The slash URL to link to for the face's front page: `/face/name/{name}/`.
    pub fn href(&self) -> String {
        format!("{PATH}/{}/", self.name)
    }

    /// The IRI the face's directory is bound at: `urn:iki:face:name:{name}:dir:`.
    fn dir_base(&self) -> String {
        format!("urn:iki:face:name:{}:dir:", self.name)
    }

    /// The spaces the HTTP door binds for this face: [`FaceFile`] at
    /// `urn:face:name:{name}:{path}`, framed with `roster` ([`listed`]), and
    /// the directory at `urn:iki:face:name:{name}:dir:{path}`.
    fn spaces(&self, roster: &[String], page_assets: &PageAssets) -> Vec<Arc<dyn Space>> {
        let files = EndpointSpace::new().bind(
            UriTemplate::parse(format!("{IRI}{}:{{path}}", self.name))
                .expect("a checked face name makes a template"),
            FaceFile {
                base: self.dir_base(),
                frame: Frame::new(&self.name, roster).with_page_assets(page_assets),
            },
        );
        let dir = EndpointSpace::new().bind(
            UriTemplate::parse(format!("{}{{path}}", self.dir_base()))
                .expect("a checked face name makes a template"),
            ikigai_fs::FileEndpoint::new(self.dir.clone()),
        );
        vec![Arc::new(files), Arc::new(dir)]
    }

    /// The read the HTTP door's anonymous caller needs: `urn:cap:fs:read:{directory}`, and no
    /// write or delete anywhere.
    ///
    /// ```
    /// use std::path::PathBuf;
    /// let dir = std::env::temp_dir();
    /// let face = ikigai_gonk::face::Face::at("ops", dir.clone()).unwrap();
    /// assert_eq!(face.grants(), [format!("urn:cap:fs:read:{}", dir.to_str().unwrap())]);
    /// ```
    pub fn grants(&self) -> Vec<String> {
        vec![format!(
            "urn:cap:fs:read:{}",
            self.dir.to_str().expect("Face::at checked UTF-8")
        )]
    }
}

/// Every `gonk.face` line, parsed: `<name> <directory>`, or `<name> <directory> library` for a
/// library face, the directory `~/`-expanded against `home`.
///
/// # Errors
///
/// A line that is neither of those shapes (a third word other than exactly `library`, or more
/// than three words), a name or directory [`Face::at`] refuses, or a name given twice.
pub fn parse_all(lines: &[String], home: &Path) -> Result<Vec<Face>, String> {
    let mut faces: Vec<Face> = Vec::new();
    for line in lines {
        let words: Vec<&str> = line.split_whitespace().collect();
        let (name, dir, library) = match words.as_slice() {
            [name, dir] => (name, dir, false),
            [name, dir, LIBRARY] => (name, dir, true),
            _ => {
                return Err(format!(
                    "{KEY} = \"{line}\" is not `<name> <directory>` or \
                     `<name> <directory> {LIBRARY}` (for example `{KEY} = \"ops ~/ops-face\"`, \
                     or `{KEY} = \"graph ~/graph-face {LIBRARY}\"` for a face that only holds \
                     code other faces import)"
                ));
            }
        };
        let face = Face::at(name, crate::config::expand_home(dir, home))?;
        let face = if library { face.as_library() } else { face };
        if faces.iter().any(|seen| seen.name == face.name) {
            return Err(format!(
                "{KEY}: face `{name}` is given twice: one line per face"
            ));
        }
        faces.push(face);
    }
    Ok(faces)
}

/// The names of the faces an Add-ons row lists: every face that is not a library, in config
/// order. Both a face's frame ([`spaces_with`]) and gonk's own pages (`main`) list exactly these.
pub fn listed(faces: &[Face]) -> Vec<String> {
    faces
        .iter()
        .filter(|face| !face.library)
        .map(|face| face.name.clone())
        .collect()
}

/// Every face's spaces, for the HTTP door, each framed with the [`listed`] roster.
pub fn spaces(faces: &[Face]) -> Vec<Arc<dyn Space>> {
    spaces_with(faces, &PageAssets::default())
}

/// [`spaces`], with the deployment's own stylesheets and scripts in every frame (ledger #3379).
pub fn spaces_with(faces: &[Face], page_assets: &PageAssets) -> Vec<Arc<dyn Space>> {
    let roster = listed(faces);
    faces
        .iter()
        .flat_map(|face| face.spaces(&roster, page_assets))
        .collect()
}

/// `urn:face:name:{name}:{path}`: Source the file at `{path}` (its `:`s read as `/`) from the
/// face's directory under the CALLER's capability, and serve it with the type
/// [`MEDIA_TYPES`] fixes. A hidden name or an extension outside the allowlist is `NotFound`
/// with no sub-request; every other failure (the jail's refusals, a read the caller is not
/// granted) passes through as it came.
pub struct FaceFile {
    base: String,
    frame: Frame,
}

impl FaceFile {
    /// The media type and the request for the file, or `NotFound`.
    fn plan(&self, inv: &Invocation<'_>) -> Result<(&'static str, Request), Error> {
        let asked = inv.request.target.as_str();
        let path = inv
            .bindings
            .get("path")
            .unwrap_or_default()
            .replace(':', "/");
        if path.split('/').any(|segment| segment.starts_with('.')) {
            return Err(Error::NotFound(format!(
                "{asked}: a face serves no hidden name"
            )));
        }
        let Some(media) = media_type(&path) else {
            return Err(Error::NotFound(format!(
                "{asked}: a face serves only {}",
                MEDIA_TYPES
                    .iter()
                    .map(|(extension, _)| format!(".{extension}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
        };
        let base = &self.base;
        let source = Iri::parse(format!("{base}{path}"))
            .map_err(|e| Error::Endpoint(format!("{asked}: no IRI for the file: {e}")))?;
        let request = Request::new(Verb::Source, source)
            .with_arg("as", ArgRef::Inline(b"application/octet-stream".to_vec()));
        Ok((media, request))
    }
}

/// The directory's `NotFound` as the face file's: it names the IRI asked, never the host path.
fn as_asked(inv: &Invocation<'_>, error: Error) -> Error {
    match error {
        Error::NotFound(why) => Error::NotFound(format!("{}: {why}", inv.request.target.as_str())),
        other => other,
    }
}

#[async_trait]
impl Endpoint for FaceFile {
    async fn invoke(&self, inv: &Invocation<'_>) -> ikigai_core::Result<Representation> {
        let (media, request) = self.plan(inv)?;
        let rep = inv.issue(request).await.map_err(|e| as_asked(inv, e))?;
        let bytes = match media {
            HTML => self
                .frame
                .apply_in(&rep.bytes, crate::page_assets::safe_of(inv))
                .unwrap_or(rep.bytes),
            _ => rep.bytes,
        };
        Ok(Representation::new(ReprType::new(media), bytes))
    }

    async fn invoke_body(&self, inv: &Invocation<'_>) -> ikigai_core::Result<Representation<Body>> {
        let (media, request) = self.plan(inv)?;
        let rep = inv
            .issue_body(request)
            .await
            .map_err(|e| as_asked(inv, e))?;
        // ★ A page past what one read may hold is served as written, never refused: only the
        // frame needs it in memory, and the frame is never worth breaking a face for.
        let body = match (media, rep.bytes.len_hint()) {
            (HTML, Some(len)) if len <= ikigai_fs::MAX_FILE_SOURCE_BYTES => {
                let page = rep
                    .bytes
                    .collect(ikigai_fs::MAX_FILE_SOURCE_BYTES as usize)
                    .await
                    .map_err(|e| as_asked(inv, e))?;
                Body::Bytes(
                    match self.frame.apply_in(&page, crate::page_assets::safe_of(inv)) {
                        Some(framed) => framed.into(),
                        None => page,
                    },
                )
            }
            _ => rep.bytes,
        };
        Ok(Representation::from_body(ReprType::new(media), body))
    }

    fn name(&self) -> &str {
        "gonk-face-file"
    }

    fn describe(&self) -> Description {
        let mut description = Description::new(self.name())
            .title("A face file")
            .summary(
                "One file of a deployment's own pages (a `gonk.face` directory), read-only and \
                 jailed to that directory, read under the caller's capability and served with \
                 the media type its extension fixes.",
            )
            .verb(Verb::Source)
            .verb(Verb::Meta)
            .input(crate::web::safe_arg())
            .input(
                ArgSpec::new("path")
                    .summary("the file's path in the face's directory, `:` for `/`")
                    .class("http://www.w3.org/2001/XMLSchema#string")
                    .binding(),
            );
        for (_, media) in MEDIA_TYPES {
            description = description.output(media);
        }
        description
    }
}

/// The `/face/name/{name}` row: a face's front page, [`INDEX`]. Its files take the door's
/// mechanical mapping. No row carries a CSP of its own, so every face is under the door's
/// default policy.
///
/// ```
/// let rows = ikigai_gonk::face::routes();
/// assert_eq!(rows.len(), 1);
/// assert_eq!(rows[0].pattern, "/face/name/{name}");
/// assert_eq!(rows[0].iri_template, "urn:face:name:{name}:index.html");
/// assert!(rows[0].csp.is_none());
/// ```
pub fn routes() -> Vec<Route> {
    vec![Route {
        pattern: format!("{PATH}/{{name}}"),
        iri_template: format!("{IRI}{{name}}:{INDEX}"),
        redirect: None,
        cap: None,
        cors: None,
        csp: None,
    }]
}

/// `config` with the [`routes`] appended, for a door that serves at least one face, and the
/// bare front page redirected to the slash form (ledger #3231).
///
/// The redirect is ikigai-web's trailing-slash read rule over `/face/name/`: a `GET` or `HEAD`
/// of a path exactly one segment below it answers `308` with `/` appended and the raw query
/// kept, before any endpoint runs. A file below a face (`/face/name/{name}/js/app.js`) is two
/// or more segments below, so it is never redirected, and the slash form serves as before.
///
/// ```
/// let config = ikigai_gonk::face::route(ikigai_web::EdgeConfig::default());
/// assert_eq!(config.read_redirects.len(), 1);
/// ```
pub fn route(mut config: EdgeConfig) -> EdgeConfig {
    config.routes.routes.extend(routes());
    config.read_redirects.push(
        ReadRedirect::trailing_slash(&format!("{PATH}/"))
            .expect("the face prefix is an absolute path ending in /"),
    );
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ★ Ledger #3778: two words are a listed face, a third word of exactly `library` a library
    /// face; any other third word, or a fourth, is refused, naming the line and both forms.
    #[test]
    fn a_line_is_two_words_or_a_library() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir(home.path().join("x")).unwrap();
        let parse = |lines: &[&str]| {
            let lines: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
            parse_all(&lines, home.path())
        };

        let faces = parse(&["ops ~/x", "graph ~/x library"]).unwrap();
        assert_eq!(faces.len(), 2);
        assert_eq!(faces[0].name(), "ops");
        assert!(!faces[0].is_library());
        assert_eq!(faces[1].name(), "graph");
        assert!(faces[1].is_library());
        assert_eq!(faces[1].dir(), home.path().join("x"));
        assert_eq!(listed(&faces), ["ops"]);

        for line in [
            "graph ~/x hidden",
            "graph ~/x library extra",
            "graph ~/x Library",
        ] {
            let refused = parse(&[line]).unwrap_err();
            assert!(refused.contains(&format!("\"{line}\"")), "{refused}");
            assert!(refused.contains("`<name> <directory>`"), "{refused}");
            assert!(
                refused.contains("`<name> <directory> library`"),
                "{refused}"
            );
        }

        // The name and duplicate checks hold for a library line too.
        assert!(parse(&["Graph ~/x library"])
            .unwrap_err()
            .contains("not a face name"));
        assert!(parse(&["graph ~/x", "graph ~/x library"])
            .unwrap_err()
            .contains("given twice"));
    }

    /// Only libraries: nothing is listed.
    #[test]
    fn only_libraries_list_nothing() {
        let dir = std::env::temp_dir();
        let faces = [Face::at("graph", dir.clone()).unwrap().as_library()];
        assert!(listed(&faces).is_empty());
    }
}
