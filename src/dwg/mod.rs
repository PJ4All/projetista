// SPDX-License-Identifier: GPL-3.0-or-later
//! Native DWG reader: AutoCAD R13 to 2018 and later (AC1012 to AC1032), with
//! no external converter.
//!
//! It reads what Projetista uses: the model space geometry, layers, blocks and
//! their attributes, texts, drawing units and the geographic location. The
//! format is described in the Open Design Specification for .dwg files and in
//! the sources of GNU LibreDWG (GPL-3.0-or-later).

mod bits;
mod container;

use crate::cad::{Drawing, Entity, GeoData, Kind, clean_mtext, clean_text, unit_metres};
use crate::curves::{self, Pt};
use anyhow::{Result, bail};
use bits::Bits;
use std::collections::{BTreeMap, HashMap};

/// True when the bytes are a DWG file, whatever its extension.
pub fn is_dwg(file: &[u8]) -> bool {
    file.len() > 6 && file.starts_with(b"AC1") && file[3..6].iter().all(u8::is_ascii_digit)
}

pub fn read(file: &[u8]) -> Result<Drawing> {
    if !is_dwg(file) || file.len() < 0x100 {
        bail!("DWG_INVALID: this is not a valid DWG file");
    }
    // AC1015 -> 15 and so on; the numbers grow with the versions.
    let version = match &file[..6] {
        b"AC1012" | b"AC1013" => 12,
        b"AC1014" => 14,
        b"AC1015" => 15,
        b"AC1018" => 18,
        b"AC1021" => 21,
        b"AC1024" => 24,
        b"AC1027" => 27,
        b"AC1032" => 32,
        v => bail!(
            "DWG_VERSION: DWG version {} is not supported",
            String::from_utf8_lossy(v)
        ),
    };
    let s = container::open(file, version)?;
    let mut r = Reader {
        version,
        maintenance: file[0x0b],
        objects: &s.objects,
        map: container::object_map(&s.handles),
        classes: HashMap::new(),
    };
    if r.map.is_empty() {
        bail!("DWG_INVALID: the DWG file has no objects");
    }
    r.classes = r.read_classes(&s.classes);
    let mut d = r.read_objects();
    d.unit_metres = r.read_units(&s.header).and_then(unit_metres);
    Ok(d)
}

struct Reader<'a> {
    version: u8,
    maintenance: u8,
    objects: &'a [u8],
    map: Vec<(u64, usize)>,
    /// Class number -> DXF name.
    classes: HashMap<u16, String>,
}

/// The three streams of an object: data, texts and handles. Before R2007 the
/// texts are in the data stream.
struct Object<'a> {
    version: u8,
    kind: u16,
    handle: u64,
    data: Bits<'a>,
    text: Option<Bits<'a>>,
    refs: Bits<'a>,
}

impl Object<'_> {
    fn t(&mut self) -> String {
        match &mut self.text {
            Some(t) => t.tu(),
            None if self.version >= 21 => String::new(),
            None => self.data.tv(),
        }
    }
    fn h(&mut self) -> u64 {
        self.refs.h(self.handle)
    }
    /// Colour with an index and, since R2004, RGB and names.
    fn cmc(&mut self) {
        self.data.bs();
        if self.version >= 18 {
            self.data.bl();
            let flag = self.data.rc();
            if flag & 1 != 0 {
                self.t();
            }
            if flag & 2 != 0 {
                self.t();
            }
        }
    }
    /// Extrusion direction: one bit when it is the default.
    fn extrusion(&mut self) -> [f64; 3] {
        if self.version >= 15 && self.data.b() {
            [0.0, 0.0, 1.0]
        } else {
            self.data.bd3()
        }
    }
    fn thickness(&mut self) {
        if self.version < 15 || !self.data.b() {
            self.data.bd();
        }
    }
    /// True when some field was outside the object: it is damaged, or not
    /// what this reader expects.
    fn damaged(&self) -> bool {
        self.data.over || self.refs.over || self.text.as_ref().is_some_and(|t| t.over)
    }
}

/// Where an entity is drawn.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Model,
    Paper,
    /// Inside a block, an insert (attributes) or a polyline (vertices).
    Owned(u64),
}

struct Common {
    place: Place,
    layer: u64,
    next: u64,
    visible: bool,
}

