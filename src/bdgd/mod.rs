// SPDX-License-Identifier: GPL-3.0-or-later
//! Poles from the BDGD, the geodatabase each electricity distributor publishes to ANEEL.
//!
//! Given the box around some cables, this finds the municipalities in it and the distributor of
//! each, downloads only the pole table of that distributor (about a tenth of its file), keeps it in
//! the cache, and returns the poles of those municipalities that lie in the box.

pub mod gdb;
mod remote;

use crate::poles::Pole;
use anyhow::{Context, Result, bail};
use gdb::{Cell, Rows};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The BDGD table of poles. Its name inside the geodatabase is `PONNOT` ("ponto notável").
const POLE_TABLE: &str = "PONNOT";
/// The `TIP_PN` value of a pole; the table also holds other notable points (fuses, transformers).
const POLE_KIND: &str = "POS";
/// Degrees added around the box, so a pole on its edge is not lost (about 100 m).
const MARGIN: f64 = 0.001;

/// Where the search for poles is now, for the progress bar. It is kept apart from the interface
/// session, which is locked while a search runs, so the page can read it meanwhile.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    /// `locate`, `find`, `download`, `read`; empty when no search runs.
    pub stage: &'static str,
    /// Work done in this stage, and the work the stage has in all (0 when not known).
    pub done: u64,
    pub total: u64,
}

static PROGRESS: Mutex<Progress> = Mutex::new(Progress {
    stage: "",
    done: 0,
    total: 0,
});

/// The progress of the search running now.
pub fn progress() -> Progress {
    *PROGRESS.lock().unwrap_or_else(|e| e.into_inner())
}

fn report(stage: &'static str, done: u64, total: u64) {
    *PROGRESS.lock().unwrap_or_else(|e| e.into_inner()) = Progress { stage, done, total };
}

/// Where the poles of the distributors are kept between runs.
pub fn cache_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("PROJETISTA_CACHE") {
        return PathBuf::from(dir);
    }
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Caches"))
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("projetista")
}

/// The poles inside a box (`[west, south, east, north]`, in degrees) for the distributors whose
/// municipalities the box touches. Poles come with their ID (`COD_ID`) and their longitude and
/// latitude.
pub fn poles_in_area(bbox: [f64; 4], cache: &Path) -> Result<Vec<Pole>> {
    report("locate", 0, 0);
    let search = [
        bbox[0] - MARGIN,
        bbox[1] - MARGIN,
        bbox[2] + MARGIN,
        bbox[3] + MARGIN,
    ];
    let mut by_distributor: BTreeMap<u32, HashSet<u32>> = BTreeMap::new();
    for area in remote::coverage(search)? {
        for distributor in area.distributors {
            by_distributor
                .entry(distributor)
                .or_default()
                .insert(area.municipality);
        }
    }
    if by_distributor.is_empty() {
        bail!("NO_BDGD: no electricity distributor in the BDGD serves these cables");
    }
    let mut poles = Vec::new();
    for (distributor, municipalities) in &by_distributor {
        report("find", 0, 0);
        let item = remote::find_item(*distributor)?;
        let file = ensure_cached(&item, cache)?;
        poles.extend(read_poles(&file, municipalities, search)?);
    }
    report("", 0, 0);
    Ok(poles)
}

/// The cached pole table of an item, built on first use. The cache holds only the table and its
/// index, in a zip, so the next run does not download again.
fn ensure_cached(item: &remote::Item, cache: &Path) -> Result<PathBuf> {
    let dir = cache.join("bdgd");
    fs::create_dir_all(&dir)?;
    let file = dir.join(format!("{}.zip", item.id));
    if file.is_file() && zip::ZipArchive::new(File::open(&file)?).is_ok() {
        return Ok(file);
    }
    // Built under its own name first, so two runs at once cannot write the same file.
    let partial = dir.join(format!("{}.{}.part", item.id, std::process::id()));
    if let Err(error) = build_cache(item, &partial) {
        let _ = fs::remove_file(&partial);
        return Err(error).with_context(|| format!("could not read the BDGD {}", item.title));
    }
    fs::rename(&partial, &file)?;
    Ok(file)
}

