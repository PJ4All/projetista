// SPDX-License-Identifier: GPL-3.0-or-later
//! A drawing sheet in PDF: the items to scale, UTM grid, north, legend and the
//! company's title block. Everything is vector, so it prints sharp at any size.
//! The satellite picture is left out: its licence does not cover printed copies.

use crate::company::Company;
use crate::geo::{self, Datum};
use crate::kmz::{Doc, Geom};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::io::Write as _;

/// Points of a PDF in a millimetre.
const MM: f64 = 72.0 / 25.4;
const SCALES: [u32; 21] = [
    50, 100, 200, 250, 500, 750, 1000, 1250, 2000, 2500, 5000, 7500, 10_000, 15_000, 20_000,
    25_000, 50_000, 100_000, 250_000, 500_000, 1_000_000,
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize, Serialize, clap::ValueEnum)]
#[value(rename_all = "UPPER")]
pub enum Paper {
    #[default]
    A4,
    A3,
    A2,
    A1,
    A0,
}

impl Paper {
    /// Shorter and longer side, in millimetres.
    fn size(self) -> (f64, f64) {
        match self {
            Paper::A4 => (210.0, 297.0),
            Paper::A3 => (297.0, 420.0),
            Paper::A2 => (420.0, 594.0),
            Paper::A1 => (594.0, 841.0),
            Paper::A0 => (841.0, 1189.0),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Options {
    pub paper: Paper,
    pub portrait: bool,
    /// 1000 for 1:1000; the largest one that fits when not given.
    pub scale: Option<u32>,
    pub datum: Datum,
    pub title: String,
    pub client: String,
    pub number: String,
    pub revision: String,
    pub date: String,
    pub grid: bool,
    pub labels: bool,
    /// Texts of the sheet in Portuguese.
    pub pt: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Made {
    pub scale: u32,
    /// False when the scale asked for leaves part of the drawing out.
    pub fits: bool,
}

// ------------------------------------------------------------------ PDF

/// Widths of Helvetica, from the space to `~`, in thousandths of the size.
const WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

fn text_width(s: &str, size: f64) -> f64 {
    let sum: u32 = s
        .chars()
        .map(|c| match c {
            ' '..='~' => u32::from(WIDTHS[c as usize - 32]),
            'í' | 'ì' => 278,
            _ => 600,
        })
        .sum();
    f64::from(sum) / 1000.0 * size
}

/// The text cut to a width, with "…" at the end when it does not fit.
fn fit_text(s: &str, size: f64, width: f64) -> String {
    if text_width(s, size) <= width {
        return s.to_string();
    }
    let mut out: String = s.to_string();
    while !out.is_empty() && text_width(&out, size) + size > width {
        out.pop();
    }
    out.trim_end().to_string() + "…"
}

fn win_ansi(c: char) -> u8 {
    match c {
        '…' => 0x85,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '–' => 0x96,
        '—' => 0x97,
        '€' => 0x80,
        ' '..='~' | '\u{a0}'..='\u{ff}' => c as u8,
        _ => b'?',
    }
}

/// The page being drawn, measured in millimetres from the bottom left corner.
struct Page {
    out: String,
}

impl Page {
    fn color(&mut self, hex: &str) {
        let part = |i: usize| {
            hex.get(i..i + 2)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .map_or(0.0, |v| f64::from(v) / 255.0)
        };
        let (r, g, b) = (part(1), part(3), part(5));
        let _ = writeln!(self.out, "{r:.3} {g:.3} {b:.3} rg {r:.3} {g:.3} {b:.3} RG");
    }
    fn width(&mut self, mm: f64) {
        let _ = writeln!(self.out, "{:.3} w", mm * MM);
    }
    fn path(&mut self, pts: &[(f64, f64)]) {
        for (i, p) in pts.iter().enumerate() {
            let op = if i == 0 { 'm' } else { 'l' };
            let _ = write!(self.out, "{:.2} {:.2} {op} ", p.0 * MM, p.1 * MM);
        }
    }
    fn line(&mut self, pts: &[(f64, f64)]) {
        self.path(pts);
        self.out.push_str("S\n");
    }
    fn shape(&mut self, pts: &[(f64, f64)]) {
        self.path(pts);
        self.out.push_str("h f\n");
    }
    /// `op` is the painting operator: `S` for the outline, `f` to fill, `W n` to clip.
    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, op: &str) {
        let _ = writeln!(
            self.out,
            "{:.2} {:.2} {:.2} {:.2} re {op}",
            x * MM,
            y * MM,
            w * MM,
            h * MM
        );
    }
    fn dot(&mut self, (x, y): (f64, f64), r: f64) {
        let k = r * 0.5523;
        let v = |x: f64, y: f64| format!("{:.2} {:.2}", x * MM, y * MM);
        let _ = writeln!(
            self.out,
            "{} m {} {} {} c {} {} {} c {} {} {} c {} {} {} c f",
            v(x + r, y),
            v(x + r, y + k),
            v(x + k, y + r),
            v(x, y + r),
            v(x - k, y + r),
            v(x - r, y + k),
            v(x - r, y),
            v(x - r, y - k),
            v(x - k, y - r),
            v(x, y - r),
            v(x + k, y - r),
            v(x + r, y - k),
            v(x + r, y),
        );
    }
    /// Text with its baseline at (x, y), `size` in millimetres, turned by `angle` degrees.
    fn text(&mut self, (x, y): (f64, f64), size: f64, angle: f64, bold: bool, s: &str) {
        let (sin, cos) = angle.to_radians().sin_cos();
        let font = if bold { "FB" } else { "F" };
        let _ = write!(
            self.out,
            "BT /{font} {:.2} Tf {cos:.4} {sin:.4} {:.4} {cos:.4} {:.2} {:.2} Tm <",
            size * MM,
            -sin,
            x * MM,
            y * MM
        );
        for c in s.chars() {
            let _ = write!(self.out, "{:02X}", win_ansi(c));
        }
        self.out.push_str("> Tj ET\n");
    }
}

/// Width and height of a JPEG and its number of colour channels.
fn jpeg_size(b: &[u8]) -> Option<(u16, u16, u8)> {
    if !b.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut at = 2;
    while at + 9 < b.len() {
        if b[at] != 0xff {
            return None;
        }
        let kind = b[at + 1];
        if matches!(kind, 0xc0..=0xc2) {
            let two = |i: usize| u16::from_be_bytes([b[i], b[i + 1]]);
            return Some((two(at + 7), two(at + 5), b[at + 9]));
        }
        at += 2 + usize::from(u16::from_be_bytes([b[at + 2], b[at + 3]]));
    }
    None
}

fn pdf(page: &str, (w, h): (f64, f64), title: &str, logo: Option<&[u8]>) -> Result<Vec<u8>> {
    let mut packed = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    packed.write_all(page.as_bytes())?;
    let packed = packed.finish()?;
    let picture = logo.and_then(|b| Some((b, jpeg_size(b)?)));
    let utf16: String = title.encode_utf16().map(|u| format!("{u:04X}")).collect();
    let font = |name: &str| {
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>")
            .into_bytes()
    };
    let stream = |head: String, body: &[u8]| {
        let mut o = format!("<< {head} /Length {} >>\nstream\n", body.len()).into_bytes();
        o.extend_from_slice(body);
        o.extend_from_slice(b"\nendstream");
        o
    };
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Contents 4 0 R /Resources << /Font << /F 5 0 R /FB 6 0 R >> /ExtGState << /T << /ca 0.25 >> /O << /ca 1 >> >> {} >> >>",
            w * MM,
            h * MM,
            if picture.is_some() { "/XObject << /Logo 8 0 R >>" } else { "" }
        )
        .into_bytes(),
        stream("/Filter /FlateDecode".into(), &packed),
        font("Helvetica"),
        font("Helvetica-Bold"),
        format!("<< /Title <FEFF{utf16}> /Producer (Projetista) >>").into_bytes(),
    ];
    if let Some((bytes, (w, h, channels))) = picture {
        let space = if channels == 1 {
            "DeviceGray"
        } else {
            "DeviceRGB"
        };
        objects.push(stream(
            format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /{space} /BitsPerComponent 8 /Filter /DCTDecode"),
            bytes,
        ));
    }
    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut places = vec![];
    for (i, o) in objects.iter().enumerate() {
        places.push(out.len());
        writeln!(out, "{} 0 obj", i + 1)?;
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let table = out.len();
    write!(out, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1)?;
    for p in places {
        writeln!(out, "{p:010} 00000 n ")?;
    }
    write!(
        out,
        "trailer\n<< /Size {} /Root 1 0 R /Info 7 0 R >>\nstartxref\n{table}\n%%EOF\n",
        objects.len() + 1
    )?;
    Ok(out)
}

// ------------------------------------------------------------------ the sheet

/// 1, 2 or 5 times a power of ten: the first at least as large as `v`.
fn round_step(v: f64) -> f64 {
    let ten = 10f64.powf(v.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .map(|k| k * ten)
        .into_iter()
        .find(|s| *s >= v * 0.999)
        .unwrap_or(ten * 10.0)
}

/// 1234567 -> "1.234.567" in Portuguese, "1,234,567" in English.
fn thousands(v: f64, pt: bool) -> String {
    let digits = format!("{:.0}", v.abs());
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(if pt { '.' } else { ',' });
        }
        out.push(c);
    }
    if v <= -0.5 { format!("-{out}") } else { out }
}

/// The page before it becomes a file.
struct Sheet {
    ops: String,
    /// In millimetres.
    size: (f64, f64),
    title: String,
    logo: Option<Vec<u8>>,
    made: Made,
}

/// The same drawing commands that go in the PDF, for the interface to paint.
#[derive(Debug, Clone, Serialize)]
pub struct Preview {
    pub ops: String,
    /// In points, as the commands.
    pub width: f64,
    pub height: f64,
    pub made: Made,
}

/// Draws the sheet. Returns the PDF and the scale used.
pub fn draw(doc: &Doc, o: &Options, company: &Company) -> Result<(Vec<u8>, Made)> {
    let sheet = compose(doc, o, company)?;
    let bytes = pdf(&sheet.ops, sheet.size, &sheet.title, sheet.logo.as_deref())?;
    Ok((bytes, sheet.made))
}

pub fn preview(doc: &Doc, o: &Options, company: &Company) -> Result<Preview> {
    let sheet = compose(doc, o, company)?;
    Ok(Preview {
        ops: sheet.ops,
        width: sheet.size.0 * MM,
        height: sheet.size.1 * MM,
        made: sheet.made,
    })
}

fn compose(doc: &Doc, o: &Options, company: &Company) -> Result<Sheet> {
    let (lon, lat) =
        crate::dxf_out::middle(doc).context("EMPTY_KMZ: the file has nothing to draw")?;
    let (zone, south) = (geo::zone_of(lon), lat < 0.0);
    let utm = |p: &(f64, f64)| geo::sirgas_to_utm(p.1, p.0, zone, south, o.datum);
    let (mut low, mut high) = ((f64::MAX, f64::MAX), (f64::MIN, f64::MIN));
    for p in &doc.placemarks {
        p.geom.each(&mut |pts| {
            for (e, n) in pts.iter().map(utm) {
                low = (low.0.min(e), low.1.min(n));
                high = (high.0.max(e), high.1.max(n));
            }
        });
    }
    let say = |pt: &'static str, en: &'static str| if o.pt { pt } else { en };

    // The paper: frame as in NBR 10068, with the wide margin to file it at the left.
    let (short, long) = o.paper.size();
    let (w, h) = if o.portrait {
        (short, long)
    } else {
        (long, short)
    };
    let edge = if matches!(o.paper, Paper::A0 | Paper::A1) {
        10.0
    } else {
        7.0
    };
    let (left, block) = (25.0, 34.0);
    let (fw, fh) = (w - left - edge, h - 2.0 * edge);
    let (mx, my, mw, mh) = (left, edge + block, fw, fh - block);
    let need = ((high.0 - low.0).max(1.0), (high.1 - low.1).max(1.0));
    // Metres on the ground to millimetres on the paper.
    let covers = |scale: u32, room: f64| {
        let mm = f64::from(scale) / 1000.0;
        need.0 / mm <= mw - room && need.1 / mm <= mh - room
    };
    let best = SCALES
        .into_iter()
        .find(|s| covers(*s, 24.0))
        .unwrap_or_else(|| (need.0 / (mw - 24.0)).max(need.1 / (mh - 24.0)).ceil() as u32 * 1000);
    let scale = o.scale.filter(|s| *s > 0).unwrap_or(best);
    let mm = f64::from(scale) / 1000.0;
    let centre = ((low.0 + high.0) / 2.0, (low.1 + high.1) / 2.0);
    let (cx, cy) = (mx + mw / 2.0, my + mh / 2.0);
    let place = |(e, n): (f64, f64)| (cx + (e - centre.0) / mm, cy + (n - centre.1) / mm);

    let mut page = Page {
        out: String::from("1 J 1 j\n"),
    };
    page.out.push_str("q\n");
    page.rect(mx, my, mw, mh, "W n");
    let (e0, n0) = (centre.0 - mw / 2.0 * mm, centre.1 - mh / 2.0 * mm);
    if o.grid {
        let step = round_step(50.0 * mm);
        page.width(0.1);
        for upright in [true, false] {
            let (from, room) = if upright { (e0, mw) } else { (n0, mh) };
            let mut v = (from / step).ceil() * step;
            while v < from + room * mm {
                page.color("#c3c8d2");
                let at = (v - from) / mm;
                let label = thousands(v, o.pt);
                if upright {
                    page.line(&[(mx + at, my), (mx + at, my + mh)]);
                    page.color("#5b6270");
                    page.text(
                        (mx + at - 0.6, my + 1.5),
                        1.9,
                        90.0,
                        false,
                        &format!("E {label}"),
                    );
                } else {
                    page.line(&[(mx, my + at), (mx + mw, my + at)]);
                    page.color("#5b6270");
                    page.text(
                        (mx + 1.5, my + at + 0.6),
                        1.9,
                        0.0,
                        false,
                        &format!("N {label}"),
                    );
                }
                v += step;
            }
        }
    }
    // Areas under lines, lines under points.
    for kind in ["polygon", "line", "point"] {
        for p in doc.placemarks.iter().filter(|p| p.geom.kind() == kind) {
            page.color(&p.style.main_hex(kind));
            page.width((p.style.width.unwrap_or(2.0) * 0.14).clamp(0.13, 1.2));
            let place = |p: &(f64, f64)| place(utm(p));
            draw_geometry(&mut page, &p.geom, &place);
        }
    }
    let named = doc.placemarks.iter().filter(|p| !p.name.trim().is_empty());
    // More names than this only cover the drawing.
    if o.labels && named.clone().count() <= 600 {
        page.color("#1f242e");
        for p in named {
            let (at, angle) = match &p.geom {
                Geom::Point(q) => (place(utm(q)), 0.0),
                Geom::Line(line) => {
                    let pts: Vec<_> = line.iter().map(|q| place(utm(q))).collect();
                    let Some(found) = crate::dxf_out::halfway(&pts) else {
                        continue;
                    };
                    found
                }
                _ => continue,
            };
            page.text(
                (at.0 + 1.0, at.1 + 0.8),
                1.9,
                angle,
                false,
                &fit_text(p.name.trim(), 1.9, 45.0),
            );
        }
    }
    page.out.push_str("Q\n");

    legend(
        &mut page,
        doc,
        (mx + mw, my + mh),
        say("LEGENDA", "LEGEND"),
        mh * 0.6,
    );
    north(&mut page, (mx + 11.0, my + mh - 20.0));
    scale_bar(&mut page, (mx + 6.0, my + 6.0), mm, o.pt);

    // Frame and title block.
    page.color("#14161d");
    page.width(0.5);
    page.rect(left, edge, fw, fh, "S");
    page.line(&[(left, my), (left + fw, my)]);
    page.width(0.2);
    let who = (fw * 0.3).min(90.0);
    let facts = (fw * 0.3).min(80.0);
    let (x1, x2) = (left + who, left + fw - facts);
    page.line(&[(x1, edge), (x1, my)]);
    page.line(&[(x2, edge), (x2, my)]);

    // The company.
    let logo = company.jpeg();
    let mut top = my - 5.0;
    if let Some((iw, ih, _)) = logo
        .as_deref()
        .and_then(jpeg_size)
        .filter(|s| s.0 > 0 && s.1 > 0)
    {
        let shrink = ((who - 8.0) / f64::from(iw)).min(14.0 / f64::from(ih));
        let (iw, ih) = (f64::from(iw) * shrink, f64::from(ih) * shrink);
        let _ = writeln!(
            page.out,
            "q {:.2} 0 0 {:.2} {:.2} {:.2} cm /Logo Do Q",
            iw * MM,
            ih * MM,
            (left + 4.0) * MM,
            (my - 3.0 - ih) * MM
        );
        top = my - 3.0 - ih - 4.5;
    }
    for (words, size, bold) in [
        (&company.name, 3.2, true),
        (&company.responsible, 2.3, false),
        (&company.contact, 2.1, false),
    ] {
        if !words.trim().is_empty() {
            page.text(
                (left + 4.0, top),
                size,
                0.0,
                bold,
                &fit_text(words.trim(), size, who - 8.0),
            );
            top -= size + 1.6;
        }
    }

    // The project.
    let cell = |page: &mut Page, x: f64, y: f64, room: f64, key: &str, value: &str, size: f64| {
        page.color("#5b6270");
        page.text((x + 2.5, y + size + 3.0), 1.8, 0.0, false, key);
        page.color("#14161d");
        page.text(
            (x + 2.5, y + 2.4),
            size,
            0.0,
            true,
            &fit_text(value.trim(), size, room - 5.0),
        );
    };
    let title = if o.title.trim().is_empty() {
        &doc.name
    } else {
        &o.title
    };
    let room = x2 - x1;
    cell(
        &mut page,
        x1,
        edge + 21.0,
        room,
        say("PROJETO", "PROJECT"),
        title,
        4.2,
    );
    page.line(&[(x1, edge + 19.0), (x2, edge + 19.0)]);
    cell(
        &mut page,
        x1,
        edge + 9.5,
        room,
        say("CLIENTE", "CLIENT"),
        &o.client,
        3.0,
    );
    page.line(&[(x1, edge + 8.5), (x2, edge + 8.5)]);
    page.color("#5b6270");
    let system = format!(
        "{} · UTM {zone}{}{}",
        o.datum.name(),
        if south { "S" } else { "N" },
        o.datum
            .epsg_utm(zone, south)
            .map(|c| format!(" · EPSG:{c}"))
            .unwrap_or_default()
    );
    page.text(
        (x1 + 2.5, edge + 3.2),
        2.1,
        0.0,
        false,
        &fit_text(&system, 2.1, room - 5.0),
    );

    // Number, revision, scale, date, in two rows.
    let half = facts / 2.0;
    page.line(&[(x2, edge + 17.0), (x2 + facts, edge + 17.0)]);
    page.line(&[(x2 + half, edge), (x2 + half, my)]);
    let shown = format!("1:{}", thousands(f64::from(scale), o.pt));
    for (x, y, key, value) in [
        (x2, 20.5, say("PRANCHA", "SHEET"), &o.number),
        (x2 + half, 20.5, say("REVISÃO", "REVISION"), &o.revision),
        (x2, 3.5, say("ESCALA", "SCALE"), &shown),
        (x2 + half, 3.5, say("DATA", "DATE"), &o.date),
    ] {
        cell(&mut page, x, edge + y, half, key, value, 3.4);
    }
    Ok(Sheet {
        ops: page.out,
        size: (w, h),
        title: title.clone(),
        logo,
        made: Made {
            scale,
            fits: covers(scale, 0.0),
        },
    })
}

fn draw_geometry(page: &mut Page, geom: &Geom, place: &impl Fn(&(f64, f64)) -> (f64, f64)) {
    match geom {
        Geom::Point(p) => page.dot(place(p), 0.75),
        Geom::Line(v) => page.line(&v.iter().map(place).collect::<Vec<_>>()),
        Geom::Polygon(rings) => {
            page.out.push_str("/T gs\n");
            for ring in rings {
                page.path(&ring.iter().map(place).collect::<Vec<_>>());
                page.out.push_str("h ");
            }
            // Even-odd: the inner rings are holes.
            page.out.push_str("B*\n/O gs\n");
        }
        Geom::Multi(parts) => parts.iter().for_each(|g| draw_geometry(page, g, place)),
    }
}

/// The legend, hanging from the top right corner of the map.
fn legend(page: &mut Page, doc: &Doc, (right, top): (f64, f64), title: &str, room: f64) {
    let row = 5.0;
    let all = crate::kmz::first_of_groups(doc);
    let rows = all.len().min(((room - 9.0) / row).max(1.0) as usize);
    let shown = &all[..rows];
    let name = |g: &str| fit_text(g.rsplit(" / ").next().unwrap_or(g), 2.4, 55.0);
    let wide = shown
        .iter()
        .map(|(g, _)| text_width(&name(g), 2.4))
        .fold(text_width(title, 2.4), f64::max)
        + 17.0;
    let high = 9.0 + rows as f64 * row;
    let (x, y) = (right - wide - 4.0, top - high - 4.0);
    page.color("#ffffff");
    page.rect(x, y, wide, high, "f");
    page.color("#14161d");
    page.width(0.2);
    page.rect(x, y, wide, high, "S");
    page.text((x + 3.0, y + high - 5.0), 2.4, 0.0, true, title);
    for (i, (group, first)) in shown.iter().enumerate() {
        let at = y + high - 9.0 - i as f64 * row;
        let kind = first.geom.kind();
        page.color(&first.style.main_hex(kind));
        match kind {
            "point" => page.dot((x + 6.5, at), 1.0),
            "polygon" => {
                page.out.push_str("/T gs\n");
                page.rect(x + 3.0, at - 1.4, 7.0, 2.8, "B");
                page.out.push_str("/O gs\n");
            }
            _ => {
                page.width(0.6);
                page.line(&[(x + 3.0, at), (x + 10.0, at)]);
                page.width(0.2);
            }
        }
        page.color("#14161d");
        page.text((x + 13.0, at - 0.9), 2.4, 0.0, false, &name(group));
    }
}

fn north(page: &mut Page, (x, y): (f64, f64)) {
    page.color("#ffffff");
    page.dot((x, y + 4.0), 8.5);
    page.color("#14161d");
    page.shape(&[(x, y + 9.0), (x - 3.2, y - 1.5), (x, y + 0.8)]);
    page.width(0.25);
    page.line(&[(x, y + 9.0), (x + 3.2, y - 1.5), (x, y + 0.8)]);
    page.text((x - 1.2, y + 9.4), 3.2, 0.0, true, "N");
}

fn scale_bar(page: &mut Page, (x, y): (f64, f64), mm: f64, pt: bool) {
    let step = round_step(10.0 * mm);
    let part = step / mm;
    page.color("#ffffff");
    page.rect(x - 2.0, y - 2.0, part * 4.0 + 16.0, 8.5, "f");
    page.color("#14161d");
    page.width(0.2);
    for i in 0..4 {
        let at = x + f64::from(i) * part;
        page.rect(at, y, part, 1.6, if i % 2 == 0 { "B" } else { "S" });
    }
    for i in [0u32, 2, 4] {
        let v = step * f64::from(i);
        let words = if v >= 10_000.0 {
            format!("{} km", thousands(v / 1000.0, pt))
        } else if step < 1.0 {
            format!("{v:.1} m")
        } else {
            format!("{} m", thousands(v, pt))
        };
        page.text((x + f64::from(i) * part, y + 2.8), 2.0, 0.0, false, &words);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kmz;

    fn doc() -> Doc {
        kmz::parse("<kml><Document><name>Rede São João</name><Folder><name>Postes</name><Placemark><name>P1</name><Point><coordinates>-46.634,-23.5503</coordinates></Point></Placemark></Folder>\
<Folder><name>Cabos</name><Placemark><name>C1</name><LineString><coordinates>-46.634,-23.5503 -46.632,-23.5503</coordinates></LineString></Placemark></Folder></Document></kml>", "x").unwrap()
    }

    #[test]
    fn the_scale_is_the_largest_that_fits() {
        // 204 m: 1:1000 on A4 (265 mm wide) and 1:750 on A3 (388 mm).
        let made = |paper| {
            let o = Options {
                paper,
                ..Default::default()
            };
            draw(&doc(), &o, &Company::default()).unwrap().1
        };
        assert_eq!(made(Paper::A4).scale, 1000);
        assert_eq!(made(Paper::A3).scale, 750);
        assert!(made(Paper::A4).fits);
        let o = Options {
            scale: Some(100),
            ..Default::default()
        };
        assert!(!draw(&doc(), &o, &Company::default()).unwrap().1.fits);
    }

    #[test]
    fn the_file_is_a_pdf_whose_table_points_to_its_objects() {
        let (bytes, _) = draw(
            &doc(),
            &Options {
                grid: true,
                labels: true,
                ..Default::default()
            },
            &Company::default(),
        )
        .unwrap();
        assert!(bytes.starts_with(b"%PDF-1.4") && bytes.ends_with(b"%%EOF\n"));
        let find = |what: &[u8]| bytes.windows(what.len()).position(|w| w == what).unwrap();
        let table = String::from_utf8_lossy(&bytes[find(b"xref\n")..]).to_string();
        for (i, line) in table.lines().skip(3).take(7).enumerate() {
            let at: usize = line[..10].parse().unwrap();
            let head = format!("{} 0 obj", i + 1);
            assert!(bytes[at..].starts_with(head.as_bytes()));
        }
    }

    #[test]
    fn the_preview_is_the_sheet() {
        let o = Options {
            paper: Paper::A3,
            portrait: true,
            ..Default::default()
        };
        let seen = preview(&doc(), &o, &Company::default()).unwrap();
        assert_eq!((seen.width.round(), seen.height.round()), (842.0, 1191.0));
        assert_eq!(
            seen.made.scale,
            draw(&doc(), &o, &Company::default()).unwrap().1.scale
        );
        assert!(seen.ops.contains(" Tj ET"));
    }

    #[test]
    fn steps_and_numbers() {
        assert_eq!(
            [round_step(3.0), round_step(50.0), round_step(51.0)],
            [5.0, 50.0, 100.0]
        );
        assert_eq!(thousands(7394600.2, true), "7.394.600");
        assert_eq!(thousands(950.0, false), "950");
        assert!(text_width(&fit_text("a very long name indeed", 2.0, 12.0), 2.0) <= 12.0);
    }
}