/// An entity of the model space, waiting for its layer and block names.
struct Pending {
    e: Entity,
    handle: u64,
    place: Place,
    layer: u64,
    block: u64,
    /// Vertices of an old-style polyline.
    vertices: Option<Vertices>,
}

struct Vertices {
    list: Vec<u64>,
    /// First and last (up to R2000, which link them).
    ends: Option<(u64, u64)>,
    closed: bool,
    ext: [f64; 3],
    z: f64,
}

struct Vertex {
    p: Pt,
    bulge: f64,
    flag: u8,
    next: u64,
}

impl<'a> Reader<'a> {
    /// Opens the object at an offset: its type, handle and streams.
    fn object(&self, at: usize) -> Option<Object<'a>> {
        let v = self.version;
        let mut b = Bits::new(self.objects.get(at..)?);
        let size = b.ms();
        let handle_bits = if v >= 24 { b.umc() as usize } else { 0 };
        let start = at + b.pos / 8;
        let body = self.objects.get(start..start.checked_add(size)?)?;
        let mut data = Bits::new(body);
        let kind = if v >= 24 {
            data.object_type()
        } else {
            data.bs()
        };
        // Where the handles start. R13 and R14 tell it later, in `common`.
        let refs_at = match v {
            24.. => (size * 8).checked_sub(handle_bits)?,
            15..24 => data.rl() as usize,
            _ => 0,
        };
        if refs_at > size * 8 {
            return None;
        }
        let refs = data.at(refs_at);
        let text = if v >= 21 {
            text_stream(&data, refs_at)
        } else {
            None
        };
        let handle = data.h(0);
        (!data.over).then_some(Object {
            version: v,
            kind,
            handle,
            data,
            text,
            refs,
        })
    }

    /// Skips the extended data (XDATA) of an object, returning the handles
    /// stored in it.
    fn extended(o: &mut Object) -> Vec<u64> {
        let mut found = vec![];
        loop {
            let size = o.data.bs() as usize;
            if size == 0 || o.data.over {
                return found;
            }
            o.data.h(0); // application
            let end = o.data.pos + size * 8;
            let mut b = o.data.clone();
            while b.pos < end && !b.over {
                match b.rc() {
                    // text
                    0 if o.version >= 21 => {
                        let n = b.rs() as usize;
                        b.skip(n * 16);
                    }
                    0 => {
                        let n = b.rc() as usize;
                        b.skip(16 + n * 8);
                    }
                    2 => b.skip(8),
                    // layer, entity handle: big-endian, unlike everything else
                    c @ (3 | 5) => {
                        let h = u64::from_be_bytes(std::array::from_fn(|_| b.rc()));
                        if c == 5 {
                            found.push(h);
                        }
                    }
                    4 => {
                        let n = b.rc() as usize;
                        b.skip(n * 8);
                    }
                    10..=15 => b.skip(24 * 8),
                    40..=42 => b.skip(64),
                    70 => b.skip(16),
                    71 => b.skip(32),
                    _ => break,
                }
            }
            o.data.skip(size * 8);
        }
    }

    /// The fields that start every entity.
    fn common(&self, o: &mut Object) -> Common {
        let v = self.version;
        Self::extended(o);
        if o.data.b() {
            // preview image
            let n = if v >= 24 {
                o.data.bll() as usize
            } else {
                o.data.rl() as usize
            };
            o.data.skip(n.saturating_mul(8));
        }
        if v < 15 {
            let at = o.data.rl() as usize;
            o.refs = o.data.at(at);
        }
        let mode = o.data.bb();
        let reactors = o.data.bl() as usize;
        let layer_linetype = v >= 15 || o.data.b();
        let no_dictionary = v >= 18 && o.data.b();
        let no_links = v > 15 || o.data.b();
        if v >= 27 {
            o.data.b();
        }
        let color = o.data.bs();
        let book = v >= 18 && color & 0x4000 != 0;
        if v >= 18 {
            if !book && color & 0x8000 != 0 {
                o.data.bl();
            }
            if color & 0x2000 != 0 {
                o.data.bl();
            }
            if book && color & 0x0100 != 0 {
                o.t();
            }
            if book && color & 0x0200 != 0 {
                o.t();
            }
        }
        o.data.bd(); // line type scale
        let mut flags = [0; 4]; // line type, plot style, material, shadow
        if v >= 15 {
            flags[0] = o.data.bb();
            if v >= 21 {
                flags[2] = o.data.bb();
            }
            flags[1] = o.data.bb();
            if v >= 21 {
                flags[3] = o.data.rc();
            }
        }
        let styles = if v >= 24 {
            (0..3).filter(|_| o.data.b()).count()
        } else {
            0
        };
        let visible = o.data.bs() & 1 == 0;
        if v >= 15 {
            o.data.rc(); // line weight
        }

        // Handles.
        let place = match mode {
            0 => Place::Owned(o.h()),
            1 => Place::Paper,
            _ => Place::Model,
        };
        for _ in 0..reactors {
            if o.refs.over {
                break;
            }
            o.h();
        }
        if !no_dictionary {
            o.h();
        }
        let mut layer = 0;
        if v < 15 {
            layer = o.h();
            if !layer_linetype {
                o.h();
            }
        }
        let mut next = o.handle.wrapping_add(1);
        if !no_links {
            o.h();
            next = o.h();
        }
        if book {
            o.h();
        }
        if v >= 15 {
            layer = o.h();
            for f in [flags[0], flags[2], flags[3], flags[1]] {
                if f == 3 {
                    o.h();
                }
            }
        }
        for _ in 0..styles {
            o.h();
        }
        Common {
            place,
            layer,
            next,
            visible,
        }
    }

    /// The fields that start every table entry: its name and extended handles.
    fn table_entry(&self, o: &mut Object) -> (String, Vec<u64>) {
        let ext = Self::extended(o);
        if self.version < 15 {
            o.data.rl();
        }
        o.data.bl(); // reactors
        if self.version >= 18 {
            o.data.b();
        }
        if self.version >= 27 {
            o.data.b();
        }
        (o.t(), ext)
    }

    fn read_objects(&self) -> Drawing {
        let mut d = Drawing::default();
        let mut layers: HashMap<u64, String> = HashMap::new();
        let mut blocks: HashMap<u64, String> = HashMap::new();
        let mut made_from: HashMap<u64, Vec<u64>> = HashMap::new();
        let mut attributes: HashMap<u64, BTreeMap<String, String>> = HashMap::new();
        let mut vertices: HashMap<u64, Vertex> = HashMap::new();
        let mut pending: Vec<Pending> = vec![];

        for &(_, at) in &self.map {
            let Some(mut o) = self.object(at) else {
                continue;
            };
            let o = &mut o;
            match o.kind {
                49 => {
                    let (name, ext) = self.table_entry(o);
                    blocks.insert(o.handle, name);
                    if !ext.is_empty() {
                        made_from.insert(o.handle, ext);
                    }
                }
                51 => {
                    layers.insert(o.handle, self.table_entry(o).0);
                }
                2 => {
                    let c = self.common(o);
                    let (_, value) = self.text(o);
                    if let (Place::Owned(h), Some((tag, value))) = (c.place, self.tag(o, value))
                        && !o.damaged()
                    {
                        attributes.entry(h).or_default().insert(tag, value);
                    }
                }
                10 | 11 => {
                    let c = self.common(o);
                    let flag = o.data.rc();
                    let p = o.data.bd3();
                    let mut bulge = 0.0;
                    if o.kind == 10 {
                        if o.data.bd() >= 0.0 {
                            o.data.bd();
                        }
                        bulge = o.data.bd();
                    }
                    if !o.damaged() {
                        let p = (p[0], p[1]);
                        let next = c.next;
                        vertices.insert(
                            o.handle,
                            Vertex {
                                p,
                                bulge,
                                flag,
                                next,
                            },
                        );
                    }
                }
                _ => {
                    let class = self.classes.get(&o.kind).map(String::as_str);
                    if class == Some("GEODATA") {
                        d.geodata = d.geodata.take().or_else(|| self.geodata(o));
                    } else if let Some(p) = self.entity(o, class)
                        && !o.damaged()
                    {
                        pending.push(p);
                    }
                }
            }
        }

        let model = |place| match place {
            Place::Model => true,
            Place::Paper => false,
            Place::Owned(h) => blocks
                .get(&h)
                .is_some_and(|b| b.eq_ignore_ascii_case("*Model_Space")),
        };
        for mut p in pending {
            if !model(p.place) {
                continue;
            }
            if let Some(l) = layers.get(&p.layer) {
                p.e.layer = l.clone();
            }
            if p.e.kind == Kind::Block {
                // A changed dynamic block is stored as an anonymous copy (*U12)
                // that points to the block it was made from.
                let name = blocks.get(&p.block).map(String::as_str).unwrap_or("");
                let origin = name
                    .starts_with("*U")
                    .then(|| made_from.get(&p.block))
                    .flatten()
                    .and_then(|h| h.iter().find_map(|h| blocks.get(h)));
                p.e.block = Some(origin.map_or(name, String::as_str).to_string());
                p.e.attributes = attributes.remove(&p.handle).unwrap_or_default();
            }
            if let Some(v) = &p.vertices {
                p.e.pts = join(v, &vertices);
            }
            let ok = |v: &Pt| v.0.is_finite() && v.1.is_finite();
            if !p.e.pts.is_empty() && p.e.pts.iter().all(ok) {
                d.entities.push(p.e);
            }
        }
        d
    }

    /// TEXT and the first half of ATTRIB: insertion point and value.
    fn text(&self, o: &mut Object) -> (Pt, String) {
        if self.version < 15 {
            let z = o.data.bd();
            let p = (o.data.rd(), o.data.rd());
            o.data.skip(128);
            let ext = o.data.bd3();
            for _ in 0..5 {
                o.data.bd();
            }
            let s = o.t();
            for _ in 0..3 {
                o.data.bs();
            }
            return (curves::ocs(ext, p, z), s);
        }
        // A set bit means that the field is absent.
        let absent = o.data.rc();
        let has = |bit: u8| absent & bit == 0;
        let z = if has(1) { o.data.rd() } else { 0.0 };
        let p = (o.data.rd(), o.data.rd());
        if has(2) {
            o.data.dd(p.0);
            o.data.dd(p.1);
        }
        let ext = o.extrusion();
        o.thickness();
        for bit in [4, 8] {
            if has(bit) {
                o.data.rd();
            }
        }
        o.data.rd(); // height
        if has(0x10) {
            o.data.rd();
        }
        let s = o.t();
        for bit in [0x20, 0x40, 0x80] {
            if has(bit) {
                o.data.bs();
            }
        }
        (curves::ocs(ext, p, z), s)
    }

    /// The second half of ATTRIB: the tag, with the value (which is in an
    /// embedded MTEXT when it has several lines).
    fn tag(&self, o: &mut Object, mut value: String) -> Option<(String, String)> {
        if self.version >= 24 {
            o.data.rc();
        }
        if self.version >= 32 && o.data.rc() > 1 {
            // The texts are in their own stream: the MTEXT comes first.
            let long = o.t();
            if value.is_empty() {
                value = clean_mtext(&long);
            }
            // Between the two texts there may be others (annotation data);
            // the tag is the last one.
            let mut tag = o.t();
            while o.text.as_ref().is_some_and(|t| t.left() > 10) {
                let t = o.t();
                if t.is_empty() || o.damaged() {
                    break;
                }
                tag = t;
            }
            return Some((tag, value));
        }
        Some((o.t(), clean_text(&value))).filter(|(t, _)| !t.is_empty())
    }

    fn entity(&self, o: &mut Object, class: Option<&str>) -> Option<Pending> {
        let cad_type = match (o.kind, class) {
            (1, _) => "TEXT",
            (7 | 8, _) => "INSERT",
            (15 | 16, _) => "POLYLINE",
            (17, _) => "ARC",
            (18, _) => "CIRCLE",
            (19, _) => "LINE",
            (27, _) => "POINT",
            (35, _) => "ELLIPSE",
            (36, _) => "SPLINE",
            (44, _) => "MTEXT",
            (77, _) | (_, Some("LWPOLYLINE")) => "LWPOLYLINE",
            _ => return None,
        };
        let c = self.common(o);
        if c.place == Place::Paper || !c.visible {
            return None;
        }
        let v = self.version;
        let mut e = Entity::new(cad_type);
        let (mut block, mut vertices) = (0, None);
        match cad_type {
            "TEXT" => {
                let (p, s) = self.text(o);
                e.pts = vec![p];
                e.text = Some(clean_text(&s));
            }
            "MTEXT" => {
                let p = o.data.bd3();
                e.pts = vec![(p[0], p[1])];
                if v < 21 {
                    // Later versions have the text in its own stream.
                    o.data.bd3();
                    o.data.bd3();
                    o.data.bd();
                    o.data.bd();
                    o.data.bs();
                    o.data.bs();
                    o.data.bd();
                    o.data.bd();
                }
                e.text = Some(clean_mtext(&o.t()));
            }
            "INSERT" => {
                let p = o.data.bd3();
                if v < 15 {
                    o.data.bd3();
                } else {
                    match o.data.bb() {
                        0 => {
                            let x = o.data.rd();
                            o.data.dd(x);
                            o.data.dd(x);
                        }
                        1 => {
                            o.data.dd(1.0);
                            o.data.dd(1.0);
                        }
                        2 => {
                            o.data.rd();
                        }
                        _ => {}
                    }
                }
                o.data.bd(); // rotation
                let ext = o.data.bd3();
                e.pts = vec![curves::ocs(ext, (p[0], p[1]), p[2])];
                block = o.h();
            }
            "POLYLINE" => {
                let (flag, ext, z);
                if o.kind == 15 {
                    flag = o.data.bs();
                    o.data.bs();
                    o.data.bd();
                    o.data.bd();
                    o.thickness();
                    z = o.data.bd();
                    ext = o.extrusion();
                } else {
                    o.data.rc();
                    (flag, ext, z) = (o.data.rc() as u16, [0.0, 0.0, 1.0], 0.0);
                }
                let n = if v >= 18 { o.data.bl() as usize } else { 0 };
                let mut list = vec![];
                let mut ends = None;
                if v >= 18 {
                    while list.len() < n && !o.refs.over {
                        list.push(o.h());
                    }
                } else {
                    ends = Some((o.h(), o.h()));
                }
                let closed = flag & 1 == 1;
                if closed {
                    e.kind = Kind::Polygon;
                }
                vertices = Some(Vertices {
                    list,
                    ends,
                    closed,
                    ext,
                    z,
                });
            }
            "CIRCLE" | "ARC" => {
                let p = o.data.bd3();
                let r = o.data.bd();
                o.thickness();
                let ext = o.extrusion();
                let whole = cad_type == "CIRCLE";
                let (a0, a1) = if whole {
                    (0.0, 0.0)
                } else {
                    (o.data.bd(), o.data.bd())
                };
                e.pts = curves::arc((p[0], p[1]), r, a0, a1, whole)
                    .into_iter()
                    .map(|q| curves::ocs(ext, q, p[2]))
                    .collect();
            }
            "LINE" => {
                if v < 15 {
                    let (a, b) = (o.data.bd3(), o.data.bd3());
                    e.pts = vec![(a[0], a[1]), (b[0], b[1])];
                } else {
                    o.data.b();
                    let x0 = o.data.rd();
                    let x1 = o.data.dd(x0);
                    let y0 = o.data.rd();
                    let y1 = o.data.dd(y0);
                    e.pts = vec![(x0, y0), (x1, y1)];
                }
            }
            "POINT" => {
                let p = o.data.bd3();
                e.pts = vec![(p[0], p[1])];
            }
            "ELLIPSE" => {
                let (c, major, ext) = (o.data.bd3(), o.data.bd3(), o.data.bd3());
                let (ratio, a0, a1) = (o.data.bd(), o.data.bd(), o.data.bd());
                e.set_ellipse((c[0], c[1]), (major[0], major[1]), ratio, (a0, a1), ext[2]);
            }
            "SPLINE" => e.pts = self.spline(o)?,
            _ => {
                let flag = o.data.bs();
                let mut opt = |bit| if flag & bit != 0 { o.data.bd() } else { 0.0 };
                let (_width, z, _thickness) = (opt(4), opt(8), opt(2));
                let ext = if flag & 1 != 0 {
                    o.data.bd3()
                } else {
                    [0.0, 0.0, 1.0]
                };
                let n = o.data.bl() as usize;
                let bulges = if flag & 16 != 0 {
                    o.data.bl() as usize
                } else {
                    0
                };
                if v >= 24 && flag & 1024 != 0 {
                    o.data.bl();
                }
                if flag & 32 != 0 {
                    o.data.bl();
                }
                // Each vertex takes at least 4 bits: a larger count is damage.
                if n > o.data.left() / 4 + 1 || bulges > n {
                    return None;
                }
                let mut list: Vec<(Pt, f64)> = Vec::with_capacity(n);
                for _ in 0..n {
                    let p = match list.last() {
                        Some(&(q, _)) if v >= 15 => (o.data.dd(q.0), o.data.dd(q.1)),
                        _ => (o.data.rd(), o.data.rd()),
                    };
                    list.push((p, 0.0));
                }
                for p in list.iter_mut().take(bulges) {
                    p.1 = o.data.bd();
                }
                let closed = flag & 512 != 0;
                e.pts = curves::bulged(&list, closed)
                    .into_iter()
                    .map(|p| curves::ocs(ext, p, z))
                    .collect();
                if closed && e.pts.len() > 2 {
                    e.kind = Kind::Polygon;
                }
            }
        }
        Some(Pending {
            e,
            handle: o.handle,
            place: c.place,
            layer: c.layer,
            block,
            vertices,
        })
    }

    fn spline(&self, o: &mut Object) -> Option<Vec<Pt>> {
        let mut by_control = o.data.bl() & 1 == 1;
        if self.version >= 27 {
            let flags = o.data.bl();
            let knots = o.data.bl();
            if flags & 1 != 0 {
                by_control = false;
            }
            if knots == 15 {
                by_control = true;
            }
        }
        let degree = o.data.bl() as usize;
        let xy = |p: [f64; 3]| (p[0], p[1]);
        if !by_control {
            o.data.bd();
            o.data.bd3();
            o.data.bd3();
            let n = o.data.bl() as usize;
            if n > o.data.left() / 6 {
                return None;
            }
            let fit: Vec<Pt> = (0..n).map(|_| xy(o.data.bd3())).collect();
            return Some(curves::through(&fit));
        }
        for _ in 0..3 {
            o.data.b();
        }
        o.data.bd();
        o.data.bd();
        let (nk, nc) = (o.data.bl() as usize, o.data.bl() as usize);
        let weighted = o.data.b();
        if nk > o.data.left() / 2 || nc > o.data.left() / 6 {
            return None;
        }
        let knots: Vec<f64> = (0..nk).map(|_| o.data.bd()).collect();
        let (mut ctrl, mut weights) = (vec![], vec![]);
        for _ in 0..nc {
            ctrl.push(xy(o.data.bd3()));
            if weighted {
                weights.push(o.data.bd());
            }
        }
        Some(curves::spline(degree, &knots, &ctrl, &weights))
    }

    /// The geographic location set in AutoCAD.
    fn geodata(&self, o: &mut Object) -> Option<GeoData> {
        Self::extended(o);
        o.data.bl();
        o.data.b();
        if self.version >= 27 {
            o.data.b();
        }
        // Until 2009 the object has another layout, rarely seen.
        if self.version < 24 || o.data.bl() > 10 {
            return None;
        }
        o.data.bs();
        let (design, reference) = (o.data.bd3(), o.data.bd3());
        let scale = o.data.bd();
        o.data.bl();
        o.data.bd();
        o.data.bl();
        o.data.bd3();
        let north = (o.data.rd(), o.data.rd());
        let crs = o.t();
        (!o.damaged()).then_some(GeoData {
            design: (design[0], design[1]),
            reference: (reference[0], reference[1]),
            north,
            unit_scale: if scale > 0.0 { scale } else { 1.0 },
            crs,
        })
    }

    /// Opens the header or classes section: data and texts.
    fn section<'b>(&self, s: &'b [u8]) -> Option<Object<'b>> {
        let mut data = Bits::new(s);
        data.skip(16 * 8); // start mark
        data.rl();
        if self.version >= 32 || (self.version >= 24 && self.maintenance > 3) {
            data.rl();
        }
        let mut text = None;
        if self.version >= 21 {
            let at = data.pos;
            let bits = data.rl() as usize;
            text = text_stream(&data, at + bits);
        }
        let refs = data.clone();
        (!data.over).then_some(Object {
            version: self.version,
            kind: 0,
            handle: 0,
            data,
            text,
            refs,
        })
    }

    fn read_classes(&self, s: &[u8]) -> HashMap<u16, String> {
        let mut out = HashMap::new();
        let Some(mut o) = self.section(s) else {
            return out;
        };
        let end = match self.version {
            18.. => {
                let max = o.data.bs();
                o.data.rs();
                o.data.b();
                max
            }
            _ => u16::MAX,
        };
        let size = u32::from_le_bytes(std::array::from_fn(|i| s[16 + i])) as usize;
        while !o.damaged() && o.data.pos / 8 + 1 < 20 + size {
            let number = o.data.bs();
            o.data.bs();
            o.t();
            o.t();
            let name = o.t();
            o.data.b();
            o.data.bs();
            if self.version >= 18 {
                for _ in 0..5 {
                    o.data.bl();
                }
            }
            if number < 500 || o.damaged() {
                break;
            }
            out.insert(number, name);
            if number >= end {
                break;
            }
        }
        out
    }

    /// `$INSUNITS`, far inside the header variables, which have no index: all
    /// the ones before it are read in order.
    fn read_units(&self, s: &[u8]) -> Option<i32> {
        let v = self.version;
        if v < 15 {
            return None; // it came with AutoCAD 2000
        }
        let mut o = self.section(s)?;
        let o = &mut o;
        // Types: b bit, s short, l long, d double, r raw double, c colour,
        // and, up to R2004 only, t text and h handle (later in other streams).
        let mut skip = |types: &str, from: u8, to: u8| {
            if !(from..=to).contains(&v) {
                return;
            }
            let mut n = 0;
            for c in types.chars() {
                if let Some(digit) = c.to_digit(10) {
                    n = n * 10 + digit;
                    continue;
                }
                for _ in 0..n.max(1) {
                    match c {
                        'b' => _ = o.data.b(),
                        's' => _ = o.data.bs(),
                        'l' => _ = o.data.bl(),
                        'q' => _ = o.data.bll(),
                        'd' => _ = o.data.bd(),
                        'r' => _ = o.data.rd(),
                        'c' => o.cmc(),
                        'H' => _ = o.data.h(0),
                        'h' if v < 21 => _ = o.data.h(0),
                        't' if v < 21 => _ = o.data.tv(),
                        _ => {}
                    }
                }
                n = 0;
            }
        };
        const ALL: u8 = u8::MAX;
        skip("q", 27, ALL);
        skip("4d4t2l", 0, ALL);
        skip("h", 0, 15);
        skip("9b", 0, ALL);
        skip("b", 18, ALL);
        skip("11b8s", 0, ALL);
        skip("3l", 18, ALL);
        skip("19s21dt4l", 0, ALL);
        skip("3l", 18, ALL);
        skip("4lcH5h", 0, ALL);
        skip("h", 21, ALL);
        skip("d", 0, ALL);
        for _ in 0..2 {
            // paper space, then model space
            skip("9d4r10dhhsh18d", 0, ALL);
        }
        skip("2t9d", 0, ALL);
        skip("2dsc", 21, ALL);
        skip("6b3s", 0, ALL);
        skip("s", 21, ALL);
        skip("9dbs4b3c11s2b4sbs", 0, ALL);
        skip("b", 21, ALL);
        skip("b2d", 24, ALL);
        skip("5h2s12h", 0, ALL);
        skip("h", 0, 15);
        skip("2s2t3h", 0, ALL);
        skip("2h", 18, ALL);
        skip("l", 0, ALL);
        let units = o.data.bs() as i32;
        (!o.damaged() && units <= 24).then_some(units)
    }
}

