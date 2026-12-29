// SPDX-License-Identifier: GPL-3.0-or-later
//! The homes connected to the power network, from the BDGD: every low-voltage customer, with its
//! class, whether it is on, and the pole it hangs from. ANEEL publishes them again every year.
//!
//! The table of a big distributor has millions of rows. It is read once, as it comes, and what is
//! kept is only the count at each pole.

use super::gdb::{self, Cell, Rows};
use super::{ensure_cached, read_entry, remote, report};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

const CUSTOMERS: &str = "UCBT_tab";

/// The customers that hang from one pole.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub lon: f64,
    pub lat: f64,
    /// Homes with the power on, and homes with it off.
    pub on: u32,
    pub off: u32,
    /// Shops and other businesses with the power on.
    pub shops: u32,
    /// The neighbourhood as the distributor writes it.
    pub hood: String,
}

/// The customers of a municipality.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Power {
    /// The day the data is about, such as `2025-12-31`.
    pub date: String,
    /// The files it came from.
    pub items: Vec<String>,
    pub spots: Vec<Spot>,
}

/// What can be fetched for a municipality.
#[derive(Debug, Clone, Serialize)]
pub struct Offer {
    pub date: String,
    /// Bytes to download; 0 when everything is here already.
    pub bytes: u64,
}

fn date_of(item: &remote::Item) -> String {
    let date = regex::Regex::new(r"\d{4}-\d{2}-\d{2}").expect("valid pattern");
    date.find(&item.title)
        .map_or(String::new(), |d| d.as_str().to_string())
}

fn items_of(town: u32, bbox: [f64; 4]) -> Result<Vec<remote::Item>> {
    let area = remote::coverage(bbox)?
        .into_iter()
        .find(|area| area.municipality == town)
        .filter(|area| !area.distributors.is_empty())
        .context("NO_POWER: no electricity distributor was found for this city")?;
    area.distributors
        .iter()
        .map(|d| remote::find_item(*d))
        .collect()
}

fn counted_file(item: &remote::Item, cache: &Path) -> PathBuf {
    cache
        .join("bdgd")
        .join("power")
        .join(format!("{}.zip", item.id))
}

fn town_file(town: u32, cache: &Path) -> PathBuf {
    cache.join("homes").join(format!("{town}-power.json"))
}

/// The newest count for a municipality, and how much there is to download for it.
pub fn offer(town: u32, bbox: [f64; 4], cache: &Path) -> Result<Offer> {
    let mut offer = Offer {
        date: String::new(),
        bytes: 0,
    };
    for item in items_of(town, bbox)? {
        offer.date = offer.date.max(date_of(&item));
        let counted = counted_file(&item, cache).is_file();
        let poles = cache
            .join("bdgd")
            .join(format!("{}.zip", item.id))
            .is_file();
        if counted && poles {
            continue;
        }
        let mut remote = remote::Tables::open(&item)?;
        if !counted {
            offer.bytes += remote.size(CUSTOMERS)?;
        }
        if !poles {
            offer.bytes += remote.size(super::POLE_TABLE)?;
        }
    }
    Ok(offer)
}

/// The customers of a municipality counted before, if they were.
pub fn kept(town: u32, cache: &Path) -> Option<Power> {
    serde_json::from_slice(&fs::read(town_file(town, cache)).ok()?).ok()
}

/// The customers of a municipality, from the newest file of each of its distributors.
pub fn of_town(town: u32, bbox: [f64; 4], cache: &Path) -> Result<Power> {
    report("find", 0, 0);
    let items = items_of(town, bbox)?;
    let ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
    if let Some(power) = kept(town, cache).filter(|p| p.items == ids) {
        return Ok(power);
    }
    let mut power = Power {
        items: ids,
        ..Default::default()
    };
    for item in &items {
        power.date = power.date.max(date_of(item));
        let counted = counted_file(item, cache);
        if zip::ZipArchive::new(match File::open(&counted) {
            Ok(file) => file,
            Err(_) => {
                count_all(item, &counted)?;
                File::open(&counted)?
            }
        })
        .is_err()
        {
            count_all(item, &counted)?;
        }
        let poles = ensure_cached(item, cache)?;
        place(&counted, &poles, town, &mut power.spots)?;
    }
    if power.spots.iter().all(|s| s.on == 0) {
        bail!("NO_POWER: the distributor has no homes in this city");
    }
    let file = town_file(town, cache);
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(file, serde_json::to_vec(&power)?)?;
    Ok(power)
}

