// SPDX-License-Identifier: GPL-3.0-or-later
//! Counting homes: how many there are in a neighbourhood, a street, a block, any area drawn on the
//! map or along a network, and how close together they are.
//!
//! The homes are the addresses of the 2022 Census (IBGE's CNEFE), one record for each home, shop,
//! school or building site, with the coordinate the census taker noted and the block it is in.

mod ground;
mod out;
mod source;

use crate::bdgd::power::Power;
use ground::Face;
pub use out::{document, sheets};
pub use source::{Sector, towns};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

pub type Pt = (f64, f64);

/// What an address is, as an index in the counts of a [`Tally`].
pub mod kind {
    pub const HOUSE: u8 = 0;
    /// House in a condominium or in a "vila".
    pub const CONDO: u8 = 1;
    pub const FLAT: u8 = 2;
    pub const OTHER_HOME: u8 = 3;
    pub const COLLECTIVE: u8 = 4;
    pub const FARM: u8 = 5;
    pub const SCHOOL: u8 = 6;
    pub const HEALTH: u8 = 7;
    pub const SHOP: u8 = 8;
    /// Being built or renovated.
    pub const SITE: u8 = 9;
    pub const RELIGIOUS: u8 = 10;
    /// Homes on the power network where the Census found nobody.
    pub const NEW: u8 = 11;
    pub const ALL: usize = 12;
}

/// Homes in a hectare from which each class starts, and its colour on the map and in the files.
pub const CLASSES: [(f64, &str); 6] = [
    (0.0, "#fef08a"),
    (10.0, "#fdba4d"),
    (25.0, "#f97316"),
    (50.0, "#dc2626"),
    (100.0, "#9f1239"),
    (200.0, "#4c0519"),
];

pub fn class_of(density: f64) -> usize {
    CLASSES.iter().rposition(|c| density >= c.0).unwrap_or(0)
}

const NONE: u32 = u32::MAX;
/// Metres around the front doors of a block that count as its own: up to the middle of the street.
const EDGE: f64 = 8.0;
/// Most shapes sent to the map at once.
const MOST_SHAPES: usize = 1500;
/// Most front doors sent to the map at once.
const MOST_SPOTS: usize = 4000;
/// Flats at one door that make a building; fewer are houses split in two or three.
const BUILDING: usize = 4;
const MOST_BUILDINGS: usize = 600;

/// One address of the Census. A municipality may have millions, so it is kept small.
#[derive(Debug, Clone, Copy)]
struct Address {
    /// Millionths of a degree, all the detail there is.
    lon: i32,
    lat: i32,
    hood: u32,
    street: u32,
    block: u32,
    sector: u32,
    number: u32,
    /// The side of the block it is on.
    face: u32,
    /// Its share of the homes on the power network nearby, on and off, and of the businesses.
    on: f32,
    off: f32,
    trade: f32,
    kind: u8,
}

impl Address {
    fn at(&self) -> Pt {
        (f64::from(self.lon) / 1e6, f64::from(self.lat) / 1e6)
    }
    fn is_home(&self) -> bool {
        self.kind <= kind::OTHER_HOME
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Town {
    pub code: u32,
    pub name: String,
    pub uf: String,
    pub outline: Vec<Vec<Pt>>,
}

struct Block {
    ring: Vec<Pt>,
    area_ha: f64,
}

/// The addresses of each hood, street or block, together.
#[derive(Default)]
struct Groups {
    order: Vec<u32>,
    starts: Vec<u32>,
}

impl Groups {
    fn new(addresses: &[Address], count: usize, key: impl Fn(&Address) -> u32) -> Self {
        let mut starts = vec![0_u32; count + 1];
        for a in addresses {
            if key(a) != NONE {
                starts[key(a) as usize + 1] += 1;
            }
        }
        for i in 0..count {
            starts[i + 1] += starts[i];
        }
        let mut next = starts.clone();
        let mut order = vec![0; starts[count] as usize];
        for (i, a) in addresses.iter().enumerate() {
            if key(a) != NONE {
                let place = &mut next[key(a) as usize];
                order[*place as usize] = i as u32;
                *place += 1;
            }
        }
        Groups { order, starts }
    }
    fn of(&self, id: u32) -> &[u32] {
        let i = id as usize;
        match (self.starts.get(i), self.starts.get(i + 1)) {
            (Some(&a), Some(&b)) => &self.order[a as usize..b as usize],
            _ => &[],
        }
    }
    fn len(&self) -> usize {
        self.starts.len().saturating_sub(1)
    }
}

/// What there is in a place.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Tally {
    pub addresses: usize,
    /// Houses, flats and the other private homes.
    pub homes: usize,
    /// The homes to show and compare: the ones with the power on, when that is known, or `homes`.
    pub total: f64,
    /// Homes with the power off, and businesses with it on.
    pub off: Option<f64>,
    pub trade: Option<f64>,
    pub houses: usize,
    pub condos: usize,
    pub flats: usize,
    pub other_homes: usize,
    pub collective: usize,
    pub farms: usize,
    pub schools: usize,
    pub health: usize,
    pub shops: usize,
    pub sites: usize,
    pub religious: usize,
    /// Estimated: the homes here by the people in each home of their census sector.
    pub people: f64,
    /// Mean income of who answers for each home, weighted by the homes here.
    pub income: Option<f64>,
    pub blocks: usize,
    pub streets: usize,
    pub area_ha: f64,
    /// Homes in a hectare, for the homes that are in blocks or in the area drawn.
    pub density: Option<f64>,
    /// Metres of the streets chosen, from the first address to the last.
    pub length_m: Option<f64>,
    #[serde(rename = "box")]
    pub bounds: Option<[f64; 4]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum By {
    Hood,
    Street,
    Block,
}

/// What to count.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Pick {
    All,
    Some {
        by: By,
        ids: Vec<u32>,
    },
    /// Everything a search finds.
    Found {
        by: By,
        q: String,
    },
    /// Inside an outline, in degrees.
    Area {
        ring: Vec<Pt>,
    },
    /// Within some metres of the lines of the network, or inside its outlines when it has no line.
    Near {
        reach: f64,
    },
}

/// The lines and outlines of the file that was opened.
#[derive(Debug, Clone, Default)]
pub struct Network {
    pub lines: Vec<Vec<Pt>>,
    pub areas: Vec<Vec<Pt>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub id: u32,
    pub name: String,
    /// The neighbourhood a street or block is in; the town of a neighbourhood when there are many.
    pub place: String,
    #[serde(flatten)]
    pub tally: Tally,
}

/// A neighbourhood or a block on the map.
#[derive(Debug, Clone, Serialize)]
pub struct Shape {
    pub id: u32,
    pub name: String,
    pub rings: Vec<Vec<Pt>>,
    /// Where its name goes.
    pub at: Pt,
    pub homes: f64,
    pub density: f64,
    pub class: usize,
    /// Whether most of its homes are flats.
    pub tall: bool,
}

/// A front door on the map, with everything that shares it.
#[derive(Debug, Clone, Serialize)]
pub struct Door {
    pub at: Pt,
    pub name: String,
    pub homes: usize,
    pub others: usize,
    /// How many of the homes are flats.
    pub flats: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    /// What the shapes are: blocks, or neighbourhoods when it is too far to see the blocks.
    pub by: By,
    pub shapes: Vec<Shape>,
}

/// How a choice is marked on the map.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Marks {
    pub rings: Vec<Vec<Pt>>,
    /// The sides of the blocks along a street.
    pub lines: Vec<Vec<Pt>>,
    /// Places without a block: the countryside.
    pub spots: Vec<Pt>,
}

/// The ground of a neighbourhood.
#[derive(Default)]
struct Hood {
    rings: Vec<Vec<Pt>>,
    at: Pt,
}

/// Every address of one or more municipalities, ready to be counted.
pub struct Homes {
    pub towns: Vec<Town>,
    /// False when the people and the income could not be fetched.
    pub census: bool,
    /// The day the homes on the power network are from, when they are counted.
    pub recent: Option<String>,
    addresses: Vec<Address>,
    /// Name and town.
    hoods: Vec<(String, u32)>,
    /// Name and hood.
    streets: Vec<(String, u32)>,
    blocks: Vec<Block>,
    /// The neighbourhood most of each block is in.
    block_hoods: Vec<u32>,
    /// The lines of each side of a block, and how many addresses it has.
    faces: Vec<(Vec<Vec<Pt>>, u32)>,
    grounds: std::sync::OnceLock<Vec<Hood>>,
    /// People in each home and income, by sector.
    sectors: Vec<(f64, Option<f64>)>,
    by_hood: Groups,
    by_street: Groups,
    by_block: Groups,
    /// Metres in a degree of longitude and of latitude here.
    scale: Pt,
}

/// The box of a municipality.
fn town_box(code: u32, cache: &Path) -> Result<[f64; 4]> {
    crate::cities::lookup(&[code], cache)
        .first()
        .and_then(|c| bounds(c.outline.iter().flatten().copied()))
        .context("NETWORK: the outline of the city could not be fetched")
}

