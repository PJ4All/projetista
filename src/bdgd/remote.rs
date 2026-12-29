// SPDX-License-Identifier: GPL-3.0-or-later
//! The ANEEL and ArcGIS services: which distributor serves a place, and where each distributor's
//! BDGD file is. The file is read in pieces over HTTP, so only the parts that are needed travel.

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde_json::{Value, json};
use std::io::{self, Read, Seek, SeekFrom};
use std::time::Duration;

/// The layer "Distribuidora por Município" of the ANEEL service: each municipality with the
/// distributors that serve it, by IBGE code and by ANEEL agent code.
const COVERAGE_URL: &str = "https://sigel.aneel.gov.br/arcgis/rest/services/PORTAL/%C3%81rea_de_Atua%C3%A7%C3%A3o/FeatureServer/2/query";
const SEARCH_URL: &str = "https://www.arcgis.com/sharing/rest/search";
const ITEM_URL: &str = "https://www.arcgis.com/sharing/rest/content/items";
/// Bytes asked for in one request while a file is read.
const CHUNK: u64 = 4 << 20;

/// A municipality (IBGE code) and the distributors (ANEEL agent codes) that serve it.
#[derive(Debug, Clone, PartialEq)]
pub struct Coverage {
    pub municipality: u32,
    pub distributors: Vec<u32>,
}

/// A BDGD file published by ANEEL on ArcGIS.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: String,
    pub title: String,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(180))
        .user_agent("projetista")
        .build()
}

/// The municipalities that meet the box (`[west, south, east, north]`), with their distributors.
pub fn coverage(bbox: [f64; 4]) -> Result<Vec<Coverage>> {
    let geometry = json!({
        "xmin": bbox[0], "ymin": bbox[1], "xmax": bbox[2], "ymax": bbox[3],
        "spatialReference": {"wkid": 4326}
    })
    .to_string();
    let body: Value = agent()
        .get(COVERAGE_URL)
        .query("geometry", &geometry)
        .query("geometryType", "esriGeometryEnvelope")
        .query("inSR", "4326")
        .query("spatialRel", "esriSpatialRelIntersects")
        .query("outFields", "CD_GEOCMU,DIST_1,DIST_2,DIST_3")
        .query("returnGeometry", "false")
        .query("f", "json")
        .call()
        .context("NETWORK: could not reach the ANEEL map of distributors")?
        .into_json()
        .context("NETWORK: the ANEEL map of distributors sent something unreadable")?;
    if let Some(error) = body.get("error") {
        bail!("NETWORK: the ANEEL map of distributors answered {error}");
    }
    let mut areas = Vec::new();
    for feature in body["features"].as_array().into_iter().flatten() {
        let attributes = &feature["attributes"];
        let Some(municipality) = attributes["CD_GEOCMU"]
            .as_str()
            .and_then(|code| code.parse().ok())
        else {
            continue;
        };
        let mut distributors: Vec<u32> = ["DIST_1", "DIST_2", "DIST_3"]
            .iter()
            .filter_map(|key| attributes[*key].as_u64())
            .map(|code| code as u32)
            .collect();
        distributors.sort_unstable();
        distributors.dedup();
        areas.push(Coverage {
            municipality,
            distributors,
        });
    }
    Ok(areas)
}

/// The newest BDGD file of a distributor, by its ANEEL agent code. The title looks like
/// `Cemig-D_4950_2025-12-31_V11_20260821-0106`: the year is the one the data is about.
pub fn find_item(distributor: u32) -> Result<Item> {
    let body: Value = agent()
        .get(SEARCH_URL)
        .query(
            "q",
            &format!(
                "owner:aneel_aneel AND type:\"File Geodatabase\" AND title:\"_{distributor}_\""
            ),
        )
        .query("num", "100")
        .query("f", "json")
        .call()
        .context("NETWORK: could not reach ArcGIS to find the BDGD")?
        .into_json()
        .context("NETWORK: ArcGIS sent something unreadable")?;
    let pattern =
        Regex::new(&format!(r"_{distributor}_(\d{{4}})-12-31_V\d+")).expect("valid pattern");
    let mut best: Option<(u32, u64, Item)> = None;
    for result in body["results"].as_array().into_iter().flatten() {
        let Some(title) = result["title"].as_str() else {
            continue;
        };
        let Some(captures) = pattern.captures(title) else {
            continue;
        };
        let year: u32 = captures[1].parse().unwrap_or(0);
        let modified = result["modified"].as_u64().unwrap_or(0);
        let item = Item {
            id: result["id"].as_str().unwrap_or_default().to_string(),
            title: title.to_string(),
        };
        if best
            .as_ref()
            .is_none_or(|(y, m, _)| (year, modified) > (*y, *m))
        {
            best = Some((year, modified, item));
        }
    }
    best.map(|(_, _, item)| item).with_context(|| {
        format!("NO_BDGD: no BDGD file was found for the distributor {distributor}")
    })
}

