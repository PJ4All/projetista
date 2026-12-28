// SPDX-License-Identifier: GPL-3.0-or-later
//! KMZ -> DXF, in UTM metres.
//!
//! It writes the oldest DXF still in use (R12): every CAD program opens it. That
//! version has 256 colours, layer names without spaces, and no accents in names;
//! texts keep theirs (`\U+00E7`). Points become blocks with their fields as
//! attributes, so they can be listed and extracted in the CAD program.

use crate::geo::{self, Datum};
use crate::kmz::{Doc, Geom, Placemark};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Options {
    pub datum: Datum,
    /// Worked out from where the items are when not given.
    pub zone: Option<u8>,
    /// Height of the texts, in metres.
    pub text_m: f64,
    /// Writes the names of lines and areas on the drawing.
    pub labels: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            datum: Datum::default(),
            zone: None,
            text_m: 1.5,
            labels: true,
        }
    }
}

/// What was written, to tell the user.
#[derive(Debug, Clone, Serialize)]
pub struct Written {
    pub zone: u8,
    pub south: bool,
    pub datum: Datum,
    pub epsg: Option<u32>,
    pub layers: usize,
    pub objects: usize,
}

/// The middle of the items, `(lon, lat)`: the median, so a stray one does not move it.
pub fn middle(doc: &Doc) -> Option<(f64, f64)> {
    let mut all: Vec<(f64, f64)> = doc
        .placemarks
        .iter()
        .filter_map(|p| p.geom.first())
        .collect();
    if all.is_empty() {
        return None;
    }
    let half = all.len() / 2;
    let lon = all
        .select_nth_unstable_by(half, |a, b| a.0.total_cmp(&b.0))
        .1
        .0;
    let lat = all
        .select_nth_unstable_by(half, |a, b| a.1.total_cmp(&b.1))
        .1
        .1;
    Some((lon, lat))
}

/// The colour of the AutoCAD table (1–255) closest to `#rrggbb`.
pub fn color_index(hex: &str) -> u8 {
    let part = |i: usize| {
        hex.get(i..i + 2)
            .and_then(|h| u8::from_str_radix(h, 16).ok())
            .map_or(128.0, f64::from)
    };
    let want = [part(1), part(3), part(5)];
    let far = |i: u8| -> f64 {
        let c = table_color(i);
        want.iter()
            .zip(c)
            .zip([0.3, 0.59, 0.11])
            .map(|((a, b), weight)| weight * (a - b).powi(2))
            .sum()
    };
    (1..=255u8)
        .min_by(|a, b| far(*a).total_cmp(&far(*b)))
        .unwrap_or(7)
}

/// The AutoCAD colour table: nine named colours, 24 hues in ten shades, six greys.
fn table_color(i: u8) -> [f64; 3] {
    const NAMED: [[f64; 3]; 9] = [
        [255., 0., 0.],
        [255., 255., 0.],
        [0., 255., 0.],
        [0., 255., 255.],
        [0., 0., 255.],
        [255., 0., 255.],
        [255., 255., 255.],
        [128., 128., 128.],
        [192., 192., 192.],
    ];
    match i {
        0 => [0.; 3],
        1..=9 => NAMED[i as usize - 1],
        10..=249 => {
            let hue = f64::from(i / 10 - 1) * 15.0 / 60.0;
            let value = [255., 165., 127., 76., 38.][(i % 10 / 2) as usize];
            let low = if i % 2 == 1 { 0.5 } else { 0.0 };
            [5.0, 3.0, 1.0].map(|n| {
                let k = (n + hue) % 6.0;
                let share: f64 = 1.0 - k.min(4.0 - k).clamp(0.0, 1.0);
                value * (low + (1.0 - low) * share)
            })
        }
        _ => [[51., 91., 132., 173., 214., 255.][(i - 250) as usize]; 3],
    }
}

fn plain(c: char) -> char {
    match c {
        'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'A',
        'É' | 'È' | 'Ê' | 'Ë' => 'E',
        'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
        'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'O',
        'Ú' | 'Ù' | 'Û' | 'Ü' => 'U',
        'Ç' => 'C',
        'Ñ' => 'N',
        c if c.is_ascii_alphanumeric() || c == '-' || c == '$' => c,
        _ => '_',
    }
}

/// A name R12 accepts: capitals, digits, `-`, `_` and `$`, up to 31 of them.
fn symbol(name: &str, fallback: &str) -> String {
    let s: String = name.to_uppercase().chars().map(plain).take(31).collect();
    let s = s.trim_matches('_');
    if s.is_empty() { fallback } else { s }.to_string()
}

