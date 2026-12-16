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
