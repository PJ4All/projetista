// SPDX-License-Identifier: GPL-3.0-or-later
//! Decides which poles the cables really hang from.
//!
//! A drawn cable is rarely on top of its poles: it can be 10 m off, about as far as the poles of
//! the other side of the street, so the distance from a pole to the cable does not tell whether it
//! is used. What tells is the route: a cable goes from pole to pole, from its start to its end.
//!
//! So each cable gets the cheapest chain of poles that follows it. A chain pays for spans longer
//! than a real one (a stretch of cable without poles), for crossing the street, for running far
//! from the drawing, and for poles no other cable uses, so cables of one street share one row.

use crate::geo::{self, GRS80};
use std::collections::HashMap;

/// Default greatest distance from a cable to its poles, in metres.
pub const REACH_M: f64 = 30.0;

/// Default longest span, in metres, that costs nothing.
pub const SPAN_M: f64 = 45.0;
/// The longest stretch, in metres, from an end of the cable to its first pole that costs nothing.
const END_M: f64 = 25.0;
/// Spans and ends longer than this, in metres, are reported as cable without poles.
const BARE_M: f64 = 60.0;
/// Chains do not join poles farther apart along the cable than this, in metres.
const JOIN_M: f64 = 400.0;
/// A pole this close to the line between two poles of a chain, in metres, holds the cable too.
const ON_SPAN_M: f64 = 3.0;

/// Cost of each metre of a span beyond `SPAN_M`.
const COST_LONG: f64 = 5.0;
/// Cost of each metre along the cable, for each metre away from it.
const COST_AWAY: f64 = 0.015;
/// Cost of each metre moved sideways between two poles.
const COST_CROSS: f64 = 0.5;
/// Cost of each metre along poles that no other cable uses. It is per metre, not per pole, so that
/// a row is not preferred for having fewer poles.
const COST_NEW: f64 = 0.7;
/// The same beside the poles of an anchored cable: the user said which side that street uses.
const COST_NEW_BY_ANCHOR: f64 = 1.7;
const BY_ANCHOR_M: f64 = 25.0;
/// Times every cable is routed: from the second on, knowing the poles of all the others.
const PASSES: usize = 3;

/// Side of the cells poles are indexed in, in metres.
const CELL_M: f64 = 50.0;

type Point = [f64; 2];

/// A pole in degrees (`lon`, `lat`), with its ID from the `name` tag.
#[derive(Debug, Clone, PartialEq)]
pub struct Pole {
    pub id: String,
    pub lon: f64,
    pub lat: f64,
    /// IBGE code of its municipality, from the BDGD; 0 when not known.
    pub municipality: u32,
    /// True when the BDGD says it is outside the towns.
    pub rural: bool,
}

/// How poles are chosen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// Greatest distance from a cable to its poles, in metres.
    pub reach_m: f64,
    /// The longest span wanted, in metres.
    pub span_m: f64,
    /// How much cables prefer the poles other cables already use: 1 is normal, 0 does not care.
    pub share: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            reach_m: REACH_M,
            span_m: SPAN_M,
            share: 1.0,
        }
    }
}

impl Options {
    /// Spans and ends longer than this, in metres, are cable without poles.
    pub fn bare_m(&self) -> f64 {
        self.span_m.max(BARE_M)
    }
}

/// Result for one pole: `used` is true when a cable hangs from it.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub id: String,
    pub used: bool,
    /// Distance to the closest cable, when it is within reach.
    pub cable_distance_m: Option<f64>,
}

/// A wire tied to the pole it hangs from: `cable` indexes the cables, `pole` the poles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    pub cable: usize,
    pub pole: usize,
}

/// The poles the cables hang from.
#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    /// One per pole, in their order.
    pub verdicts: Vec<Verdict>,
    /// Metres of cable in stretches without poles.
    pub bare_m: f64,
    /// For each cable, the poles it hangs from in order: the pole, and metres along the cable.
    pub chains: Vec<Vec<(usize, f64)>>,
}

/// A pole beside a cable: its place along it, and its signed distance from it (left is positive).
#[derive(Debug, Clone, Copy)]
struct Place {
    along: f64,
    offset: f64,
    pole: usize,
}

