// SPDX-License-Identifier: GPL-3.0-or-later
//! Municipalities: their names and outlines from IBGE, and cables cut to the ones the user keeps.
//!
//! A backbone cable can cross several towns while the project is about one of them. The poles
//! already say which municipality they are in (the BDGD `MUN` field); the outlines let the
//! cables be cut at the town limits too.

use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

const NAMES_URL: &str = "https://servicodados.ibge.gov.br/api/v1/localidades/municipios";
const OUTLINE_URL: &str = "https://servicodados.ibge.gov.br/api/v3/malhas/municipios";

type Pt = (f64, f64);

/// A municipality by its IBGE code. `outline` holds every ring of its limits as `(lon, lat)`;
/// it is empty when IBGE could not be reached.
#[derive(Debug, Clone, PartialEq)]
pub struct City {
    pub code: u32,
    pub name: String,
    pub uf: String,
    pub outline: Vec<Vec<Pt>>,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(60))
        .user_agent("projetista")
        .build()
}

fn cache_file(cache: &Path, code: u32) -> PathBuf {
    cache.join("cities").join(format!("{code}.json"))
}

/// The cities of these IBGE codes, in the same order. Names and outlines are kept in the cache;
/// without the network a city keeps its code as its name and has no outline.
pub fn lookup(codes: &[u32], cache: &Path) -> Vec<City> {
    let mut cities: Vec<City> = codes
        .iter()
        .map(|&code| {
            read_cached(cache, code).unwrap_or(City {
                code,
                name: code.to_string(),
                uf: String::new(),
                outline: Vec::new(),
            })
        })
        .collect();
    let missing: Vec<u32> = cities
        .iter()
        .filter(|city| city.outline.is_empty())
        .map(|city| city.code)
        .collect();
    if missing.is_empty() {
        return cities;
    }
    let names = fetch_names(&missing).unwrap_or_default();
    for city in cities.iter_mut().filter(|city| city.outline.is_empty()) {
        if let Some((name, uf)) = names
            .iter()
            .find(|n| n.0 == city.code)
            .map(|n| (&n.1, &n.2))
        {
            city.name = name.clone();
            city.uf = uf.clone();
        }
        if let Ok(outline) = fetch_outline(city.code) {
            city.outline = outline;
        }
        if !city.outline.is_empty() && city.name != city.code.to_string() {
            write_cached(cache, city);
        }
    }
    cities
}

fn read_cached(cache: &Path, code: u32) -> Option<City> {
    let v: Value = serde_json::from_slice(&std::fs::read(cache_file(cache, code)).ok()?).ok()?;
    Some(City {
        code,
        name: v["name"].as_str()?.to_string(),
        uf: v["uf"].as_str().unwrap_or_default().to_string(),
        outline: serde_json::from_value(v["outline"].clone()).ok()?,
    })
}

fn write_cached(cache: &Path, city: &City) {
    let file = cache_file(cache, city.code);
    let body = json!({"name": city.name, "uf": city.uf, "outline": city.outline});
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, body.to_string());
}

/// Names and states of the municipalities, in one request.
fn fetch_names(codes: &[u32]) -> Result<Vec<(u32, String, String)>> {
    let list = codes
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join("|");
    let body: Value = agent()
        .get(&format!("{NAMES_URL}/{list}"))
        .query("view", "nivelado")
        .call()
        .context("NETWORK: could not reach IBGE")?
        .into_json()?;
    // One code gives an object, several an array.
    let items = match body {
        Value::Array(items) => items,
        other => vec![other],
    };
    Ok(items
        .iter()
        .filter_map(|item| {
            Some((
                item["municipio-id"].as_u64()? as u32,
                item["municipio-nome"].as_str()?.to_string(),
                item["UF-sigla"].as_str().unwrap_or_default().to_string(),
            ))
        })
        .collect())
}