/// The newest count of the homes on the power network, and the bytes to download for it.
pub fn offer(codes: &[u32], cache: &Path) -> Result<crate::bdgd::power::Offer> {
    let mut all: Option<crate::bdgd::power::Offer> = None;
    for &code in codes {
        let one = crate::bdgd::power::offer(code, town_box(code, cache)?, cache)?;
        // Neighbours share a distributor, and so the download.
        all = Some(match all {
            Some(before) if before.bytes >= one.bytes => before,
            _ => one,
        });
    }
    all.context("NO_TOWN: choose a city first")
}

/// Fetches the newest homes on the power network; the next [`open`] counts them.
pub fn fetch_recent(codes: &[u32], cache: &Path) -> Result<()> {
    let result = codes.iter().try_for_each(|&code| {
        crate::bdgd::power::of_town(code, town_box(code, cache)?, cache).map(|_| ())
    });
    crate::bdgd::report("", 0, 0);
    result
}

/// Reads the municipalities, fetching from IBGE what is not in the cache. The homes on the power
/// network are counted when they were fetched before.
pub fn open(codes: &[u32], cache: &Path) -> Result<Homes> {
    let result = open_all(codes, cache);
    crate::bdgd::report("", 0, 0);
    result
}

fn open_all(codes: &[u32], cache: &Path) -> Result<Homes> {
    if codes.is_empty() {
        bail!("NO_TOWN: choose a city first");
    }
    let mut files = Vec::new();
    for &code in codes {
        files.push(source::addresses(code, cache)?);
    }
    let kept = |&code| crate::bdgd::power::kept(code, cache);
    let mut power: Vec<Power> = codes.iter().filter_map(kept).collect();
    if power.len() < codes.len() {
        power.clear(); // one city of 2025 beside one of 2022 would not compare
    }
    let mut builder = Builder {
        census: true,
        ..Default::default()
    };
    for (&code, file) in codes.iter().zip(&files) {
        // The homes can be counted without the people and the income.
        let sectors = source::sectors(code, cache).unwrap_or_else(|error| {
            eprintln!("census: {error:#}");
            builder.census = false;
            HashMap::new()
        });
        // Without the official blocks, they are drawn from the front doors.
        let faces = source::faces(code, cache).unwrap_or_else(|error| {
            eprintln!("blocks: {error:#}");
            Vec::new()
        });
        crate::bdgd::report("homes_read", 0, 0);
        let mut zip = zip::ZipArchive::new(std::fs::File::open(file)?)?;
        builder.read(zip.by_index(0)?, &sectors, faces)?;
    }
    let towns = crate::cities::lookup(codes, cache)
        .into_iter()
        .map(|c| Town {
            code: c.code,
            name: c.name,
            uf: c.uf,
            outline: c.outline,
        })
        .collect();
    builder.finish(towns, power)
}

/// The municipalities a network goes through.
pub fn towns_of(network: &Network, cache: &Path) -> Result<Vec<u32>> {
    let points: Vec<Pt> = network
        .lines
        .iter()
        .chain(&network.areas)
        .flatten()
        .copied()
        .collect();
    let b = bounds(points.iter().copied()).context("NO_CABLES: the file has no lines or areas")?;
    let found = crate::bdgd::municipalities(b)?;
    if found.len() == 1 {
        return Ok(found);
    }
    if found.len() > 60 {
        bail!("TOO_WIDE: the file covers too many cities at once");
    }
    // The box may touch neighbours the network never enters.
    let cities = crate::cities::lookup(&found, cache);
    let mut inside: Vec<(usize, u32)> = cities
        .iter()
        .map(|city| {
            let n = points
                .iter()
                .filter(|p| crate::cities::inside(&city.outline, **p))
                .count();
            (n, city.code)
        })
        .filter(|c| c.0 > 0)
        .collect();
    inside.sort_by(|a, b| b.cmp(a));
    if inside.is_empty() {
        bail!("NO_TOWN: no Brazilian city was found under this file");
    }
    if inside.len() > 12 {
        bail!("TOO_WIDE: the file covers too many cities at once");
    }
    Ok(inside.into_iter().map(|c| c.1).collect())
}

/// Names given a number the first time they are seen.
#[derive(Default)]
struct Names<K> {
    ids: HashMap<K, u32>,
}

impl<K: std::hash::Hash + Eq> Names<K> {
    fn id(&mut self, key: K, new: impl FnOnce()) -> u32 {
        let next = self.ids.len() as u32;
        *self.ids.entry(key).or_insert_with(|| {
            new();
            next
        })
    }
}

#[derive(Default)]
struct Builder {
    census: bool,
    towns: u32,
    addresses: Vec<Address>,
    hoods: Vec<(String, u32)>,
    streets: Vec<(String, u32)>,
    sectors: Vec<(f64, Option<f64>)>,
    hood_ids: Names<(u32, Vec<u8>)>,
    street_ids: Names<(u32, Vec<u8>)>,
    block_ids: Names<(u32, u32)>,
    sector_ids: Names<u64>,
    face_ids: Names<(u32, u32)>,
    faces: Vec<(Vec<Vec<Pt>>, u32)>,
    /// The sides of each block.
    sides: HashMap<u32, Vec<Vec<Pt>>>,
}

impl Builder {
    fn sector(&mut self, code: u64, census: &HashMap<u64, Sector>, usual: f64) -> u32 {
        self.sector_ids.id(code, || {
            let known = census.get(&code).copied().unwrap_or_default();
            let each = if known.homes > 0 {
                f64::from(known.people) / f64::from(known.homes)
            } else {
                usual
            };
            self.sectors.push((each, known.income.map(f64::from)));
        })
    }

    fn read(
        &mut self,
        from: impl Read,
        census: &HashMap<u64, Sector>,
        faces: Vec<Face>,
    ) -> Result<()> {
        let town = self.towns;
        self.towns += 1;
        let (people, homes) = census.values().fold((0_u64, 0_u64), |(p, h), s| {
            (p + u64::from(s.people), h + u64::from(s.homes))
        });
        // For a sector the totals do not have, the town's own mean.
        let usual = if homes > 0 {
            people as f64 / homes as f64
        } else {
            0.0
        };
        let mut csv = source::table(from, false);
        let head = csv.byte_headers()?.clone();
        let find = |name: &str| {
            head.iter()
                .position(|h| h.strip_prefix(b"\xef\xbb\xbf").unwrap_or(h) == name.as_bytes())
                .with_context(|| format!("NO_CENSUS: the address file has no column {name}"))
        };
        let [
            sector,
            block,
            hood,
            title,
            first,
            name,
            number,
            lat,
            lon,
            species,
            dwelling,
            face,
        ] = [
            "COD_SETOR",
            "NUM_QUADRA",
            "DSC_LOCALIDADE",
            "NOM_TIPO_SEGLOGR",
            "NOM_TITULO_SEGLOGR",
            "NOM_SEGLOGR",
            "NUM_ENDERECO",
            "LATITUDE",
            "LONGITUDE",
            "COD_ESPECIE",
            "COD_TIPO_ESPECI",
            "NUM_FACE",
        ]
        .map(find);
        let columns = [
            sector?, block?, hood?, title?, first?, name?, number?, lat?, lon?, species?,
            dwelling?, face?,
        ];
        let mut row = csv::ByteRecord::new();
        while csv.read_byte_record(&mut row)? {
            let [
                sector,
                block,
                hood,
                title,
                first,
                name,
                number,
                lat,
                lon,
                species,
                dwelling,
                face,
            ] = columns.map(|i| row.get(i).unwrap_or_default().trim_ascii());
            let degrees = |text: &[u8]| -> Option<i32> {
                let v: f64 = std::str::from_utf8(text).ok()?.parse().ok()?;
                (v != 0.0 && v.abs() <= 180.0).then(|| (v * 1e6).round() as i32)
            };
            let (Some(lon), Some(lat)) = (degrees(lon), degrees(lat)) else {
                continue;
            };
            let kind = match (species, dwelling) {
                (b"1", b"101") => kind::HOUSE,
                (b"1", b"102") => kind::CONDO,
                (b"1", b"103") => kind::FLAT,
                (b"1", _) => kind::OTHER_HOME,
                (b"2", _) => kind::COLLECTIVE,
                (b"3", _) => kind::FARM,
                (b"4", _) => kind::SCHOOL,
                (b"5", _) => kind::HEALTH,
                (b"6", _) => kind::SHOP,
                (b"7", _) => kind::SITE,
                (b"8", _) => kind::RELIGIOUS,
                _ => continue,
            };
            let count = |text: &[u8]| -> u32 {
                std::str::from_utf8(text)
                    .ok()
                    .and_then(|t| t.parse().ok())
                    .unwrap_or(0)
            };
            let hood = self.hood_ids.id((town, hood.to_vec()), || {
                self.hoods.push((titled(hood), town));
            });
            let whole = [title, first, name]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(&b' ');
            let street = self.street_ids.id((hood, whole.clone()), || {
                self.streets.push((titled(&whole), hood));
            });
            let code = source::sector_code(sector);
            let sector = self.sector(code, census, usual);
            // The countryside has no blocks: the Census writes 0.
            let block = match count(block) {
                0 => NONE,
                n => self.block_ids.id((sector, n), || {}),
            };
            let face = if block == NONE {
                NONE
            } else {
                self.face_ids.id((block, count(face)), || {
                    self.faces.push(Default::default());
                })
            };
            if let Some(face) = self.faces.get_mut(face as usize) {
                face.1 += 1;
            }
            self.addresses.push(Address {
                on: 0.0,
                off: 0.0,
                trade: 0.0,
                face,
                lon,
                lat,
                hood,
                street,
                block,
                sector,
                number: count(number),
                kind,
            });
        }
        for side in faces {
            let sector = self.sector(side.sector, census, usual);
            let block = self.block_ids.id((sector, side.block), || {});
            let face = self.face_ids.id((block, side.face), || {
                self.faces.push(Default::default());
            });
            self.faces[face as usize].0.push(side.line.clone());
            self.sides.entry(block).or_default().push(side.line);
        }
        Ok(())
    }