/// Finds the poles each cable hangs from. `cables` are lines in degrees (`lon`, `lat`), projected
/// to UTM `zone` (`south` for the southern hemisphere) to measure in metres. Only poles within
/// `options.reach_m` of a cable are considered. A cable with an anchor passes by the anchor's pole and
/// keeps to its side of the street.
pub fn link(
    poles: &[Pole],
    cables: &[Vec<(f64, f64)>],
    zone: u8,
    south: bool,
    options: Options,
    anchors: &[Anchor],
) -> Link {
    let reach_m = options.reach_m;
    let project = |lon: f64, lat: f64| -> Point {
        let (east, north) = geo::geo_to_utm_el(lat, lon, zone, south, GRS80);
        [east, north]
    };
    let points: Vec<Point> = poles
        .iter()
        .map(|pole| project(pole.lon, pole.lat))
        .collect();
    let lines: Vec<Vec<Point>> = cables
        .iter()
        .map(|line| line.iter().map(|&(lon, lat)| project(lon, lat)).collect())
        .collect();
    let lengths: Vec<f64> = lines
        .iter()
        .map(|line| line.windows(2).map(|s| distance(s[0], s[1])).sum())
        .collect();

    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (index, point) in points.iter().enumerate() {
        grid.entry(cell(*point)).or_default().push(index);
    }

    let mut cable_distance: Vec<Option<f64>> = vec![None; poles.len()];
    // For each cable, the poles beside it, in order, and which of those are anchors.
    let mut beside: Vec<Vec<Place>> = Vec::with_capacity(lines.len());
    let mut fixed: Vec<Vec<usize>> = Vec::with_capacity(lines.len());
    for (cable, line) in lines.iter().enumerate() {
        let mut places = Vec::new();
        for pole in near_line(line, &grid, reach_m) {
            places.extend(passes(line, points[pole], reach_m).into_iter().map(
                |(along, offset)| Place {
                    along,
                    offset,
                    pole,
                },
            ));
        }
        for place in &places {
            let best = &mut cable_distance[place.pole];
            *best = Some(best.map_or(place.offset.abs(), |known: f64| {
                known.min(place.offset.abs())
            }));
        }
        let mut tied: Vec<Place> = Vec::new();
        for anchor in anchors
            .iter()
            .filter(|anchor| anchor.cable == cable && anchor.pole < points.len())
        {
            // Where the cable is closest to the pole, however far that is.
            let closest = passes(line, points[anchor.pole], f64::INFINITY)
                .into_iter()
                .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()));
            if let Some((along, offset)) = closest {
                places.retain(|place| place.pole != anchor.pole);
                tied.retain(|place| place.pole != anchor.pole);
                tied.push(Place {
                    along,
                    offset,
                    pole: anchor.pole,
                });
            }
        }
        places.extend(&tied);
        places.sort_by(|a, b| a.along.total_cmp(&b.along).then(a.pole.cmp(&b.pole)));
        fixed.push(
            (0..places.len())
                .filter(|&at| tied.iter().any(|place| place.pole == places[at].pole))
                .collect(),
        );
        beside.push(places);
    }

    // Anchored cables first, then the longest: the others follow the rows those choose.
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|&a, &b| {
        fixed[a]
            .is_empty()
            .cmp(&fixed[b].is_empty())
            .then(lengths[b].total_cmp(&lengths[a]))
    });

    let mut users = vec![0u32; poles.len()]; // how many cables use each pole
    let mut held: Vec<Vec<usize>> = vec![Vec::new(); lines.len()]; // the poles of each cable
    let mut chains: Vec<Vec<(usize, f64)>> = vec![Vec::new(); lines.len()];
    let mut bare = lengths.clone();
    let mut by_anchor = vec![false; poles.len()];
    for pass in 0..PASSES {
        for &cable in &order {
            let anchored = !fixed[cable].is_empty();
            if anchored && pass > 0 {
                continue; // nothing the other cables choose changes it
            }
            for pole in held[cable].drain(..) {
                users[pole] -= 1;
            }
            let pole_cost = |pole: usize| match (users[pole] > 0 || anchored, by_anchor[pole]) {
                (true, _) => 0.0,
                (false, true) => COST_NEW_BY_ANCHOR,
                (false, false) => COST_NEW * options.share,
            };
            let places = &beside[cable];
            let chain = route(
                places,
                &fixed[cable],
                &points,
                lengths[cable],
                options.span_m,
                pole_cost,
            );
            let (Some(&first), Some(&last)) = (chain.first(), chain.last()) else {
                continue;
            };

            let spans = chain
                .windows(2)
                .map(|pair| distance(points[places[pair[0]].pole], points[places[pair[1]].pole]));
            let ends = [places[first].along, lengths[cable] - places[last].along];
            bare[cable] = spans
                .chain(ends)
                .filter(|length| *length > options.bare_m())
                .sum();

            let mut poles_held: Vec<usize> = chain.iter().map(|&at| places[at].pole).collect();
            for pair in chain.windows(2) {
                let span = [points[places[pair[0]].pole], points[places[pair[1]].pole]];
                let between = &places[pair[0] + 1..pair[1]];
                poles_held.extend(
                    between
                        .iter()
                        .map(|place| place.pole)
                        .filter(|&pole| against(points[pole], span[0], span[1]).0 < ON_SPAN_M),
                );
            }
            poles_held.sort_unstable();
            poles_held.dedup();
            // Along the cable, with the poles its spans pass over.
            chains[cable] = places[first_at(&chain)..=last_at(&chain)]
                .iter()
                .enumerate()
                .filter(|(at, place)| {
                    let at = at + first_at(&chain);
                    chain.contains(&at)
                        || chain.iter().all(|&other| places[other].pole != place.pole)
                            && poles_held.binary_search(&place.pole).is_ok()
                })
                .map(|(_, place)| (place.pole, place.along))
                .collect();
            for &pole in &poles_held {
                users[pole] += 1;
                if anchored {
                    for other in near_line(&[points[pole], points[pole]], &grid, BY_ANCHOR_M) {
                        by_anchor[other] |= distance(points[pole], points[other]) <= BY_ANCHOR_M;
                    }
                }
            }
            held[cable] = poles_held;
        }
    }

    let verdicts = poles
        .iter()
        .enumerate()
        .map(|(index, pole)| Verdict {
            id: pole.id.clone(),
            used: users[index] > 0,
            cable_distance_m: cable_distance[index],
        })
        .collect();
    Link {
        verdicts,
        bare_m: bare
            .iter()
            .filter(|length| **length > options.bare_m())
            // From +0: an empty sum of floats is -0, shown as "-0 m".
            .fold(0.0, |sum, length| sum + length),
        chains,
    }
}

