// SPDX-License-Identifier: GPL-3.0-or-later
//! The street network: cables follow it, poles stand beside it.
//!
//! - [`Streets::align`] puts a drawn cable on the centre line of the streets it follows. The whole
//!   route is matched at once (hidden Markov model, Viterbi), so a cable drawn with few vertices
//!   still follows every curve, and one passing a crossing does not jump to the other street.
//!   Stretches with no street beside them (woods, hills) stay as drawn.
//! - [`Streets::pull`] sends a cable through a chosen place and on to its end.
//! - [`Streets::kerb`] moves a pole registered on the road or inside a block to the kerb.

mod ways;

pub use ways::{Aim, Plan};
mod worth;
pub use worth::Worth;

use crate::geo::{self, GRS80};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

type Point = [f64; 2];
type Line = Vec<(f64, f64)>;

/// Farthest a street can be from the cable drawn along it, in metres.
const REACH_M: f64 = 45.0;
/// Distance between the places of the cable that are matched, in metres.
const STEP_M: f64 = 15.0;
/// Typical distance from a drawn cable to the centre of its street, in metres.
const DRAWN_M: f64 = 12.0;
/// How different a step along the streets may be from the same step on the drawing, in metres.
const DETOUR_M: f64 = 8.0;
/// Cost of a place with no street, about that of a street 32 m away.
const COST_OFF: f64 = 3.5;
/// Cost of leaving the streets or coming back to them.
const COST_LEAVE: f64 = 4.0;
/// Streets considered for each place.
const CANDIDATES: usize = 8;
/// An end this much farther from the street than the rest of its cable goes into a property: the
/// cable still reaches it.
const DROP_M: f64 = 12.0;
/// Cable ends drawn this close to another cable are joined to it.
const JOIN_M: f64 = 3.0;
/// A pull never looks for streets farther than this along them.
const PULL_M: f64 = 4000.0;
/// A cable that comes back by the way it went is this much worse than one that goes on.
const COST_BACK_M: f64 = 200.0;

/// The kerb is between these distances from the centre of a street.
const KERB_NEAR_M: f64 = 4.0;
const KERB_FAR_M: f64 = 6.5;
/// Town poles farther than this from every street are really away from it.
pub const KERB_REACH_M: f64 = 25.0;

const CELL_M: f64 = 50.0;

struct Edge {
    from: usize,
    to: usize,
    length: f64,
}

/// A place on a street.
#[derive(Clone, Copy, Debug)]
struct Spot {
    edge: usize,
    /// Metres from the start of the edge.
    along: f64,
    point: Point,
    /// Metres from the place that was asked for.
    gap: f64,
}

/// Shortest ways from a spot: metres to each node reached, and the node before it.
type Ways = HashMap<usize, (f64, Option<usize>)>;

/// A way to a place: its cost in metres, and the node or place it comes from.
type Way = Option<(f64, usize)>;

pub struct Streets {
    zone: u8,
    south: bool,
    nodes: Vec<Point>,
    edges: Vec<Edge>,
    near: Vec<Vec<usize>>,
    grid: HashMap<(i64, i64), Vec<usize>>,
}

impl Streets {
    /// Builds the network from street lines in degrees. Streets that cross share a vertex, as in
    /// OpenStreetMap. The work is done in metres of UTM `zone`.
    pub fn new(streets: &[Line], zone: u8, south: bool) -> Self {
        let mut net = Streets {
            zone,
            south,
            nodes: Vec::new(),
            edges: Vec::new(),
            near: Vec::new(),
            grid: HashMap::new(),
        };
        let mut known: HashMap<(i64, i64), usize> = HashMap::new();
        for street in streets {
            let mut previous: Option<usize> = None;
            for &(lon, lat) in street {
                let key = ((lon * 1e7).round() as i64, (lat * 1e7).round() as i64);
                let node = *known.entry(key).or_insert_with(|| {
                    net.nodes.push(net.project(lon, lat));
                    net.near.push(Vec::new());
                    net.nodes.len() - 1
                });
                if let Some(from) = previous.filter(|&from| from != node) {
                    let edge = net.edges.len();
                    let (a, b) = (net.nodes[from], net.nodes[node]);
                    net.edges.push(Edge {
                        from,
                        to: node,
                        length: distance(a, b),
                    });
                    net.near[from].push(edge);
                    net.near[node].push(edge);
                    for cell in cells(a, b, 0.0) {
                        net.grid.entry(cell).or_default().push(edge);
                    }
                }
                previous = Some(node);
            }
        }
        net
    }

