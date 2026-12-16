// SPDX-License-Identifier: GPL-3.0-or-later
//! CAD drawing reader.
//!
//! DXF (ASCII) is parsed here and DWG by [`crate::dwg`]. Only a DWG that the
//! native reader cannot open is handed to a converter, if one is installed:
//! LibreDWG (`dwg2dxf`) or the free ODA File Converter.

use crate::curves::{self, Pt};
use crate::dwg;
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Point,
    Line,
    Polygon,
    Text,
    Block,
}

#[derive(Debug, Clone)]
pub struct Entity {
    pub kind: Kind,
    pub cad_type: String,
    pub layer: String,
    pub pts: Vec<(f64, f64)>,
    pub text: Option<String>,
    pub block: Option<String>,
    pub attributes: BTreeMap<String, String>,
}

impl Entity {
    pub(crate) fn new(cad_type: &str) -> Self {
        let kind = match cad_type {
            "LINE" | "LWPOLYLINE" | "POLYLINE" | "ARC" | "ELLIPSE" | "SPLINE" => Kind::Line,
            "CIRCLE" => Kind::Polygon,
            "TEXT" | "MTEXT" => Kind::Text,
            "INSERT" => Kind::Block,
            _ => Kind::Point,
        };
        Entity {
            kind,
            cad_type: cad_type.to_string(),
            layer: "0".into(),
            pts: vec![],
            text: None,
            block: None,
            attributes: BTreeMap::new(),
        }
    }

    /// `side` is the z of the extrusion: below zero, the ellipse is mirrored.
    pub(crate) fn set_ellipse(&mut self, c: Pt, axis: Pt, ratio: f64, a: (f64, f64), side: f64) {
        let closed = ((a.1 - a.0).abs() - std::f64::consts::TAU).abs() < 1e-6;
        let ratio = if side < 0.0 { -ratio } else { ratio };
        self.pts = curves::ellipse(c, axis, ratio, a.0, a.1, closed);
        if closed {
            self.kind = Kind::Polygon;
        }
    }
}

/// AutoCAD geographic location (`GEODATA` object), when the drawing has one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GeoData {
    /// Point in drawing units…
    pub design: (f64, f64),
    /// …and the same point in the coordinate system below.
    pub reference: (f64, f64),
    /// Direction of north in drawing coordinates.
    pub north: (f64, f64),
    /// Drawing units -> metres.
    pub unit_scale: f64,
    /// Coordinate system definition (id or XML).
    pub crs: String,
}

#[derive(Debug, Clone, Default)]
pub struct Drawing {
    pub entities: Vec<Entity>,
    pub geodata: Option<GeoData>,
    /// Metres per drawing unit, from `$INSUNITS`, if declared.
    pub unit_metres: Option<f64>,
}

/// Opens a .dxf or .dwg file.
pub fn open(path: &Path) -> Result<Drawing> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if ext != "dxf" && ext != "dwg" {
        bail!(
            "unsupported file type: {} (use .dwg or .dxf)",
            path.display()
        );
    }
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    if ext == "dxf" && !dwg::is_dwg(&bytes) {
        return open_dxf(bytes);
    }
    // A damaged file must never take the whole program down.
    let native = std::panic::catch_unwind(|| dwg::read(&bytes))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("DWG_INVALID: the DWG file is damaged")));
    native.or_else(|e| {
        let dxf = dwg_to_dxf(path).ok_or(e)?;
        open_dxf(std::fs::read(&dxf).with_context(|| format!("reading {}", dxf.display()))?)
    })
}

fn open_dxf(bytes: Vec<u8>) -> Result<Drawing> {
    if bytes.starts_with(b"AutoCAD Binary DXF") {
        bail!("binary DXF is not supported; save the drawing as ASCII DXF");
    }
    // Old DXFs are ANSI_1252; treat non-UTF-8 bytes as Latin-1.
    let text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => e.into_bytes().iter().map(|&b| b as char).collect(),
    };
    Ok(read_dxf(&text))
}

