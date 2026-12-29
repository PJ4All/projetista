// SPDX-License-Identifier: GPL-3.0-or-later
//! Graphical interface. The page in `ui/` talks to a [`Session`] through
//! `call(route, json)`. Two front ends carry it:
//! - the desktop app (`app/`), through native commands;
//! - [`start`], a small web server on 127.0.0.1 for the browser.

use crate::cad::Drawing;
use crate::company::Company;
use crate::kmz;
use anyhow::Result;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

pub use crate::server::start;

const PAGE: &str = include_str!("ui/index.html");
const APP_JS: &str = include_str!("ui/app.js");
const OFFICE_JS: &str = include_str!("ui/office.js");
const BUDGET_JS: &str = include_str!("ui/budget.js");
const ROUTES_JS: &str = include_str!("ui/routes.js");
const POLES_JS: &str = include_str!("ui/poles.js");
const HOMES_JS: &str = include_str!("ui/homes.js");
const POLECHECK_JS: &str = include_str!("ui/polecheck.js");
const POLEDRAW_JS: &str = include_str!("ui/poledraw.js");
const I18N_JS: &str = include_str!("ui/i18n.js");
const ICONS_JS: &str = include_str!("ui/icons.js");
const LEAFLET_JS: &str = include_str!("ui/vendor/leaflet/leaflet.js");
const LEAFLET_CSS: &str = include_str!("ui/vendor/leaflet/leaflet.css");
const LEAFLET_IMAGES: &[(&str, &[u8])] = &[
    (
        "layers.png",
        include_bytes!("ui/vendor/leaflet/images/layers.png"),
    ),
    (
        "layers-2x.png",
        include_bytes!("ui/vendor/leaflet/images/layers-2x.png"),
    ),
    (
        "marker-icon.png",
        include_bytes!("ui/vendor/leaflet/images/marker-icon.png"),
    ),
    (
        "marker-icon-2x.png",
        include_bytes!("ui/vendor/leaflet/images/marker-icon-2x.png"),
    ),
    (
        "marker-shadow.png",
        include_bytes!("ui/vendor/leaflet/images/marker-shadow.png"),
    ),
];

const FONTS: &[(&str, &[u8])] = &[
    ("inter.woff2", include_bytes!("ui/fonts/inter.woff2")),
    (
        "jetbrains-mono.woff2",
        include_bytes!("ui/fonts/jetbrains-mono.woff2"),
    ),
];

/// Removes the "CODE: " prefix used to tag errors for the interface.
pub fn strip_code(msg: &str) -> String {
    error_code(msg)
        .map(|c| msg.replacen(&format!("{c}: "), "", 1))
        .unwrap_or_else(|| msg.to_string())
}

fn error_code(msg: &str) -> Option<String> {
    static CODE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\b([A-Z][A-Z_]{3,}): ").unwrap());
    CODE.captures(msg).map(|c| c[1].to_string())
}

/// Uploaded files and parsed drawings, so a DWG is converted only once.
#[derive(Default)]
pub(crate) struct State {
    pub(crate) files: HashMap<u64, PathBuf>,
    pub(crate) drawings: HashMap<u64, Arc<Drawing>>,
    /// The last KMZ read, so each edit does not read it again.
    pub(crate) doc: Option<(u64, Arc<kmz::Doc>)>,
    /// The streets of the last area worked on.
    pub(crate) streets: Option<(u64, Arc<crate::streets::Streets>)>,
    /// The addresses of the towns whose homes are being counted, and the network opened there.
    pub(crate) homes: Option<(Vec<u32>, Arc<crate::homes::Homes>)>,
    pub(crate) homes_network: Arc<crate::homes::Network>,
    /// Name, logo and layer standard, put on every file made.
    pub(crate) company: Company,
    /// Files converted together, waiting to be packed: name and place.
    pub(crate) batch: Vec<(String, PathBuf)>,
    pub(crate) dir: PathBuf,
    pub(crate) quit: bool,
}

/// An error for the interface: the message, and a code it can translate.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ApiError {
    pub error: String,
    pub code: Option<String>,
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        let msg = format!("{e:#}");
        ApiError {
            error: strip_code(&msg),
            code: error_code(&msg),
        }
    }
}

/// One user's working session: uploaded files, parsed drawings and a private
/// temporary folder, removed when the session is dropped.
pub struct Session {
    pub(crate) st: State,
}

impl Session {
    pub fn new() -> Result<Self> {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("projetista-ui-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(Session {
            st: State {
                dir,
                ..Default::default()
            },
        })
    }
    /// Runs one interface request, e.g. `cad/locate` with its JSON body.
    pub fn call(&mut self, route: &str, body: Value) -> std::result::Result<Value, ApiError> {
        crate::api::run(&mut self.st, route, body).map_err(ApiError::from)
    }
    /// True once the interface asked to quit.
    pub fn quit_requested(&self) -> bool {
        self.st.quit
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.st.dir);
    }
}

