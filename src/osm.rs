// SPDX-License-Identifier: GPL-3.0-or-later

//! Street centrelines from OpenStreetMap, fetched through the Overpass API.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};

/// Public Overpass servers, tried in this order.
const OVERPASS_URLS: [&str; 3] = [
    "https://overpass-api.de/api/interpreter",
    "https://overpass.kumi.systems/api/interpreter",
    "https://overpass.private.coffee/api/interpreter",
];

const STREET_HIGHWAY_TYPES: &str = "motorway|trunk|primary|secondary|tertiary|unclassified|residential|living_street|service|motorway_link|trunk_link|primary_link|secondary_link|tertiary_link";

/// Reads the street polylines out of a raw Overpass `out geom` response.
/// Each polyline is a list of (lon, lat) points.
pub fn parse_overpass(json: &str) -> Result<Vec<Vec<(f64, f64)>>> {
    let root: serde_json::Value = serde_json::from_str(json).context("invalid Overpass JSON")?;
    let mut streets = Vec::new();
    let Some(elements) = root.get("elements").and_then(|value| value.as_array()) else {
        return Ok(streets);
    };
    for element in elements {
        if element.get("type").and_then(|value| value.as_str()) != Some("way") {
            continue;
        }
        let Some(geometry) = element.get("geometry").and_then(|value| value.as_array()) else {
            continue;
        };
        let street: Vec<(f64, f64)> = geometry
            .iter()
            .filter_map(|point| {
                let latitude = point.get("lat")?.as_f64()?;
                let longitude = point.get("lon")?.as_f64()?;
                Some((longitude, latitude))
            })
            .collect();
        if street.len() >= 2 {
            streets.push(street);
        }
    }
    Ok(streets)
}

/// Side of the squares streets are asked in, in degrees (about 2 km).
const TILE: f64 = 0.02;
/// Margin around the cables, in degrees (about 250 m): room to pull a cable to the next streets.
const MARGIN: f64 = 0.0025;
/// Squares in one request.
const TILES_AT_ONCE: usize = 50;

/// The squares that some lines pass through, by column and row. A cable between two towns asks
/// only for the streets beside it, not for everything in the box around it.
pub fn tiles(lines: &[Vec<(f64, f64)>]) -> Vec<(i64, i64)> {
    let cell = |v: f64| (v / TILE).floor() as i64;
    let mut found = std::collections::BTreeSet::new();
    let mut add = |lon: f64, lat: f64| {
        for x in cell(lon - MARGIN)..=cell(lon + MARGIN) {
            for y in cell(lat - MARGIN)..=cell(lat + MARGIN) {
                found.insert((x, y));
            }
        }
    };
    for line in lines {
        for &(lon, lat) in line.iter().take(1) {
            add(lon, lat);
        }
        for pair in line.windows(2) {
            let (dx, dy) = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
            let parts = (dx.abs().max(dy.abs()) / MARGIN).ceil().max(1.0) as usize;
            for part in 0..=parts {
                let t = part as f64 / parts as f64;
                add(pair[0].0 + dx * t, pair[0].1 + dy * t);
            }
        }
    }
    found.into_iter().collect()
}

/// The streets around some lines. Each group of squares is kept in `cache`, and asked again only
/// after a month.
pub fn streets_along(lines: &[Vec<(f64, f64)>], cache: &Path) -> Result<Vec<Vec<(f64, f64)>>> {
    let mut streets = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for group in tiles(lines).chunks(TILES_AT_ONCE) {
        let boxes: String = group
            .iter()
            .map(|&(x, y)| {
                let (west, south) = (x as f64 * TILE, y as f64 * TILE);
                format!(
                    "way[\"highway\"~\"^({STREET_HIGHWAY_TYPES})$\"]({south:.4},{west:.4},{:.4},{:.4});",
                    south + TILE,
                    west + TILE
                )
            })
            .collect();
        let query = format!("[out:json][timeout:60];({boxes});out geom;");
        let raw = fetch(&query, cache)?;
        for street in parse_overpass(&raw)? {
            // A street on the edge of two groups comes twice.
            let key: Vec<(i64, i64)> = street
                .iter()
                .map(|p| ((p.0 * 1e7) as i64, (p.1 * 1e7) as i64))
                .collect();
            if seen.insert(key) {
                streets.push(street);
            }
        }
    }
    Ok(streets)
}