fn oda_path() -> Option<String> {
    if let Ok(p) = std::env::var("ODA_CONVERTER") {
        return Some(p);
    }
    let mut candidates: Vec<PathBuf> = vec![
        "/Applications/ODAFileConverter.app/Contents/MacOS/ODAFileConverter".into(),
        "/usr/bin/ODAFileConverter".into(),
        "/opt/ODAFileConverter/ODAFileConverter".into(),
    ];
    for base in ["C:\\Program Files\\ODA", "C:\\Program Files (x86)\\ODA"] {
        if let Ok(dirs) = std::fs::read_dir(base) {
            for d in dirs.flatten() {
                candidates.push(d.path().join("ODAFileConverter.exe"));
            }
        }
    }
    candidates
        .into_iter()
        .find(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
}

/// Converts with an installed converter: for the rare DWG that the native
/// reader does not open.
fn dwg_to_dxf(dwg: &Path) -> Option<PathBuf> {
    let tmp = std::env::temp_dir().join(format!("projetista-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).ok()?;
    let stem = dwg.file_stem()?.to_string_lossy().to_string();
    let out = tmp.join(format!("{stem}.dxf"));

    // 1) LibreDWG
    if let Ok(st) = Command::new("dwg2dxf")
        .arg("-y")
        .arg("-o")
        .arg(&out)
        .arg(dwg)
        .status()
        && st.success()
        && out.exists()
    {
        return Some(out);
    }
    // 2) ODA File Converter: <in_dir> <out_dir> <version> <type> <recurse> <audit> [filter]
    let oda = oda_path().unwrap_or_else(|| "ODAFileConverter".into());
    let dir = dwg
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let filter = dwg.file_name()?.to_string_lossy().to_string();
    if let Ok(st) = Command::new(&oda)
        .args([dir.as_os_str(), tmp.as_os_str()])
        .args(["ACAD2013", "DXF", "0", "1", &filter])
        .status()
        && st.success()
        && out.exists()
    {
        return Some(out);
    }
    None
}

type Pairs<'a> = [(i32, &'a str)];
/// A vertex and the bulge of the segment after it.
type Bulged = (Pt, f64);

/// ASCII DXF parser (group code / value pairs).
pub fn read_dxf(txt: &str) -> Drawing {
    let mut lines = txt.lines().map(str::trim);
    let mut pairs: Vec<(i32, &str)> = vec![];
    while let (Some(k), Some(v)) = (lines.next(), lines.next()) {
        if let Ok(k) = k.parse() {
            pairs.push((k, v));
        }
    }
    let mut drawing = Drawing {
        unit_metres: header_units(&pairs),
        geodata: read_geodata(&pairs),
        ..Default::default()
    };
    let origins = dynamic_blocks(&pairs);
    let Some(start) = pairs
        .windows(2)
        .position(|w| w[0] == (0, "SECTION") && w[1] == (2, "ENTITIES"))
    else {
        return drawing;
    };
    let ents = &mut drawing.entities;
    // An old-style POLYLINE collects the VERTEX records after it, an INSERT the
    // ATTRIB ones. `keep` is false for what is not in the model space.
    let mut polyline: Option<(Entity, Vec<Bulged>, Extrusion, bool)> = None;
    let mut keep = false;
    for rec in pairs[start + 1..].chunk_by(|_, b| b.0 != 0) {
        let name = rec[0].1;
        match name {
            "ENDSEC" => break,
            "VERTEX" => {
                if let Some((_, v, ..)) = polyline.as_mut()
                    && int(rec, 70) & 16 == 0
                {
                    v.push(((num(rec, 10), num(rec, 20)), num(rec, 42)));
                }
                continue;
            }
            "ATTRIB" => {
                if let Some(e) = ents.last_mut().filter(|e| keep && e.kind == Kind::Block)
                    && let Some(tag) = get(rec, 2)
                {
                    e.attributes
                        .insert(tag.into(), clean_text(get(rec, 1).unwrap_or("")));
                }
                continue;
            }
            _ => {}
        }
        if let Some((e, v, ext, closed)) = polyline.take() {
            push_polyline(ents, e, &v, ext, closed);
        }
        keep = int(rec, 67) == 0 && int(rec, 60) & 1 == 0;
        if !keep {
            continue;
        }
        if name == "POLYLINE" {
            if int(rec, 70) & (16 | 64) != 0 {
                continue; // a 3D mesh, not a line
            }
            let mut e = Entity::new(name);
            e.layer = get(rec, 8).unwrap_or("0").into();
            let closed = int(rec, 70) & 1 == 1;
            let ext = Extrusion::of(rec, num(rec, 30));
            polyline = Some((e, vec![], ext, closed));
        } else if let Some(mut e) = dxf_entity(name, rec) {
            if let Some(o) = e.block.as_ref().and_then(|b| origins.get(b.as_str())) {
                e.block = Some(o.to_string());
            }
            ents.push(e);
        } else {
            keep = false;
        }
    }
    ents.retain(|e| !e.pts.is_empty());
    drawing
}

fn get<'a>(rec: &Pairs<'a>, code: i32) -> Option<&'a str> {
    rec.iter()
        // Embedded objects repeat codes with other meanings.
        .take_while(|p| p.0 != 101)
        .find(|p| p.0 == code)
        .map(|p| p.1)
}