/// Where the zip of an item is served from.
pub fn item_url(id: &str) -> String {
    format!("{ITEM_URL}/{id}/data")
}

/// The tables of a published geodatabase, read without downloading the rest of it.
pub struct Tables {
    url: String,
    archive: zip::ZipArchive<RangeReader>,
    /// The folder of the geodatabase inside the zip.
    folder: String,
    catalog: Vec<u8>,
    catalog_index: Vec<u8>,
}

impl Tables {
    pub fn open(item: &Item) -> Result<Self> {
        const CATALOG: &str = "a00000001.gdbtable";
        let url = item_url(&item.id);
        let mut archive = zip::ZipArchive::new(RangeReader::open(&url)?)
            .context("BDGD_FORMAT: the BDGD file is not a zip")?;
        // The geodatabase is a folder inside the zip; its catalog is table 1.
        let path = archive
            .file_names()
            .filter_map(Result::ok)
            .find(|name| name.ends_with(&format!("/{CATALOG}")))
            .map(|name| name.to_string())
            .context("BDGD_FORMAT: the BDGD has no geodatabase catalog")?;
        let catalog = super::read_entry(&mut archive, &path)?;
        let catalog_index = super::read_entry(&mut archive, &path.replace("table", "tablx"))?;
        Ok(Self {
            url,
            archive,
            folder: path.trim_end_matches(CATALOG).to_string(),
            catalog,
            catalog_index,
        })
    }

    /// Where a table is in the zip, with one of its two endings.
    pub fn path(&self, table: &str, ending: &str) -> Result<String> {
        let id = super::gdb::find_table(&self.catalog, &self.catalog_index, table)?
            .with_context(|| format!("BDGD_FORMAT: the BDGD has no {table} table"))?;
        Ok(format!("{}a{id:08x}.{ending}", self.folder))
    }

    /// Bytes to download for a table.
    pub fn size(&mut self, table: &str) -> Result<u64> {
        let mut bytes = 0;
        for ending in ["gdbtable", "gdbtablx"] {
            let path = self.path(table, ending)?;
            bytes += self.archive.by_name(&path)?.compressed_size();
        }
        Ok(bytes)
    }

    /// Bytes of a file of a table once it is unpacked.
    pub fn unpacked(&mut self, table: &str, ending: &str) -> Result<u64> {
        let path = self.path(table, ending)?;
        Ok(self.archive.by_name(&path)?.size())
    }

    pub fn whole(&mut self, table: &str, ending: &str) -> Result<Vec<u8>> {
        let path = self.path(table, ending)?;
        super::read_entry(&mut self.archive, &path)
    }

    /// The rows of a table, unpacked as they come.
    pub fn stream(&mut self, table: &str) -> Result<Box<dyn Read>> {
        let path = self.path(table, "gdbtable")?;
        let entry = self.archive.by_name(&path)?;
        let start = entry
            .data_start()
            .context("BDGD_FORMAT: the table has no start")?;
        let raw = Ahead::new(&self.url, start, entry.compressed_size());
        Ok(match entry.compression() {
            zip::CompressionMethod::Stored => Box::new(raw),
            zip::CompressionMethod::Deflated => Box::new(flate2::read::DeflateDecoder::new(raw)),
            other => bail!("BDGD_FORMAT: the table is packed with {other}"),
        })
    }
}

/// Requests at the same time while a big table is read from start to end.
const AHEAD: usize = 8;

type Piece = std::thread::JoinHandle<io::Result<Vec<u8>>>;

/// A stretch of a file over HTTP, read once from start to end. The next pieces are asked for before
/// they are needed, several at a time: a single request is held back by the server.
pub struct Ahead {
    url: String,
    agent: ureq::Agent,
    /// Where the next request starts, and where the stretch ends.
    next: u64,
    end: u64,
    coming: std::collections::VecDeque<Piece>,
    piece: io::Cursor<Vec<u8>>,
}