/// Copies the pole table and its index out of the item's zip, reading only those parts over HTTP.
fn build_cache(item: &remote::Item, partial: &Path) -> Result<()> {
    let mut archive = zip::ZipArchive::new(remote::RangeReader::open(&remote::item_url(&item.id))?)
        .context("BDGD_FORMAT: the BDGD file is not a zip")?;
    // The geodatabase is a folder inside the zip; its catalog is table 1.
    let catalog_path = archive
        .file_names()
        .find(|name| name.ends_with("/a00000001.gdbtable"))
        .map(str::to_string)
        .context("BDGD_FORMAT: the BDGD has no geodatabase catalog")?;
    let folder = catalog_path
        .trim_end_matches("a00000001.gdbtable")
        .to_string();
    let catalog = read_entry(&mut archive, &format!("{folder}a00000001.gdbtable"))?;
    let catalog_index = read_entry(&mut archive, &format!("{folder}a00000001.gdbtablx"))?;
    let oid = gdb::find_table(&catalog, &catalog_index, POLE_TABLE)?
        .with_context(|| format!("BDGD_FORMAT: the BDGD has no {POLE_TABLE} table"))?;
    let table = format!("{folder}a{oid:08x}");

    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .compression_level(Some(1));
    let entries = [
        (format!("{table}.gdbtable"), "PONNOT.gdbtable"),
        (format!("{table}.gdbtablx"), "PONNOT.gdbtablx"),
    ];
    let total = entries
        .iter()
        .map(|(from, _)| archive.by_name(from).map(|entry| entry.size()))
        .sum::<std::result::Result<u64, _>>()?;
    let mut writer = zip::ZipWriter::new(io::BufWriter::new(File::create(partial)?));
    let mut done = 0;
    report("download", 0, total);
    for (from, to) in &entries {
        writer.start_file(*to, options)?;
        let mut counted = Counted {
            inner: archive.by_name(from)?,
            done,
            total,
        };
        io::copy(&mut counted, &mut writer)?;
        done = counted.done;
    }
    writer.finish()?;
    Ok(())
}

/// Counts the bytes read through it, for the progress of the download. `done` starts where the
/// previous entries ended.
struct Counted<R> {
    inner: R,
    done: u64,
    total: u64,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.done += n as u64;
        report("download", self.done, self.total);
        Ok(n)
    }
}

fn read_entry<R: Read + io::Seek>(archive: &mut zip::ZipArchive<R>, name: &str) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    archive.by_name(name)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The poles of the given municipalities that lie in the box, from a cached pole table.
pub fn read_poles(file: &Path, municipalities: &HashSet<u32>, bbox: [f64; 4]) -> Result<Vec<Pole>> {
    let mut archive = zip::ZipArchive::new(File::open(file)?)?;
    let index = read_entry(&mut archive, "PONNOT.gdbtablx")?;
    let mut head = Vec::new();
    archive
        .by_name("PONNOT.gdbtable")?
        .take(64 * 1024)
        .read_to_end(&mut head)?;
    let table = gdb::read_header(&head)?;

    let id_at =
        gdb::field_index(&table.fields, "COD_ID").context("BDGD_FORMAT: no COD_ID field")?;
    let kind_at =
        gdb::field_index(&table.fields, "TIP_PN").context("BDGD_FORMAT: no TIP_PN field")?;
    let mun_at = gdb::field_index(&table.fields, "MUN").context("BDGD_FORMAT: no MUN field")?;
    let shape_at =
        gdb::field_index(&table.fields, "Shape").context("BDGD_FORMAT: no Shape field")?;

    let mut rows = Rows::new(archive.by_name("PONNOT.gdbtable")?, &index)?;
    let mut poles = Vec::new();
    let mut read = 0u64;
    report("read", 0, u64::from(table.rows));
    while let Some((_, row)) = rows.next_row()? {
        read += 1;
        if read.is_multiple_of(16_384) {
            report("read", read, u64::from(table.rows));
        }
        let mut cells = Vec::with_capacity(table.fields.len());
        gdb::read_row(row, &table.fields, &mut cells)?;
        let (Cell::Str(kind), Cell::Str(mun), Cell::Point(lon, lat), Cell::Str(id)) = (
            &cells[kind_at],
            &cells[mun_at],
            &cells[shape_at],
            &cells[id_at],
        ) else {
            bail!("BDGD_FORMAT: the pole table has other types than expected");
        };
        if *kind != POLE_KIND {
            continue;
        }
        let Ok(municipality) = mun.parse::<u32>() else {
            continue;
        };
        if !municipalities.contains(&municipality) {
            continue;
        }
        if *lon < bbox[0] || *lon > bbox[2] || *lat < bbox[1] || *lat > bbox[3] {
            continue;
        }
        poles.push(Pole {
            id: id.to_string(),
            lon: *lon,
            lat: *lat,
            municipality,
        });
    }
    report("read", u64::from(table.rows), u64::from(table.rows));
    Ok(poles)
}