fn num(rec: &Pairs, code: i32) -> f64 {
    get(rec, code).and_then(|v| v.parse().ok()).unwrap_or(0.0)
}

fn int(rec: &Pairs, code: i32) -> i32 {
    get(rec, code).and_then(|v| v.parse().ok()).unwrap_or(0)
}

/// All the values of a code.
fn nums(rec: &Pairs, code: i32) -> Vec<f64> {
    rec.iter()
        .filter(|p| p.0 == code)
        .map(|p| p.1.parse().unwrap_or(0.0))
        .collect()
}

fn points(rec: &Pairs, x: i32) -> Vec<Pt> {
    nums(rec, x).into_iter().zip(nums(rec, x + 10)).collect()
}

/// The plane of an object: its extrusion direction and elevation.
#[derive(Clone, Copy)]
struct Extrusion([f64; 3], f64);

impl Extrusion {
    fn of(rec: &Pairs, z: f64) -> Self {
        let n = get(rec, 210).map(|_| [num(rec, 210), num(rec, 220), num(rec, 230)]);
        Extrusion(n.unwrap_or([0.0, 0.0, 1.0]), z)
    }
    fn to_world(self, pts: Vec<Pt>) -> Vec<Pt> {
        pts.into_iter()
            .map(|p| curves::ocs(self.0, p, self.1))
            .collect()
    }
}

fn push_polyline(
    ents: &mut Vec<Entity>,
    mut e: Entity,
    v: &[(Pt, f64)],
    ext: Extrusion,
    closed: bool,
) {
    e.pts = ext.to_world(curves::bulged(v, closed));
    if closed && e.pts.len() > 2 {
        e.kind = Kind::Polygon;
    }
    ents.push(e);
}

fn dxf_entity(name: &str, rec: &Pairs) -> Option<Entity> {
    let mut e = Entity::new(name);
    e.layer = get(rec, 8).unwrap_or("0").into();
    let p = (num(rec, 10), num(rec, 20));
    let ext = Extrusion::of(rec, num(rec, 30));
    match name {
        "POINT" => e.pts = vec![p],
        "LINE" => e.pts = vec![p, (num(rec, 11), num(rec, 21))],
        "CIRCLE" => e.pts = ext.to_world(curves::arc(p, num(rec, 40), 0.0, 0.0, true)),
        "ARC" => {
            let (a0, a1) = (num(rec, 50).to_radians(), num(rec, 51).to_radians());
            e.pts = ext.to_world(curves::arc(p, num(rec, 40), a0, a1, false));
        }
        "ELLIPSE" => {
            let (axis, angles) = ((num(rec, 11), num(rec, 21)), (num(rec, 41), num(rec, 42)));
            e.set_ellipse(p, axis, num(rec, 40), angles, ext.0[2]);
        }
        "SPLINE" => {
            let ctrl = points(rec, 10);
            e.pts = if ctrl.is_empty() {
                curves::through(&points(rec, 11))
            } else {
                let degree = int(rec, 71).max(0) as usize;
                curves::spline(degree, &nums(rec, 40), &ctrl, &nums(rec, 41))
            };
        }
        "LWPOLYLINE" => {
            let mut v: Vec<(Pt, f64)> = vec![];
            for &(k, x) in rec {
                let x = || x.parse::<f64>().unwrap_or(0.0);
                match (k, v.last_mut()) {
                    (10, _) => v.push(((x(), 0.0), 0.0)),
                    (20, Some(l)) => l.0.1 = x(),
                    (42, Some(l)) => l.1 = x(),
                    _ => {}
                }
            }
            let ext = Extrusion::of(rec, num(rec, 38));
            let closed = int(rec, 70) & 1 == 1;
            let mut one = vec![];
            push_polyline(&mut one, e, &v, ext, closed);
            return one.pop();
        }
        "TEXT" => {
            e.pts = ext.to_world(vec![p]);
            e.text = Some(clean_text(get(rec, 1)?));
        }
        "MTEXT" => {
            // Long texts come in pieces: 3, 3, …, 1.
            let text: String = rec
                .iter()
                .take_while(|p| p.0 != 101)
                .filter(|p| p.0 == 3 || p.0 == 1)
                .map(|p| p.1)
                .collect();
            e.pts = vec![p];
            e.text = Some(clean_mtext(&text));
        }
        "INSERT" => {
            e.pts = ext.to_world(vec![p]);
            e.block = get(rec, 2).map(str::to_string);
        }
        _ => return None,
    }
    Some(e)
}

