// SPDX-License-Identifier: GPL-3.0-or-later

//! Street centrelines from OpenStreetMap, fetched through the Overpass API.

use std::io::Read;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};

const OVERPASS_URL: &str = "https://overpass-api.de/api/interpreter";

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

/// Returns the streets inside the bounding box. The raw response is cached at
/// `cache_path`; when that file exists it is read instead of querying Overpass.
pub fn fetch_streets(
    south: f64,
    west: f64,
    north: f64,
    east: f64,
    cache_path: &Path,
) -> Result<Vec<Vec<(f64, f64)>>> {
    let raw_json = if cache_path.exists() {
        eprintln!("osm: reading cached streets from {}", cache_path.display());
        std::fs::read_to_string(cache_path)
            .with_context(|| format!("reading {}", cache_path.display()))?
    } else {
        let query = format!(
            "[out:json][timeout:60];way[\"highway\"~\"^({STREET_HIGHWAY_TYPES})$\"]({south},{west},{north},{east});out geom;"
        );
        eprintln!("osm: fetching streets from Overpass");
        let mut body = String::new();
        ureq::post(OVERPASS_URL)
            .set("User-Agent", "projetista")
            .timeout(Duration::from_secs(60))
            .send_form(&[("data", query.as_str())])
            .context("Overpass request failed")?
            .into_reader()
            .read_to_string(&mut body)
            .context("reading Overpass response")?;
        // Overpass answers 200 with a `remark` and partial ways when a query times out.
        if body.contains("\"remark\"") {
            anyhow::bail!("Overpass returned a partial result (timeout); not cached");
        }
        if let Some(parent) = cache_path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        // Write to a temporary file first, so a crash never leaves a broken cache.
        let temporary_path = cache_path.with_extension("json.tmp");
        std::fs::write(&temporary_path, &body)
            .with_context(|| format!("writing {}", temporary_path.display()))?;
        std::fs::rename(&temporary_path, cache_path)
            .with_context(|| format!("renaming to {}", cache_path.display()))?;
        body
    };
    parse_overpass(&raw_json)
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