/// Hangs the nearest cable on each of the poles `seen` holding one that no chain goes through, in its
/// place along the cable. The other poles stay as they were.
pub fn hang(
    chains: &mut [Vec<(usize, f64)>],
    poles: &[Pole],
    cables: &[Vec<(f64, f64)>],
    zone: u8,
    south: bool,
    seen: &[usize],
) {
    /// Farther than this, in metres, the cable was taken somewhere else since.
    const NEAR_M: f64 = 40.0;
    let project = |lon: f64, lat: f64| -> Point {
        let (east, north) = geo::geo_to_utm_el(lat, lon, zone, south, GRS80);
        [east, north]
    };
    let left: Vec<usize> = seen
        .iter()
        .copied()
        .filter(|pole| chains.iter().flatten().all(|link| link.0 != *pole))
        .collect();
    if left.is_empty() {
        return;
    }
    let lines: Vec<Vec<Point>> = cables
        .iter()
        .map(|line| line.iter().map(|&(lon, lat)| project(lon, lat)).collect())
        .collect();
    for pole in left {
        let point = project(poles[pole].lon, poles[pole].lat);
        let nearest = lines
            .iter()
            .enumerate()
            .flat_map(|(cable, line)| {
                passes(line, point, NEAR_M)
                    .into_iter()
                    .map(move |p| (cable, p))
            })
            .min_by(|a, b| a.1.1.abs().total_cmp(&b.1.1.abs()));
        if let Some((cable, (along, _))) = nearest {
            let chain = &mut chains[cable];
            let at = chain.partition_point(|link| link.1 <= along);
            chain.insert(at, (pole, along));
        }
    }
}