/// A changed dynamic block is stored as an anonymous copy (`*U12`), with the
/// handle of the block it was made from: copy -> original name.
fn dynamic_blocks<'a>(pairs: &Pairs<'a>) -> HashMap<&'a str, &'a str> {
    let records: Vec<&Pairs> = pairs
        .chunk_by(|_, b| b.0 != 0)
        .filter(|r| r[0].1 == "BLOCK_RECORD")
        .collect();
    let names: HashMap<&str, &str> = records
        .iter()
        .filter_map(|r| Some((get(r, 5)?, get(r, 2)?)))
        .collect();
    records
        .iter()
        .filter_map(|r| {
            let name = get(r, 2).filter(|n| n.starts_with("*U"))?;
            Some((name, *names.get(get(r, 1005)?)?))
        })
        .collect()
}

fn header_units(pairs: &[(i32, &str)]) -> Option<f64> {
    let i = pairs.iter().position(|p| p.0 == 9 && p.1 == "$INSUNITS")?;
    unit_metres(pairs.get(i + 1).filter(|p| p.0 == 70)?.1.parse().ok()?)
}

/// `$INSUNITS` -> metres per drawing unit.
pub(crate) fn unit_metres(code: i32) -> Option<f64> {
    match code {
        1 => Some(0.0254),
        2 => Some(0.3048),
        4 => Some(0.001),
        5 => Some(0.01),
        6 => Some(1.0),
        7 => Some(1000.0),
        14 => Some(0.1),
        _ => None,
    }
}

/// Reads the AutoCAD `GEODATA` object from the OBJECTS section.
fn read_geodata(pairs: &[(i32, &str)]) -> Option<GeoData> {
    let start = pairs.iter().position(|p| p.0 == 0 && p.1 == "GEODATA")?;
    let mut g = GeoData {
        unit_scale: 1.0,
        north: (0.0, 1.0),
        ..Default::default()
    };
    let mut seen = (false, false);
    let mut crs = String::new();
    for &(k, v) in pairs[start + 1..].iter().take_while(|p| p.0 != 0) {
        let n = v.parse::<f64>().unwrap_or(0.0);
        match k {
            10 => {
                g.design.0 = n;
                seen.0 = true;
            }
            20 => g.design.1 = n,
            11 => {
                g.reference.0 = n;
                seen.1 = true;
            }
            21 => g.reference.1 = n,
            12 => g.north.0 = n,
            22 => g.north.1 = n,
            40 => g.unit_scale = if n > 0.0 { n } else { 1.0 },
            301 | 303 => crs.push_str(v),
            _ => {}
        }
    }
    g.crs = crs;
    (seen.0 && seen.1).then_some(g)
}