/// A number for a pole's identifier: the same in every run (FNV-1a).
fn key(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

const ON: u8 = 1;
const HOME: u8 = 2;
const SHOP: u8 = 4;
/// Bytes of a customer in memory: its pole, its neighbourhood and what it is.
const SMALL: usize = 8 + 4 + 1;

/// Reads every customer of a distributor and writes the count at each pole, a text for each
/// municipality in one zip.
fn count_all(item: &remote::Item, file: &Path) -> Result<()> {
    let mut tables = remote::Tables::open(item)?;
    let index = tables.whole(CUSTOMERS, "gdbtablx")?;
    let mut head = Vec::new();
    tables
        .stream(CUSTOMERS)?
        .take(256 * 1024)
        .read_to_end(&mut head)?;
    let table = gdb::read_header(&head)?;
    let at = |name: &str| {
        gdb::field_index(&table.fields, name)
            .with_context(|| format!("BDGD_FORMAT: the customers have no {name}"))
    };
    let columns = [
        at("PN_CON")?,
        at("MUN")?,
        at("CLAS_SUB")?,
        at("SIT_ATIV")?,
        at("BRR")?,
    ];
    let mut towns: HashMap<u32, Vec<u8>> = HashMap::new();
    let mut hoods: HashMap<String, u32> = HashMap::new();
    let mut names: Vec<String> = Vec::new();
    let reader = io::BufReader::with_capacity(1 << 20, tables.stream(CUSTOMERS)?);
    let mut rows = Rows::new(reader, &index)?;
    let (mut read, total) = (0_u64, u64::from(table.rows));
    while let Some((_, row)) = rows.next_row()? {
        if read.is_multiple_of(16_384) {
            report("power", read, total);
        }
        read += 1;
        let mut cells = Vec::with_capacity(table.fields.len());
        gdb::read_row(row, &table.fields, &mut cells)?;
        let [pole, town, class, state, hood] = columns.map(|i| match cells[i] {
            Cell::Str(text) => text.trim(),
            _ => "",
        });
        let Ok(town) = town.parse::<u32>() else {
            continue;
        };
        let what = match class.get(..2) {
            Some("RE") => HOME,
            Some("CO" | "IN") => SHOP,
            _ => continue,
        } | if state == "AT" { ON } else { 0 };
        let hood = match hoods.get(hood) {
            Some(&id) => id,
            None => {
                let id = names.len() as u32;
                names.push(hood.replace(['\t', '\n', '\r'], " "));
                hoods.insert(hood.to_string(), id);
                id
            }
        };
        let list = towns.entry(town).or_default();
        list.extend_from_slice(&key(pole).to_le_bytes());
        list.extend_from_slice(&hood.to_le_bytes());
        list.push(what);
    }
    if towns.is_empty() {
        bail!("NO_POWER: the distributor lists no customers");
    }
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let partial = file.with_extension(format!("{}.part", std::process::id()));
    let written = (|| -> Result<()> {
        let mut zip = zip::ZipWriter::new(io::BufWriter::new(File::create(&partial)?));
        let options = zip::write::SimpleFileOptions::default();
        for (town, list) in towns {
            zip.start_file(town.to_string(), options)?;
            let mut poles: HashMap<u64, ([u32; 3], u32)> = HashMap::new();
            for one in list.as_chunks::<SMALL>().0 {
                let pole = u64::from_le_bytes(one[..8].try_into()?);
                let hood = u32::from_le_bytes(one[8..12].try_into()?);
                let here = poles.entry(pole).or_insert(([0; 3], hood));
                match one[12] {
                    w if w & HOME != 0 => here.0[usize::from(w & ON == 0)] += 1,
                    w if w & ON != 0 => here.0[2] += 1,
                    _ => {}
                }
            }
            for (pole, ([on, off, shops], hood)) in poles {
                writeln!(
                    zip,
                    "{pole:x}\t{on}\t{off}\t{shops}\t{}",
                    names[hood as usize]
                )?;
            }
        }
        zip.finish()?;
        Ok(())
    })();
    if written.is_err() {
        let _ = fs::remove_file(&partial);
        return written;
    }
    fs::rename(&partial, file)?;
    Ok(())
}

/// Puts the count of a municipality on the map, by its poles.
fn place(counted: &Path, poles: &Path, town: u32, out: &mut Vec<Spot>) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(counted)?)?;
    let Ok(entry) = zip.by_name(&town.to_string()) else {
        return Ok(());
    };
    let mut waiting: HashMap<u64, Spot> = HashMap::new();
    for line in io::BufReader::new(entry).lines() {
        let line = line?;
        let mut parts = line.split('\t');
        let mut next = || parts.next().unwrap_or_default();
        let pole = u64::from_str_radix(next(), 16).context("BDGD_FORMAT: a damaged count")?;
        let [on, off, shops] = [next(), next(), next()].map(|n| n.parse().unwrap_or(0));
        let spot = Spot {
            on,
            off,
            shops,
            hood: next().to_string(),
            ..Default::default()
        };
        waiting.insert(pole, spot);
    }
    let mut archive = zip::ZipArchive::new(File::open(poles)?)?;
    let index = read_entry(&mut archive, "PONNOT.gdbtablx")?;
    let mut head = Vec::new();
    archive
        .by_name("PONNOT.gdbtable")?
        .take(64 * 1024)
        .read_to_end(&mut head)?;
    let table = gdb::read_header(&head)?;
    let find = |name: &str| {
        gdb::field_index(&table.fields, name)
            .with_context(|| format!("BDGD_FORMAT: the poles have no {name}"))
    };
    let (id, shape) = (find("COD_ID")?, find("Shape")?);
    let reader = io::BufReader::with_capacity(1 << 18, archive.by_name("PONNOT.gdbtable")?);
    let mut rows = Rows::new(reader, &index)?;
    let mut read = 0_u64;
    while let Some((_, row)) = rows.next_row()? {
        if read.is_multiple_of(16_384) {
            report("read", read, u64::from(table.rows));
        }
        read += 1;
        let mut cells = Vec::with_capacity(table.fields.len());
        gdb::read_row(row, &table.fields, &mut cells)?;
        if let (Cell::Str(id), Cell::Point(lon, lat)) = (&cells[id], &cells[shape])
            && let Some(spot) = waiting.remove(&key(id))
        {
            out.push(Spot {
                lon: *lon,
                lat: *lat,
                ..spot
            });
        }
    }
    let lost: u32 = waiting.values().map(|s| s.on).sum();
    let placed: u32 = out.iter().map(|s| s.on).sum();
    if lost > placed / 4 {
        bail!("NO_POWER: the distributor does not say where {lost} of its homes are");
    }
    Ok(())
}