/// A cable drawn from pole to pole: its start, the poles it hangs from, its end. Where the poles
/// are too far apart to be one span, it follows the cable between them.
pub fn strung(
    cable: &[(f64, f64)],
    chain: &[(usize, f64)],
    poles: &[Pole],
    zone: u8,
    south: bool,
    options: Options,
) -> Vec<(f64, f64)> {
    if chain.is_empty() || cable.len() < 2 {
        return cable.to_vec();
    }
    let project = |&(lon, lat): &(f64, f64)| -> Point {
        let (east, north) = geo::geo_to_utm_el(lat, lon, zone, south, GRS80);
        [east, north]
    };
    let mut vertices = vec![(0.0, cable[0])];
    for pair in cable.windows(2) {
        let along = vertices[vertices.len() - 1].0 + distance(project(&pair[0]), project(&pair[1]));
        vertices.push((along, pair[1]));
    }
    let length = vertices[vertices.len() - 1].0;
    let mut stops: Vec<(f64, (f64, f64))> = vec![(0.0, cable[0])];
    stops.extend(
        chain
            .iter()
            .map(|&(pole, along)| (along, (poles[pole].lon, poles[pole].lat))),
    );
    stops.push((length, cable[cable.len() - 1]));
    let mut line = vec![stops[0].1];
    for pair in stops.windows(2) {
        if distance(project(&pair[0].1), project(&pair[1].1)) > options.bare_m() {
            line.extend(
                vertices
                    .iter()
                    .filter(|vertex| vertex.0 > pair[0].0 + 1.0 && vertex.0 < pair[1].0 - 1.0)
                    .map(|vertex| vertex.1),
            );
        }
        if line.last() != Some(&pair[1].1) {
            line.push(pair[1].1);
        }
    }
    line
}

fn first_at(chain: &[usize]) -> usize {
    chain.first().copied().unwrap_or(0)
}
fn last_at(chain: &[usize]) -> usize {
    chain.last().copied().unwrap_or(0)
}

/// The cheapest chain of poles along a cable, as indexes of `places` (sorted along the cable). It
/// goes through every place of `fixed`. Empty only when there are no places.
fn route(
    places: &[Place],
    fixed: &[usize],
    points: &[Point],
    length: f64,
    span_m: f64,
    pole_cost: impl Fn(usize) -> f64,
) -> Vec<usize> {
    // An anchored cable was drawn away from its poles by the offset of its closest anchor.
    let away = |place: &Place| {
        let anchor = fixed.iter().map(|&at| &places[at]).min_by(|a, b| {
            (a.along - place.along)
                .abs()
                .total_cmp(&(b.along - place.along).abs())
        });
        (place.offset - anchor.map_or(0.0, |anchor| anchor.offset)).abs()
    };
    let away: Vec<f64> = places.iter().map(away).collect();
    let new: Vec<f64> = places.iter().map(|place| pole_cost(place.pole)).collect();
    let end_cost = |gap: f64, at: usize| {
        COST_LONG * (gap - END_M).max(0.0)
            + (COST_AWAY * away[at] + new[at]) * (gap.min(span_m) + 15.0)
    };

    // For each place, the cost of the best chain that ends there, and the place before it.
    let mut best: Vec<(f64, Option<usize>)> = Vec::with_capacity(places.len());
    for (at, place) in places.iter().enumerate() {
        // The chain cannot skip the last anchor before this place.
        let anchor = fixed.iter().copied().rfind(|&fixed| fixed < at);
        let mut choice = match anchor {
            None => (end_cost(place.along, at), None),
            Some(_) => (f64::INFINITY, None),
        };
        for before in (anchor.unwrap_or(0)..at).rev() {
            let previous = &places[before];
            let along = place.along - previous.along;
            if along > JOIN_M && anchor.is_none() {
                break;
            }
            if previous.pole == place.pole {
                continue;
            }
            let span = distance(points[place.pole], points[previous.pole]);
            let cost = best[before].0
                + COST_LONG * (span - span_m).max(0.0)
                + (span - along).max(0.0)
                + COST_CROSS * (place.offset - previous.offset).abs()
                + (COST_AWAY * (away[at] + away[before]) + new[at] + new[before]) / 2.0 * along;
            if cost < choice.0 {
                choice = (cost, Some(before));
            }
        }
        best.push(choice);
    }

    let first_end = fixed.last().copied().unwrap_or(0);
    let total = |at: usize| best[at].0 + end_cost(length - places[at].along, at);
    let mut at = (first_end..places.len()).min_by(|&a, &b| total(a).total_cmp(&total(b)));
    let mut chain = Vec::new();
    while let Some(index) = at {
        chain.push(index);
        at = best[index].1;
    }
    chain.reverse();
    chain
}