/// The texts of an object (R2007+) end where its handles start: a flag, then
/// the size, both read backwards.
fn text_stream<'a>(data: &Bits<'a>, end: usize) -> Option<Bits<'a>> {
    let flag = end.checked_sub(1)?;
    if !data.at(flag).b() {
        return None;
    }
    let mut at = flag.checked_sub(16)?;
    let mut size = data.at(at).rs() as usize;
    if size & 0x8000 != 0 {
        at = at.checked_sub(16)?;
        size = (size & 0x7fff) | (data.at(at).rs() as usize) << 15;
    }
    Some(data.at(at.checked_sub(size)?))
}

/// The points of an old-style polyline.
fn join(v: &Vertices, all: &HashMap<u64, Vertex>) -> Vec<Pt> {
    let mut list = v.list.clone();
    if let Some((first, last)) = v.ends {
        let mut h = first;
        while let Some(x) = all.get(&h) {
            list.push(h);
            if h == last || list.len() > all.len() {
                break;
            }
            h = x.next;
        }
    }
    let pts: Vec<(Pt, f64)> = list
        .iter()
        .filter_map(|h| all.get(h))
        .filter(|x| x.flag & 16 == 0) // the frame of a fitted curve
        .map(|x| (x.p, x.bulge))
        .collect();
    curves::bulged(&pts, v.closed)
        .into_iter()
        .map(|p| curves::ocs(v.ext, p, v.z))
        .collect()
}