    fn finish(mut self, towns: Vec<Town>, power: Vec<Power>) -> Result<Homes> {
        if self.addresses.is_empty() {
            bail!("NO_CENSUS: the Census has no addresses here");
        }
        let middle = self.addresses.iter().map(|a| f64::from(a.lat)).sum::<f64>()
            / self.addresses.len() as f64
            / 1e6;
        let scale = (111_320.0 * middle.to_radians().cos(), 110_640.0);
        let doors = Groups::new(&self.addresses, self.block_ids.ids.len(), |a| a.block);
        let sides = std::mem::take(&mut self.sides);
        let blocks = ground_of(&sides, &doors, &self.addresses, scale);
        let recent = power.iter().map(|p| p.date.clone()).max();
        for (town, power) in power.iter().enumerate() {
            self.connect(town as u32, power, &blocks, scale);
        }
        let addresses = self.addresses;
        let by_block = Groups::new(&addresses, blocks.len(), |a| a.block);
        let block_hoods = (0..by_block.len() as u32)
            .map(|id| {
                let ids = by_block.of(id).iter();
                most(ids.map(|&i| addresses[i as usize].hood))
                    .first()
                    .map_or(NONE, |h| h.0)
            })
            .collect();
        Ok(Homes {
            census: self.census,
            recent,
            by_hood: Groups::new(&addresses, self.hoods.len(), |a| a.hood),
            by_street: Groups::new(&addresses, self.streets.len(), |a| a.street),
            by_block,
            towns,
            addresses,
            hoods: self.hoods,
            streets: self.streets,
            blocks,
            block_hoods,
            faces: self.faces,
            grounds: Default::default(),
            sectors: self.sectors,
            scale,
        })
    }

    /// Shares the homes on each pole among the addresses of the Census around it. Where there were
    /// none, they are homes built since: they become an address of their own.
    fn connect(&mut self, town: u32, power: &Power, blocks: &[Block], scale: Pt) {
        /// Metres from a pole to the homes it feeds, and to the farthest one it may.
        const NEAR: f64 = 45.0;
        const FAR: f64 = 120.0;
        type Place = rstar::primitives::GeomWithData<[f64; 2], u32>;
        let flat = |lon: f64, lat: f64| [lon * scale.0, lat * scale.1];
        let tree = |homes: bool| -> rstar::RTree<Place> {
            let wanted = |a: &Address| !homes || a.is_home();
            let places = self.addresses.iter().enumerate().filter(|(_, a)| wanted(a));
            rstar::RTree::bulk_load(
                places
                    .map(|(i, a)| {
                        let p = a.at();
                        Place::new(flat(p.0, p.1), i as u32)
                    })
                    .collect(),
            )
        };
        let (homes, all) = (tree(true), tree(false));
        let known: HashMap<String, u32> = self
            .hoods
            .iter()
            .enumerate()
            .filter(|(_, h)| h.1 == town)
            .map(|(i, h)| (plain(&h.0), i as u32))
            .collect();
        for spot in &power.spots {
            let p = flat(spot.lon, spot.lat);
            let reach = homes.nearest_neighbor(p).map_or(f64::MAX, |n| {
                let g = n.geom();
                (g[0] - p[0]).hypot(g[1] - p[1])
            });
            if spot.on + spot.off > 0 && reach <= FAR {
                let reach = if reach <= NEAR { NEAR } else { reach + 15.0 };
                let near: Vec<u32> = homes
                    .locate_within_distance(p, reach * reach)
                    .map(|n| n.data)
                    .collect();
                let share = |n: u32| (f64::from(n) / near.len() as f64) as f32;
                for &i in &near {
                    let a = &mut self.addresses[i as usize];
                    a.on += share(spot.on);
                    a.off += share(spot.off);
                }
            }
            let Some(nearest) = all.nearest_neighbor(p) else {
                continue;
            };
            let g = nearest.geom();
            let alone = (g[0] - p[0]).hypot(g[1] - p[1]) > FAR;
            if !alone {
                self.addresses[nearest.data as usize].trade += spot.shops as f32;
            }
            if spot.on + spot.off == 0 || reach <= FAR {
                continue;
            }
            // Homes where there were none in 2022.
            let like = self.addresses[nearest.data as usize];
            let vague = matches!(
                spot.hood.as_str(),
                "" | "NA" | "0" | "AREA RURAL" | "ZONA RURAL"
            );
            let hood = match known.get(&plain(&spot.hood)) {
                Some(&id) => id,
                None if vague => like.hood,
                None => {
                    let hoods = &mut self.hoods;
                    let name = spot.hood.as_bytes();
                    self.hood_ids.id((town, name.to_vec()), || {
                        hoods.push((titled(name), town));
                    })
                }
            };
            let streets = &mut self.streets;
            let street = self.street_ids.id((hood, Vec::new()), || {
                streets.push((String::new(), hood));
            });
            let here = (p[0], p[1]);
            let block = blocks.iter().position(|b| {
                let ring: Vec<Pt> = b
                    .ring
                    .iter()
                    .filter(|q| {
                        let q = flat(q.0, q.1);
                        (q[0] - p[0]).abs() < 600.0 && (q[1] - p[1]).abs() < 600.0
                    })
                    .map(|q| (q.0 * scale.0, q.1 * scale.1))
                    .collect();
                ring.len() == b.ring.len() && ring.len() > 2 && ground::distance(&ring, here) < 15.0
            });
            self.addresses.push(Address {
                lon: (spot.lon * 1e6).round() as i32,
                lat: (spot.lat * 1e6).round() as i32,
                hood,
                street,
                block: block.map_or(NONE, |b| b as u32),
                sector: like.sector,
                number: 0,
                face: NONE,
                on: spot.on as f32,
                off: spot.off as f32,
                trade: if alone { spot.shops as f32 } else { 0.0 },
                kind: kind::NEW,
            });
        }
    }
}

/// What appears most, first.
fn most(all: impl Iterator<Item = u32>) -> Vec<(u32, usize)> {
    let mut seen: HashMap<u32, usize> = HashMap::new();
    for one in all {
        *seen.entry(one).or_default() += 1;
    }
    let mut seen: Vec<(u32, usize)> = seen.into_iter().collect();
    seen.sort_by_key(|s| (std::cmp::Reverse(s.1), s.0));
    seen
}

/// The ground of every block: as IBGE drew it, with the lots of the ones it left open, unless the
/// front doors are somewhere else.
fn ground_of(
    sides: &HashMap<u32, Vec<Vec<Pt>>>,
    doors: &Groups,
    addresses: &[Address],
    scale: Pt,
) -> Vec<Block> {
    use rstar::primitives::{GeomWithData, Rectangle};
    let flat = |p: Pt| (p.0 * scale.0, p.1 * scale.1);
    let sides: Vec<Vec<Vec<Pt>>> = (0..doors.len() as u32)
        .map(|id| {
            let lines = sides.get(&id).into_iter().flatten();
            lines
                .map(|line| line.iter().map(|&p| flat(p)).collect())
                .collect()
        })
        .collect();
    let drawn: Vec<(Vec<Pt>, bool)> = sides.iter().map(|s| ground::ring(s)).collect();
    let places: Vec<Vec<Pt>> = (0..doors.len() as u32)
        .map(|id| {
            let ids = doors.of(id).iter();
            let mut at: Vec<Pt> = ids.map(|&i| flat(addresses[i as usize].at())).collect();
            at.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
            at.dedup();
            at
        })
        .collect();
    // The ones that others do not enter: their sides close, or have most of their doors inside.
    let whole = drawn.iter().enumerate().filter(|(i, d)| {
        let within = |p: &&Pt| ground::distance(&d.0, **p) < 3.0;
        d.1 || places[*i].iter().filter(within).count() * 2 >= places[*i].len()
    });
    let whole = rstar::RTree::bulk_load(
        whole
            .filter_map(|(i, d)| {
                let b = bounds(d.0.iter().copied())?;
                let place = Rectangle::from_corners([b[0], b[1]], [b[2], b[3]]);
                Some(GeomWithData::new(place, i))
            })
            .collect(),
    );
    let one = |id: usize| {
        let at = &places[id];
        let (ring, closed) = &drawn[id];
        let mut ring = ring.clone();
        // Of a block that closes, only the houses across its street, well away from it.
        let out: Vec<Pt> = if *closed {
            let away = |d: &&Pt| ground::distance(&ring, **d) > 8.0;
            let out: Vec<Pt> = at.iter().filter(away).copied().collect();
            if out.len() < 3 { Vec::new() } else { out }
        } else {
            at.clone()
        };
        if let (false, Some(b)) = (out.is_empty(), bounds(ring.iter().copied())) {
            let near =
                rstar::AABB::from_corners([b[0] - 40.0, b[1] - 40.0], [b[2] + 40.0, b[3] + 40.0]);
            let others: Vec<&[Pt]> = whole
                .locate_in_envelope_intersecting(near)
                .filter(|o| o.data != id)
                .map(|o| drawn[o.data].0.as_slice())
                .collect();
            // A door noted across the street, in another block, says nothing of this one.
            let free = |d: &Pt| others.iter().all(|o| ground::distance(o, *d) > 0.0);
            let out: Vec<Pt> = out.into_iter().filter(free).collect();
            if let Some(more) = ground::lots(&ring, &sides[id], &out, &others) {
                ring = more;
            }
        }
        let area = crate::geo::area(&ring);
        let near = at.iter().filter(|&&d| ground::distance(&ring, d) < 30.0);
        if area < 100.0 || near.count() * 10 < at.len() * 6 {
            let ids = doors.of(id as u32).iter();
            return outline(ids.map(|&i| addresses[i as usize].at()), scale);
        }
        Block {
            ring: ring
                .into_iter()
                .map(|p| (p.0 / scale.0, p.1 / scale.1))
                .collect(),
            area_ha: area / 1e4,
        }
    };
    let workers = std::thread::available_parallelism().map_or(4, usize::from);
    let ids: Vec<usize> = (0..doors.len()).collect();
    let (one, share) = (&one, ids.len().div_ceil(workers).max(1));
    std::thread::scope(|scope| {
        let work = |ids: &[usize]| ids.iter().map(|&id| one(id)).collect::<Vec<_>>();
        let all: Vec<_> = ids
            .chunks(share)
            .map(|ids| scope.spawn(move || work(ids)))
            .collect();
        all.into_iter()
            .flat_map(|w| w.join().expect("the ground of a block"))
            .collect()
    })
}

