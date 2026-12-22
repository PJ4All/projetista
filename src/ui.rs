// SPDX-License-Identifier: GPL-3.0-or-later
//! Graphical interface. The page in `ui/` talks to a [`Session`] through
//! `call(route, json)`. Two front ends carry it:
//! - the desktop app (`app/`), through native commands;
//! - [`start`], a small web server on 127.0.0.1 for the browser.

use crate::cad::{self, Drawing};
use crate::geo::Datum;
use crate::georef::{self, Transform};
use crate::{kml, kmz, locate, mapper, ops, pptx};
use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde::Deserialize;
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

const PAGE: &str = include_str!("ui/index.html");
const APP_JS: &str = include_str!("ui/app.js");
const BUDGET_JS: &str = include_str!("ui/budget.js");
const ROUTES_JS: &str = include_str!("ui/routes.js");
const POLES_JS: &str = include_str!("ui/poles.js");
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
    let re = regex::Regex::new(r"\b([A-Z][A-Z_]{3,}): ").unwrap();
    re.captures(msg).map(|c| c[1].to_string())
}

/// Uploaded files and parsed drawings, so a DWG is converted only once.
#[derive(Default)]
struct State {
    files: HashMap<u64, PathBuf>,
    drawings: HashMap<u64, Drawing>,
    /// The streets of the last area worked on.
    streets: Option<(u64, Arc<crate::streets::Streets>)>,
    dir: PathBuf,
    quit: bool,
}

/// An error for the interface: the message, and a code it can translate.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ApiError {
    pub error: String,
    pub code: Option<String>,
}

/// One user's working session: uploaded files, parsed drawings and a private
/// temporary folder, removed when the session is dropped.
pub struct Session {
    st: State,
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
        api(&mut self.st, route, body).map_err(|e| {
            let msg = format!("{e:#}");
            ApiError {
                error: strip_code(&msg),
                code: error_code(&msg),
            }
        })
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

/// A file of the interface by its URL path, with its content type.
pub fn asset(path: &str) -> Option<(&'static [u8], &'static str)> {
    let js = "text/javascript; charset=utf-8";
    Some(match path {
        "/" | "/index.html" => (PAGE.as_bytes(), "text/html; charset=utf-8"),
        "/app.js" => (APP_JS.as_bytes(), js),
        "/budget.js" => (BUDGET_JS.as_bytes(), js),
        "/routes.js" => (ROUTES_JS.as_bytes(), js),
        "/poles.js" => (POLES_JS.as_bytes(), js),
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

pub fn start(port: u16, open_browser: bool) -> Result<()> {
    let (listener, port) = (port..port + 20)
        .find_map(|p| TcpListener::bind(("127.0.0.1", p)).ok().map(|l| (l, p)))
        .context("no free port for the interface")?;
    let url = format!("http://127.0.0.1:{port}/");
    println!("Projetista is running at {url}");
    println!(
        "Keep this window open while you use it. Use the Quit button (or close this window) to stop."
    );
    if open_browser {
        let _ = webbrowser::open(&url);
    }
    let session = Arc::new(Mutex::new(Session::new()?));
    let (quit_tx, quit_rx) = mpsc::channel::<()>();
    let shared = session.clone();
    // One thread per connection: the page's files are served at once, while
    // the tools themselves run one at a time (they share the session).
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (session, quit) = (shared.clone(), quit_tx.clone());
            thread::spawn(move || {
                if serve(stream, port, &session) {
                    let _ = quit.send(());
                }
            });
        }
    });
    let _ = quit_rx.recv();
    // The listener thread still holds the session: clean up its files here.
    let _ = std::fs::remove_dir_all(&session.lock().unwrap_or_else(|e| e.into_inner()).st.dir);
    Ok(())
}

/// Routes that do not use the session, so the page can ask them while a long request holds it:
/// the progress of a search for poles. `None` for every other route.
pub fn unlocked(route: &str) -> Option<Value> {
    (route == "poles/progress").then(|| {
        let p = crate::bdgd::progress();
        json!({"stage": p.stage, "done": p.done, "total": p.total})
    })
}

/// Answers one HTTP request, then closes the connection. Returns true when
/// the page asked to quit.
fn serve(stream: TcpStream, port: u16, session: &Mutex<Session>) -> bool {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return false;
    }
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    let (mut len, mut host, mut origin) = (0usize, String::new(), None::<String>);
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).unwrap_or(0) == 0 {
            return false;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let v = v.trim();
            if k.eq_ignore_ascii_case("content-length") {
                len = v.parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("host") {
                host = v.to_ascii_lowercase();
            } else if k.eq_ignore_ascii_case("origin") {
                origin = Some(v.to_ascii_lowercase());
            }
        }
    }
    // Only this page may use the server: other web sites (directly, or by
    // pointing their own domain at 127.0.0.1) are turned away.
    let ours = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    let trusted = ours.contains(&host)
        && origin.is_none_or(|o| ours.iter().any(|h| o == format!("http://{h}")));
    let path = target.split('?').next().unwrap_or("");
    let mut quit = false;
    let (status, ct, body): (u16, &str, Cow<[u8]>) = if !trusted {
        (403, "text/plain", Cow::Borrowed(b"forbidden"))
    } else if let Some(route) = path.strip_prefix("/api/") {
        let mut buf = vec![0; len];
        let parsed = reader
            .read_exact(&mut buf)
            .map_err(|e| e.to_string())
            .and_then(|_| {
                serde_json::from_slice::<Value>(if buf.is_empty() { b"{}" } else { &buf })
                    .map_err(|e| e.to_string())
            });
        let r = match parsed {
            Ok(v) => match unlocked(route) {
                Some(out) => Ok(out),
                None => {
                    let mut s = session.lock().unwrap_or_else(|e| e.into_inner());
                    let r = s.call(route, v);
                    quit = s.quit_requested();
                    r
                }
            },
            Err(e) => Err(ApiError {
                error: e,
                code: None,
            }),
        };
        let (status, v) = match r {
            Ok(v) => (200, v),
            Err(e) => (400, json!(e)),
        };
        let body = Cow::Owned(v.to_string().into_bytes());
        (status, "application/json; charset=utf-8", body)
    } else if let Some((bytes, ct)) = asset(path).filter(|_| matches!(method, "GET" | "HEAD")) {
        (200, ct, Cow::Borrowed(bytes))
    } else {
        (404, "text/plain", Cow::Borrowed(b"not found"))
    };
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        _ => "Not Found",
    };
    let mut out = &stream;
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = out.write_all(head.as_bytes());
    if method != "HEAD" {
        let _ = out.write_all(&body);
    }
    let _ = out.flush();
    let _ = stream.shutdown(Shutdown::Write);
    quit
}