/// The limits of a municipality, at the best detail IBGE publishes.
fn fetch_outline(code: u32) -> Result<Vec<Vec<Pt>>> {
    let body: Value = agent()
        .get(&format!("{OUTLINE_URL}/{code}"))
        .query("formato", "application/vnd.geo+json")
        .query("qualidade", "maxima")
        .call()
        .context("NETWORK: could not reach IBGE")?
        .into_json()?;
    Ok(outline_rings(&body))
}

/// Every ring of the polygons in a GeoJSON feature collection, feature or geometry.
pub fn outline_rings(geojson: &Value) -> Vec<Vec<Pt>> {
    fn ring(v: &Value) -> Option<Vec<Pt>> {
        v.as_array()?
            .iter()
            .map(|p| Some((p[0].as_f64()?, p[1].as_f64()?)))
            .collect()
    }
    let mut rings = Vec::new();
    let mut geometries = Vec::new();
    match geojson["type"].as_str() {
        Some("FeatureCollection") => {
            for feature in geojson["features"].as_array().into_iter().flatten() {
                geometries.push(&feature["geometry"]);
            }
        }
        Some("Feature") => geometries.push(&geojson["geometry"]),
        _ => geometries.push(geojson),
    }
    for geometry in geometries {
        let coordinates = &geometry["coordinates"];
        let polygons: Vec<&Value> = match geometry["type"].as_str() {
            Some("Polygon") => vec![coordinates],
            Some("MultiPolygon") => coordinates.as_array().into_iter().flatten().collect(),
            _ => Vec::new(),
        };
        for polygon in polygons {
            rings.extend(polygon.as_array().into_iter().flatten().filter_map(ring));
        }
    }
    rings.retain(|r| r.len() >= 3);
    rings
}

/// True when the point is inside the rings (even-odd, so holes and islands count right).
pub(crate) fn inside(rings: &[Vec<Pt>], p: Pt) -> bool {
    let mut hit = false;
    for ring in rings {
        let mut j = ring.len() - 1;
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[j]);
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
                hit = !hit;
            }
            j = i;
        }
    }
    hit
}

/// Where along `p`→`q` (0 to 1) it crosses the edge `a`→`b`, if it does.
fn crossing(p: Pt, q: Pt, a: Pt, b: Pt) -> Option<f64> {
    let r = (q.0 - p.0, q.1 - p.1);
    let s = (b.0 - a.0, b.1 - a.1);
    let denominator = r.0 * s.1 - r.1 * s.0;
    if denominator == 0.0 {
        return None;
    }
    let t = ((a.0 - p.0) * s.1 - (a.1 - p.1) * s.0) / denominator;
    let u = ((a.0 - p.0) * r.1 - (a.1 - p.1) * r.0) / denominator;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some(t)
}