impl Homes {
    fn groups(&self, by: By) -> &Groups {
        match by {
            By::Hood => &self.by_hood,
            By::Street => &self.by_street,
            By::Block => &self.by_block,
        }
    }

    /// The homes an address stands for.
    fn worth(&self, a: &Address) -> f64 {
        if self.recent.is_some() {
            f64::from(a.on)
        } else {
            f64::from(u8::from(a.is_home()))
        }
    }

    /// Adds up some addresses.
    fn tally(&self, ids: impl Iterator<Item = u32>) -> Tally {
        let mut counts = [0_usize; kind::ALL];
        let (mut people, mut income, mut with_income) = (0.0, 0.0, 0.0);
        let live = self.recent.is_some();
        let (mut on, mut off, mut trade) = (0.0, 0.0, 0.0);
        // For each block: its addresses here, and the homes to compare among them.
        let mut blocks: HashMap<u32, (u32, f64)> = HashMap::new();
        let mut streets = std::collections::HashSet::new();
        let mut around = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for id in ids {
            let a = &self.addresses[id as usize];
            counts[a.kind as usize] += 1;
            streets.insert(a.street);
            around = [
                around[0].min(a.lon),
                around[1].min(a.lat),
                around[2].max(a.lon),
                around[3].max(a.lat),
            ];
            on += f64::from(a.on);
            off += f64::from(a.off);
            trade += f64::from(a.trade);
            if a.is_home() {
                let (each, earns) = self.sectors[a.sector as usize];
                people += each;
                if let Some(value) = earns {
                    income += value;
                    with_income += 1.0;
                }
            }
            if a.block != NONE {
                let here = blocks.entry(a.block).or_default();
                here.0 += 1;
                here.1 += self.worth(a);
            }
        }
        // A block that is only partly here gives only that part of its ground.
        let (mut area_ha, mut inside) = (0.0, 0.0);
        for (&block, &(here, homes)) in &blocks {
            let share = f64::from(here) / self.by_block.of(block).len() as f64;
            area_ha += self.blocks[block as usize].area_ha * share;
            inside += homes;
        }
        let n = |k: u8| counts[k as usize];
        let addresses: usize = counts.iter().sum();
        let homes: usize = counts[..=kind::OTHER_HOME as usize].iter().sum();
        Tally {
            addresses: addresses - n(kind::NEW),
            homes,
            total: if live { on } else { homes as f64 },
            off: live.then_some(off),
            trade: live.then_some(trade),
            houses: n(kind::HOUSE),
            condos: n(kind::CONDO),
            flats: n(kind::FLAT),
            other_homes: n(kind::OTHER_HOME),
            collective: n(kind::COLLECTIVE),
            farms: n(kind::FARM),
            schools: n(kind::SCHOOL),
            health: n(kind::HEALTH),
            shops: n(kind::SHOP),
            sites: n(kind::SITE),
            religious: n(kind::RELIGIOUS),
            people,
            income: (with_income > 0.0).then_some(income / with_income),
            blocks: blocks.len(),
            streets: streets.len(),
            area_ha,
            density: (area_ha > 0.0).then_some(inside / area_ha),
            length_m: None,
            bounds: (addresses > 0).then(|| around.map(|v| f64::from(v) / 1e6)),
        }
    }

    pub fn count(&self, pick: &Pick, network: &Network) -> Tally {
        let mut tally = self.tally(self.chosen(pick, network).into_iter());
        match pick {
            Pick::All => tally.bounds = self.built_up().or(tally.bounds),
            Pick::Some {
                by: By::Street,
                ids,
            } => tally.length_m = Some(ids.iter().map(|&id| self.street_length(id)).sum()),
            Pick::Found { by: By::Street, q } => {
                let ids = self.find(By::Street, q);
                tally.length_m = Some(ids.iter().map(|&id| self.street_length(id)).sum());
            }
            Pick::Area { ring } => {
                let flat: Vec<Pt> = ring.iter().map(|&p| self.flat(p)).collect();
                tally.area_ha = crate::geo::area(&flat) / 1e4;
                tally.density = (tally.area_ha > 0.0).then_some(tally.total / tally.area_ha);
            }
            _ => {}
        }
        tally
    }

    /// The box around the town itself: the blocks, without the 2% farthest on each side.
    fn built_up(&self) -> Option<[f64; 4]> {
        let middle = |key: fn(&Address) -> i32| {
            let mut values: Vec<i32> = self
                .addresses
                .iter()
                .filter(|a| a.block != NONE)
                .map(key)
                .collect();
            let (n, cut) = (values.len(), values.len() / 50);
            if values.is_empty() {
                return None;
            }
            let low = *values.select_nth_unstable(cut).1;
            let high = *values.select_nth_unstable(n - 1 - cut).1;
            Some((f64::from(low) / 1e6, f64::from(high) / 1e6))
        };
        let ((w, e), (s, n)) = (middle(|a| a.lon)?, middle(|a| a.lat)?);
        Some([w, s, e, n])
    }

    /// What to draw over the map for a choice.
    pub fn marks(&self, pick: &Pick) -> Marks {
        let (by, ids) = match pick {
            Pick::Some { by, ids } => (*by, ids.clone()),
            Pick::Found { by, q } => (*by, self.find(*by, q)),
            _ => return Marks::default(),
        };
        let mut marks = Marks::default();
        let mut spots = std::collections::BTreeSet::new();
        for id in ids {
            let ids = self.groups(by).of(id);
            match by {
                By::Hood => marks
                    .rings
                    .extend(self.grounds()[id as usize].rings.clone()),
                By::Block => marks.rings.extend(self.block_ring(id).map(<[Pt]>::to_vec)),
                By::Street => {
                    for (face, here) in most(ids.iter().map(|&i| self.addresses[i as usize].face)) {
                        // The odd address of a corner does not make the other street this one.
                        if let Some((lines, all)) = self.faces.get(face as usize)
                            && here * 2 >= *all as usize
                        {
                            marks.lines.extend(lines.iter().cloned());
                        }
                    }
                }
            }
            for a in ids.iter().map(|&i| &self.addresses[i as usize]) {
                if a.block == NONE && spots.len() < MOST_SPOTS {
                    spots.insert((a.lon, a.lat));
                }
            }
        }
        let degrees = |p: (i32, i32)| (f64::from(p.0) / 1e6, f64::from(p.1) / 1e6);
        marks.spots = spots.into_iter().map(degrees).collect();
        marks
    }

