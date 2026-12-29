// SPDX-License-Identifier: GPL-3.0-or-later
//! What the interface can ask for: one route for each action.

use crate::cad::{self, Drawing};
use crate::company::Company;
use crate::geo::{self, Datum};
use crate::georef::{self, Transform};
use crate::kmz::Doc;
use crate::ui::State;
use crate::{dxf_out, kml, kmz, locate, mapper, ops, pptx, sheet};
use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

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
    /// A KMZ or KML, read only once while it is the one being worked on.
    fn doc(&mut self, u: &Upload) -> Result<Arc<kmz::Doc>> {
        let key = u.key();
        if let Some((_, doc)) = self.doc.as_ref().filter(|kept| kept.0 == key) {
            return Ok(doc.clone());
        }
        let doc = Arc::new(kmz::parse(&kml::read_text(&self.save(u)?)?, &u.stem())?);
        self.doc = Some((key, doc.clone()));
        Ok(doc)
    }
    #[allow(clippy::type_complexity)]
    fn homes(&self) -> Result<(Arc<crate::homes::Homes>, Arc<crate::homes::Network>)> {
        let homes = self
            .homes
            .as_ref()
            .context("NO_TOWN: choose a city first")?;
        Ok((homes.1.clone(), self.homes_network.clone()))
    }
    fn drawing(&mut self, u: &Upload) -> Result<Arc<Drawing>> {
        let key = u.key();
        if let Some(d) = self.drawings.get(&key) {
            return Ok(d.clone());
        }
        let p = self.save(u)?;
        let d = Arc::new(cad::open(&p)?);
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

/// The lines and the outlines of an object, for counting the homes along or inside them.
fn network_of(geom: &kmz::Geom, network: &mut crate::homes::Network) {
    match geom {
        kmz::Geom::Line(line) if line.len() > 1 => network.lines.push(line.clone()),
        kmz::Geom::Polygon(rings) => network.areas.extend(rings.first().cloned()),
        kmz::Geom::Multi(parts) => parts.iter().for_each(|part| network_of(part, network)),
        _ => {}
    }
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

/// The poles in a box, from the BDGD of the distributor that serves it, and the towns they are in,
/// the one with most poles first, so a backbone that crosses several can be kept to some of them.
fn poles_and_towns(area: [f64; 4]) -> Result<(Vec<Value>, Vec<Value>)> {
    let cache = crate::bdgd::cache_dir();
    let poles = crate::bdgd::poles_in_area(area, &cache)?;
    let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
    for pole in &poles {
        *counts.entry(pole.municipality).or_default() += 1;
    }
    let mut codes: Vec<u32> = counts.keys().copied().filter(|&code| code > 0).collect();
    codes.sort_by_key(|code| std::cmp::Reverse(counts[code]));
    let cities = crate::cities::lookup(&codes, &cache)
        .into_iter()
        .map(|city| {
            json!({"code": city.code, "name": city.name, "uf": city.uf,
                "poles": counts[&city.code], "outline": city.outline})
        })
        .collect();
    let poles = poles
        .iter()
        .map(|pole| json!({"id": pole.id, "lon": pole.lon, "lat": pole.lat, "mun": pole.municipality, "rural": pole.rural}))
        .collect();
    Ok((poles, cities))
}

/// A box of real places, not larger than a town.
fn checked_area(area: [f64; 4]) -> Result<[f64; 4]> {
    const WIDEST: f64 = 0.5;
    let [west, south, east, north] = area;
    let real = west <= east && south <= north && west >= -180.0 && east <= 180.0;
    if !real || south < -90.0 || north > 90.0 {
        bail!("NO_PLACE: this is not a place on the map");
    }
    if east - west > WIDEST || north - south > WIDEST {
        bail!("FAR_APART: the stretch is too long; draw it in smaller parts");
    }
    Ok(area)
}

/// Lines over the whole box between two clicks: the way between them may leave the straight line,
/// and the next click of the same neighbourhood finds the same streets already there.
fn route_area(ends: [(f64, f64); 2]) -> Vec<Vec<(f64, f64)>> {
    const STEP: f64 = 0.01;
    const WIDE: f64 = 0.08;
    let [west, south, east, north] = bounds(&[ends.to_vec()]);
    if east - west > WIDE || north - south > WIDE {
        return vec![ends.to_vec()];
    }
    let rows = ((north - south) / STEP).ceil().max(1.0) as usize;
    (0..=rows)
        .map(|row| south + (north - south) * row as f64 / rows as f64)
        .map(|lat| vec![(west, lat), (east, lat)])
        .collect()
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

/// The drawing without the layers, texts and stray objects left out, and how many of these there are.
fn wanted(st: &mut State, u: &Upload, v: &Value) -> Result<(Drawing, usize)> {
    let mut d = Drawing::clone(&*st.drawing(u)?);
    let (layers, skip) = layers_and_texts(v);
    ops::filter(&mut d, &layers, skip);
    let far = ops::drop_far(&mut d, !v["skip_far"].as_bool().unwrap_or(false));
    Ok((d, far))
}

/// What a tool made: for the map, for the layers panel and as a file to save.
fn result(doc: &Doc, name: &str, decimals: usize, legend: Option<&kmz::Legend>) -> Result<Value> {
    // The two long parts do not depend on each other.
    let (geojson, bytes) = std::thread::scope(|s| {
        let geojson = s.spawn(|| kmz::geojson_text(doc));
        let bytes = kmz::to_kmz(doc, decimals, legend);
        (geojson.join(), bytes)
    });
    Ok(json!({
        "geojson": geojson.map_err(|_| anyhow::anyhow!("the map could not be made"))?,
        "groups": kmz::group_summary(doc),
        "file": download(name, &bytes?),
    }))
}

fn merge(mut a: Value, b: Value) -> Value {
    if let (Some(a), Value::Object(b)) = (a.as_object_mut(), b) {
        a.extend(b);
    }
    a
}

/// The document on the screen: a drawing in its place, or a KMZ with the changes made to it.
fn on_screen(st: &mut State, u: &Upload, v: &Value) -> Result<Doc> {
    if v["transform"].is_object() {
        let t: Transform =
            serde_json::from_value(v["transform"].clone()).context("invalid transform")?;
        let (d, _) = wanted(st, u, v)?;
        return Ok(st.company.dress(ops::cad_to_doc(&d, &t, &u.stem())));
    }
    let ending = u.name.rsplit('.').next().unwrap_or("").to_lowercase();
    if matches!(ending.as_str(), "dwg" | "dxf") {
        let (d, _) = wanted(st, u, v)?;
        let t = locate::locate(&d, &whereabouts(u, v))?
            .transform
            .context("NOT_LOCATED: nothing in the drawing tells where it is")?;
        return Ok(st.company.dress(ops::cad_to_doc(&d, &t, &u.stem())));
    }
    let doc = st.doc(u)?;
    if v["edits"].is_object() {
        let e: kmz::Edits = serde_json::from_value(v["edits"].clone()).context("invalid edits")?;
        return Ok(kmz::apply(&doc, &e).0);
    }
    Ok(st.company.dress(Doc::clone(&doc)))
}

/// What the user said, or the computer knows, about where the drawing is.
fn whereabouts(u: &Upload, v: &Value) -> locate::Input {
    locate::Input {
        reference: v
            .get("reference")
            .and_then(|r| serde_json::from_value(r.clone()).ok()),
        address: s(v, "address"),
        zone: s(v, "zone")
            .and_then(|z| z.parse().ok())
            .or(v["zone"].as_u64().map(|z| z as u8)),
        south: v["south"].as_bool(),
        datum: datum(v, "datum"),
        tolerance_km: v["tolerance_km"].as_f64(),
        force_local: v["local"].as_bool().unwrap_or(false),
        file_name: u.name.clone(),
        recent: serde_json::from_value(v["recent"].clone()).unwrap_or_default(),
        timezone: s(v, "timezone"),
        online: v["online"].as_bool().unwrap_or(true),
    }
}

fn cad_result(st: &mut State, u: &Upload, v: &Value, t: &Transform) -> Result<Value> {
    let (d, far) = wanted(st, u, v)?;
    let doc = st.company.dress(ops::cad_to_doc(&d, t, &u.stem()));
    let c = georef::center(
        &d.entities
            .iter()
            .flat_map(|e| e.pts.iter().copied())
            .collect::<Vec<_>>(),
    );
    let (lat, lon) = t.to_geo(c);
    Ok(merge(
        result(&doc, &format!("{}.kmz", u.stem()), 8, None)?,
        json!({
            "transform": t,
            "far": far,
            "center": [lat, lon],
            "center_m": t.to_metres(c),
        }),
    ))
}

/// Converts one file of a batch to the other format: drawings to KMZ, KMZ to DXF.
fn batch_add(st: &mut State, v: &Value) -> Result<Value> {
    let u = upload(v, "file")?;
    let ending = u.name.rsplit('.').next().unwrap_or("").to_lowercase();
    let (to, bytes, note) = if matches!(ending.as_str(), "kmz" | "kml") {
        let options = serde_json::from_value(v["options"].clone()).unwrap_or_default();
        let doc = kmz::parse(&kml::read_text(&st.save(&u)?)?, &u.stem())?;
        let (text, written) = dxf_out::write(&st.company.dress(doc), &options)?;
        ("dxf", text.into_bytes(), json!({"written": written}))
    } else {
        // Not kept in memory: a batch may have hundreds of drawings.
        let mut d = cad::open(&st.save(&u)?)?;
        let (layers, skip) = layers_and_texts(v);
        ops::filter(&mut d, &layers, skip);
        let rep = locate::locate(&d, &whereabouts(&u, v))?;
        let t = rep
            .transform
            .context("NOT_LOCATED: nothing in the drawing tells where it is")?;
        ops::drop_far(&mut d, !v["skip_far"].as_bool().unwrap_or(false));
        let doc = st.company.dress(ops::cad_to_doc(&d, &t, &u.stem()));
        let zone = format!("{}{}", t.zone, if t.south { "S" } else { "N" });
        (
            "kmz",
            kmz::to_kmz(&doc, 8, None)?,
            json!({"confidence": rep.confidence, "zone": zone, "objects": doc.placemarks.len()}),
        )
    };
    let stem = safe_name(&u.stem());
    let taken = |name: &str| st.batch.iter().any(|b| b.0.eq_ignore_ascii_case(name));
    let name = std::iter::once(format!("{stem}.{to}"))
        .chain((2..).map(|n| format!("{stem} ({n}).{to}")))
        .find(|name| !taken(name))
        .unwrap_or_default();
    let dir = st.dir.join("batch");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(st.batch.len().to_string());
    std::fs::write(&path, &bytes)?;
    st.batch.push((name.clone(), path));
    Ok(merge(json!({"name": name, "size": bytes.len()}), note))
}

pub(crate) fn run(st: &mut State, route: &str, v: Value) -> Result<Value> {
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
            let mut d = Drawing::clone(&*st.drawing(&u)?);
            let (layers, skip) = layers_and_texts(&v);
            ops::filter(&mut d, &layers, skip);
            let rep = locate::locate(&d, &whereabouts(&u, &v))?;
            let out = json!({"report": rep});
            Ok(match &rep.transform {
                Some(t) => merge(out, cad_result(st, &u, &v, t)?),
                None => out,
            })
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
            let doc = st.doc(&u)?;
            if route == "kmz/open" {
                return Ok(json!({
                    "name": doc.name,
                    "size": size,
                    "groups": kmz::group_summary(&doc),
                    "geojson": kmz::geojson_text(&doc),
                    "dropped": doc.dropped,
                    "fields": mapper::field_samples(&doc),
                    "icons": kmz::ICONS.iter().map(|(n, h)| json!({"name": n, "href": h})).collect::<Vec<_>>(),
                }));
            }
            let e: kmz::Edits =
                serde_json::from_value(v["edits"].clone()).context("invalid edits")?;
            let (mut out, rep) = kmz::apply(&doc, &e);
            st.company.sign(&mut out);
            let made = result(
                &out,
                &format!("{}_edited.kmz", u.stem()),
                e.decimals.unwrap_or(7),
                e.legend.as_ref(),
            )?;
            let size_out = made["file"]["size"].clone();
            Ok(merge(
                made,
                json!({"report": rep, "size_in": size, "size_out": size_out}),
            ))
        }
        "map" => {
            let u = upload(&v, "file")?;
            let doc = st.doc(&u)?;
            let rules: mapper::RuleSet =
                serde_json::from_value(v["rules"].clone()).context("invalid rules")?;
            if rules.rules.is_empty() {
                bail!("NO_RULES: create at least one rule");
            }
            let (mut out, counts) = mapper::map(&doc, &rules)?;
            st.company.sign(&mut out);
            Ok(merge(
                result(&out, &format!("{}_mapped.kmz", u.stem()), 8, None)?,
                json!({"counts": counts}),
            ))
        }
        "poles/load" => {
            let cable_upload = upload(&v, "cables")?;
            let cable_doc = st.doc(&cable_upload)?;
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
            let (poles, cities) = poles_and_towns(around)?;
            if poles.is_empty() {
                bail!("NO_POLES: the BDGD has no poles along these cables");
            }
            Ok(
                json!({"lines": lines, "names": names, "poles": poles, "cities": cities, "stops": stops}),
            )
        }
        "poles/area" => {
            // The poles of a place, to draw the cables over them instead of opening a file.
            let area: [f64; 4] = serde_json::from_value(v["area"].clone())
                .context("NO_PLACE: choose a place first")?;
            let (poles, cities) = poles_and_towns(checked_area(area)?)?;
            Ok(json!({"poles": poles, "cities": cities}))
        }
        "poles/route" => {
            // The way along the streets between two clicks. Without one the page draws a straight line.
            let ends: [(f64, f64); 2] = serde_json::from_value(v["ends"].clone())
                .context("NO_PLACE: choose a place first")?;
            let around = route_area(ends);
            let (zone, south) = work_zone(&around);
            let streets = st
                .streets(&around, zone, south)
                .context("OSM_UNAVAILABLE: the streets could not be fetched")?;
            Ok(json!({"line": streets.route(ends[0], ends[1])}))
        }
        "poles/marks" => {
            // The poles someone marked by hand, to compare with the ones found here.
            let doc = st.doc(&upload(&v, "file")?)?;
            let marks: Vec<Value> = doc
                .placemarks
                .iter()
                .filter_map(|placemark| match &placemark.geom {
                    kmz::Geom::Point(p) => {
                        Some(json!({"name": placemark.name, "folder": placemark.group, "at": p}))
                    }
                    _ => None,
                })
                .collect();
            if marks.is_empty() {
                bail!("NO_MARKS: this file has no points");
            }
            Ok(json!({"marks": marks}))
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
                _ => {
                    let mut doc = crate::pole_kmz::document(&title, &cables, &poles, &points, pt);
                    st.company.sign(&mut doc);
                    ("kmz", kmz::to_kmz(&doc, 7, None)?)
                }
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
            let mut rows = pptx::read_rows(&st.save(&data)?)?;
            for row in &mut rows {
                for (key, value) in [
                    ("_company", &st.company.name),
                    ("_responsible", &st.company.responsible),
                    ("_contact", &st.company.contact),
                ] {
                    row.insert(key.into(), value.clone());
                }
            }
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
            Ok(merge(
                result(
                    &st.company.dress(doc),
                    &format!("{}.kmz", u.stem()),
                    8,
                    None,
                )?,
                json!({"message": msg, "zone_step": step}),
            ))
        }
        "homes/towns" => {
            let q = crate::homes::plain(&s(&v, "q").unwrap_or_default());
            if q.trim().chars().count() < 2 {
                return Ok(json!({"towns": []}));
            }
            let mut found: Vec<(u8, u32, String, String)> =
                crate::homes::towns(&crate::bdgd::cache_dir())?
                    .into_iter()
                    .filter_map(|(code, name, uf)| {
                        let text = crate::homes::plain(&format!("{name} {uf}"));
                        let rank = match () {
                            () if crate::homes::plain(&name) == q => 0,
                            () if text.starts_with(q.as_str()) => 1,
                            () if q.split_whitespace().all(|w| text.contains(w)) => 2,
                            () => return None,
                        };
                        Some((rank, code, name, uf))
                    })
                    .collect();
            found.sort_by(|a, b| (a.0, &a.2, &a.3).cmp(&(b.0, &b.2, &b.3)));
            found.truncate(8);
            let towns: Vec<Value> = found
                .into_iter()
                .map(|(_, code, name, uf)| json!({"code": code, "name": name, "uf": uf}))
                .collect();
            Ok(json!({"towns": towns}))
        }
        // By the code of a city, or by a file: then the cities it goes through.
        "homes/open" => {
            let cache = crate::bdgd::cache_dir();
            let mut network = crate::homes::Network::default();
            let mut codes: Vec<u32> =
                serde_json::from_value(v["codes"].clone()).unwrap_or_default();
            if !v["file"].is_null() {
                let doc = st.doc(&upload(&v, "file")?)?;
                for placemark in &doc.placemarks {
                    network_of(&placemark.geom, &mut network);
                }
                if network.lines.is_empty() && network.areas.is_empty() {
                    bail!("NO_NETWORK: the file has no lines or areas");
                }
                codes = crate::homes::towns_of(&network, &cache)?;
            }
            // The same cities and network again, to count what was fetched since.
            let again = v["again"].as_bool().unwrap_or(false);
            if again {
                codes = st.homes.as_ref().map_or(codes, |kept| kept.0.clone());
                network = (*st.homes_network).clone();
            }
            let kept = st.homes.as_ref().filter(|kept| kept.0 == codes && !again);
            let homes = match kept {
                Some((_, kept)) => kept.clone(),
                None => {
                    // The ones before go first: a large city takes a lot of memory.
                    st.homes = None;
                    let homes = Arc::new(crate::homes::open(&codes, &cache)?);
                    st.homes = Some((codes, homes.clone()));
                    homes
                }
            };
            let classes: Vec<Value> = crate::homes::CLASSES
                .iter()
                .map(|(from, color)| json!({"from": from, "color": color}))
                .collect();
            let metres: f64 = network.lines.iter().map(|l| geo::ground_length(l)).sum();
            let out = json!({
                "towns": homes.towns, "census": homes.census, "recent": homes.recent, "classes": classes,
                "network": {"lines": network.lines, "areas": network.areas, "metres": metres},
            });
            st.homes_network = Arc::new(network);
            Ok(out)
        }
        "homes/list" => {
            let (homes, _) = st.homes()?;
            let by: crate::homes::By =
                serde_json::from_value(v["by"].clone()).context("invalid list")?;
            let mut rows = homes.rows(by, &s(&v, "q").unwrap_or_default());
            let total = rows.len();
            let sum: f64 = rows.iter().map(|r| r.tally.total).sum();
            if v["dense"].as_bool() == Some(true) {
                // A handful of homes on a tiny piece of ground is not a dense place.
                let key = |r: &crate::homes::Row| match by {
                    _ if r.tally.total < 10.0 => 0.0,
                    crate::homes::By::Street => {
                        r.tally.total / r.tally.length_m.unwrap_or(0.0).max(50.0)
                    }
                    _ => r.tally.density.unwrap_or(0.0),
                };
                rows.sort_by(|a, b| key(b).total_cmp(&key(a)));
            }
            rows.truncate(v["limit"].as_u64().unwrap_or(200) as usize);
            Ok(json!({"rows": rows, "total": total, "homes": sum}))
        }
        "homes/view" => {
            let (homes, _) = st.homes()?;
            let seen: [f64; 4] = serde_json::from_value(v["box"].clone()).context("invalid box")?;
            let by = serde_json::from_value(v["by"].clone()).context("invalid list")?;
            Ok(json!(homes.view(
                by,
                seen,
                v["zoom"].as_f64().unwrap_or(12.0)
            )))
        }
        "homes/at" => {
            let (homes, _) = st.homes()?;
            let by = serde_json::from_value(v["by"].clone()).context("invalid list")?;
            let at = serde_json::from_value(v["at"].clone()).context("invalid place")?;
            Ok(json!(
                homes
                    .at(by, at)
                    .map(|(id, name)| json!({"id": id, "name": name}))
            ))
        }
        "homes/doors" => {
            let (homes, network) = st.homes()?;
            let seen: [f64; 4] = serde_json::from_value(v["box"].clone()).context("invalid box")?;
            let pick = serde_json::from_value(v["pick"].clone()).context("invalid choice")?;
            let doors = if v["buildings"].as_bool().unwrap_or(false) {
                homes.buildings_of(&pick, &network, seen)
            } else {
                homes.doors_of(&pick, &network, seen)
            };
            Ok(json!({"doors": doors}))
        }
        "homes/count" => {
            let (homes, network) = st.homes()?;
            let pick: crate::homes::Pick =
                serde_json::from_value(v["pick"].clone()).context("invalid choice")?;
            Ok(json!({"tally": homes.count(&pick, &network), "marks": homes.marks(&pick)}))
        }
        "homes/export" => {
            let (homes, network) = st.homes()?;
            let pick: crate::homes::Pick =
                serde_json::from_value(v["pick"].clone()).context("invalid choice")?;
            let title = s(&v, "title").unwrap_or_else(|| "Casas".into());
            let pt = v["lang"].as_str() == Some("pt");
            let (ending, bytes) = if v["format"].as_str() == Some("xlsx") {
                let what = s(&v, "what").unwrap_or_default();
                let sheets = crate::homes::sheets(&homes, &pick, &network, &title, &what, pt);
                ("xlsx", crate::xlsx::workbook(&sheets)?)
            } else {
                let doors = v["doors"].as_bool().unwrap_or(false);
                let mut doc = crate::homes::document(&homes, &pick, &network, &title, doors, pt)?;
                st.company.sign(&mut doc);
                ("kmz", kmz::to_kmz(&doc, 7, None)?)
            };
            Ok(json!({"file": download(&format!("{}.{ending}", safe_name(&title)), &bytes)}))
        }
        "company/set" => {
            st.company = serde_json::from_value(v["company"].clone())
                .context("BAD_COMPANY: this is not a company file")?;
            Ok(json!({}))
        }
        // The changes the layer standard makes to these folders, for the editor to show.
        "company/match" => {
            let groups: Vec<String> =
                serde_json::from_value(v["groups"].clone()).unwrap_or_default();
            let edits: BTreeMap<String, Value> = st
                .company
                .edits(&groups)
                .groups
                .into_iter()
                .map(|(group, e)| {
                    let look = json!({"rename": e.rename, "color": e.color, "icon": e.icon, "width": e.width});
                    (group, look)
                })
                .collect();
            Ok(json!({"edits": edits}))
        }
        "dxf" => {
            let u = upload(&v, "file")?;
            let options: dxf_out::Options =
                serde_json::from_value(v["options"].clone()).unwrap_or_default();
            let (text, written) = dxf_out::write(&on_screen(st, &u, &v)?, &options)?;
            let z = format!("{}{}", written.zone, if written.south { "S" } else { "N" });
            let file = download(&format!("{}_UTM{z}.dxf", u.stem()), text.as_bytes());
            Ok(json!({"written": written, "file": file}))
        }
        "sheet/pdf" => {
            let u = upload(&v, "file")?;
            let options: sheet::Options =
                serde_json::from_value(v["options"].clone()).context("invalid sheet options")?;
            let doc = on_screen(st, &u, &v)?;
            let (bytes, made) = sheet::draw(&doc, &options, &st.company)?;
            let title = if options.title.trim().is_empty() {
                u.stem()
            } else {
                options.title.trim().to_string()
            };
            Ok(
                json!({"made": made, "file": download(&format!("{}.pdf", safe_name(&title)), &bytes)}),
            )
        }
        // What the DXF, or a file of the batch, will have, before it is made.
        "preview" => {
            let u = upload(&v, "file")?;
            let options: dxf_out::Options =
                serde_json::from_value(v["options"].clone()).unwrap_or_default();
            let doc = on_screen(st, &u, &v)?;
            let (_, written) = dxf_out::write(&doc, &options)?;
            let (lon, lat) =
                dxf_out::middle(&doc).context("EMPTY_KMZ: the file has nothing to draw")?;
            let at = geo::sirgas_to_utm(lat, lon, written.zone, written.south, options.datum);
            Ok(json!({
                "geojson": kmz::geojson_text(&doc),
                "groups": kmz::group_summary(&doc),
                "written": written,
                "at": [at.0, at.1],
            }))
        }
        "sheet/preview" => {
            let u = upload(&v, "file")?;
            let options: sheet::Options =
                serde_json::from_value(v["options"].clone()).context("invalid sheet options")?;
            // The company's form shows what it would do before it is saved.
            let trying: Option<Company> = if v["company"].is_object() {
                Some(
                    serde_json::from_value(v["company"].clone())
                        .context("BAD_COMPANY: this is not a company file")?,
                )
            } else {
                None
            };
            let kept = trying.map(|c| std::mem::replace(&mut st.company, c));
            let out = match on_screen(st, &u, &v) {
                Ok(doc) => sheet::preview(&doc, &options, &st.company),
                Err(e) => Err(e),
            };
            if let Some(kept) = kept {
                st.company = kept;
            }
            Ok(json!(out?))
        }
        "batch/start" => {
            st.batch.clear();
            let _ = std::fs::remove_dir_all(st.dir.join("batch"));
            Ok(json!({}))
        }
        "batch/add" => batch_add(st, &v),
        "batch/pack" => {
            if st.batch.is_empty() {
                bail!("NO_FILE: there is nothing to save");
            }
            let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
            for (name, path) in &st.batch {
                // A KMZ is already compressed.
                let how = if name.ends_with(".kmz") {
                    zip::CompressionMethod::Stored
                } else {
                    zip::CompressionMethod::Deflated
                };
                let options = zip::write::SimpleFileOptions::default().compression_method(how);
                z.start_file(name, options)?;
                std::io::copy(&mut std::fs::File::open(path)?, &mut z)?;
            }
            let bytes = z.finish()?.into_inner();
            Ok(json!({"file": download("projetista.zip", &bytes)}))
        }
        _ => bail!("unknown route: {route}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_a_box_of_a_town_at_most() {
        assert!(checked_area([-44.6, -20.1, -44.5, -20.0]).is_ok());
        for (area, code) in [
            ([-44.5, -20.1, -44.6, -20.0], "NO_PLACE"),
            ([-44.6, -95.0, -44.5, -94.9], "NO_PLACE"),
            ([-44.6, f64::NAN, -44.5, -20.0], "NO_PLACE"),
            ([-50.0, -20.1, -44.5, -20.0], "FAR_APART"),
        ] {
            let error = checked_area(area).unwrap_err().to_string();
            assert!(error.starts_with(code), "{error}");
        }
    }

    #[test]
    fn the_streets_between_two_clicks_are_the_same_the_other_way() {
        let (a, b) = ((-44.585, -20.085), (-44.565, -20.065));
        let there = crate::osm::tiles(&route_area([a, b]));
        assert_eq!(there, crate::osm::tiles(&route_area([b, a])));
        // The corners the straight line does not pass by are there too.
        let corner = crate::osm::tiles(&[vec![(-44.585, -20.065)]]);
        assert!(corner.iter().all(|tile| there.contains(tile)));
        // Far apart, only what is along the way.
        assert_eq!(route_area([a, (-44.0, -20.0)]).len(), 1);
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
}