/// The same, different from the ones already taken.
fn unique(name: &str, fallback: &str, taken: &mut HashSet<String>) -> String {
    let base = symbol(name, fallback);
    let mut out = base.clone();
    for n in 2.. {
        if taken.insert(out.clone()) {
            break;
        }
        let end = format!("_{n}");
        out = format!("{}{end}", &base[..base.len().min(31 - end.len())]);
    }
    out
}

/// One line of text, with what is not ASCII written as `\U+XXXX`.
fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    // R12 has no lines longer than 255.
    for c in s.trim().chars() {
        if out.len() > 243 {
            break;
        }
        match c {
            c if c.is_control() => out.push(' '),
            '%' => out.push_str("%%%"),
            ' '..='~' => out.push(c),
            c if (c as u32) < 0x10000 => {
                let _ = write!(out, "\\U+{:04X}", c as u32);
            }
            _ => out.push('?'),
        }
    }
    out
}

struct Layer<'a> {
    name: String,
    /// Fields of its points, with their names as attributes.
    tags: Vec<(&'a str, String)>,
    color: u8,
    items: Vec<&'a Placemark>,
}

struct Writer {
    out: String,
    text_m: f64,
    objects: usize,
}

impl Writer {
    fn pair(&mut self, code: u16, value: impl std::fmt::Display) {
        let _ = writeln!(self.out, "{code}\n{value}");
    }
    fn at(&mut self, (x, y): (f64, f64)) {
        let _ = write!(self.out, "10\n{x:.4}\n20\n{y:.4}\n30\n0.0\n");
    }
    fn start(&mut self, kind: &str, layer: &str) {
        self.pair(0, kind);
        self.pair(8, layer);
    }
    fn polyline(&mut self, layer: &str, pts: &[(f64, f64)], closed: bool) {
        self.start("POLYLINE", layer);
        self.pair(66, 1);
        self.at((0.0, 0.0));
        self.pair(70, u8::from(closed));
        for p in pts {
            self.start("VERTEX", layer);
            self.at(*p);
        }
        self.start("SEQEND", layer);
        self.objects += 1;
    }
    fn label(&mut self, layer: &str, p: (f64, f64), angle: f64, words: &str) {
        self.start("TEXT", layer);
        self.at(p);
        self.pair(40, self.text_m);
        self.pair(1, text(words));
        self.pair(50, format!("{angle:.2}"));
    }
    fn insert(&mut self, layer: &Layer, p: (f64, f64), item: &Placemark) {
        self.start("INSERT", &layer.name);
        self.pair(66, 1);
        self.pair(2, &layer.name);
        self.at(p);
        let t = self.text_m;
        self.attribute(
            &layer.name,
            (p.0 + t * 0.6, p.1 + t * 0.4),
            "NAME",
            &item.name,
            0,
        );
        for (field, tag) in &layer.tags {
            if let Some(value) = item.fields.get(*field) {
                self.attribute(&layer.name, p, tag, value, 1);
            }
        }
        self.start("SEQEND", &layer.name);
        self.objects += 1;
    }
    /// `hidden` is 1 for the attributes that are only data.
    fn attribute(&mut self, layer: &str, p: (f64, f64), tag: &str, value: &str, hidden: u8) {
        self.start("ATTRIB", layer);
        self.at(p);
        self.pair(40, self.text_m);
        self.pair(1, text(value));
        self.pair(2, tag);
        self.pair(70, hidden);
    }
    fn geometry(
        &mut self,
        layer: &Layer,
        item: &Placemark,
        geom: &Geom,
        utm: &impl Fn((f64, f64)) -> (f64, f64),
        labels: bool,
    ) {
        match geom {
            Geom::Point(p) => self.insert(layer, utm(*p), item),
            Geom::Line(line) => {
                let pts: Vec<_> = line.iter().map(|p| utm(*p)).collect();
                self.polyline(&layer.name, &pts, false);
                if labels
                    && !item.name.trim().is_empty()
                    && let Some((p, angle)) = halfway(&pts)
                {
                    self.label(&layer.name, p, angle, &item.name);
                }
            }
            Geom::Polygon(rings) => {
                for (i, ring) in rings.iter().enumerate() {
                    let mut pts: Vec<_> = ring.iter().map(|p| utm(*p)).collect();
                    if pts.len() > 1 && ring.first() == ring.last() {
                        pts.pop();
                    }
                    self.polyline(&layer.name, &pts, true);
                    if i == 0 && labels && !item.name.trim().is_empty() {
                        let n = pts.len() as f64;
                        let sum = pts.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
                        self.label(&layer.name, (sum.0 / n, sum.1 / n), 0.0, &item.name);
                    }
                }
            }
            Geom::Multi(parts) => {
                for (i, part) in parts.iter().enumerate() {
                    self.geometry(layer, item, part, utm, labels && i == 0);
                }
            }
        }
    }
}