impl Ahead {
    pub fn new(url: &str, start: u64, len: u64) -> Self {
        Self {
            url: url.to_string(),
            agent: agent(),
            next: start,
            end: start + len,
            coming: Default::default(),
            piece: Default::default(),
        }
    }

    fn ask(&mut self) {
        while self.coming.len() < AHEAD && self.next < self.end {
            let (start, end) = (self.next, (self.next + CHUNK).min(self.end));
            let (url, agent) = (self.url.clone(), self.agent.clone());
            self.next = end;
            self.coming
                .push_back(std::thread::spawn(move || piece(&agent, &url, start, end)));
        }
    }
}

/// The bytes from `start` to before `end`, asked for again when the connection fails.
fn piece(agent: &ureq::Agent, url: &str, start: u64, end: u64) -> io::Result<Vec<u8>> {
    let mut last = io::Error::other("no answer");
    for wait in [0, 1, 4] {
        std::thread::sleep(Duration::from_secs(wait));
        let request = agent
            .get(url)
            .set("Range", &format!("bytes={start}-{}", end - 1));
        let mut bytes = Vec::with_capacity((end - start) as usize);
        let read = request.call().map_err(io::Error::other).and_then(|answer| {
            answer
                .into_reader()
                .take(end - start)
                .read_to_end(&mut bytes)
        });
        match read {
            Ok(_) if bytes.len() as u64 == end - start => return Ok(bytes),
            Ok(_) => {
                last = io::Error::new(io::ErrorKind::UnexpectedEof, "the answer was cut short")
            }
            Err(error) => last = error,
        }
    }
    Err(last)
}

impl Read for Ahead {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        loop {
            let n = self.piece.read(out)?;
            if n > 0 || out.is_empty() {
                return Ok(n);
            }
            self.ask();
            let Some(coming) = self.coming.pop_front() else {
                return Ok(0);
            };
            let bytes = coming
                .join()
                .map_err(|_| io::Error::other("a download stopped"))??;
            self.piece = io::Cursor::new(bytes);
            self.ask();
        }
    }
}

/// A file read over HTTP, a piece at a time, with the `Range` header. It is enough for the zip
/// reader, which seeks to the end of the file for the list of entries and then to each entry.
pub struct RangeReader {
    url: String,
    agent: ureq::Agent,
    len: u64,
    pos: u64,
    chunk_at: u64,
    chunk: Vec<u8>,
}

impl RangeReader {
    pub fn open(url: &str) -> Result<Self> {
        let agent = agent();
        let response = agent
            .get(url)
            .set("Range", "bytes=0-0")
            .call()
            .context("NETWORK: could not download the BDGD file")?;
        if response.status() != 206 {
            bail!("NETWORK: the server does not send parts of the BDGD file");
        }
        let len = response
            .header("Content-Range")
            .and_then(|range| range.rsplit('/').next())
            .and_then(|total| total.parse::<u64>().ok())
            .context("NETWORK: the server did not say how big the BDGD file is")?;
        Ok(Self {
            url: url.to_string(),
            agent,
            len,
            pos: 0,
            chunk_at: 0,
            chunk: Vec::new(),
        })
    }

    fn fill(&mut self) -> io::Result<()> {
        let start = self.pos;
        let end = (start + CHUNK).min(self.len) - 1;
        let response = self
            .agent
            .get(&self.url)
            .set("Range", &format!("bytes={start}-{end}"))
            .call()
            .map_err(io::Error::other)?;
        self.chunk.clear();
        response.into_reader().read_to_end(&mut self.chunk)?;
        self.chunk_at = start;
        Ok(())
    }
}

impl Read for RangeReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.pos >= self.len {
            return Ok(0);
        }
        let inside =
            self.pos >= self.chunk_at && self.pos < self.chunk_at + self.chunk.len() as u64;
        if !inside {
            self.fill()?;
            if self.chunk.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the BDGD file ended early",
                ));
            }
        }
        let offset = (self.pos - self.chunk_at) as usize;
        let count = out.len().min(self.chunk.len() - offset);
        out[..count].copy_from_slice(&self.chunk[offset..offset + count]);
        self.pos += count as u64;
        Ok(count)
    }
}

impl Seek for RangeReader {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let next: i64 = match from {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::End(delta) => self.len as i64 + delta,
            SeekFrom::Current(delta) => self.pos as i64 + delta,
        };
        if next < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start of the file",
            ));
        }
        self.pos = next as u64;
        Ok(self.pos)
    }
}