    /// The ground of every neighbourhood, drawn the first time it is needed.
    fn grounds(&self) -> &[Hood] {
        self.grounds.get_or_init(|| {
            let mut blocks: Vec<Vec<Vec<Pt>>> = vec![Vec::new(); self.hoods.len()];
            for block in 0..self.blocks.len() as u32 {
                for (hood, ring) in self.shares(block) {
                    blocks[hood as usize].push(ring);
                }
            }
            let workers = std::thread::available_parallelism().map_or(4, usize::from);
            let next = std::sync::atomic::AtomicUsize::new(0);
            let mut out: Vec<Hood> = Vec::new();
            out.resize_with(blocks.len(), Hood::default);
            let done = std::thread::scope(|scope| {
                let work = || {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(blocks) = blocks.get(i) else {
                            return mine;
                        };
                        mine.push((i, self.ground(blocks)));
                    }
                };
                let all: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
                let done = all.into_iter().filter_map(|w| w.join().ok());
                done.flatten().collect::<Vec<_>>()
            });
            for (i, hood) in done {
                out[i] = hood;
            }
            out
        })
    }

    /// The ground of a block in metres, parted among the neighbourhoods its homes are in.
    fn shares(&self, block: u32) -> Vec<(u32, Vec<Pt>)> {
        let ring = &self.blocks[block as usize].ring;
        let main = self.block_hoods[block as usize];
        if main == NONE || ring.len() < 3 {
            return Vec::new();
        }
        let ring: Vec<Pt> = ring.iter().map(|&p| self.flat(p)).collect();
        let ids = self.by_block.of(block);
        let all = || ids.iter().map(|&i| &self.addresses[i as usize]);
        // A few addresses with another name are a slip of the census taker, not a border.
        let mut hoods = most(all().map(|a| a.hood));
        hoods.retain(|h| h.0 == main || (h.1 >= 5 && h.1 * 7 >= ids.len()));
        if hoods.len() < 2 {
            return vec![(main, ring)];
        }
        let doors: Vec<(Pt, u32)> = all()
            .filter(|a| hoods.iter().any(|h| h.0 == a.hood))
            .map(|a| (self.flat(a.at()), a.hood))
            .collect();
        ground::parted(&ring, &doors)
    }

    fn ground(&self, blocks: &[Vec<Pt>]) -> Hood {
        let mut rings: Vec<(Vec<Pt>, [f64; 4])> = blocks
            .iter()
            .filter_map(|ring| Some((ring.clone(), bounds(ring.iter().copied())?)))
            .collect();
        // Blocks far from the others are drawn apart, not to make one coarse drawing of all.
        let mut out: Vec<Vec<Pt>> = Vec::new();
        while let Some(first) = rings.pop() {
            let mut group = vec![first];
            let mut at = 0;
            while at < group.len() {
                let b = group[at].1;
                let near = |r: &(Vec<Pt>, [f64; 4])| {
                    r.1[0] < b[2] + 40.0
                        && r.1[2] > b[0] - 40.0
                        && r.1[1] < b[3] + 40.0
                        && r.1[3] > b[1] - 40.0
                };
                let (close, rest) = rings.into_iter().partition(near);
                group.extend::<Vec<_>>(close);
                rings = rest;
                at += 1;
            }
            let group: Vec<&[Pt]> = group.iter().map(|g| g.0.as_slice()).collect();
            out.extend(ground::around(&group));
        }
        out.sort_by(|a, b| crate::geo::area(b).total_cmp(&crate::geo::area(a)));
        Hood {
            at: out.first().map_or((0.0, 0.0), |r| self.degrees(center(r))),
            rings: out
                .into_iter()
                .map(|r| r.into_iter().map(|p| self.degrees(p)).collect())
                .collect(),
        }
    }

    fn degrees(&self, p: Pt) -> Pt {
        (p.0 / self.scale.0, p.1 / self.scale.1)
    }

    /// The neighbourhood, street or block at a point of the map.
    pub fn at(&self, by: By, p: Pt) -> Option<(u32, String)> {
        let id = match by {
            By::Block => self.block_at(p)?,
            By::Hood => {
                Some(self.block_hoods[self.block_at(p)? as usize]).filter(|&h| h != NONE)?
            }
            By::Street => {
                let p = self.flat(p);
                let far = |a: &Address| {
                    let q = self.flat(a.at());
                    (q.0 - p.0).hypot(q.1 - p.1)
                };
                let named = self.addresses.iter().filter(|a| a.kind != kind::NEW);
                let (away, a) = named
                    .map(|a| (far(a), a))
                    .min_by(|a, b| a.0.total_cmp(&b.0))?;
                (away < 80.0).then_some(a.street)?
            }
        };
        Some((id, self.name(by, id).0))
    }

    /// The front doors of a choice that are in a box.
    pub fn doors_of(&self, pick: &Pick, network: &Network, seen: [f64; 4]) -> Vec<Door> {
        let mut ids = self.chosen(pick, network);
        ids.retain(|&i| holds(&seen, self.addresses[i as usize].at()));
        ids.truncate(MOST_SPOTS);
        self.doors(ids)
    }

    /// The apartment buildings of a choice that are in a box, the biggest first.
    pub fn buildings_of(&self, pick: &Pick, network: &Network, seen: [f64; 4]) -> Vec<Door> {
        let mut ids = self.chosen(pick, network);
        ids.retain(|&i| {
            let a = &self.addresses[i as usize];
            a.kind == kind::FLAT && holds(&seen, a.at())
        });
        let mut doors = self.doors(ids);
        doors.retain(|d| d.flats >= BUILDING);
        doors.sort_by_key(|d| std::cmp::Reverse(d.flats));
        doors.truncate(MOST_BUILDINGS);
        doors
    }

    /// The addresses of a choice, each once.
    fn chosen(&self, pick: &Pick, network: &Network) -> Vec<u32> {
        let group = |by: By, ids: &[u32]| {
            let mut ids = ids.to_vec();
            ids.sort_unstable();
            ids.dedup();
            let groups = self.groups(by);
            ids.iter().flat_map(|&id| groups.of(id)).copied().collect()
        };
        let within = |rings: &[&[Pt]]| {
            // Each outline on its own, so two that overlap do not cancel each other.
            let rings: Vec<([f64; 4], [Vec<Pt>; 1])> = rings
                .iter()
                .filter(|r| r.len() > 2)
                .filter_map(|r| Some((bounds(r.iter().copied())?, [r.to_vec()])))
                .collect();
            self.which(|p| {
                rings
                    .iter()
                    .any(|(b, ring)| holds(b, p) && crate::cities::inside(ring, p))
            })
        };
        match pick {
            Pick::All => (0..self.addresses.len() as u32).collect(),
            Pick::Some { by, ids } => group(*by, ids),
            Pick::Found { by, q } => group(*by, &self.find(*by, q)),
            Pick::Area { ring } => within(&[ring]),
            Pick::Near { .. } if network.lines.is_empty() => {
                within(&network.areas.iter().map(Vec::as_slice).collect::<Vec<_>>())
            }
            Pick::Near { reach } => {
                let reach = reach.clamp(1.0, 2000.0);
                let near = Near::new(&network.lines, reach, |p| self.flat(p));
                self.which(|p| near.holds(self.flat(p)))
            }
        }
    }

    fn which(&self, test: impl Fn(Pt) -> bool) -> Vec<u32> {
        (0..self.addresses.len() as u32)
            .filter(|&i| test(self.addresses[i as usize].at()))
            .collect()
    }

    fn flat(&self, p: Pt) -> Pt {
        (p.0 * self.scale.0, p.1 * self.scale.1)
    }

    /// Metres of a street, following its addresses from one end to the other.
    fn street_length(&self, id: u32) -> f64 {
        let points: Vec<Pt> = self
            .by_street
            .of(id)
            .iter()
            .map(|&i| self.flat(self.addresses[i as usize].at()))
            .collect();
        chain(&points)
    }

    /// The name of a place and what it is part of.
    fn name(&self, by: By, id: u32) -> (String, String) {
        let hood = |id: u32| self.hoods[id as usize].0.clone();
        match by {
            By::Hood => {
                let (name, town) = &self.hoods[id as usize];
                let many = self.towns.len() > 1;
                let town = self.towns.get(*town as usize).filter(|_| many);
                (name.clone(), town.map_or(String::new(), |t| t.name.clone()))
            }
            By::Street => {
                let (name, of) = &self.streets[id as usize];
                (name.clone(), hood(*of))
            }
            // A block is known by the streets around it.
            By::Block => {
                let ids = self.by_block.of(id);
                let most = |key: fn(&Address) -> u32| {
                    most(ids.iter().map(|&i| key(&self.addresses[i as usize])))
                };
                let mut names: Vec<&str> = Vec::new();
                for (street, _) in most(|a| a.street) {
                    let name = self.streets[street as usize].0.as_str();
                    if !name.is_empty() && !names.contains(&name) && names.len() < 2 {
                        names.push(name);
                    }
                }
                let place = most(|a| a.hood)
                    .first()
                    .map_or(String::new(), |h| hood(h.0));
                (names.join(" / "), place)
            }
        }
    }

    /// The places whose name has every word of a search; all of them when it is empty.
    fn find(&self, by: By, q: &str) -> Vec<u32> {
        let q = plain(q);
        let words: Vec<&str> = q.split_whitespace().collect();
        (0..self.groups(by).len() as u32)
            .filter(|&id| {
                words.is_empty() || {
                    let (name, place) = self.name(by, id);
                    let text = plain(&format!("{name} {place}"));
                    words.iter().all(|w| text.contains(w))
                }
            })
            .collect()
    }

    /// The places of a kind that a search finds, the ones with most homes first.
    pub fn rows(&self, by: By, q: &str) -> Vec<Row> {
        let ids = self.find(by, q);
        self.rows_of(by, ids)
    }

    fn rows_of(&self, by: By, ids: Vec<u32>) -> Vec<Row> {
        let mut rows: Vec<Row> = ids
            .into_iter()
            .filter(|&id| !self.groups(by).of(id).is_empty())
            .map(|id| {
                let (name, place) = self.name(by, id);
                let mut tally = self.tally(self.groups(by).of(id).iter().copied());
                if by == By::Street {
                    tally.length_m = Some(self.street_length(id));
                }
                Row {
                    id,
                    name,
                    place,
                    tally,
                }
            })
            .collect();
        rows.sort_by(|a, b| {
            let by_total = b.tally.total.total_cmp(&a.tally.total);
            by_total
                .then(b.tally.addresses.cmp(&a.tally.addresses))
                .then_with(|| a.name.cmp(&b.name))
        });
        rows
    }

    /// The outline of a block.
    pub fn block_ring(&self, id: u32) -> Option<&[Pt]> {
        Some(&self.blocks.get(id as usize)?.ring)
    }

    /// The block under a point.
    pub fn block_at(&self, p: Pt) -> Option<u32> {
        self.blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| crate::cities::inside(std::slice::from_ref(&b.ring), p))
            .min_by(|a, b| a.1.area_ha.total_cmp(&b.1.area_ha))
            .map(|(id, _)| id as u32)
    }

    /// What the map shows of a box: its neighbourhoods, or its blocks when asked and near enough.
    pub fn view(&self, by: By, seen: [f64; 4], zoom: f64) -> View {
        let meets = |ring: &[Pt]| {
            bounds(ring.iter().copied()).is_some_and(|b| {
                b[0] <= seen[2] && b[2] >= seen[0] && b[1] <= seen[3] && b[3] >= seen[1]
            })
        };
        if by != By::Hood && zoom >= 14.0 {
            let ids: Vec<u32> = (0..self.blocks.len() as u32)
                .filter(|&id| meets(&self.blocks[id as usize].ring))
                .filter(|&id| !self.by_block.of(id).is_empty())
                .take(MOST_SHAPES + 1)
                .collect();
            if ids.len() <= MOST_SHAPES {
                return View {
                    by: By::Block,
                    shapes: ids
                        .into_iter()
                        .map(|id| self.shape(By::Block, id))
                        .collect(),
                };
            }
        }
        let mut shapes: Vec<Shape> = (0..self.hoods.len() as u32)
            .filter(|&id| self.grounds()[id as usize].rings.iter().any(|r| meets(r)))
            .map(|id| self.shape(By::Hood, id))
            .collect();
        shapes.sort_by(|a, b| b.homes.total_cmp(&a.homes));
        shapes.truncate(MOST_SHAPES);
        View {
            by: By::Hood,
            shapes,
        }
    }

    fn shape(&self, by: By, id: u32) -> Shape {
        let tally = self.tally(self.groups(by).of(id).iter().copied());
        let density = tally.density.unwrap_or(0.0);
        let (rings, at) = if by == By::Hood {
            let hood = &self.grounds()[id as usize];
            (hood.rings.clone(), hood.at)
        } else {
            let ring = &self.blocks[id as usize].ring;
            let flat: Vec<Pt> = ring.iter().map(|&p| self.flat(p)).collect();
            (vec![ring.clone()], self.degrees(center(&flat)))
        };
        Shape {
            id,
            name: self.name(by, id).0,
            rings,
            at,
            homes: tally.total,
            density,
            class: class_of(density),
            tall: tally.flats * 2 > tally.homes,
        }
    }

    /// Addresses at the same spot, such as the flats of a building, become one door.
    fn doors(&self, ids: Vec<u32>) -> Vec<Door> {
        type Spot = (i32, i32, u32, u32);
        let mut at: HashMap<Spot, (usize, usize, usize)> = HashMap::new();
        for id in ids {
            let a = &self.addresses[id as usize];
            if a.kind == kind::NEW {
                continue;
            }
            let here = at.entry((a.lon, a.lat, a.street, a.number)).or_default();
            if a.is_home() {
                here.0 += 1;
                here.2 += usize::from(a.kind == kind::FLAT);
            } else {
                here.1 += 1;
            }
        }
        let mut doors: Vec<_> = at.into_iter().collect();
        doors.sort_unstable();
        doors
            .into_iter()
            .map(|((lon, lat, street, number), (homes, others, flats))| {
                let street = &self.streets[street as usize].0;
                Door {
                    at: (f64::from(lon) / 1e6, f64::from(lat) / 1e6),
                    name: match number {
                        0 => format!("{street}, s/n"),
                        n => format!("{street}, {n}"),
                    },
                    homes,
                    others,
                    flats,
                }
            })
            .collect()
    }
}