/// The point half way along a line and the angle to write there, never upside down.
pub(crate) fn halfway(pts: &[(f64, f64)]) -> Option<((f64, f64), f64)> {
    let mut left = geo::length(pts) / 2.0;
    for w in pts.windows(2) {
        let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
        let step = dx.hypot(dy);
        if step > 0.0 && step >= left {
            let k = left / step;
            let mut angle = dy.atan2(dx).to_degrees();
            if angle > 90.0 {
                angle -= 180.0;
            } else if angle <= -90.0 {
                angle += 180.0;
            }
            return Some(((w[0].0 + k * dx, w[0].1 + k * dy), angle));
        }
        left -= step;
    }
    None
}

/// Writes a document as DXF. One layer per folder, with the colour of its first item.
pub fn write(doc: &Doc, options: &Options) -> Result<(String, Written)> {
    let (lon, lat) = middle(doc).context("EMPTY_KMZ: the file has nothing to draw")?;
    let zone = options
        .zone
        .unwrap_or_else(|| geo::zone_of(lon))
        .clamp(1, 60);
    let south = lat < 0.0;
    let datum = options.datum;
    let utm = |(lon, lat): (f64, f64)| geo::sirgas_to_utm(lat, lon, zone, south, datum);

    // Layers, in the order of the folders.
    let mut items: HashMap<&str, Vec<&Placemark>> = HashMap::new();
    for p in &doc.placemarks {
        items.entry(&p.group).or_default().push(p);
    }
    let mut taken = HashSet::from(["0".to_string()]);
    let layers: Vec<Layer> = doc
        .groups
        .iter()
        .filter_map(|g| {
            let items = items.remove(g.as_str())?;
            let mut used = HashSet::from(["NAME".to_string()]);
            let mut tags: BTreeMap<&str, String> = BTreeMap::new();
            for p in items.iter().filter(|p| p.geom.kind() == "point") {
                for field in p.fields.keys().filter(|k| !k.starts_with('_')) {
                    if !tags.contains_key(field.as_str()) {
                        tags.insert(field, unique(field, "FIELD", &mut used));
                    }
                }
            }
            let last = g.rsplit(" / ").next().unwrap_or(g);
            Some(Layer {
                name: unique(last, "LAYER", &mut taken),
                tags: tags.into_iter().collect(),
                color: color_index(&items[0].style.main_hex(items[0].geom.kind())),
                items,
            })
        })
        .collect();

    let text_m = if options.text_m > 0.0 {
        options.text_m
    } else {
        1.5
    };
    let mut w = Writer {
        out: String::with_capacity(doc.placemarks.len() * 400),
        text_m,
        objects: 0,
    };
    w.out
        .push_str("0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n9\n$INSUNITS\n70\n6\n");
    let (mut low, mut high) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for p in doc.placemarks.iter().filter_map(|p| p.geom.first()) {
        let (e, n) = utm(p);
        low = (low.0.min(e), low.1.min(n));
        high = (high.0.max(e), high.1.max(n));
    }
    for (name, p) in [("$EXTMIN", low), ("$EXTMAX", high)] {
        w.pair(9, name);
        w.at(p);
    }
    w.out.push_str("0\nENDSEC\n0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLTYPE\n70\n1\n0\nLTYPE\n2\nCONTINUOUS\n70\n0\n3\nSolid line\n72\n65\n73\n0\n40\n0.0\n0\nENDTAB\n0\nTABLE\n2\nLAYER\n");
    w.pair(70, layers.len() + 1);
    for (name, color) in
        std::iter::once(("0", 7)).chain(layers.iter().map(|l| (l.name.as_str(), l.color)))
    {
        w.pair(0, "LAYER");
        w.pair(2, name);
        w.pair(70, 0);
        w.pair(62, color);
        w.pair(6, "CONTINUOUS");
    }
    w.out
        .push_str("0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n");
    for layer in layers
        .iter()
        .filter(|l| l.items.iter().any(|p| p.geom.has_point()))
    {
        w.start("BLOCK", "0");
        w.pair(2, &layer.name);
        w.pair(70, 2); // has attributes
        w.at((0.0, 0.0));
        w.pair(3, &layer.name);
        w.start("CIRCLE", "0");
        w.at((0.0, 0.0));
        w.pair(40, text_m * 0.35);
        let tags = std::iter::once(("NAME", 0)).chain(layer.tags.iter().map(|t| (t.1.as_str(), 1)));
        for (tag, hidden) in tags {
            w.start("ATTDEF", "0");
            w.at((text_m * 0.6, text_m * 0.4));
            w.pair(40, text_m);
            w.pair(1, "");
            w.pair(3, tag);
            w.pair(2, tag);
            w.pair(70, hidden);
        }
        w.start("ENDBLK", "0");
    }
    w.out.push_str("0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");
    for layer in &layers {
        for item in &layer.items {
            w.geometry(layer, item, &item.geom, &utm, options.labels);
        }
    }
    w.out.push_str("0\nENDSEC\n0\nEOF\n");
    let written = Written {
        zone,
        south,
        datum,
        epsg: datum.epsg_utm(zone, south),
        layers: layers.len(),
        objects: w.objects,
    };
    Ok((w.out, written))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cad::{self, Kind};
    use crate::kmz;

    const KML: &str = r##"<kml><Document><name>x</name><Folder><name>Postes à vista</name>
<Placemark><name>P1</name><Style><IconStyle><color>ff0000ff</color></IconStyle></Style><ExtendedData><Data name="Código"><value>São 50%</value></Data></ExtendedData><Point><coordinates>-46.634,-23.5503</coordinates></Point></Placemark></Folder>
<Folder><name>Rede</name><Placemark><name>C1</name><LineString><coordinates>-46.634,-23.5503 -46.633,-23.5503</coordinates></LineString></Placemark>
<Placemark><name>Lote</name><Polygon><outerBoundaryIs><LinearRing><coordinates>-46.634,-23.5503 -46.633,-23.5503 -46.633,-23.551 -46.634,-23.5503</coordinates></LinearRing></outerBoundaryIs></Polygon></Placemark></Folder></Document></kml>"##;

    #[test]
    fn the_drawing_comes_back_in_the_same_place() {
        let doc = kmz::parse(KML, "x").unwrap();
        let (dxf, info) = write(&doc, &Options::default()).unwrap();
        assert_eq!((info.zone, info.south, info.epsg), (23, true, Some(31983)));
        assert_eq!((info.layers, info.objects), (2, 3));
        let d = cad::read_dxf(&dxf);
        assert_eq!(d.unit_metres, Some(1.0));
        let pole = d.entities.iter().find(|e| e.kind == Kind::Block).unwrap();
        assert_eq!(pole.layer, "POSTES_A_VISTA");
        assert_eq!(pole.attributes["CODIGO"], "São 50%");
        assert_eq!(pole.attributes["NAME"], "P1");
        let (lat, lon) =
            geo::utm_to_sirgas(pole.pts[0].0, pole.pts[0].1, 23, true, Datum::Sirgas2000);
        assert!(geo::distance(lat, lon, -23.5503, -46.634) < 0.001);
        let area = d.entities.iter().find(|e| e.kind == Kind::Polygon).unwrap();
        assert_eq!(area.pts.len(), 3, "the closing point is not repeated");
    }

    #[test]
    fn another_datum_moves_the_drawing() {
        let doc = kmz::parse(KML, "x").unwrap();
        let options = Options {
            datum: Datum::Sad69,
            ..Default::default()
        };
        let (dxf, info) = write(&doc, &options).unwrap();
        assert_eq!(info.epsg, Some(29183));
        let d = cad::read_dxf(&dxf);
        let p = d.entities[0].pts[0];
        let (lat, lon) = geo::utm_to_sirgas(p.0, p.1, 23, true, Datum::Sad69);
        assert!(geo::distance(lat, lon, -23.5503, -46.634) < 0.001);
    }

    #[test]
    fn names_are_valid_and_never_repeat() {
        let mut taken = HashSet::new();
        let long = "Rede de média tensão com nome muito comprido";
        let (a, b) = (unique(long, "L", &mut taken), unique(long, "L", &mut taken));
        assert_ne!(a, b);
        assert!(a.len() <= 31 && b.len() <= 31);
        assert_eq!(unique("///", "LAYER", &mut taken), "LAYER");
    }

    #[test]
    fn colours_go_to_the_closest_of_the_table() {
        assert_eq!(color_index("#ff0000"), 1);
        assert_eq!(color_index("#0000ff"), 5);
        assert_eq!(color_index("#ffffff"), 7);
        assert_eq!(color_index("#ff7f00"), 30);
    }

    #[test]
    fn labels_are_never_upside_down() {
        let (p, angle) = halfway(&[(10.0, 0.0), (0.0, 0.0)]).unwrap();
        assert_eq!((p, angle), ((5.0, 0.0), 0.0));
    }
}