    pub fn is_empty(&self) -> bool {
        self.edges.is_empty()
    }

    fn project(&self, lon: f64, lat: f64) -> Point {
        let (east, north) = geo::geo_to_utm_el(lat, lon, self.zone, self.south, GRS80);
        [east, north]
    }
    fn degrees(&self, point: Point) -> (f64, f64) {
        let (lat, lon) = geo::utm_to_geo_el(point[0], point[1], self.zone, self.south, GRS80);
        (lon, lat)
    }
    fn metres(&self, line: &[(f64, f64)]) -> Vec<Point> {
        line.iter().map(|&(x, y)| self.project(x, y)).collect()
    }

    /// The streets within `reach` of a point, the closest first. A crossing counts once.
    fn spots(&self, point: Point, reach: f64) -> Vec<Spot> {
        let mut edges: Vec<usize> = cells(point, point, reach)
            .filter_map(|cell| self.grid.get(&cell))
            .flatten()
            .copied()
            .collect();
        edges.sort_unstable();
        edges.dedup();
        let mut spots: Vec<Spot> = edges
            .into_iter()
            .map(|edge| {
                let e = &self.edges[edge];
                let (gap, along, foot) = closest(point, self.nodes[e.from], self.nodes[e.to]);
                Spot {
                    edge,
                    along,
                    point: foot,
                    gap,
                }
            })
            .filter(|spot| spot.gap <= reach)
            .collect();
        spots.sort_by(|a, b| a.gap.total_cmp(&b.gap));
        let mut kept: Vec<Spot> = Vec::new();
        for spot in spots {
            if kept.iter().all(|k| distance(k.point, spot.point) > 0.5) {
                kept.push(spot);
            }
        }
        kept
    }

    /// The shortest way along the streets between two points (degrees).
    pub fn route(&self, from: (f64, f64), to: (f64, f64)) -> Option<Line> {
        let start = *self.spots(self.project(from.0, from.1), REACH_M).first()?;
        let end = *self.spots(self.project(to.0, to.1), REACH_M).first()?;
        let ways = self.ways_from(&start, 5.0 * PULL_M);
        let mut line = vec![start.point];
        if let (_, Some(node)) = self.between(&start, &ways, &end)? {
            line.extend(self.corners(&ways, node));
        }
        line.push(end.point);
        Some(line.into_iter().map(|point| self.degrees(point)).collect())
    }

    /// Metres from a point (degrees) to the closest street within `reach`.
    pub fn distance_m(&self, lon: f64, lat: f64, reach: f64) -> Option<f64> {
        self.spots(self.project(lon, lat), reach)
            .first()
            .map(|spot| spot.gap)
    }

    /// Dijkstra from a set of nodes with a first distance, up to `limit` metres.
    fn ways(&self, starts: &[(usize, f64)], limit: f64, closed: Option<usize>) -> Ways {
        let mut found: Ways = HashMap::new();
        let mut queue = BinaryHeap::new();
        // Millimetres, so the heap can order them.
        let key = |metres: f64| Reverse((metres * 1000.0) as u64);
        for &(node, metres) in starts {
            if metres <= limit && found.get(&node).is_none_or(|known| metres < known.0) {
                found.insert(node, (metres, None));
                queue.push((key(metres), node));
            }
        }
        while let Some((at, node)) = queue.pop() {
            let metres = found[&node].0;
            if key(metres).0 < at.0 {
                continue;
            }
            for &edge in &self.near[node] {
                if closed == Some(edge) {
                    continue;
                }
                let e = &self.edges[edge];
                let next = if e.from == node { e.to } else { e.from };
                let total = metres + e.length;
                if total <= limit && found.get(&next).is_none_or(|known| total < known.0) {
                    found.insert(next, (total, Some(node)));
                    queue.push((key(total), next));
                }
            }
        }
        found
    }