/// A point inside an outline, for its name: its middle, or the widest place at that height.
fn center(ring: &[Pt]) -> Pt {
    let sum = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| (a.0 * b.1 - b.0 * a.1, a.0 + b.0, a.1 + b.1))
        .fold((0.0, 0.0, 0.0), |s, (w, x, y)| {
            (s.0 + w, s.1 + x * w, s.2 + y * w)
        });
    let middle = if sum.0.abs() > 1e-6 {
        (sum.1 / (3.0 * sum.0), sum.2 / (3.0 * sum.0))
    } else {
        ring.first().copied().unwrap_or_default()
    };
    if ground::distance(ring, middle) == 0.0 {
        return middle;
    }
    let mut cuts: Vec<f64> = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .filter(|(a, b)| (a.1 > middle.1) != (b.1 > middle.1))
        .map(|(a, b)| a.0 + (middle.1 - a.1) / (b.1 - a.1) * (b.0 - a.0))
        .collect();
    cuts.sort_by(f64::total_cmp);
    cuts.as_chunks::<2>()
        .0
        .iter()
        .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
        .map_or(middle, |c| ((c[0] + c[1]) / 2.0, middle.1))
}

fn holds(b: &[f64; 4], p: Pt) -> bool {
    p.0 >= b[0] && p.0 <= b[2] && p.1 >= b[1] && p.1 <= b[3]
}

fn bounds(points: impl Iterator<Item = Pt>) -> Option<[f64; 4]> {
    points.fold(None, |b, (x, y)| {
        let b = b.unwrap_or([x, y, x, y]);
        Some([b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)])
    })
}

/// `PARQUE JARDIM DAS FLORES II` -> `Parque Jardim das Flores II`: IBGE writes in capitals.
fn titled(name: &[u8]) -> String {
    let name = String::from_utf8_lossy(name);
    let mut out = String::with_capacity(name.len());
    for (i, word) in name.split_whitespace().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let small = word.to_lowercase();
        let joins = matches!(small.as_str(), "de" | "da" | "do" | "das" | "dos" | "e");
        let roman = word.chars().all(|c| matches!(c, 'I' | 'V' | 'X'));
        if i > 0 && joins {
            out.push_str(&small);
        } else if roman {
            out.push_str(word);
        } else {
            let mut letters = small.chars();
            out.extend(letters.next().into_iter().flat_map(char::to_uppercase));
            out.push_str(letters.as_str());
        }
    }
    out
}

/// Small letters without accents, for searching.
pub fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'ê' | 'è' | 'ë' => 'e',
            'í' | 'î' | 'ì' | 'ï' => 'i',
            'ó' | 'ô' | 'õ' | 'ò' | 'ö' => 'o',
            'ú' | 'û' | 'ù' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            '\'' | '’' | '-' => ' ',
            c => c,
        })
        .collect()
}

/// The corners of the smallest outline without dents around some points, counter-clockwise.
fn hull(mut points: Vec<Pt>) -> Vec<Pt> {
    points.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    points.dedup();
    if points.len() < 3 {
        return points;
    }
    fn half<'a>(points: impl Iterator<Item = &'a Pt>) -> Vec<Pt> {
        let mut out: Vec<Pt> = Vec::new();
        for &p in points {
            while let [.., a, b] = out[..] {
                if (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) > 0.0 {
                    break;
                }
                out.pop();
            }
            out.push(p);
        }
        out.pop();
        out
    }
    let mut out = half(points.iter());
    out.extend(half(points.iter().rev()));
    out
}

fn median(mut values: Vec<f64>) -> f64 {
    let half = values.len() / 2;
    *values.select_nth_unstable_by(half, f64::total_cmp).1
}

/// The ground of a block, from its front doors, up to the middle of the streets around it.
fn outline(doors: impl Iterator<Item = Pt>, scale: Pt) -> Block {
    let mut points: Vec<Pt> = doors.map(|p| (p.0 * scale.0, p.1 * scale.1)).collect();
    if points.is_empty() {
        return Block {
            ring: Vec::new(),
            area_ha: 0.0,
        };
    }
    // A building has all its flats at one door, which counts once here: it says nothing about how far
    // the block goes.
    points.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    points.dedup();
    // A door noted far from all the others would stretch the block over its neighbours.
    let middle = (
        median(points.iter().map(|p| p.0).collect()),
        median(points.iter().map(|p| p.1).collect()),
    );
    let far = |p: &Pt| (p.0 - middle.0).hypot(p.1 - middle.1);
    let limit = 80.0 + 5.0 * median(points.iter().map(far).collect());
    points.retain(|p| far(p) <= limit);
    let around = hull(points)
        .into_iter()
        .flat_map(|p| {
            (0..8).map(move |k| {
                let turn = f64::from(k) * std::f64::consts::FRAC_PI_4;
                (p.0 + EDGE * turn.cos(), p.1 + EDGE * turn.sin())
            })
        })
        .collect();
    let ring = hull(around);
    Block {
        area_ha: crate::geo::area(&ring) / 1e4,
        ring: ring
            .into_iter()
            .map(|p| (p.0 / scale.0, p.1 / scale.1))
            .collect(),
    }
}