/// Each time a line passes within `reach` of a point: the closest place of that pass, as the
/// distance along the line and the signed distance from it.
fn passes(line: &[Point], point: Point, reach: f64) -> Vec<(f64, f64)> {
    let mut found = Vec::new();
    let mut current: Option<(f64, f64)> = None;
    let mut start = 0.0;
    for segment in line.windows(2) {
        let length = distance(segment[0], segment[1]);
        if length == 0.0 {
            continue;
        }
        let (gap, along, side) = against(point, segment[0], segment[1]);
        if gap > reach {
            found.extend(current.take());
        } else if current.is_none_or(|(_, offset)| gap < offset.abs()) {
            current = Some((start + along, gap.copysign(side)));
        }
        start += length;
    }
    found.extend(current);
    found
}

/// A point against a segment: the distance, how far along it the closest place is, and a number
/// that is positive on the left of it and negative on the right.
fn against(point: Point, from: Point, to: Point) -> (f64, f64, f64) {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let (px, py) = (point[0] - from[0], point[1] - from[1]);
    let length = dx.hypot(dy);
    if length == 0.0 {
        return (px.hypot(py), 0.0, 1.0);
    }
    let along = ((px * dx + py * dy) / length).clamp(0.0, length);
    let gap = (px - along * dx / length).hypot(py - along * dy / length);
    (gap, along, dx * py - dy * px)
}

fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn cell(point: Point) -> (i64, i64) {
    (
        (point[0] / CELL_M).floor() as i64,
        (point[1] / CELL_M).floor() as i64,
    )
}