/// The parts of the lines that are inside any of the cities, each with the index of the line it
/// comes from. A line that never leaves them comes back whole; one that leaves is cut where it
/// crosses the limit, and the parts outside are left out.
pub fn clip(lines: &[Vec<Pt>], cities: &[&[Vec<Pt>]]) -> Vec<(usize, Vec<Pt>)> {
    let boxes: Vec<[f64; 4]> = cities
        .iter()
        .map(|rings| {
            let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
            for &(x, y) in rings.iter().flatten() {
                b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            }
            b
        })
        .collect();
    let within = |p: Pt| {
        cities.iter().zip(&boxes).any(|(rings, b)| {
            p.0 >= b[0] && p.0 <= b[2] && p.1 >= b[1] && p.1 <= b[3] && inside(rings, p)
        })
    };
    let mut pieces = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let mut piece: Vec<Pt> = Vec::new();
        for segment in line.windows(2) {
            let (p, q) = (segment[0], segment[1]);
            let lo = (p.0.min(q.0), p.1.min(q.1));
            let hi = (p.0.max(q.0), p.1.max(q.1));
            let mut cuts = vec![0.0, 1.0];
            for (rings, b) in cities.iter().zip(&boxes) {
                if hi.0 < b[0] || lo.0 > b[2] || hi.1 < b[1] || lo.1 > b[3] {
                    continue;
                }
                for ring in rings.iter() {
                    for edge in ring
                        .windows(2)
                        .chain(std::iter::once(&[ring[ring.len() - 1], ring[0]][..]))
                    {
                        let (a, c) = (edge[0], edge[1]);
                        if a.0.max(c.0) < lo.0
                            || a.0.min(c.0) > hi.0
                            || a.1.max(c.1) < lo.1
                            || a.1.min(c.1) > hi.1
                        {
                            continue;
                        }
                        if let Some(t) = crossing(p, q, a, c) {
                            cuts.push(t);
                        }
                    }
                }
            }
            cuts.sort_by(f64::total_cmp);
            cuts.dedup();
            // The ends are kept exact, so the parts of one line join up.
            let at = |t: f64| match t {
                0.0 => p,
                1.0 => q,
                _ => (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t),
            };
            for pair in cuts.windows(2) {
                if pair[1] - pair[0] < 1e-12 {
                    continue;
                }
                let (start, end) = (at(pair[0]), at(pair[1]));
                if within(at((pair[0] + pair[1]) / 2.0)) {
                    if piece.last() != Some(&start) {
                        if piece.len() >= 2 {
                            pieces.push((index, std::mem::take(&mut piece)));
                        }
                        piece = vec![start];
                    }
                    piece.push(end);
                } else if piece.len() >= 2 {
                    pieces.push((index, std::mem::take(&mut piece)));
                } else {
                    piece.clear();
                }
            }
        }
        if piece.len() >= 2 {
            pieces.push((index, piece));
        }
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec<Pt>> {
        vec![vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]]
    }

    #[test]
    fn a_cable_inside_the_city_comes_back_whole() {
        let city = square(0.0, 0.0, 10.0, 10.0);
        let line = vec![(1.0, 1.0), (5.0, 2.0), (9.0, 9.0)];
        let pieces = clip(std::slice::from_ref(&line), &[&city]);
        assert_eq!(pieces, vec![(0, line)]);
    }

    #[test]
    fn a_backbone_is_cut_at_the_city_limit() {
        // From the chosen town (x < 10) into the next one, then back.
        let city = square(0.0, 0.0, 10.0, 10.0);
        let line = vec![(5.0, 5.0), (15.0, 5.0), (15.0, 8.0), (5.0, 8.0)];
        let pieces = clip(&[line], &[&city]);
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[0], (0, vec![(5.0, 5.0), (10.0, 5.0)]));
        assert_eq!(pieces[1], (0, vec![(10.0, 8.0), (5.0, 8.0)]));
    }

    #[test]
    fn a_cable_outside_the_chosen_cities_is_left_out() {
        let city = square(0.0, 0.0, 10.0, 10.0);
        let line = vec![(20.0, 5.0), (30.0, 5.0)];
        assert!(clip(&[line], &[&city]).is_empty());
    }

    #[test]
    fn crossing_between_two_chosen_cities_keeps_the_cable_whole() {
        let a = square(0.0, 0.0, 10.0, 10.0);
        let b = square(10.0, 0.0, 20.0, 10.0);
        let line = vec![(5.0, 5.0), (15.0, 5.0)];
        let pieces = clip(&[line], &[&a, &b]);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].1.first(), Some(&(5.0, 5.0)));
        assert_eq!(pieces[0].1.last(), Some(&(15.0, 5.0)));
    }

    #[test]
    fn reads_polygons_and_multipolygons() {
        let polygon = json!({"type": "FeatureCollection", "features": [{"type": "Feature",
            "geometry": {"type": "Polygon", "coordinates": [[[0, 0], [1, 0], [1, 1], [0, 0]]]}}]});
        assert_eq!(outline_rings(&polygon).len(), 1);
        let multi = json!({"type": "MultiPolygon", "coordinates": [
            [[[0, 0], [1, 0], [1, 1], [0, 0]]], [[[5, 5], [6, 5], [6, 6], [5, 5]]]]});
        let rings = outline_rings(&multi);
        assert_eq!(rings.len(), 2);
        assert!(inside(&rings, (5.8, 5.2)));
        assert!(!inside(&rings, (3.0, 3.0)));
    }
}