    fn ways_from(&self, spot: &Spot, limit: f64) -> Ways {
        let e = &self.edges[spot.edge];
        self.ways(
            &[(e.from, spot.along), (e.to, e.length - spot.along)],
            limit,
            None,
        )
    }

    /// Metres to a spot, and the node of its edge the way comes in by.
    fn reach(&self, ways: &Ways, to: &Spot) -> Option<(f64, usize)> {
        let e = &self.edges[to.edge];
        [(e.from, to.along), (e.to, e.length - to.along)]
            .into_iter()
            .filter_map(|(node, rest)| ways.get(&node).map(|way| (way.0 + rest, node)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Metres between two spots; the node is `None` when they are on the same edge.
    fn between(&self, from: &Spot, ways: &Ways, to: &Spot) -> Option<(f64, Option<usize>)> {
        if from.edge == to.edge {
            return Some(((from.along - to.along).abs(), None));
        }
        self.reach(ways, to).map(|(m, node)| (m, Some(node)))
    }

    /// The corners on the way to `node`, from the start.
    fn corners(&self, ways: &Ways, node: usize) -> Vec<Point> {
        let mut corners = vec![self.nodes[node]];
        let mut at = node;
        while let Some(before) = ways[&at].1 {
            corners.push(self.nodes[before]);
            at = before;
        }
        corners.reverse();
        corners
    }

    /// The cables on the centre of the streets they follow; `None` entries are left as they are.
    /// Ends drawn on another cable stay on it.
    pub fn align(&self, cables: &[Line], as_drawn: &[bool]) -> Vec<Line> {
        let drawn: Vec<Vec<Point>> = cables.iter().map(|line| self.metres(line)).collect();
        let kept = |at: usize| as_drawn.get(at).copied().unwrap_or(false);
        let mut lines: Vec<Vec<Point>> = drawn
            .iter()
            .enumerate()
            .map(|(at, line)| {
                if kept(at) {
                    line.clone()
                } else {
                    self.matched(line)
                }
            })
            .collect();
        for at in 0..lines.len() {
            if kept(at) || lines[at].len() < 2 {
                continue;
            }
            for last in [false, true] {
                let end = if last {
                    *drawn[at].last().unwrap()
                } else {
                    drawn[at][0]
                };
                let now = if last {
                    *lines[at].last().unwrap()
                } else {
                    lines[at][0]
                };
                let host = (0..lines.len()).find(|&other| {
                    if other == at || kept(other) || drawn[other].len() < 2 {
                        return false;
                    }
                    let (gap, foot) = on_line(end, &drawn[other]);
                    let at_end = [drawn[other][0], *drawn[other].last().unwrap()]
                        .iter()
                        .any(|&tip| distance(tip, foot) < JOIN_M);
                    // Two ends that meet: the later cable goes to the earlier one.
                    gap < JOIN_M && (other < at || !at_end)
                });
                let Some(host) = host else { continue };
                let (gap, foot) = on_line(now, &lines[host]);
                if gap > 0.3 && gap < REACH_M {
                    if last {
                        lines[at].push(foot);
                    } else {
                        lines[at].insert(0, foot);
                    }
                }
            }
        }
        lines
            .iter()
            .enumerate()
            .map(|(at, line)| {
                if kept(at) || line.len() < 2 {
                    cables[at].clone()
                } else {
                    line.iter().map(|&point| self.degrees(point)).collect()
                }
            })
            .collect()
    }

    /// One cable on the streets it follows.
    fn matched(&self, line: &[Point]) -> Vec<Point> {
        let samples = sampled(line, STEP_M);
        if samples.len() < 2 || self.is_empty() {
            return line.to_vec();
        }
        // The last option of each place is having no street.
        let spots: Vec<Vec<Spot>> = samples
            .iter()
            .map(|&(point, _)| {
                let mut spots = self.spots(point, REACH_M);
                spots.truncate(CANDIDATES);
                spots
            })
            .collect();
        let cost = |spot: &Spot| (spot.gap / DRAWN_M).powi(2) / 2.0;
        let mut best: Vec<f64> = spots[0].iter().map(cost).collect();
        best.push(COST_OFF);
        let mut before: Vec<Vec<usize>> = vec![Vec::new()];
        for at in 1..samples.len() {
            let gap = distance(samples[at - 1].0, samples[at].0);
            let limit = gap * 2.0 + 60.0;
            let (old, new) = (&spots[at - 1], &spots[at]);
            // Leaving from, or staying on, no street.
            let mut choice: Vec<(f64, usize)> = new
                .iter()
                .map(|spot| (best[old.len()] + COST_LEAVE + cost(spot), old.len()))
                .collect();
            let mut off = (best[old.len()] + COST_OFF, old.len());
            for (from, spot) in old.iter().enumerate() {
                if best[from] + COST_LEAVE + COST_OFF < off.0 {
                    off = (best[from] + COST_LEAVE + COST_OFF, from);
                }
                if new.is_empty() {
                    continue;
                }
                let ways = self.ways_from(spot, limit);
                for (to, next) in new.iter().enumerate() {
                    if let Some((metres, _)) = self.between(spot, &ways, next) {
                        let total = best[from] + (metres - gap).abs() / DETOUR_M + cost(next);
                        if total < choice[to].0 {
                            choice[to] = (total, from);
                        }
                    }
                }
            }
            choice.push(off);
            best = choice.iter().map(|c| c.0).collect();
            before.push(choice.iter().map(|c| c.1).collect());
        }
        let mut state = (0..best.len())
            .min_by(|&a, &b| best[a].total_cmp(&best[b]))
            .unwrap_or(0);
        let mut states = vec![state];
        for at in (1..samples.len()).rev() {
            state = before[at][state];
            states.push(state);
        }
        states.reverse();

        let chosen: Vec<Option<Spot>> = states
            .iter()
            .enumerate()
            .map(|(at, &state)| spots[at].get(state).copied())
            .collect();
        let mut gaps: Vec<f64> = chosen.iter().flatten().map(|spot| spot.gap).collect();
        if gaps.is_empty() {
            return line.to_vec();
        }
        gaps.sort_by(f64::total_cmp);
        let usual = gaps[gaps.len() / 2];

        let mut out: Vec<Point> = Vec::new();
        if chosen[0].is_some_and(|spot| spot.gap > usual + DROP_M) {
            out.push(line[0]);
        }
        for at in 0..samples.len() {
            match chosen[at] {
                None => {
                    let (point, vertex) = samples[at];
                    if vertex || at == 0 || chosen[at - 1].is_some() {
                        out.push(point);
                    }
                }
                Some(spot) => {
                    if let Some(from) = at.checked_sub(1).and_then(|at| chosen[at]) {
                        let gap = distance(samples[at - 1].0, samples[at].0);
                        let ways = self.ways_from(&from, gap * 2.0 + 60.0);
                        if let Some((_, Some(node))) = self.between(&from, &ways, &spot) {
                            out.extend(self.corners(&ways, node));
                        }
                    }
                    out.push(spot.point);
                }
            }
        }
        if chosen[samples.len() - 1].is_some_and(|spot| spot.gap > usual + DROP_M) {
            out.push(line[line.len() - 1]);
        }
        tidy(out)
    }

    /// Sends a cable through places (degrees), one after the other, and on to its end. Each pull
    /// leaves and rejoins the cable where the way is shortest, along the streets, and keeps the
    /// places pulled before it. The ends never move.
    pub fn pull(&self, cable: &[(f64, f64)], through: &[(f64, f64)]) -> Line {
        let mut line = self.metres(cable);
        let mut held: Vec<Point> = Vec::new();
        for &(lon, lat) in through {
            let target = self.project(lon, lat);
            line = self.pulled(&line, target, &held);
            held.push(target);
        }
        line.iter().map(|&point| self.degrees(point)).collect()
    }

    fn pulled(&self, line: &[Point], target: Point, held: &[Point]) -> Vec<Point> {
        if line.len() < 2 {
            return line.to_vec();
        }
        // Already in front of it.
        let (gap, here) = along_line(target, line);
        let spot = self.spots(target, REACH_M).into_iter().next();
        if gap <= spot.map_or(1.0, |spot| spot.gap + 2.0) {
            return line.to_vec();
        }
        let length: f64 = line.windows(2).map(|s| distance(s[0], s[1])).sum();
        // The stretch that may change ends at the places pulled before.
        let (mut low, mut high) = (0.0, length);
        for &point in held {
            let (_, along) = along_line(point, line);
            if along < here {
                low = along.max(low);
            } else {
                high = along.min(high);
            }
        }
        let (Some(first), Some(last)) = (line.first(), line.last()) else {
            return line.to_vec();
        };
        let mut detour: Option<(f64, f64, Vec<Point>)> = None;
        if let Some(spot) = spot {
            let e = &self.edges[spot.edge];
            // Leaving by one end of the street or by the other.
            let sides = [
                self.ways(&[(e.from, spot.along)], PULL_M, Some(spot.edge)),
                self.ways(&[(e.to, e.length - spot.along)], PULL_M, Some(spot.edge)),
            ];
            // Places of the cable that are on a street, with the ways to them.
            let mut places: Vec<(f64, [Way; 2])> = Vec::new();
            let mut spots: Vec<Point> = Vec::new();
            let mut start = 0.0;
            for (point, along) in sampled(line, 10.0).windows(2).map(|pair| {
                let at = start;
                start += distance(pair[0].0, pair[1].0);
                (pair[0].0, at)
            }) {
                if along >= low
                    && along <= high
                    && let Some(on) = self.spots(point, 1.0).first()
                {
                    places.push((along, [0, 1].map(|side| self.reach(&sides[side], on))));
                    spots.push(on.point);
                }
            }
            if let Some(on) = self
                .spots(*last, 1.0)
                .first()
                .filter(|_| high >= length - 0.01)
            {
                places.push((length, [0, 1].map(|side| self.reach(&sides[side], on))));
                spots.push(on.point);
            }
            // Cheapest way in and way out: `out` runs over the places, `into` keeps the best yet.
            let mut into: [Way; 2] = [None, None];
            let mut chosen: Option<(f64, usize, usize, usize, usize)> = None;
            for (at, (along, ways)) in places.iter().enumerate() {
                for side in 0..2 {
                    if let Some((metres, _)) = ways[side] {
                        let cost = along + metres;
                        if into[side].is_none_or(|known| cost < known.0) {
                            into[side] = Some((cost, at));
                        }
                    }
                }
                for (side_in, best) in into.iter().enumerate() {
                    for (side_out, way) in ways.iter().enumerate() {
                        let (Some((cost, from)), Some((metres, _))) = (best, way) else {
                            continue;
                        };
                        let back = if side_in == side_out {
                            COST_BACK_M
                        } else {
                            0.0
                        };
                        let total = cost + metres + (length - along) + back;
                        if chosen.is_none_or(|known| total < known.0) {
                            chosen = Some((total, *from, side_in, at, side_out));
                        }
                    }
                }
            }
            if let Some((_, from, side_in, to, side_out)) = chosen {
                let mut way = self.corners(
                    &sides[side_in],
                    places[from].1[side_in].expect("a way in").1,
                );
                way.reverse();
                way.insert(0, spots[from]);
                way.push(spot.point);
                way.extend(self.corners(
                    &sides[side_out],
                    places[to].1[side_out].expect("a way out").1,
                ));
                way.push(spots[to]);
                detour = Some((places[from].0, places[to].0, way));
            }
        }
        // No street leads there: straight to the pole and back to the cable.
        let (from, to, way) = detour.unwrap_or_else(|| {
            let from = (here - 30.0).max(low);
            let to = (here + 30.0).min(high);
            (from, to, vec![target])
        });
        let mut out = vec![*first];
        let mut at = 0.0;
        for pair in line.windows(2) {
            at += distance(pair[0], pair[1]);
            if at < from {
                out.push(pair[1]);
            }
        }
        out.push(point_at(line, from));
        out.extend(way);
        out.push(point_at(line, to));
        at = 0.0;
        for pair in line.windows(2) {
            at += distance(pair[0], pair[1]);
            if at > to {
                out.push(pair[1]);
            }
        }
        out.push(*last);
        tidy_keeping(out, target)
    }

    /// Where a pole registered beside a street really stands: at the kerb, on its own side. A pole
    /// with no street within `KERB_REACH_M` stays where it is (`None`).
    pub fn kerb(&self, lon: f64, lat: f64) -> Option<(f64, f64)> {
        let start = self.project(lon, lat);
        let mut point = start;
        // At a corner, leaving one street can lead onto the other.
        for _ in 0..4 {
            let spot = *self.spots(point, KERB_REACH_M).first()?;
            if (KERB_NEAR_M - 0.01..=KERB_FAR_M + 0.01).contains(&spot.gap) {
                break;
            }
            let e = &self.edges[spot.edge];
            let (a, b) = (self.nodes[e.from], self.nodes[e.to]);
            let away = if spot.gap > 0.05 {
                [
                    (point[0] - spot.point[0]) / spot.gap,
                    (point[1] - spot.point[1]) / spot.gap,
                ]
            } else {
                [-(b[1] - a[1]) / e.length, (b[0] - a[0]) / e.length]
            };
            let gap = spot.gap.clamp(KERB_NEAR_M, KERB_FAR_M);
            point = [spot.point[0] + away[0] * gap, spot.point[1] + away[1] * gap];
        }
        (distance(point, start) > 0.05).then(|| self.degrees(point))
    }
}

/// The vertices of a line and the places between them, at most `step` metres apart, each with
/// whether it is a vertex.
fn sampled(line: &[Point], step: f64) -> Vec<(Point, bool)> {
    let mut out: Vec<(Point, bool)> = Vec::new();
    for pair in line.windows(2) {
        let length = distance(pair[0], pair[1]);
        if length < 0.01 {
            continue;
        }
        if out.is_empty() {
            out.push((pair[0], true));
        }
        let parts = (length / step).ceil() as usize;
        for part in 1..=parts {
            let t = part as f64 / parts as f64;
            out.push((mix(pair[0], pair[1], t), part == parts));
        }
    }
    out
}

/// Removes repeated points, short comings and goings, and points on a straight line.
fn tidy(line: Vec<Point>) -> Vec<Point> {
    clean(line, None)
}
fn tidy_keeping(line: Vec<Point>, keep: Point) -> Vec<Point> {
    clean(line, Some(keep))
}
fn clean(line: Vec<Point>, keep: Option<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::new();
    for point in line {
        loop {
            if out.last().is_some_and(|&last| distance(last, point) < 0.05) {
                out.pop();
                continue;
            }
            let n = out.len();
            if n >= 2 && keep.is_none_or(|k| distance(k, out[n - 1]) > KERB_REACH_M) {
                let (a, b) = (out[n - 2], out[n - 1]);
                let ahead = (b[0] - a[0]) * (point[0] - b[0]) + (b[1] - a[1]) * (point[1] - b[1]);
                // Straight on, or a tip shorter than 25 m gone over twice.
                let straight = ahead > 0.0 && closest(b, a, point).0 < 0.05;
                let tip = ahead < 0.0
                    && (closest(point, a, b).0 < 0.05 && distance(b, point) < 25.0
                        || closest(a, b, point).0 < 0.05 && distance(a, b) < 25.0);
                if straight || tip {
                    out.pop();
                    continue;
                }
            }
            break;
        }
        out.push(point);
    }
    out
}

fn mix(a: Point, b: Point, t: f64) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The place of a segment closest to a point: metres to it, metres along, and the place.
fn closest(point: Point, from: Point, to: Point) -> (f64, f64, Point) {
    let length = distance(from, to);
    if length == 0.0 {
        return (distance(point, from), 0.0, from);
    }
    let along = ((point[0] - from[0]) * (to[0] - from[0])
        + (point[1] - from[1]) * (to[1] - from[1]))
        / length;
    let along = along.clamp(0.0, length);
    let foot = mix(from, to, along / length);
    (distance(point, foot), along, foot)
}

fn on_line(point: Point, line: &[Point]) -> (f64, Point) {
    line.windows(2)
        .map(|pair| closest(point, pair[0], pair[1]))
        .map(|(gap, _, foot)| (gap, foot))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap_or((f64::INFINITY, point))
}

/// Metres from a point to a line, and how far along the line the closest place is.
fn along_line(point: Point, line: &[Point]) -> (f64, f64) {
    let (mut best, mut start) = ((f64::INFINITY, 0.0), 0.0);
    for pair in line.windows(2) {
        let (gap, along, _) = closest(point, pair[0], pair[1]);
        if gap < best.0 {
            best = (gap, start + along);
        }
        start += distance(pair[0], pair[1]);
    }
    best
}

fn point_at(line: &[Point], along: f64) -> Point {
    let mut left = along;
    for pair in line.windows(2) {
        let length = distance(pair[0], pair[1]);
        if left <= length && length > 0.0 {
            return mix(pair[0], pair[1], left / length);
        }
        left -= length;
    }
    line[line.len() - 1]
}

fn cells(a: Point, b: Point, reach: f64) -> impl Iterator<Item = (i64, i64)> {
    let cell = |v: f64| (v / CELL_M).floor() as i64;
    let x = cell(a[0].min(b[0]) - reach)..=cell(a[0].max(b[0]) + reach);
    let y = cell(a[1].min(b[1]) - reach)..=cell(a[1].max(b[1]) + reach);
    x.flat_map(move |x| y.clone().map(move |y| (x, y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZONE: u8 = 23;

    fn at(x: f64, y: f64) -> (f64, f64) {
        let (lat, lon) = geo::utm_to_geo_el(500_000.0 + x, 7_700_000.0 + y, ZONE, true, GRS80);
        (lon, lat)
    }
    fn line(points: &[(f64, f64)]) -> Line {
        points.iter().map(|&(x, y)| at(x, y)).collect()
    }
    fn xy(point: (f64, f64)) -> (f64, f64) {
        let (e, n) = geo::geo_to_utm_el(point.1, point.0, ZONE, true, GRS80);
        (e - 500_000.0, n - 7_700_000.0)
    }
    /// Blocks of 100 m: streets at x and y = 0, 100, 200, 300, with a vertex at each crossing.
    fn town() -> Streets {
        let mut streets = Vec::new();
        for i in 0..4 {
            let k = i as f64 * 100.0;
            streets.push(line(&[(0.0, k), (100.0, k), (200.0, k), (300.0, k)]));
            streets.push(line(&[(k, 0.0), (k, 100.0), (k, 200.0), (k, 300.0)]));
        }
        Streets::new(&streets, ZONE, true)
    }
    fn assert_line(found: &Line, wanted: &[(f64, f64)]) {
        let found: Vec<(f64, f64)> = found.iter().map(|&p| xy(p)).collect();
        let same = found.len() == wanted.len()
            && found
                .iter()
                .zip(wanted)
                .all(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1) < 0.2);
        assert!(same, "{found:.1?} instead of {wanted:?}");
    }

    #[test]
    fn a_cable_drawn_beside_the_street_goes_to_its_centre() {
        let found = town().align(&[line(&[(10.0, 7.0), (290.0, 9.0)])], &[]);
        assert_line(&found[0], &[(10.0, 0.0), (290.0, 0.0)]);
    }

    #[test]
    fn a_corner_cut_by_the_drawing_is_followed() {
        // Few vertices: the old alignment moved these three and cut through the block.
        let found = town().align(&[line(&[(5.0, 8.0), (92.0, 8.0), (108.0, 195.0)])], &[]);
        assert_line(&found[0], &[(5.0, 0.0), (100.0, 0.0), (100.0, 195.0)]);
    }

    #[test]
    fn a_vertex_near_a_crossing_does_not_jump_to_the_other_street() {
        // (97, 9) is closer to the street x = 100 than to its own.
        let found = town().align(&[line(&[(10.0, 9.0), (97.0, 9.0), (190.0, 9.0)])], &[]);
        assert_line(&found[0], &[(10.0, 0.0), (190.0, 0.0)]);
    }

    #[test]
    fn the_stretch_through_the_woods_stays_as_drawn() {
        let drawn = [
            (150.0, 295.0),
            (290.0, 296.0),
            (420.0, 420.0),
            (600.0, 700.0),
        ];
        let found = town().align(&[line(&drawn)], &[]);
        let points: Vec<_> = found[0].iter().map(|&p| xy(p)).collect();
        assert!((points[0].1 - 300.0).abs() < 0.2, "{points:?}");
        for wanted in &drawn[2..] {
            assert!(
                points
                    .iter()
                    .any(|p| (p.0 - wanted.0).hypot(p.1 - wanted.1) < 0.2)
            );
        }
    }

    #[test]
    fn a_cable_kept_as_drawn_is_not_touched() {
        let cable = line(&[(10.0, 7.0), (290.0, 9.0)]);
        assert_eq!(
            town().align(std::slice::from_ref(&cable), &[true])[0],
            cable
        );
    }

    #[test]
    fn a_branch_stays_joined_to_its_cable() {
        // The branch leaves the main cable at (103, 8) and goes up x = 100.
        let main = line(&[(10.0, 8.0), (103.0, 8.0), (290.0, 8.0)]);
        let branch = line(&[(103.0, 8.0), (104.0, 180.0)]);
        let found = town().align(&[main, branch], &[]);
        assert_line(&found[0], &[(10.0, 0.0), (290.0, 0.0)]);
        let start = xy(found[1][0]);
        assert!(start.1.abs() < 0.2, "{start:?}");
    }

    #[test]
    fn pulling_goes_round_by_the_pole_and_on_to_the_end() {
        // Straight along y = 0; the pole is on y = 100, between x = 100 and 200.
        let cable = line(&[(0.0, 0.0), (300.0, 0.0)]);
        let found = town().pull(&cable, &[at(150.0, 105.0)]);
        assert_eq!(xy(found[0]).0.round(), 0.0);
        assert_eq!(xy(*found.last().unwrap()).0.round(), 300.0);
        let points: Vec<Point> = found.iter().map(|&p| <[f64; 2]>::from(xy(p))).collect();
        assert!(on_line([150.0, 100.0], &points).0 < 0.2, "{points:?}");
        assert!(
            (geo::length(&found.iter().map(|&p| xy(p)).collect::<Vec<_>>()) - 500.0).abs() < 1.0
        );
    }

    #[test]
    fn a_second_pull_keeps_the_first() {
        let cable = line(&[(0.0, 0.0), (300.0, 0.0)]);
        let found = town().pull(&cable, &[at(50.0, 105.0), at(250.0, 195.0)]);
        let points: Vec<Point> = found.iter().map(|&p| <[f64; 2]>::from(xy(p))).collect();
        for place in [[50.0, 100.0], [250.0, 200.0], [0.0, 0.0], [300.0, 0.0]] {
            assert!(on_line(place, &points).0 < 0.2, "{place:?}: {points:?}");
        }
    }

    #[test]
    fn pulling_to_a_pole_with_no_street_goes_straight() {
        let cable = line(&[(0.0, 0.0), (300.0, 0.0)]);
        let found = town().pull(&cable, &[at(150.0, -120.0)]);
        assert_line(
            &found,
            &[
                (0.0, 0.0),
                (120.0, 0.0),
                (150.0, -120.0),
                (180.0, 0.0),
                (300.0, 0.0),
            ],
        );
    }

    #[test]
    fn poles_go_to_the_kerb_on_their_side() {
        let town = town();
        let y = |x: f64, y: f64| town.kerb(at(x, y).0, at(x, y).1).map(|p| xy(p).1);
        assert!(
            (y(50.0, 14.0).unwrap() - KERB_FAR_M).abs() < 0.05,
            "inside a house"
        );
        assert!(
            (y(50.0, -1.0).unwrap() + KERB_NEAR_M).abs() < 0.05,
            "on the road"
        );
        assert!(y(50.0, 5.0).is_none(), "already at the kerb");
        assert!(y(50.0, 50.0).is_none(), "away from every street");
    }

    #[test]
    fn a_pole_on_a_crossing_leaves_both_streets() {
        let town = town();
        let (lon, lat) = at(101.0, 102.0);
        let (x, y) = xy(town.kerb(lon, lat).unwrap());
        assert!(
            (x - 100.0).abs() > 3.9 && (y - 100.0).abs() > 3.9,
            "{x} {y}"
        );
    }
}