/// Metres along a street, from its front doors on both sides: the middle of the doors at every
/// 40 m, one after the other. It follows bends, but not a street that turns back.
fn chain(points: &[Pt]) -> f64 {
    let n = points.len() as f64;
    if points.len() < 2 {
        return 0.0;
    }
    let (sx, sy) = points
        .iter()
        .fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
    let middle = (sx / n, sy / n);
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for p in points {
        let (x, y) = (p.0 - middle.0, p.1 - middle.1);
        xx += x * x;
        xy += x * y;
        yy += y * y;
    }
    let turn = 0.5 * (2.0 * xy).atan2(xx - yy);
    let (cos, sin) = (turn.cos(), turn.sin());
    let mut along: Vec<(f64, f64)> = points
        .iter()
        .map(|p| {
            let (x, y) = (p.0 - middle.0, p.1 - middle.1);
            (x * cos + y * sin, y * cos - x * sin)
        })
        .collect();
    along.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (first, last) = (along[0].0, along[along.len() - 1].0);
    let mut steps: Vec<Pt> = Vec::new();
    let mut from = 0;
    while from < along.len() {
        let slot = ((along[from].0 - first) / 40.0).floor();
        let to = along[from..]
            .iter()
            .position(|p| ((p.0 - first) / 40.0).floor() > slot)
            .map_or(along.len(), |n| from + n);
        let part = &along[from..to];
        let sum = part.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
        steps.push((sum.0 / part.len() as f64, sum.1 / part.len() as f64));
        from = to;
    }
    // The middles of the first and last steps are short of the ends.
    crate::geo::length(&steps) + (steps[0].0 - first) + (last - steps[steps.len() - 1].0)
}

/// Lines in metres, in squares, to tell quickly whether a point is near any of them.
struct Near {
    reach: f64,
    pieces: Vec<(Pt, Pt)>,
    squares: HashMap<(i64, i64), Vec<u32>>,
}