/// A file chosen in the interface: its content in base64 (browser), or its
/// path on this computer (desktop app, which reads it directly).
#[derive(Deserialize)]
struct Upload {
    name: String,
    #[serde(default)]
    b64: String,
    #[serde(default)]
    path: Option<PathBuf>,
}

fn hash(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

/// Where the last project of a screen is kept.
fn last_file(v: &Value) -> PathBuf {
    let name = match v["screen"].as_str() {
        Some("project") => "last-project.json",
        _ => "last-poles.json",
    };
    crate::bdgd::cache_dir().join(name)
}

fn safe_name(n: &str) -> String {
    let s: String = n
        .chars()
        .map(|c| {
            if r#"\/:*?"<>|"#.contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    if s.trim().is_empty() {
        "file".into()
    } else {
        s
    }
}

impl Upload {
    fn stem(&self) -> String {
        std::path::Path::new(&self.name)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "output".into())
    }
    fn key(&self) -> u64 {
        match &self.path {
            // The same path edited since: a new key, so the drawing is read again.
            Some(p) => {
                let m = std::fs::metadata(p).ok();
                let stamp = m
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .map(|t| format!("{t:?}"))
                    .unwrap_or_default();
                hash(&p.to_string_lossy()) ^ hash(&stamp) ^ m.map_or(0, |m| m.len())
            }
            None => hash(&self.name) ^ hash(&self.b64),
        }
    }
}

impl State {
    /// Writes an upload to the temp folder (once) and returns its path.
    fn save(&mut self, u: &Upload) -> Result<PathBuf> {
        let key = u.key();
        if let Some(p) = self.files.get(&key) {
            return Ok(p.clone());
        }
        if let Some(p) = &u.path {
            if !p.is_file() {
                bail!("NO_FILE: {} was not found", p.display());
            }
            self.files.insert(key, p.clone());
            return Ok(p.clone());
        }
        let dir = self.dir.join(format!("{key:x}"));
        std::fs::create_dir_all(&dir)?;
        let p = dir.join(safe_name(&u.name));
        std::fs::write(
            &p,
            B64.decode(&u.b64)
                .context("the file was damaged during upload")?,
        )?;
        self.files.insert(key, p.clone());
        Ok(p)
    }
    fn streets(
        &mut self,
        lines: &[Vec<(f64, f64)>],
        zone: u8,
        south: bool,
    ) -> Result<Arc<crate::streets::Streets>> {
        let key = hash(&format!("{:?}{zone}{south}", crate::osm::tiles(lines)));
        if let Some((_, known)) = self.streets.as_ref().filter(|kept| kept.0 == key) {
            return Ok(known.clone());
        }
        crate::bdgd::report("streets", 0, 0);
        let found = crate::osm::streets_along(lines, &crate::bdgd::cache_dir())?;
        let streets = Arc::new(crate::streets::Streets::new(&found, zone, south));
        self.streets = Some((key, streets.clone()));
        Ok(streets)
    }
    fn drawing(&mut self, u: &Upload) -> Result<Drawing> {
        let key = u.key();
        if let Some(d) = self.drawings.get(&key) {
            return Ok(d.clone());
        }
        let p = self.save(u)?;
        let d = cad::open(&p)?;
        self.drawings.insert(key, d.clone());
        Ok(d)
    }
}

fn upload(v: &Value, k: &str) -> Result<Upload> {
    serde_json::from_value(
        v.get(k)
            .cloned()
            .filter(|x| !x.is_null())
            .with_context(|| format!("NO_FILE: choose a file first ({k})"))?,
    )
    .context("invalid upload")
}

/// The box around some lines, as `[west, south, east, north]`.
fn bounds(lines: &[Vec<(f64, f64)>]) -> [f64; 4] {
    let mut bounds = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for &(lon, lat) in lines.iter().flatten() {
        bounds[0] = bounds[0].min(lon);
        bounds[1] = bounds[1].min(lat);
        bounds[2] = bounds[2].max(lon);
        bounds[3] = bounds[3].max(lat);
    }
    bounds
}

/// The UTM zone and hemisphere to measure the cables in, from where they are:
/// lines are `(lon, lat)` degrees, so the zone never needs to be asked.
fn work_zone(lines: &[Vec<(f64, f64)>]) -> (u8, bool) {
    let (mut lon, mut lat, mut n) = (0.0, 0.0, 0.0);
    for &(x, y) in lines.iter().flatten() {
        lon += x;
        lat += y;
        n += 1.0;
    }
    if n == 0.0 {
        return (23, true);
    }
    let zone = (((lon / n + 180.0) / 6.0).floor() as i64 + 1).clamp(1, 60) as u8;
    (zone, lat / n < 0.0)
}

fn download(name: &str, bytes: &[u8]) -> Value {
    json!({"name": name, "b64": B64.encode(bytes), "size": bytes.len()})
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(|x| x.as_str())
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
}

fn datum(v: &Value, k: &str) -> Option<Datum> {
    v.get(k)
        .and_then(|x| serde_json::from_value(x.clone()).ok())
}

fn layers_and_texts(v: &Value) -> (Vec<String>, bool) {
    (
        serde_json::from_value(v["layers"].clone()).unwrap_or_default(),
        v["skip_texts"].as_bool().unwrap_or(false),
    )
}

fn cad_result(st: &mut State, u: &Upload, v: &Value, t: &Transform) -> Result<Value> {
    let mut d = st.drawing(u)?;
    let (layers, skip) = layers_and_texts(v);
    ops::filter(&mut d, &layers, skip);
    let far = ops::drop_far(&mut d, !v["skip_far"].as_bool().unwrap_or(false));
    let doc = ops::cad_to_doc(&d, t, &u.stem());
    let c = georef::center(
        &d.entities
            .iter()
            .flat_map(|e| e.pts.iter().copied())
            .collect::<Vec<_>>(),
    );
    let (lat, lon) = t.to_geo(c);
    Ok(json!({
        "geojson": kmz::to_geojson(&doc),
        "groups": kmz::group_summary(&doc),
        "transform": t,
        "far": far,
        "center": [lat, lon],
        "center_m": t.to_metres(c),
        "file": download(&format!("{}.kmz", u.stem()), &kml::kmz_bytes(&kmz::to_kml(&doc, 8, None), &[])?),
    }))
}

fn api(st: &mut State, route: &str, v: Value) -> Result<Value> {
    match route {
        "status" => Ok(json!({"version": env!("CARGO_PKG_VERSION")})),
        "quit" => {
            st.quit = true;
            Ok(json!({"ok": true}))
        }
        "geocode/suggest" => {
            let q = s(&v, "q").unwrap_or_default();
            if q.chars().count() < 4 {
                return Ok(json!({"places": []}));
            }
            Ok(json!({"places": georef::search(&q, 5)?}))
        }
        "cad/layers" => {
            let u = upload(&v, "file")?;
            let d = st.drawing(&u)?;
            Ok(
                json!({"layers": ops::layers(&d), "entities": d.entities.len(), "geodata": d.geodata.is_some(), "unit_metres": d.unit_metres}),
            )
        }
        "cad/locate" => {
            let u = upload(&v, "file")?;
            let mut d = st.drawing(&u)?;
            let (layers, skip) = layers_and_texts(&v);
            ops::filter(&mut d, &layers, skip);
            let input = locate::Input {
                reference: v
                    .get("reference")
                    .and_then(|r| serde_json::from_value(r.clone()).ok()),
                address: s(&v, "address"),
                zone: s(&v, "zone")
                    .and_then(|z| z.parse().ok())
                    .or(v["zone"].as_u64().map(|z| z as u8)),
                south: v["south"].as_bool(),
                datum: datum(&v, "datum"),
                tolerance_km: v["tolerance_km"].as_f64(),
                force_local: v["local"].as_bool().unwrap_or(false),
                file_name: u.name.clone(),
                recent: serde_json::from_value(v["recent"].clone()).unwrap_or_default(),
                timezone: s(&v, "timezone"),
                online: v["online"].as_bool().unwrap_or(true),
            };
            let rep = locate::locate(&d, &input)?;
            let mut out = json!({"report": rep});
            if let Some(t) = &rep.transform {
                let r = cad_result(st, &u, &v, t)?;
                for (k, x) in r.as_object().unwrap() {
                    out[k] = x.clone();
                }
            }
            Ok(out)
        }
        "cad/export" => {
            let u = upload(&v, "file")?;
            let t: Transform =
                serde_json::from_value(v["transform"].clone()).context("invalid transform")?;
            cad_result(st, &u, &v, &t)
        }
        "kmz/open" | "kmz/edit" => {
            let u = upload(&v, "file")?;
            let p = st.save(&u)?;
            let size = std::fs::metadata(&p)?.len();
            let doc = kmz::parse(&kml::read_text(&p)?, &u.stem())?;
            if route == "kmz/open" {
                return Ok(json!({
                    "name": doc.name,
                    "size": size,
                    "groups": kmz::group_summary(&doc),
                    "geojson": kmz::to_geojson(&doc),
                    "dropped": doc.dropped,
                    "fields": mapper::field_samples(&doc),
                    "icons": kmz::ICONS.iter().map(|(n, h)| json!({"name": n, "href": h})).collect::<Vec<_>>(),
                }));
            }
            let e: kmz::Edits =
                serde_json::from_value(v["edits"].clone()).context("invalid edits")?;
            let (out, rep) = kmz::apply(&doc, &e);
            let bytes = kmz::to_kmz(&out, e.decimals.unwrap_or(7), e.legend.as_ref())?;
            Ok(json!({
                "report": rep,
                "size_in": size,
                "size_out": bytes.len(),
                "geojson": kmz::to_geojson(&out),
                "groups": kmz::group_summary(&out),
                "file": download(&format!("{}_edited.kmz", u.stem()), &bytes),
            }))
        }
        "map" => {
            let u = upload(&v, "file")?;
            let doc = kmz::parse(&kml::read_text(&st.save(&u)?)?, &u.stem())?;
            let rules: mapper::RuleSet =
                serde_json::from_value(v["rules"].clone()).context("invalid rules")?;
            if rules.rules.is_empty() {
                bail!("NO_RULES: create at least one rule");
            }
            let (out, counts) = mapper::map(&doc, &rules)?;
            Ok(json!({
                "counts": counts,
                "geojson": kmz::to_geojson(&out),
                "groups": kmz::group_summary(&out),
                "file": download(&format!("{}_mapped.kmz", u.stem()), &kml::kmz_bytes(&kmz::to_kml(&out, 8, None), &[])?),
            }))
        }
        "poles/load" => {
            let cable_upload = upload(&v, "cables")?;
            let cable_doc = kmz::parse(
                &kml::read_text(&st.save(&cable_upload)?)?,
                &cable_upload.stem(),
            )?;
            let mut names: Vec<String> = Vec::new();
            let mut lines: Vec<Vec<(f64, f64)>> = Vec::new();
            for placemark in &cable_doc.placemarks {
                for points in placemark.geom.lines() {
                    if points.len() > 1 {
                        names.push(placemark.name.clone());
                        lines.push(points.clone());
                    }
                }
            }
            if lines.is_empty() {
                bail!("NO_CABLES: the cables file has no lines");
            }
            // Project mode looks for ways around the cables, so it needs the poles there too.
            let around = if v["room"].as_bool() == Some(true) {
                crate::route_project::area(&lines)
            } else {
                bounds(&lines)
            };
            let stops: Vec<Value> = cable_doc
                .placemarks
                .iter()
                .filter_map(|placemark| match &placemark.geom {
                    kmz::Geom::Point(p) if crate::geo::near_lines(*p, &lines, 25.0) => {
                        Some(json!({"name": placemark.name, "at": p}))
                    }
                    _ => None,
                })
                .collect();
            // The poles come from the BDGD of the distributor that serves these cables.
            let poles = crate::bdgd::poles_in_area(around, &crate::bdgd::cache_dir())?;
            if poles.is_empty() {
                bail!("NO_POLES: the BDGD has no poles along these cables");
            }
            let pole_json: Vec<Value> = poles
                .iter()
                .map(|pole| json!({"id": pole.id, "lon": pole.lon, "lat": pole.lat, "mun": pole.municipality, "rural": pole.rural}))
                .collect();
            // The towns the poles are in, the one with most poles first, so a backbone that
            // crosses several can be kept to some of them.
            let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
            for pole in &poles {
                *counts.entry(pole.municipality).or_default() += 1;
            }
            let mut codes: Vec<u32> = counts.keys().copied().filter(|&code| code > 0).collect();
            codes.sort_by_key(|code| std::cmp::Reverse(counts[code]));
            let cities: Vec<Value> = crate::cities::lookup(&codes, &crate::bdgd::cache_dir())
                .into_iter()
                .map(|city| {
                    json!({"code": city.code, "name": city.name, "uf": city.uf,
                        "poles": counts[&city.code], "outline": city.outline})
                })
                .collect();
            Ok(
                json!({"lines": lines, "names": names, "poles": pole_json, "cities": cities, "stops": stops}),
            )
        }
        "poles/clip" => {
            // Cuts the cables to the towns that were kept.
            let lines: Vec<Vec<(f64, f64)>> = serde_json::from_value(v["lines"].clone())
                .context("NO_CABLES: send the cable lines first")?;
            let codes: Vec<u32> = serde_json::from_value(v["cities"].clone()).unwrap_or_default();
            if codes.is_empty() {
                bail!("NO_CITY: keep at least one city");
            }
            let cities = crate::cities::lookup(&codes, &crate::bdgd::cache_dir());
            if cities.iter().any(|city| city.outline.is_empty()) {
                bail!(
                    "NO_OUTLINE: the city limits could not be fetched from IBGE; check the internet connection"
                );
            }
            let outlines: Vec<&[Vec<(f64, f64)>]> =
                cities.iter().map(|city| city.outline.as_slice()).collect();
            let pieces: Vec<Value> = crate::cities::clip(&lines, &outlines)
                .into_iter()
                .map(|(source, coords)| json!({"source": source, "coords": coords}))
                .collect();
            Ok(json!({"pieces": pieces}))
        }
        "poles/solve" => {
            let request: crate::pole_project::Request =
                serde_json::from_value(v).context("NO_CABLES: send the cables first")?;
            let lines: Vec<Vec<(f64, f64)>> =
                request.cables.iter().map(|c| c.coords.clone()).collect();
            if lines.is_empty() {
                bail!("NO_CABLES: there are no cables");
            }
            let (zone, south) = work_zone(&lines);
            let wanted = request.kerb || request.cables.iter().any(|cable| !cable.as_drawn);
            // Without the streets the poles can still be linked, to the cables as drawn.
            let mut trouble = None;
            let mut streets = Arc::new(crate::streets::Streets::new(&[], zone, south));
            if wanted {
                match st.streets(&lines, zone, south) {
                    Ok(found) if found.is_empty() => trouble = Some("NO_STREETS"),
                    Ok(found) => streets = found,
                    Err(error) => {
                        eprintln!("streets: {error:#}");
                        trouble = Some("OSM_UNAVAILABLE");
                    }
                }
            }
            crate::bdgd::report("link", 0, 0);
            let answer = crate::pole_project::solve(&request, &streets, zone, south);
            crate::bdgd::report("", 0, 0);
            let mut out = serde_json::to_value(answer)?;
            out["trouble"] = json!(trouble);
            Ok(out)
        }
        "project/solve" => {
            let wish: crate::route_project::Wish =
                serde_json::from_value(v).context("NO_CABLES: send the cables first")?;
            if wish.lines.is_empty() {
                bail!("NO_CABLES: there are no cables");
            }
            let (zone, south) = work_zone(&wish.lines);
            // Other ways are streets: without them there is nothing to offer.
            let streets = st
                .streets(&crate::route_project::widened(&wish.lines), zone, south)
                .context("OSM_UNAVAILABLE: the streets could not be fetched")?;
            if streets.is_empty() {
                bail!("NO_STREETS: there are no streets along the cables");
            }
            crate::bdgd::report("link", 0, 0);
            let answer = crate::route_project::solve(&wish, &streets, zone, south);
            crate::bdgd::report("", 0, 0);
            Ok(serde_json::to_value(answer)?)
        }
        "poles/export" => {
            use crate::pole_kmz::{OutCable, OutPoint, OutPole};
            let title = s(&v, "title").unwrap_or_else(|| "Postes".into());
            let pt = v["lang"].as_str() == Some("pt");
            let cables: Vec<OutCable> =
                serde_json::from_value(v["cables"].clone()).unwrap_or_default();
            let poles: Vec<OutPole> =
                serde_json::from_value(v["poles"].clone()).unwrap_or_default();
            let points: Vec<OutPoint> =
                serde_json::from_value(v["points"].clone()).unwrap_or_default();
            let (ending, bytes) = match v["format"].as_str() {
                Some("csv") => ("csv", crate::pole_kmz::table(&poles, pt)),
                _ => (
                    "kmz",
                    crate::pole_kmz::kmz(&title, &cables, &poles, &points, pt)?,
                ),
            };
            Ok(json!({"file": download(&format!("{}.{ending}", safe_name(&title)), &bytes)}))
        }
        "sheet/xlsx" => {
            let sheets: Vec<crate::xlsx::Sheet> =
                serde_json::from_value(v["sheets"].clone()).context("the table is not valid")?;
            let title = s(&v, "title").unwrap_or_else(|| "Projetista".into());
            let bytes = crate::xlsx::workbook(&sheets)?;
            Ok(json!({"file": download(&format!("{}.xlsx", safe_name(&title)), &bytes)}))
        }
        // The project is the page's own: it is only kept and handed back.
        "poles/open" => {
            let text = std::fs::read_to_string(st.save(&upload(&v, "file")?)?)
                .context("BAD_PROJECT: this is not a Projetista project")?;
            let project: Value = serde_json::from_str(&text)
                .context("BAD_PROJECT: this is not a Projetista project")?;
            if !matches!(project["projetista"].as_str(), Some("poles" | "project")) {
                bail!("BAD_PROJECT: this is not a Projetista project");
            }
            Ok(json!({"project": project}))
        }
        "poles/keep" => {
            let file = last_file(&v);
            if v["project"].is_null() {
                let _ = std::fs::remove_file(file);
            } else {
                std::fs::create_dir_all(crate::bdgd::cache_dir())?;
                let partial = file.with_extension("part");
                std::fs::write(&partial, v["project"].to_string())?;
                std::fs::rename(partial, file)?;
            }
            Ok(json!({}))
        }
        "poles/last" => {
            let project = std::fs::read_to_string(last_file(&v))
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .unwrap_or(Value::Null);
            // Only what the start screen shows, unless the whole project is asked for.
            Ok(if v["whole"].as_bool() == Some(true) || project.is_null() {
                json!({"project": project})
            } else {
                json!({"project": {"title": project["title"], "saved": project["saved"]}})
            })
        }
        "slides/info" => {
            let u = upload(&v, "template")?;
            let (m, n) = pptx::placeholders(&st.save(&u)?)?;
            Ok(json!({"placeholders": m, "slides": n}))
        }
        "data/info" => {
            let u = upload(&v, "data")?;
            let rows = pptx::read_rows(&st.save(&u)?)?;
            let columns: Vec<String> = rows
                .first()
                .map(|x| x.keys().cloned().collect())
                .unwrap_or_default();
            Ok(
                json!({"rows": rows.len(), "columns": columns, "sample": rows.iter().take(5).collect::<Vec<_>>()}),
            )
        }
        "slides" => {
            let template = st.save(&upload(&v, "template")?)?;
            let data = upload(&v, "data")?;
            let rows = pptx::read_rows(&st.save(&data)?)?;
            if rows.is_empty() {
                bail!("EMPTY_DATA: the data sheet is empty");
            }
            let out_dir = st.dir.join(format!(
                "slides-{:x}",
                hash(&format!("{:?}", std::time::SystemTime::now()))
            ));
            std::fs::create_dir_all(&out_dir)?;
            if let Some(n) = v["repeat_slide"].as_u64().filter(|n| *n > 0) {
                let out = out_dir.join("presentation.pptx");
                pptx::render_repeated(&template, &rows, n as usize, &out)?;
                return Ok(
                    json!({"files": [format!("{}.pptx", data.stem())], "count": rows.len(), "file": download(&format!("{}.pptx", data.stem()), &std::fs::read(out)?)}),
                );
            }
            let pattern = s(&v, "name").unwrap_or_else(|| "presentation_{{_n}}.pptx".into());
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
            let mut names = vec![];
            for (i, r) in rows.iter().enumerate() {
                let mut r = r.clone();
                r.insert("_n".into(), (i + 1).to_string());
                r.insert("total_items".into(), rows.len().to_string());
                let mut name = pptx::file_name(&pattern, &r, i);
                if names.contains(&name) {
                    name = name.replacen(".pptx", &format!("_{}.pptx", i + 1), 1);
                }
                let p = out_dir.join(&name);
                pptx::render_one(&template, &r, &p)?;
                z.start_file(&name, zip::write::SimpleFileOptions::default())?;
                z.write_all(&std::fs::read(&p)?)?;
                names.push(name);
            }
            let bytes = z.finish()?.into_inner();
            Ok(
                json!({"files": names, "count": rows.len(), "file": download("presentations.zip", &bytes)}),
            )
        }
        "coord" => {
            let mut text = s(&v, "text").unwrap_or_default();
            let datum = datum(&v, "datum").unwrap_or_default();
            // "E N" without a zone: work the zone out instead of asking.
            let nums: Vec<f64> = text
                .split([' ', ',', ';', '\t'])
                .filter(|x| !x.is_empty())
                .map_while(|x| x.parse().ok())
                .collect();
            let mut step = Value::Null;
            if let [e, n] = nums[..]
                && text.split_whitespace().count() <= 2
                && (100_000.0..=900_000.0).contains(&e)
                && (0.0..=10_000_000.0).contains(&n)
            {
                let recent: Vec<(f64, f64)> =
                    serde_json::from_value(v["recent"].clone()).unwrap_or_default();
                let cands = locate::zone_candidates((e, n), datum);
                let g = locate::guess_zone(&cands, n, &recent, s(&v, "timezone").as_deref())
                    .context("NO_ZONE: the UTM zone could not be worked out; add it, e.g. 23S")?;
                let cd = &cands[g.index];
                let z = format!("{}{}", cd.zone, if cd.south { "S" } else { "N" });
                text = format!("{e} {n} {z}");
                step = json!({"key": g.key, "ok": true, "vars": {"zone": z},
                    "text": format!("UTM zone {z} — {}", g.why)});
            }
            Ok(json!({"rows": ops::coord(&text, datum)?, "zone_step": step}))
        }
        "geocode" => {
            let a = s(&v, "address").context("NO_ADDRESS: type an address")?;
            let p = georef::geocode(&a)?;
            Ok(
                json!({"place": p, "rows": ops::coord(&format!("{},{}", p.lat, p.lon), Datum::Sirgas2000)?}),
            )
        }
        "takeoff" => {
            let u = upload(&v, "file")?;
            let d = st.drawing(&u)?;
            let scale = v["scale"]
                .as_f64()
                .filter(|x| *x > 0.0)
                .unwrap_or_else(|| ops::unit_metres(&d));
            let rows = ops::takeoff(&d, scale);
            Ok(
                json!({"rows": rows, "file": download(&format!("{}_takeoff.csv", u.stem()), ops::takeoff_csv(&rows).as_bytes())}),
            )
        }
        "points" => {
            let u = upload(&v, "file")?;
            let rows = pptx::read_rows(&st.save(&u)?)?;
            let col_a = s(&v, "col_a").context("NO_COLUMN: choose the latitude/easting column")?;
            let col_b =
                s(&v, "col_b").context("NO_COLUMN: choose the longitude/northing column")?;
            let datum = datum(&v, "datum").unwrap_or_default();
            let typed = s(&v, "zone").and_then(|z| {
                z.trim()
                    .trim_end_matches(['S', 's', 'N', 'n'])
                    .trim()
                    .parse::<u8>()
                    .ok()
            });
            let utm = v["utm"].as_bool().unwrap_or(false) || typed.is_some();
            // UTM without a zone: work it out like for drawings, from the
            // user's recent projects and the computer's time zone.
            let (mut zone, mut south, mut step) = (typed, None, Value::Null);
            if utm {
                let c = ops::columns_center(&rows, &col_a, &col_b).with_context(|| {
                    format!("NO_POINTS: no row has numbers in columns \"{col_a}\" and \"{col_b}\"")
                })?;
                south = match s(&v, "hemisphere").as_deref() {
                    Some("N") => Some(false),
                    Some("S") => Some(true),
                    _ => Some(c.1 > 5_000_000.0),
                };
                if zone.is_none() {
                    let recent: Vec<(f64, f64)> =
                        serde_json::from_value(v["recent"].clone()).unwrap_or_default();
                    let cands = locate::zone_candidates(c, datum);
                    let g = locate::guess_zone(&cands, c.1, &recent, s(&v, "timezone").as_deref())
                        .context("NO_ZONE: the UTM zone could not be worked out; type it in")?;
                    let cd = &cands[g.index];
                    zone = Some(cd.zone);
                    south = Some(cd.south);
                    let z = format!("{}{}", cd.zone, if cd.south { "S" } else { "N" });
                    step = json!({"key": g.key, "ok": true, "vars": {"zone": z},
                        "text": format!("UTM zone {z} — {}", g.why)});
                }
            }
            let op = ops::PointOptions {
                col_a,
                col_b,
                zone,
                south: south.unwrap_or(true),
                datum,
                name: s(&v, "name"),
                group_by: s(&v, "group_by"),
            };
            let (doc, msg) = ops::points_to_doc(&rows, &u.stem(), &op)?;
            Ok(json!({
                "message": msg,
                "zone_step": step,
                "geojson": kmz::to_geojson(&doc),
                "groups": kmz::group_summary(&doc),
                "file": download(&format!("{}.kmz", u.stem()), &kml::kmz_bytes(&kmz::to_kml(&doc, 8, None), &[])?),
            }))
        }
        _ => bail!("unknown route: {route}"),
    }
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

    /// Sends one raw request to `serve` and returns the status line and body.
    fn http(request: &str) -> (String, String) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let session = Arc::new(Mutex::new(Session::new().unwrap()));
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            serve(stream, port, &session);
        });
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        c.write_all(request.replace("PORT", &port.to_string()).as_bytes())
            .unwrap();
        let mut out = String::new();
        c.read_to_string(&mut out).unwrap();
        server.join().unwrap();
        let (head, body) = out.split_once("\r\n\r\n").unwrap();
        (head.lines().next().unwrap().to_string(), body.to_string())
    }

    #[test]
    fn progress_is_answered_without_the_session() {
        // Only the progress route skips the session; every other route waits for it.
        let out = unlocked("poles/progress").expect("progress is unlocked");
        assert_eq!(out["stage"], "");
        assert_eq!(out["total"], 0);
        assert!(unlocked("poles/load").is_none());
        assert!(unlocked("poles/solve").is_none());
    }

    #[test]
    fn poles_are_measured_in_the_cables_own_zone() {
        // São José dos Campos (23S), Manaus (20S), Recife (25S), Boa Vista (20N).
        assert_eq!(
            work_zone(&[vec![(-45.89, -23.18), (-45.88, -23.17)]]),
            (23, true)
        );
        assert_eq!(work_zone(&[vec![(-60.02, -3.10)]]), (20, true));
        assert_eq!(work_zone(&[vec![(-34.88, -8.05)]]), (25, true));
        assert_eq!(work_zone(&[vec![(-60.67, 2.82)]]), (20, false));
    }

    #[test]
    fn server_answers_only_its_own_page() {
        let (st, body) = http("GET / HTTP/1.1\r\nHost: 127.0.0.1:PORT\r\n\r\n");
        assert_eq!(st, "HTTP/1.1 200 OK");
        assert!(body.contains("<html"));
        let api =
            "POST /api/status HTTP/1.1\r\nHost: localhost:PORT\r\nContent-Length: 2\r\n\r\n{}";
        let (st, body) = http(api);
        assert_eq!(st, "HTTP/1.1 200 OK");
        assert!(body.contains("\"version\""));
        let (st, _) = http("GET / HTTP/1.1\r\nHost: evil.example:PORT\r\n\r\n");
        assert_eq!(st, "HTTP/1.1 403 Forbidden");
        let cross = "POST /api/status HTTP/1.1\r\nHost: 127.0.0.1:PORT\r\nOrigin: https://evil.example\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(http(cross).0, "HTTP/1.1 403 Forbidden");
        let (st, _) = http("GET /nope HTTP/1.1\r\nHost: 127.0.0.1:PORT\r\n\r\n");
        assert_eq!(st, "HTTP/1.1 404 Not Found");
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