/// A file of the interface by its URL path, with its content type. While
/// developing (debug builds) it is read from `src/ui`, so reloading the page is
/// enough to see a change; a release always has its own copy inside.
pub fn asset(path: &str) -> Option<(Cow<'static, [u8]>, &'static str)> {
    let (bytes, ct) = embedded(path)?;
    if cfg!(debug_assertions) {
        // Only names `embedded` knows get here, never one made up by a request.
        let name = if path == "/" { "/index.html" } else { path };
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/src/ui").to_string() + name;
        if let Ok(now) = std::fs::read(file) {
            return Some((Cow::Owned(now), ct));
        }
    }
    Some((Cow::Borrowed(bytes), ct))
}

fn embedded(path: &str) -> Option<(&'static [u8], &'static str)> {
    let js = "text/javascript; charset=utf-8";
    Some(match path {
        "/" | "/index.html" => (PAGE.as_bytes(), "text/html; charset=utf-8"),
        "/app.js" => (APP_JS.as_bytes(), js),
        "/office.js" => (OFFICE_JS.as_bytes(), js),
        "/budget.js" => (BUDGET_JS.as_bytes(), js),
        "/routes.js" => (ROUTES_JS.as_bytes(), js),
        "/poles.js" => (POLES_JS.as_bytes(), js),
        "/homes.js" => (HOMES_JS.as_bytes(), js),
        "/polecheck.js" => (POLECHECK_JS.as_bytes(), js),
        "/poledraw.js" => (POLEDRAW_JS.as_bytes(), js),
        "/i18n.js" => (I18N_JS.as_bytes(), js),
        "/icons.js" => (ICONS_JS.as_bytes(), js),
        "/vendor/leaflet/leaflet.js" => (LEAFLET_JS.as_bytes(), js),
        "/vendor/leaflet/leaflet.css" => (LEAFLET_CSS.as_bytes(), "text/css; charset=utf-8"),
        p => {
            let name = p.rsplit('/').next()?;
            if p.starts_with("/vendor/leaflet/images/") {
                (
                    LEAFLET_IMAGES.iter().find(|(n, _)| *n == name)?.1,
                    "image/png",
                )
            } else if p.starts_with("/fonts/") {
                (FONTS.iter().find(|(n, _)| *n == name)?.1, "font/woff2")
            } else {
                return None;
            }
        }
    })
}

/// Routes that do not use the session, so the page can ask them while a long request holds it, or
/// go on being used while they take long: the progress of a search for poles, and the newest homes
/// on the power network. `None` for every other route.
pub fn unlocked(route: &str, body: &Value) -> Option<Result<Value, ApiError>> {
    let codes =
        || -> Vec<u32> { serde_json::from_value(body["codes"].clone()).unwrap_or_default() };
    let cache = crate::bdgd::cache_dir;
    let out = match route {
        "poles/progress" => {
            let p = crate::bdgd::progress();
            Ok(json!({"stage": p.stage, "done": p.done, "total": p.total}))
        }
        "homes/offer" => crate::homes::offer(&codes(), &cache()).map(|offer| json!(offer)),
        "homes/fetch" => crate::homes::fetch_recent(&codes(), &cache()).map(|()| json!({})),
        _ => return None,
    };
    Some(out.map_err(ApiError::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_reads_files_by_path() {
        let mut s = Session::new().unwrap();
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/network_local.dxf");
        let v = s
            .call(
                "cad/layers",
                json!({"file": {"name": "network_local.dxf", "path": p}}),
            )
            .unwrap();
        assert!(v["layers"].as_array().unwrap().len() > 3);
        let e = s
            .call(
                "cad/layers",
                json!({"file": {"name": "x.dxf", "path": "/no/such/x.dxf"}}),
            )
            .unwrap_err();
        assert_eq!(e.code.as_deref(), Some("NO_FILE"));
    }

    #[test]
    fn progress_is_answered_without_the_session() {
        // Only the progress route skips the session; every other route waits for it.
        let out = unlocked("poles/progress", &json!({}))
            .and_then(Result::ok)
            .expect("progress is unlocked");
        assert_eq!(out["stage"], "");
        assert_eq!(out["total"], 0);
        assert!(unlocked("poles/load", &json!({})).is_none());
        assert!(unlocked("poles/solve", &json!({})).is_none());
    }

    #[test]
    fn assets_are_served() {
        assert!(asset("/").is_some());
        assert_eq!(asset("/fonts/inter.woff2").unwrap().1, "font/woff2");
        assert!(asset("/vendor/leaflet/images/layers.png").is_some());
        assert!(asset("/fonts/../ui.rs").is_none());
        assert!(asset("/nope").is_none());
    }
}