/// Special characters of TEXT and attributes: `%%d` is °, `%%c` is Ø…
pub(crate) fn clean_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(['%', '\\']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let b = rest.as_bytes();
        if rest.starts_with("%%") && b.len() > 2 {
            let known = match b[2].to_ascii_lowercase() {
                b'd' => Some("°"),
                b'c' => Some("Ø"),
                b'p' => Some("±"),
                b'%' => Some("%"),
                b'u' | b'o' | b'k' => Some(""),
                _ => None,
            };
            if let Some(k) = known {
                out.push_str(k);
                rest = &rest[3..];
                continue;
            }
        } else if let Some(c) = unicode_escape(rest) {
            out.push(c);
            rest = &rest[7..];
            continue;
        }
        out.push_str(&rest[..1]);
        rest = &rest[1..];
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// `\U+00E9` -> é
fn unicode_escape(s: &str) -> Option<char> {
    let hex = s
        .strip_prefix("\\U+")
        .or(s.strip_prefix("\\u+"))?
        .get(..4)?;
    char::from_u32(u32::from_str_radix(hex, 16).ok()?)
}

/// MTEXT without its formatting codes (fonts, heights, colours…).
pub(crate) fn clean_mtext(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(['\\', '{', '}']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if let Some(c) = unicode_escape(rest) {
            out.push(c);
            rest = &rest[7..];
            continue;
        }
        let mut it = rest.chars();
        if it.next() != Some('\\') {
            rest = it.as_str(); // a brace
            continue;
        }
        match it.next() {
            Some('P' | 'X' | 'N' | '~') => out.push(' '),
            Some(c @ ('\\' | '{' | '}')) => out.push(c),
            // Stacked text, such as a fraction: "\S1/2;"
            Some('S') => {
                let (a, b) = it.as_str().split_once(';').unwrap_or((it.as_str(), ""));
                out.push_str(&a.replace(['^', '#'], "/"));
                rest = b;
                continue;
            }
            Some('A' | 'C' | 'c' | 'F' | 'f' | 'H' | 'Q' | 'T' | 'W' | 'p') => {
                // "\H2.5x;": the code ends at the semicolon.
                if let Some((_, b)) = it.as_str().split_once(';') {
                    rest = b;
                    continue;
                }
            }
            _ => {} // \L, \O, \K and their ends
        }
        rest = it.as_str();
    }
    out.push_str(rest);
    let joined = out.split_whitespace().collect::<Vec<_>>().join(" ");
    clean_text(&joined)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_entities() {
        let dxf = "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nLINE\n8\nNET\n10\n1\n20\n2\n11\n3\n21\n4\n\
0\nLWPOLYLINE\n8\nLOT\n70\n1\n10\n0\n20\n0\n10\n10\n20\n0\n10\n10\n20\n10\n\
0\nINSERT\n8\nPOLES\n2\nPOLE\n10\n5\n20\n5\n66\n1\n0\nATTRIB\n2\nHEIGHT\n1\n11\n0\nSEQEND\n\
0\nTEXT\n8\nTX\n10\n1\n20\n1\n11\n9\n21\n9\n1\nRua A\n0\nENDSEC\n0\nEOF\n";
        let d = read_dxf(dxf);
        let e = &d.entities;
        assert_eq!(e.len(), 4);
        assert_eq!(e[0].pts, vec![(1.0, 2.0), (3.0, 4.0)]);
        assert_eq!(e[1].kind, Kind::Polygon);
        assert_eq!(e[2].attributes.get("HEIGHT").unwrap(), "11");
        assert_eq!(e[3].text.as_deref(), Some("Rua A"));
        assert_eq!(e[3].pts, vec![(1.0, 1.0)]);
        assert_eq!(d.unit_metres, Some(0.001));
    }
    #[test]
    fn old_polylines_paper_space_and_bulges() {
        let dxf = "0\nSECTION\n2\nENTITIES\n\
0\nPOLYLINE\n8\nNET\n66\n1\n10\n0\n20\n0\n30\n0\n0\nVERTEX\n10\n5\n20\n5\n0\nVERTEX\n10\n6\n20\n7\n0\nSEQEND\n\
0\nLINE\n8\nFRAME\n67\n1\n10\n1\n20\n2\n11\n3\n21\n4\n\
0\nLWPOLYLINE\n8\nNET\n90\n2\n70\n0\n10\n0\n20\n0\n42\n1\n10\n2\n20\n0\n0\nENDSEC\n0\nEOF\n";
        let e = read_dxf(dxf).entities;
        assert_eq!(e.len(), 2, "the paper space frame is left out");
        assert_eq!(e[0].pts, vec![(5.0, 5.0), (6.0, 7.0)]);
        assert!(e[1].pts.iter().any(|p| (p.1 + 1.0).abs() < 1e-9));
    }
    #[test]
    fn cleans_texts() {
        assert_eq!(clean_text("45%%d  \\U+00C9"), "45°  É");
        assert_eq!(clean_text("100%"), "100%");
        assert_eq!(
            clean_mtext("{\\fArial|b0|i0;\\H2.5x;Rua A\\PN\\U+00BA 10}"),
            "Rua A Nº 10"
        );
        assert_eq!(clean_mtext("\\A1;3\\S1/2; \\\\x"), "31/2 \\x");
    }
    #[test]
    fn reads_geodata() {
        let dxf = "0\nSECTION\n2\nOBJECTS\n0\nGEODATA\n90\n2\n70\n2\n10\n100\n20\n200\n30\n0\n11\n333000\n21\n7394000\n31\n0\n\
12\n0\n22\n1\n40\n1\n303\n<Alias id=\"SIRGAS2000.UTM-23S\"\n301\n/>\n0\nENDSEC\n0\nEOF\n";
        let g = read_dxf(dxf).geodata.unwrap();
        assert_eq!(g.design, (100.0, 200.0));
        assert_eq!(g.reference, (333000.0, 7394000.0));
        assert!(g.crs.contains("UTM-23S"));
    }
}