/// The file that keeps the answer to a query.
fn cache_file(query: &str, cache: &Path) -> std::path::PathBuf {
    // FNV-1a: the same in every version of the app, unlike the standard library's.
    let hash = query.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    });
    cache.join("streets").join(format!("{hash:016x}.json"))
}

fn fetch(query: &str, cache: &Path) -> Result<String> {
    let file = cache_file(query, cache);
    let kept = std::fs::read_to_string(&file).ok();
    let fresh = std::fs::metadata(&file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|at| at.elapsed().ok())
        .is_some_and(|age| age < Duration::from_secs(30 * 24 * 3600));
    if let Some(kept) = kept.as_ref().filter(|_| fresh) {
        return Ok(kept.clone());
    }
    let mut last = None;
    // A server of one's own, tried alone.
    let own = std::env::var("PROJETISTA_OVERPASS").ok();
    let urls = match &own {
        Some(url) => vec![url.as_str()],
        None => OVERPASS_URLS.to_vec(),
    };
    for url in urls {
        match ask(url, query) {
            Ok(body) => {
                if let Some(parent) = file.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                // To a temporary file first, so a crash never leaves a broken cache.
                let partial = file.with_extension("part");
                std::fs::write(&partial, &body)?;
                std::fs::rename(&partial, &file)?;
                return Ok(body);
            }
            Err(error) => last = Some(error),
        }
    }
    // Old streets are better than none.
    kept.ok_or_else(|| last.unwrap_or_else(|| anyhow::anyhow!("no server")))
}

fn ask(url: &str, query: &str) -> Result<String> {
    let mut body = String::new();
    ureq::post(url)
        .set("User-Agent", "projetista")
        .timeout(Duration::from_secs(60))
        .send_form(&[("data", query)])
        .context("Overpass request failed")?
        .into_reader()
        .read_to_string(&mut body)
        .context("reading Overpass response")?;
    // Overpass answers 200 with a `remark` and partial ways when a query times out.
    if body.contains("\"remark\"") || !body.contains("\"elements\"") {
        anyhow::bail!("Overpass returned a partial result");
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "elements": [
            {"type": "way", "id": 1, "geometry": [
                {"lat": -23.5, "lon": -46.6},
                {"lat": -23.6, "lon": -46.7},
                {"lat": -23.7, "lon": -46.8}
            ]},
            {"type": "node", "id": 2, "lat": -23.5, "lon": -46.6},
            {"type": "way", "id": 3, "geometry": [
                {"lat": 10.0, "lon": 20.0},
                {"lat": 11.0, "lon": 21.0}
            ]},
            {"type": "way", "id": 4, "geometry": [
                {"lat": 1.0, "lon": 2.0}
            ]}
        ]
    }"#;

    #[test]
    fn keeps_only_ways_with_two_or_more_points() {
        let streets = parse_overpass(SAMPLE).unwrap();
        assert_eq!(streets.len(), 2);
        assert_eq!(streets[0].len(), 3);
        assert_eq!(streets[1].len(), 2);
    }

    #[test]
    fn only_the_squares_along_the_cable_are_asked() {
        // 40 km diagonal: its box has about 400 squares.
        let found = tiles(&[vec![(-45.0, -20.0), (-44.6, -19.6)]]);
        assert!((20..=70).contains(&found.len()), "{}", found.len());
        // One vertex every 40 km still covers the way between them.
        assert!(found.contains(&(-2240, -990)));
    }

    #[test]
    fn points_are_lon_lat() {
        let streets = parse_overpass(SAMPLE).unwrap();
        assert_eq!(streets[0][0], (-46.6, -23.5));
        assert_eq!(streets[1][1], (21.0, 11.0));
    }

    #[test]
    fn missing_or_empty_elements_give_no_streets() {
        assert!(parse_overpass(r#"{"elements": []}"#).unwrap().is_empty());
        assert!(parse_overpass("{}").unwrap().is_empty());
    }

    #[test]
    fn invalid_json_is_an_error() {
        assert!(parse_overpass("not json").is_err());
    }
}