/// The poles in the cells around a line: every pole within `reach` of it, and some more.
fn near_line(line: &[Point], grid: &HashMap<(i64, i64), Vec<usize>>, reach: f64) -> Vec<usize> {
    let mut found = Vec::new();
    for segment in line.windows(2) {
        let low = cell([
            segment[0][0].min(segment[1][0]) - reach,
            segment[0][1].min(segment[1][1]) - reach,
        ]);
        let high = cell([
            segment[0][0].max(segment[1][0]) + reach,
            segment[0][1].max(segment[1][1]) + reach,
        ]);
        for x in low.0..=high.0 {
            for y in low.1..=high.1 {
                found.extend(grid.get(&(x, y)).into_iter().flatten().copied());
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZONE: u8 = 23;
    const EAST: f64 = 500_000.0;
    const NORTH: f64 = 7_700_000.0;

    /// Metres from a fixed place, as KML `(lon, lat)`.
    fn at(x: f64, y: f64) -> (f64, f64) {
        let (lat, lon) = geo::utm_to_geo_el(EAST + x, NORTH + y, ZONE, true, GRS80);
        (lon, lat)
    }

    /// A row of poles named `a0`, `a1`... every 35 m at `y`, the first at `x`.
    fn row(name: &str, x: f64, y: f64, count: usize) -> Vec<Pole> {
        (0..count)
            .map(|index| {
                let (lon, lat) = at(x + 35.0 * index as f64, y);
                Pole {
                    id: format!("{name}{index}"),
                    lon,
                    lat,
                    municipality: 0,
                    rural: false,
                }
            })
            .collect()
    }

    fn used(link: &Link) -> Vec<&str> {
        link.verdicts
            .iter()
            .filter(|verdict| verdict.used)
            .map(|verdict| verdict.id.as_str())
            .collect()
    }

    fn run(poles: &[Pole], cables: &[Vec<(f64, f64)>], anchors: &[Anchor]) -> Link {
        link(poles, cables, ZONE, true, Options::default(), anchors)
    }

    #[test]
    fn takes_one_side_of_the_street() {
        // The cable is drawn almost in the middle of the street, with poles on both sides.
        let poles = [row("near", 0.0, 5.0, 6), row("far", 15.0, -7.0, 6)].concat();
        let link = run(&poles, &[vec![at(0.0, 0.0), at(180.0, 0.0)]], &[]);
        assert_eq!(
            used(&link),
            ["near0", "near1", "near2", "near3", "near4", "near5"]
        );
        assert_eq!(link.bare_m, 0.0);
    }

    #[test]
    fn a_cable_drawn_far_from_its_poles_still_gets_them() {
        let poles = row("a", 0.0, 14.0, 6);
        let link = run(&poles, &[vec![at(0.0, 0.0), at(180.0, 0.0)]], &[]);
        assert_eq!(used(&link).len(), 6);
        assert!((link.verdicts[2].cable_distance_m.unwrap() - 14.0).abs() < 0.1);
    }

    #[test]
    fn crosses_the_street_when_the_row_ends() {
        let poles = [row("a", 0.0, 5.0, 4), row("b", 140.0, -5.0, 4)].concat();
        let link = run(&poles, &[vec![at(0.0, 0.0), at(250.0, 0.0)]], &[]);
        assert_eq!(used(&link).len(), 8);
    }

    #[test]
    fn cables_of_one_street_share_one_row() {
        // The short cable is nearer to the other row, but not enough to open a second one.
        let poles = [row("a", 0.0, 5.0, 8), row("b", 15.0, -5.0, 8)].concat();
        let cables = [
            vec![at(0.0, 2.0), at(250.0, 2.0)],
            vec![at(30.0, -2.0), at(200.0, -2.0)],
        ];
        assert!(
            used(&run(&poles, &cables, &[]))
                .iter()
                .all(|id| id.starts_with('a'))
        );
    }

    #[test]
    fn an_anchor_sets_the_side_for_the_whole_street() {
        let poles = [row("a", 0.0, 5.0, 12), row("b", 15.0, -9.0, 12)].concat();
        // A second cable of the street, not anchored and drawn on the poles of the other side.
        let cables = [
            vec![at(0.0, 0.0), at(400.0, 0.0)],
            vec![at(0.0, 5.0), at(390.0, 5.0)],
        ];
        assert!(
            used(&run(&poles, &cables, &[]))
                .iter()
                .all(|id| id.starts_with('a'))
        );
        let anchored = run(
            &poles,
            &cables,
            &[Anchor {
                cable: 0,
                pole: 12 + 5,
            }],
        );
        assert_eq!(used(&anchored).len(), 12);
        assert!(used(&anchored).iter().all(|id| id.starts_with('b')));
    }

    #[test]
    fn an_anchor_out_of_reach_is_used() {
        let poles = [row("a", 0.0, 5.0, 4), row("far", 50.0, 60.0, 1)].concat();
        let link = run(
            &poles,
            &[vec![at(0.0, 0.0), at(110.0, 0.0)]],
            &[Anchor { cable: 0, pole: 4 }],
        );
        assert!(used(&link).contains(&"far0"));
    }

    #[test]
    fn poles_of_a_crossing_street_are_not_used() {
        let mut poles = row("a", 0.0, 4.0, 6);
        for (index, y) in [-25.0, 25.0].into_iter().enumerate() {
            let (lon, lat) = at(88.0, y);
            poles.push(Pole {
                id: format!("side{index}"),
                lon,
                lat,
                municipality: 0,
                rural: false,
            });
        }
        let link = run(&poles, &[vec![at(0.0, 0.0), at(180.0, 0.0)]], &[]);
        assert!(used(&link).iter().all(|id| id.starts_with('a')));
    }

    #[test]
    fn cable_without_poles_is_reported() {
        let link = run(
            &row("a", 0.0, 300.0, 3),
            &[vec![at(0.0, 0.0), at(200.0, 0.0)]],
            &[],
        );
        assert!(used(&link).is_empty());
        assert!((link.bare_m - 200.0).abs() < 0.5);
        assert_eq!(run(&[], &[], &[]).bare_m, 0.0);
        assert!(run(&[], &[], &[]).bare_m.is_sign_positive());
    }
}