impl Near {
    fn new(lines: &[Vec<Pt>], reach: f64, flat: impl Fn(Pt) -> Pt) -> Self {
        let mut near = Near {
            reach,
            pieces: Vec::new(),
            squares: HashMap::new(),
        };
        for line in lines {
            for pair in line.windows(2) {
                let (a, b) = (flat(pair[0]), flat(pair[1]));
                let id = near.pieces.len() as u32;
                near.pieces.push((a, b));
                // A step no longer than the reach never skips a square within it.
                let steps = ((b.0 - a.0).hypot(b.1 - a.1) / reach).ceil().max(1.0);
                for step in 0..=steps as u32 {
                    let t = f64::from(step) / steps;
                    let (x, y) = near.square((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
                    for place in (x - 1..=x + 1).flat_map(|x| (y - 1..=y + 1).map(move |y| (x, y)))
                    {
                        let here = near.squares.entry(place).or_default();
                        if here.last() != Some(&id) {
                            here.push(id);
                        }
                    }
                }
            }
        }
        near
    }
    fn square(&self, p: Pt) -> (i64, i64) {
        let side = 2.0 * self.reach;
        ((p.0 / side).floor() as i64, (p.1 / side).floor() as i64)
    }
    fn holds(&self, p: Pt) -> bool {
        self.squares.get(&self.square(p)).is_some_and(|ids| {
            ids.iter().any(|&id| {
                let (a, b) = self.pieces[id as usize];
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let square = dx * dx + dy * dy;
                let t = if square > 0.0 {
                    (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / square).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (a.0 + dx * t - p.0).hypot(a.1 + dy * t - p.1) <= self.reach
            })
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const HEAD: &str = "COD_SETOR;NUM_QUADRA;DSC_LOCALIDADE;NOM_TIPO_SEGLOGR;NOM_TITULO_SEGLOGR;NOM_SEGLOGR;NUM_ENDERECO;LATITUDE;LONGITUDE;COD_ESPECIE;COD_TIPO_ESPECI;NUM_FACE";

    /// Two blocks of 100 m side by side in the Centro, one of them with a building, and a farm.
    pub(crate) fn sample() -> Homes {
        sample_with(Vec::new(), Vec::new())
    }

    fn sample_with(faces: Vec<Face>, power: Vec<Power>) -> Homes {
        let (lon, lat) = (-44.576, -20.07);
        let scale = (111_320.0 * f64::to_radians(-20.07).cos(), 110_640.0);
        let mut csv = format!("{HEAD}\r\n");
        let mut add = |sector: &str,
                       block: u32,
                       hood: &str,
                       street: &str,
                       n: u32,
                       x: f64,
                       y: f64,
                       what: &str| {
            csv += &format!(
                "{sector};{block};{hood};RUA;;{street};{n};{:.6};{:.6};{what}\r\n",
                lat + y / scale.1,
                lon + x / scale.0
            );
        };
        for k in 0..11 {
            let along = f64::from(k) * 10.0;
            add(
                "313380805000001P",
                1,
                "CENTRO",
                "GETULIO VARGAS",
                10 + k,
                along,
                0.0,
                "1;101",
            );
            add(
                "313380805000001P",
                1,
                "CENTRO",
                "SILVA JARDIM",
                10 + k,
                along,
                100.0,
                "1;101",
            );
            add(
                "313380805000002P",
                1,
                "CENTRO",
                "GETULIO VARGAS",
                110 + k,
                120.0 + along,
                0.0,
                "6;",
            );
            add(
                "313380805000002P",
                1,
                "LOURDES",
                "SILVA JARDIM",
                110,
                170.0,
                100.0,
                "1;103",
            );
        }
        add(
            "313380805000002P",
            1,
            "CENTRO",
            "GETULIO VARGAS",
            130,
            120.0,
            0.0,
            "7;",
        );
        add(
            "313380805000009P",
            0,
            "PAULAS",
            "DA SERRA",
            0,
            9000.0,
            9000.0,
            "3;",
        );
        add(
            "313380805000009P",
            0,
            "PAULAS",
            "DA SERRA",
            0,
            9000.0,
            9000.0,
            "1;101",
        );
        let census = HashMap::from([
            (
                313_380_805_000_001,
                Sector {
                    people: 44,
                    homes: 22,
                    income: Some(3000.0),
                },
            ),
            (
                313_380_805_000_002,
                Sector {
                    people: 33,
                    homes: 11,
                    income: Some(6000.0),
                },
            ),
        ]);
        let mut builder = Builder {
            census: true,
            ..Default::default()
        };
        builder.read(csv.as_bytes(), &census, faces).expect("a CSV");
        let town = Town {
            code: 3_133_808,
            name: "Itaúna".into(),
            uf: "MG".into(),
            outline: vec![],
        };
        builder.finish(vec![town], power).expect("homes")
    }

    fn some(by: By, homes: &Homes, name: &str) -> Pick {
        let id = homes.rows(by, name)[0].id;
        Pick::Some { by, ids: vec![id] }
    }

    #[test]
    fn homes_are_counted_by_kind() {
        let homes = sample();
        let all = homes.count(&Pick::All, &Network::default());
        assert_eq!(
            (all.addresses, all.homes, all.houses, all.flats),
            (47, 34, 23, 11)
        );
        assert_eq!((all.shops, all.sites, all.farms, all.blocks), (11, 1, 1, 2));
        // 22 homes with 2 people, 11 with 3 and one in a sector without totals (77 / 33).
        assert!((all.people - (44.0 + 33.0 + 77.0 / 33.0)).abs() < 1e-9);
        assert!((all.income.unwrap() - 4000.0).abs() < 1e-9);
    }

    #[test]
    fn a_neighbourhood_a_street_and_a_block() {
        let homes = sample();
        let none = Network::default();
        let hood = homes.count(&some(By::Hood, &homes, "centro"), &none);
        assert_eq!((hood.homes, hood.shops), (22, 11));
        // Searched as people write it, with accents and in any order.
        let rows = homes.rows(By::Street, "vargas Getúlio");
        assert_eq!(rows[0].name, "Rua Getulio Vargas");
        assert_eq!(
            (rows.len(), rows[0].tally.homes, rows[0].tally.shops),
            (1, 11, 11)
        );
        let long = rows[0].tally.length_m.unwrap();
        assert!((long - 220.0).abs() < 3.0, "{long}");
        // 100 m by 100 m, and 8 m of street all around.
        let block = &homes.rows(By::Block, "")[0];
        assert_eq!((block.tally.homes, block.place.as_str()), (22, "Centro"));
        assert!(
            (block.tally.area_ha - 1.34).abs() < 0.03,
            "{}",
            block.tally.area_ha
        );
        assert!((block.tally.density.unwrap() - 22.0 / block.tally.area_ha).abs() < 1e-6);
        // Asked twice, counted once.
        let twice = Pick::Some {
            by: By::Block,
            ids: vec![block.id, block.id],
        };
        assert_eq!(homes.count(&twice, &none).homes, 22);
    }

    #[test]
    fn a_search_adds_up_what_it_finds() {
        let homes = sample();
        let pick = Pick::Found {
            by: By::Street,
            q: "silva".into(),
        };
        let found = homes.count(&pick, &Network::default());
        // The street goes through two neighbourhoods.
        assert_eq!(
            (homes.rows(By::Street, "silva").len(), found.homes),
            (2, 22)
        );
        assert_eq!(homes.rows(By::Street, "xyz").len(), 0);
    }

    #[test]
    fn a_tall_building_does_not_shrink_its_block() {
        // 40 doors on two sides of an 80 m block, and 60 flats at one of them.
        let doors = (0..20).flat_map(|k| [(f64::from(k) * 4.0, 0.0), (f64::from(k) * 4.0, 80.0)]);
        let doors: Vec<Pt> = doors.collect();
        let without = outline(doors.iter().copied(), (1.0, 1.0)).area_ha;
        let flats = std::iter::repeat_n((40.0, 0.0), 60);
        let with = outline(doors.into_iter().chain(flats), (1.0, 1.0)).area_ha;
        assert!((with - without).abs() < 1e-9, "{with} {without}");
    }

    #[test]
    fn an_area_is_measured_by_its_own_outline() {
        let homes = sample();
        let (kx, ky) = homes.scale;
        let at = |x: f64, y: f64| (-44.576 + x / kx, -20.07 + y / ky);
        let ring = vec![
            at(-45.0, -50.0),
            at(155.0, -50.0),
            at(155.0, 50.0),
            at(-45.0, 50.0),
        ];
        let area = homes.count(&Pick::Area { ring }, &Network::default());
        assert_eq!((area.homes, area.shops), (11, 4));
        assert!((area.area_ha - 2.0).abs() < 1e-3);
        assert!((area.density.unwrap() - 5.5).abs() < 1e-2);
    }

    #[test]
    fn homes_along_a_network_are_those_within_reach() {
        let homes = sample();
        let (kx, ky) = homes.scale;
        let at = |x: f64, y: f64| (-44.576 + x / kx, -20.07 + y / ky);
        // One long piece, 30 m below the first street.
        let network = Network {
            lines: vec![vec![at(-500.0, -30.0), at(5000.0, -30.0)]],
            areas: vec![],
        };
        let near = |reach: f64| homes.count(&Pick::Near { reach }, &network).homes;
        assert_eq!((near(20.0), near(40.0), near(140.0)), (0, 11, 33));
        // Every reach agrees with looking at each piece, one by one.
        for reach in [5.0, 33.0, 77.0, 500.0] {
            let slow = homes
                .which(|p| crate::geo::near_lines(p, &network.lines, reach))
                .len();
            assert_eq!(
                homes.chosen(&Pick::Near { reach }, &network).len(),
                slow,
                "{reach}"
            );
        }
        // A file with outlines only counts what is inside them.
        let areas = vec![vec![
            at(-5.0, -5.0),
            at(105.0, -5.0),
            at(105.0, 105.0),
            at(-5.0, 105.0),
        ]];
        let inside = Network {
            lines: vec![],
            areas,
        };
        assert_eq!(homes.count(&Pick::Near { reach: 1.0 }, &inside).homes, 22);
    }

    fn metres(x: f64, y: f64) -> Pt {
        let kx = 111_320.0 * f64::to_radians(-20.07).cos();
        (-44.576 + x / kx, -20.07 + y / 110_640.0)
    }

    #[test]
    fn the_map_shows_neighbourhoods_then_blocks() {
        let homes = sample();
        let near = [-44.59, -20.08, -44.56, -20.06];
        // The second block is parted between the two.
        for (by, zoom) in [(By::Hood, 18.0), (By::Block, 12.0)] {
            let far = homes.view(by, near, zoom);
            assert_eq!((far.by, far.shapes.len()), (By::Hood, 2));
            assert_eq!(far.shapes[0].name, "Centro");
            assert_eq!(far.shapes[0].rings.len(), 1);
        }
        let blocks = homes.view(By::Block, near, 15.0);
        assert_eq!((blocks.by, blocks.shapes.len()), (By::Block, 2));
        assert_eq!(blocks.shapes.iter().map(|s| s.homes).sum::<f64>(), 33.0);
        let doors = homes.doors_of(&Pick::All, &Network::default(), near);
        let building = doors
            .iter()
            .find(|d| d.homes == 11)
            .expect("the building is one door");
        assert_eq!(building.name, "Rua Silva Jardim, 110");
        assert_eq!(
            homes.block_at(metres(50.0, 50.0)),
            Some(blocks.shapes[0].id)
        );
        assert_eq!(homes.block_at((-44.5, -20.0)), None);
        let at = |by, x, y| homes.at(by, metres(x, y)).map(|a| a.1);
        assert_eq!(at(By::Hood, 50.0, 50.0).as_deref(), Some("Centro"));
        assert_eq!(
            at(By::Street, 50.0, 95.0).as_deref(),
            Some("Rua Silva Jardim")
        );
        assert_eq!(at(By::Street, 50.0, 900.0), None);
    }

    #[test]
    fn blocks_are_as_ibge_drew_them() {
        let side = |sector, a: (f64, f64), b: (f64, f64)| Face {
            sector,
            block: 1,
            face: 1,
            line: vec![metres(a.0, a.1), metres(b.0, b.1)],
        };
        let square = |sector, x: f64, y: f64| {
            let (e, n) = (x + 110.0, y + 110.0);
            vec![
                side(sector, (x, y), (e, y)),
                side(sector, (e, y), (e, n)),
                side(sector, (x, n), (e, n)),
                side(sector, (x, n), (x, y)),
            ]
        };
        // The first around its doors, the second drawn somewhere else.
        let mut faces = square(313_380_805_000_001, -5.0, -5.0);
        faces.extend(square(313_380_805_000_002, 3000.0, 3000.0));
        let homes = sample_with(faces, Vec::new());
        assert!((homes.blocks[0].area_ha - 1.21).abs() < 1e-3);
        assert_eq!(homes.blocks[0].ring.len(), 4);
        assert!(homes.blocks[1].ring.len() > 4);
    }

    #[test]
    fn homes_on_the_power_network_go_to_the_addresses_around() {
        let spot = |x, y, on, off, shops, hood: &str| {
            let (lon, lat) = metres(x, y);
            crate::bdgd::power::Spot {
                lon,
                lat,
                on,
                off,
                shops,
                hood: hood.into(),
            }
        };
        let power = Power {
            date: "2025-12-31".into(),
            items: vec![],
            spots: vec![
                spot(50.0, -5.0, 12, 3, 1, "CENTRO"),
                spot(170.0, 105.0, 20, 0, 0, "LOURDES"),
                spot(2000.0, 2000.0, 7, 1, 0, "RESIDENCIAL NOVO"),
            ],
        };
        let homes = sample_with(Vec::new(), vec![power]);
        assert_eq!(homes.recent.as_deref(), Some("2025-12-31"));
        let none = Network::default();
        let all = homes.count(&Pick::All, &none);
        assert!((all.total - 39.0).abs() < 1e-3, "{}", all.total);
        assert!((all.off.unwrap() - 4.0).abs() < 1e-3);
        assert_eq!((all.homes, all.addresses, all.trade), (34, 47, Some(1.0)));
        // A neighbourhood that did not exist in 2022.
        let new = &homes.rows(By::Hood, "novo")[0];
        assert_eq!(
            (new.name.as_str(), new.tally.homes),
            ("Residencial Novo", 0)
        );
        assert_eq!(new.tally.total, 7.0);
        let ids = vec![homes.block_at(metres(50.0, 50.0)).unwrap()];
        let block = homes.count(&Pick::Some { by: By::Block, ids }, &none);
        assert!((block.total - 12.0).abs() < 1e-3, "{}", block.total);
    }

    #[test]
    fn one_door_far_away_does_not_stretch_a_block() {
        let scale = (100_000.0, 100_000.0);
        let mut doors: Vec<Pt> = (0..20)
            .map(|k| (f64::from(k % 10) * 1e-4, f64::from(k / 10) * 1e-3))
            .collect();
        let sound = outline(doors.iter().copied(), scale).area_ha;
        doors.push((0.05, 0.05));
        assert!((outline(doors.into_iter(), scale).area_ha - sound).abs() < 1e-6);
        // A single building still has its ground.
        assert!(outline([(0.0, 0.0)].into_iter(), scale).area_ha > 0.01);
    }

    #[test]
    fn names_are_written_as_people_write_them() {
        assert_eq!(
            titled(b"PARQUE JARDIM DAS FLORES II"),
            "Parque Jardim das Flores II"
        );
        assert_eq!(titled(b"E"), "E");
        assert_eq!(plain("São José d'Oeste"), "sao jose d oeste");
    }

    #[test]
    fn density_falls_in_its_class() {
        assert_eq!([0.0, 9.9, 10.0, 60.0, 900.0].map(class_of), [0, 0, 1, 3, 5]);
    }
}
