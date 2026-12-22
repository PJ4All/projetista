// SPDX-License-Identifier: GPL-3.0-or-later
//! Other ways for the same cables. The ends of each cable and the places where others branch from
//! it stay; between them the cable may go by any street.

use super::*;
use std::collections::HashSet;

/// Turning a corner costs as much as this many metres: it takes a stronger pole, and without it a
/// grid of streets gives staircases.
const TURN_M: f64 = 25.0;
/// When only the length counts, a corner just settles ties between ways as long.
const TIE_M: f64 = 0.2;
/// Less than this is no saving, in metres.
const SAVING_M: f64 = 5.0;
/// Cable without poles is this much worse than cable with them.
const BARE_COST: f64 = 3.0;
/// A pole this close serves a place of the street, in metres.
const SERVES_M: f64 = 25.0;
/// Two projects are different when less than this share of the cable is on the same streets.
const ALIKE: f64 = 0.8;
/// The one that looks for other streets keeps at most this share of the original's.
const APART: f64 = 0.3;
/// Cables this close are on the same street: the two sides of an avenue are one way.
pub(super) const TRACE_M: f64 = 10.0;
/// How much worse the streets of the earlier projects are made, until the way changes.
const PUSHES: [f64; 6] = [1.0, 1.4, 2.0, 3.0, 5.0, 9.0];

/// What a project looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aim {
    /// The least cable. Never more than the original.
    Shortest,
    /// The least cable by other streets, when the original already has the least of all.
    Second,
    /// Streets that already have poles.
    Poles,
    /// Streets the original does not use.
    Elsewhere,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub aim: Aim,
    pub lines: Vec<Line>,
    /// Share of the cable on the streets of the original, from 0 to 1.
    pub shared: f64,
    /// The first choice for this aim was one of the earlier projects, so this is the next one.
    pub next_best: bool,
    /// No way different enough from the earlier projects exists.
    pub alike: bool,
}

/// The places some cables go through, in squares of `TRACE_M`.
pub(super) struct Trace(pub(super) HashSet<(i64, i64)>);

impl Trace {
    pub(super) fn new(lines: &[Vec<Point>]) -> Self {
        let mut squares = HashSet::new();
        for line in lines {
            for (point, _) in sampled(line, TRACE_M / 2.0) {
                squares.insert(square(point, TRACE_M));
            }
        }
        Trace(squares)
    }
    pub(super) fn near(&self, point: Point) -> bool {
        around(square(point, TRACE_M)).any(|cell| self.0.contains(&cell))
    }
    /// The share of some cables that goes where these ones go.
    fn share(&self, lines: &[Vec<Point>]) -> f64 {
        let (mut on, mut all) = (0usize, 0usize);
        for (point, _) in lines.iter().flat_map(|line| sampled(line, TRACE_M / 2.0)) {
            all += 1;
            on += usize::from(self.near(point));
        }
        if all == 0 {
            1.0
        } else {
            on as f64 / all as f64
        }
    }
}

impl Streets {
    /// One project for each aim, for cables already on their streets. `poles` and `stops` are in
    /// degrees; the cables go through the stops they went through. Nothing leaves `area` (`[west,
    /// south, east, north]`), where the poles are known.
    pub fn alternatives(
        &self,
        cables: &[Line],
        poles: &[(f64, f64)],
        stops: &[(f64, f64)],
        area: [f64; 4],
    ) -> Vec<Plan> {
        let original: Vec<Vec<Point>> = cables.iter().map(|line| self.metres(line)).collect();
        let stops: Vec<Point> = stops.iter().map(|&(x, y)| self.project(x, y)).collect();
        let fixed = fixed_places(&original, &stops);
        let open = self.open(area);
        let served: HashSet<(i64, i64)> = poles
            .iter()
            .map(|&(x, y)| square(self.project(x, y), SERVES_M))
            .collect();

        let mut traces = vec![Trace::new(&original)];
        let mut plans = Vec::new();
        let plain: Vec<f64> = open
            .iter()
            .map(|&open| if open { 1.0 } else { f64::INFINITY })
            .collect();
        let least = self.least(&original, &stops, &fixed, &plain);
        let first = if total(&least) < total(&original) - SAVING_M {
            plans.push(Plan {
                aim: Aim::Shortest,
                shared: traces[0].share(&least),
                next_best: false,
                alike: false,
                lines: self.all_degrees(&least),
            });
            traces.push(Trace::new(&least));
            None
        } else {
            Some(Aim::Second)
        };
        for aim in first.into_iter().chain([Aim::Poles, Aim::Elsewhere]) {
            // How many earlier projects use each street; the original weighs most for `Elsewhere`.
            let used: Vec<f64> = self
                .edges
                .iter()
                .map(|e| {
                    let (a, b) = (self.nodes[e.from], self.nodes[e.to]);
                    let on =
                        |trace: &Trace| [0.2, 0.5, 0.8].iter().all(|&t| trace.near(mix(a, b, t)));
                    f64::from(u8::from(traces.iter().any(on)))
                })
                .collect();
            let base: Vec<f64> = self
                .edges
                .iter()
                .enumerate()
                .map(|(at, e)| match aim {
                    _ if !open[at] => f64::INFINITY,
                    Aim::Poles => 1.0 + BARE_COST * self.bare(e, &served),
                    Aim::Elsewhere => 1.0 + self.bare(e, &served),
                    Aim::Shortest | Aim::Second => 1.0,
                })
                .collect();
            let mut best: Option<(f64, bool, Vec<Vec<Point>>)> = None;
            for push in PUSHES {
                if aim == Aim::Elsewhere && push < 2.0 {
                    continue;
                }
                let cost: Vec<f64> = base
                    .iter()
                    .zip(&used)
                    .map(|(base, used)| base * (1.0 + used * (push - 1.0)))
                    .collect();
                let lines: Vec<Vec<Point>> = original
                    .iter()
                    .zip(&fixed)
                    .map(|(line, places)| self.rerouted(line, places, &cost))
                    .collect();
                let on_original = traces[0].share(&lines);
                let alike = traces
                    .iter()
                    .map(|trace| trace.share(&lines))
                    .fold(0.0, f64::max);
                let enough = alike < ALIKE && (aim != Aim::Elsewhere || on_original < APART);
                if enough || best.as_ref().is_none_or(|known| alike < known.0 - 0.01) {
                    best = Some((alike, push > 1.0 && aim != Aim::Elsewhere, lines));
                }
                if enough {
                    break;
                }
            }
            let Some((alike, next_best, lines)) = best else {
                continue;
            };
            plans.push(Plan {
                aim,
                shared: traces[0].share(&lines),
                next_best,
                alike: alike >= ALIKE,
                lines: self.all_degrees(&lines),
            });
            traces.push(Trace::new(&lines));
        }
        plans
    }

    /// The share of `lines` that goes where `known` goes, from 0 to 1.
    pub fn share(&self, known: &[Line], lines: &[Line]) -> f64 {
        let metres = |lines: &[Line]| -> Vec<Vec<Point>> {
            lines.iter().map(|line| self.metres(line)).collect()
        };
        Trace::new(&metres(known)).share(&metres(lines))
    }

    /// The streets inside `area`, where the poles are known.
    pub(super) fn open(&self, area: [f64; 4]) -> Vec<bool> {
        let (low, high) = (
            self.project(area[0], area[1]),
            self.project(area[2], area[3]),
        );
        let inside =
            |p: Point| (low[0]..=high[0]).contains(&p[0]) && (low[1]..=high[1]).contains(&p[1]);
        self.edges
            .iter()
            .map(|e| inside(self.nodes[e.from]) && inside(self.nodes[e.to]))
            .collect()
    }

    pub(super) fn all_degrees(&self, lines: &[Vec<Point>]) -> Vec<Line> {
        lines
            .iter()
            .map(|line| line.iter().map(|&point| self.degrees(point)).collect())
            .collect()
    }

    /// The least cable that links the same places. Each stretch takes the shortest streets, and a
    /// branch leaves its cable wherever that is closest, not only where it was drawn. Nothing gets
    /// longer than in the original.
    fn least(
        &self,
        original: &[Vec<Point>],
        stops: &[Point],
        fixed: &[Vec<f64>],
        plain: &[f64],
    ) -> Vec<Vec<Point>> {
        let tees = loose_branches(original, stops);
        let shorter = |line: &[Point], places: &[f64]| {
            let mut out: Vec<Point> = Vec::new();
            for pair in places.windows(2) {
                let old = stretch(line, pair[0], pair[1]);
                let way = self
                    .cheapest(old[0], old[old.len() - 1], plain, TIE_M)
                    .filter(|way| span(way) < pair[1] - pair[0] - 0.01);
                out.extend(way.unwrap_or(old));
            }
            tidy(out)
        };
        let route = |places: &[Vec<f64>]| -> Vec<Vec<Point>> {
            original
                .iter()
                .zip(places)
                .map(|(line, places)| shorter(line, places))
                .collect()
        };
        // The main cables may also go another way when no branch holds them. That can cost the
        // branches more than it saves, so both are worked out.
        let free = freed_places(original, fixed, &tees);
        // The first keeps every branch where it was drawn, and always holds.
        let kept = route(fixed);
        let mut best = original.to_vec();
        if total(&kept) < total(&best) {
            best = kept.clone();
        }
        let groups = networks(original);
        for mut lines in [kept, route(&free)] {
            let mut joined = true;
            // Hosts come before their branches, so each branch meets its cable where it now is.
            for tee in &tees {
                match self.closest_branch(&lines[tee.branch], tee, &lines[tee.host], plain) {
                    Some(line) => lines[tee.branch] = line,
                    None => joined = false,
                }
            }
            if joined && total(&lines) < total(&best) - 0.01 && still_together(&groups, &lines) {
                best = lines;
            }
        }
        best
    }

    /// A branch from the place of its cable that is closest along the streets. `None` when it can no
    /// longer reach the cable.
    fn closest_branch(
        &self,
        branch: &[Point],
        tee: &Tee,
        host: &[Point],
        plain: &[f64],
    ) -> Option<Vec<Point>> {
        let mut line = branch.to_vec();
        if tee.at_end {
            line.reverse();
        }
        let length = span(&line);
        let held = tee.held.min(length);
        let from = point_at(&line, held);
        let old = on_line(line[0], host).0 < JOIN_M;
        let limit = if old { held } else { held * 2.5 + 600.0 };
        let mut best: Option<(f64, Vec<Point>)> = old.then(|| (held, stretch(&line, 0.0, held)));
        if let Some(spot) = self.spots(from, REACH_M).first() {
            let ways = self.ways_from(spot, limit);
            let near = Trace::new(std::slice::from_ref(&host.to_vec()));
            let mut nodes: Vec<(f64, usize)> = ways
                .iter()
                .filter(|(node, _)| near.near(self.nodes[**node]))
                .filter(|(node, _)| on_line(self.nodes[**node], host).0 < 0.5)
                .map(|(&node, way)| (way.0, node))
                .collect();
            nodes.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            if let Some(&(_, node)) = nodes.first()
                && let Some(way) = self.cheapest(self.nodes[node], from, plain, TIE_M)
                && best
                    .as_ref()
                    .is_none_or(|known| span(&way) < known.0 - 0.01)
            {
                best = Some((span(&way), way));
            }
        }
        let mut out = best?.1;
        out.extend(stretch(&line, held, length));
        let mut out = tidy(out);
        if tee.at_end {
            out.reverse();
        }
        Some(out)
    }

    /// The share of a street with no pole beside it.
    fn bare(&self, edge: &Edge, served: &HashSet<(i64, i64)>) -> f64 {
        let parts = (edge.length / 10.0).ceil().max(1.0) as usize;
        let (a, b) = (self.nodes[edge.from], self.nodes[edge.to]);
        let bare = (0..parts)
            .filter(|&part| {
                let point = mix(a, b, (part as f64 + 0.5) / parts as f64);
                !around(square(point, SERVES_M)).any(|cell| served.contains(&cell))
            })
            .count();
        bare as f64 / parts as f64
    }

    /// A cable by the cheapest streets between its fixed places. A stretch with no other way, or
    /// only a very long one, stays as it is.
    fn rerouted(&self, line: &[Point], places: &[f64], cost: &[f64]) -> Vec<Point> {
        let mut out: Vec<Point> = Vec::new();
        for pair in places.windows(2) {
            let old = stretch(line, pair[0], pair[1]);
            let (from, to) = (old[0], old[old.len() - 1]);
            let length = pair[1] - pair[0];
            let way = self
                .cheapest(from, to, cost, TURN_M)
                .filter(|way| span(way) <= (length * 2.5).max(length + 600.0));
            out.extend(way.unwrap_or(old));
        }
        tidy(out)
    }

    /// The cheapest way between two places. The search goes over directed streets, not crossings,
    /// so that turns can cost.
    pub(super) fn cheapest(
        &self,
        from: Point,
        to: Point,
        cost: &[f64],
        turn_m: f64,
    ) -> Option<Vec<Point>> {
        let start = *self.spots(from, REACH_M).first()?;
        let end = *self.spots(to, REACH_M).first()?;
        if start.edge == end.edge {
            return Some(vec![from, start.point, end.point, to]);
        }
        // State `2 * edge` goes from `from` to `to`; the next one comes back.
        let arrives = |state: usize| {
            let e = &self.edges[state / 2];
            if state.is_multiple_of(2) {
                e.to
            } else {
                e.from
            }
        };
        let heading = |state: usize| {
            let e = &self.edges[state / 2];
            let (a, b) = (self.nodes[e.from], self.nodes[e.to]);
            let sign = if state.is_multiple_of(2) { 1.0 } else { -1.0 };
            let length = e.length.max(0.001);
            [sign * (b[0] - a[0]) / length, sign * (b[1] - a[1]) / length]
        };
        let turn = |a: usize, b: usize| {
            let (a, b) = (heading(a), heading(b));
            // About 35 degrees.
            if a[0] * b[0] + a[1] * b[1] < 0.82 {
                turn_m
            } else {
                0.0
            }
        };
        let mut best = vec![f64::INFINITY; self.edges.len() * 2];
        let mut before = vec![usize::MAX; self.edges.len() * 2];
        let mut queue = BinaryHeap::new();
        let key = |cost: f64| Reverse((cost * 1000.0) as u64);
        let first = &self.edges[start.edge];
        for (state, rest) in [
            (start.edge * 2, first.length - start.along),
            (start.edge * 2 + 1, start.along),
        ] {
            // A cable may leave a street that is closed or dear: it is already there.
            let each = if cost[start.edge].is_finite() {
                cost[start.edge]
            } else {
                1.0
            };
            best[state] = rest * each;
            queue.push((key(best[state]), state));
        }
        let last = &self.edges[end.edge];
        let last_cost = if cost[end.edge].is_finite() {
            cost[end.edge]
        } else {
            1.0
        };
        let mut found: Option<(f64, usize)> = None;
        while let Some((at, state)) = queue.pop() {
            let here = best[state];
            if key(here).0 < at.0 {
                continue;
            }
            if found.is_some_and(|known| known.0 <= here) {
                break;
            }
            let node = arrives(state);
            // Starting on a crossing, any of its streets is straight on.
            let fresh = before[state] == usize::MAX && here < 1.0;
            for (enters, rest, into) in [
                (last.from, end.along, end.edge * 2),
                (last.to, last.length - end.along, end.edge * 2 + 1),
            ] {
                if node == enters {
                    let corner = if fresh || rest < 1.0 {
                        0.0
                    } else {
                        turn(state, into)
                    };
                    let total = here + rest * last_cost + corner;
                    if found.is_none_or(|known| total < known.0) {
                        found = Some((total, state));
                    }
                }
            }
            for &edge in &self.near[node] {
                if edge == state / 2 || !cost[edge].is_finite() {
                    continue;
                }
                let next = edge * 2 + usize::from(self.edges[edge].from != node);
                let corner = if fresh { 0.0 } else { turn(state, next) };
                let total = here + self.edges[edge].length * cost[edge] + corner;
                if total < best[next] {
                    best[next] = total;
                    before[next] = state;
                    queue.push((key(total), next));
                }
            }
        }
        let mut state = found?.1;
        let mut way = vec![to, end.point];
        while state != usize::MAX {
            way.push(self.nodes[arrives(state)]);
            state = before[state];
        }
        way.push(start.point);
        way.push(from);
        way.reverse();
        Some(way)
    }
}

fn total(lines: &[Vec<Point>]) -> f64 {
    lines.iter().map(|line| span(line)).sum()
}

/// Which cables hang together: for each, the first cable of its network.
pub(super) fn networks(lines: &[Vec<Point>]) -> Vec<usize> {
    let mut group: Vec<usize> = (0..lines.len()).collect();
    for (n, line) in lines.iter().enumerate() {
        for end in [line.first(), line.last()].into_iter().flatten() {
            for host in 0..lines.len() {
                if host != n && group[host] != group[n] && along_line(*end, &lines[host]).0 < JOIN_M
                {
                    let (keep, gone) = (group[n].min(group[host]), group[n].max(group[host]));
                    group
                        .iter_mut()
                        .filter(|g| **g == gone)
                        .for_each(|g| *g = keep);
                }
            }
        }
    }
    group
}

/// Whether what hung together in `groups` still does. Others may have come to touch.
pub(super) fn still_together(groups: &[usize], lines: &[Vec<Point>]) -> bool {
    let now = networks(lines);
    groups.iter().enumerate().all(|(n, &g)| now[n] == now[g])
}

/// A cable that leaves another one along its way and goes to a place of its own.
pub(super) struct Tee {
    pub(super) branch: usize,
    pub(super) host: usize,
    /// The branch leaves by its last point, not by its first.
    pub(super) at_end: bool,
    place: Point,
    /// Metres from the host to the first place the branch may not leave.
    held: f64,
}

/// The branches that may leave their cable elsewhere, the ones of the main cables first. One with
/// both ends on cables closes a ring, and one that leaves at a stop has its box there: they stay.
pub(super) fn loose_branches(lines: &[Vec<Point>], stops: &[Point]) -> Vec<Tee> {
    let host_of = |branch: usize, end: Point| {
        (0..lines.len()).find(|&host| host != branch && along_line(end, &lines[host]).0 < JOIN_M)
    };
    let mut tees: Vec<Tee> = Vec::new();
    for (branch, line) in lines.iter().enumerate() {
        let (Some(&first), Some(&last)) = (line.first(), line.last()) else {
            continue;
        };
        let (host, at_end, place) = match (host_of(branch, first), host_of(branch, last)) {
            (Some(host), None) => (host, false, first),
            (None, Some(host)) => (host, true, last),
            _ => continue,
        };
        // End to end, one goes on where the other stops: that is no branch.
        let (_, along) = along_line(place, &lines[host]);
        if along < JOIN_M || along > span(&lines[host]) - JOIN_M {
            continue;
        }
        if stops
            .iter()
            .any(|&stop| distance(stop, place) < KERB_REACH_M)
        {
            continue;
        }
        let length = span(line);
        let mut held = length;
        let others = (0..lines.len()).filter(|&other| other != branch);
        let ends = others.flat_map(|other| [lines[other].first(), lines[other].last()]);
        let near = |point: Point, reach: f64| {
            let (gap, along) = along_line(point, line);
            (gap < reach).then_some(if at_end { length - along } else { along })
        };
        for along in ends
            .flatten()
            .filter_map(|&point| near(point, JOIN_M))
            .chain(stops.iter().filter_map(|&stop| near(stop, KERB_REACH_M)))
        {
            if along > JOIN_M {
                held = held.min(along);
            }
        }
        tees.push(Tee {
            branch,
            host,
            at_end,
            place,
            held,
        });
    }
    // A host that is itself a branch moves before the ones that hang from it.
    let hosts: HashMap<usize, usize> = tees.iter().map(|tee| (tee.branch, tee.host)).collect();
    let depth = |mut at: usize| {
        let mut depth = 0;
        while let Some(&host) = hosts.get(&at) {
            depth += 1;
            at = host;
            if depth > lines.len() {
                return None; // they hang from each other
            }
        }
        Some(depth)
    };
    tees.retain(|tee| depth(tee.branch).is_some());
    tees.sort_by_key(|tee| depth(tee.branch));
    tees
}

/// The same places, without the ones that are there only for branches that can leave elsewhere.
pub(super) fn freed_places(
    original: &[Vec<Point>],
    fixed: &[Vec<f64>],
    tees: &[Tee],
) -> Vec<Vec<f64>> {
    original
        .iter()
        .enumerate()
        .map(|(host, line)| {
            // A place is let go only when every cable that ends there can leave elsewhere.
            let stays = |place: Point| {
                original.iter().enumerate().any(|(other, line)| {
                    let ends = [(line.first(), false), (line.last(), true)];
                    other != host
                        && ends.into_iter().any(|(end, at_end)| {
                            end.is_some_and(|&end| distance(end, place) < JOIN_M)
                                && !tees.iter().any(|tee| {
                                    tee.branch == other && tee.host == host && tee.at_end == at_end
                                })
                        })
                })
            };
            let left: Vec<Point> = tees
                .iter()
                .filter(|tee| tee.host == host && !stays(tee.place))
                .map(|tee| tee.place)
                .collect();
            let mut places = fixed[host].clone();
            let end = span(line);
            places.retain(|&along| {
                along == 0.0
                    || along == end
                    || left
                        .iter()
                        .all(|&tee| distance(tee, point_at(line, along)) > JOIN_M)
            });
            places
        })
        .collect()
}

/// Metres along each cable that may not change: its ends, where another cable ends on it, and the
/// stops beside it.
pub(super) fn fixed_places(lines: &[Vec<Point>], stops: &[Point]) -> Vec<Vec<f64>> {
    let mut places: Vec<Vec<f64>> = lines.iter().map(|line| vec![0.0, span(line)]).collect();
    for (host, line) in lines.iter().enumerate() {
        for (other, branch) in lines.iter().enumerate() {
            let (Some(&a), Some(&b)) = (branch.first(), branch.last()) else {
                continue;
            };
            for end in [a, b] {
                let (gap, along) = along_line(end, line);
                if other != host && gap < JOIN_M {
                    places[host].push(along);
                }
            }
        }
    }
    for &stop in stops {
        let closest = lines
            .iter()
            .enumerate()
            .map(|(at, line)| (along_line(stop, line), at))
            .min_by(|a, b| a.0.0.total_cmp(&b.0.0));
        if let Some(((_, along), at)) = closest.filter(|found| found.0.0 < KERB_REACH_M) {
            places[at].push(along);
        }
    }
    for (line, places) in lines.iter().zip(&mut places) {
        let end = span(line);
        places.sort_by(f64::total_cmp);
        places.retain(|&along| along == 0.0 || along == end || (along > 1.0 && along < end - 1.0));
        places.dedup_by(|a, b| (*a - *b).abs() < 1.0 && *a != end);
    }
    places
}

pub(super) fn span(line: &[Point]) -> f64 {
    line.windows(2).map(|pair| distance(pair[0], pair[1])).sum()
}

/// The part of a line between two distances along it.
pub(super) fn stretch(line: &[Point], from: f64, to: f64) -> Vec<Point> {
    let mut out = vec![point_at(line, from)];
    let mut at = 0.0;
    for pair in line.windows(2) {
        at += distance(pair[0], pair[1]);
        if at > from + 0.01 && at < to - 0.01 {
            out.push(pair[1]);
        }
    }
    out.push(point_at(line, to));
    out
}

pub(super) fn square(point: Point, side: f64) -> (i64, i64) {
    (
        (point[0] / side).floor() as i64,
        (point[1] / side).floor() as i64,
    )
}
pub(super) fn around((x, y): (i64, i64)) -> impl Iterator<Item = (i64, i64)> {
    (-1..=1).flat_map(move |dx| (-1..=1).map(move |dy| (x + dx, y + dy)))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn at(x: f64, y: f64) -> (f64, f64) {
        let (lat, lon) = geo::utm_to_geo_el(500_000.0 + x, 7_700_000.0 + y, 23, true, GRS80);
        (lon, lat)
    }
    pub fn xy(p: (f64, f64)) -> Point {
        let (e, n) = geo::geo_to_utm_el(p.1, p.0, 23, true, GRS80);
        [e - 500_000.0, n - 7_700_000.0]
    }
    /// A town of 6 by 6 crossings, 100 m apart.
    pub fn town() -> Streets {
        let mut lines = Vec::new();
        for i in 0..6 {
            let i = f64::from(i) * 100.0;
            lines.push((0..6).map(|k| at(f64::from(k) * 100.0, i)).collect());
            lines.push((0..6).map(|k| at(i, f64::from(k) * 100.0)).collect());
        }
        Streets::new(&lines, 23, true)
    }
    pub fn area() -> [f64; 4] {
        let (a, b) = (at(-50.0, -50.0), at(550.0, 550.0));
        [a.0, a.1, b.0, b.1]
    }
    fn length(line: &Line) -> f64 {
        span(&line.iter().map(|&p| xy(p)).collect::<Vec<_>>())
    }
    fn turns(line: &Line) -> usize {
        line.len() - 2
    }

    #[test]
    fn three_different_ways_with_the_same_ends() {
        // Along the south and up the east side.
        let cable = vec![at(0.0, 0.0), at(500.0, 0.0), at(500.0, 500.0)];
        let plans = town().alternatives(std::slice::from_ref(&cable), &[], &[], area());
        assert_eq!(plans.len(), 3);
        // Nothing is shorter than the original, so nothing says it is.
        assert_eq!(plans[0].aim, Aim::Second);
        for plan in &plans {
            let line = &plan.lines[0];
            assert!(distance(xy(line[0]), [0.0, 0.0]) < 0.1);
            assert!(distance(xy(line[line.len() - 1]), [500.0, 500.0]) < 0.1);
            assert!(plan.shared < ALIKE && !plan.alike, "{plan:?}");
            assert!((length(line) - 1000.0).abs() < 1.0, "{}", length(line));
            assert!(turns(line) <= 4, "a staircase: {line:?}");
        }
        let traces: Vec<Vec<Vec<Point>>> = plans
            .iter()
            .map(|p| vec![p.lines[0].iter().map(|&q| xy(q)).collect()])
            .collect();
        for (a, b) in [(0, 1), (0, 2), (1, 2)] {
            assert!(Trace::new(&traces[a]).share(&traces[b]) < ALIKE);
        }
    }

    #[test]
    fn a_needless_detour_is_shortened() {
        let cable = vec![
            at(0.0, 0.0),
            at(0.0, 300.0),
            at(500.0, 300.0),
            at(500.0, 0.0),
        ];
        let plans = town().alternatives(&[cable], &[], &[], area());
        assert_eq!(plans[0].aim, Aim::Shortest);
        assert!(!plans[0].next_best);
        assert!((length(&plans[0].lines[0]) - 500.0).abs() < 1.0);
    }

    #[test]
    fn the_way_with_poles_is_taken() {
        // Only the street y = 200, and the two that lead to it, have poles.
        let mut poles = Vec::new();
        for i in 0..18 {
            poles.push(at(5.0 + 30.0 * f64::from(i), 206.0));
        }
        for i in 0..7 {
            poles.push(at(6.0, 5.0 + 30.0 * f64::from(i)));
            poles.push(at(494.0, 5.0 + 30.0 * f64::from(i)));
        }
        let cable = vec![at(0.0, 0.0), at(500.0, 0.0)];
        let plans = town().alternatives(&[cable], &poles, &[], area());
        let line: Vec<Point> = plans[1].lines[0].iter().map(|&p| xy(p)).collect();
        assert_eq!(plans[1].aim, Aim::Poles);
        assert!(on_line([250.0, 200.0], &line).0 < 0.2, "{line:?}");
    }

    #[test]
    fn branches_stay_joined_and_stops_are_kept() {
        let cables = [
            vec![at(0.0, 0.0), at(500.0, 0.0)],
            vec![at(300.0, 0.0), at(300.0, 500.0)],
        ];
        let stop = at(100.0, 5.0);
        for plan in town().alternatives(&cables, &[], &[stop], area()) {
            let main: Vec<Point> = plan.lines[0].iter().map(|&p| xy(p)).collect();
            assert_ne!(plan.aim, Aim::Shortest);
            assert!(on_line([300.0, 0.0], &main).0 < 0.1, "{main:?}");
            assert!(on_line([100.0, 0.0], &main).0 < 0.1, "{main:?}");
            assert!(distance(xy(plan.lines[1][0]), [300.0, 0.0]) < 0.1);
        }
    }

    #[test]
    fn a_branch_leaves_its_cable_where_that_takes_less_cable() {
        // Both are the shortest between their ends, but the branch goes 200 m beside the main cable.
        let cables = [
            vec![at(0.0, 0.0), at(500.0, 0.0)],
            vec![
                at(100.0, 0.0),
                at(100.0, 100.0),
                at(300.0, 100.0),
                at(300.0, 400.0),
            ],
        ];
        let plan = &town().alternatives(&cables, &[], &[], area())[0];
        assert_eq!(plan.aim, Aim::Shortest);
        assert!((length(&plan.lines[0]) - 500.0).abs() < 0.5);
        assert!((length(&plan.lines[1]) - 400.0).abs() < 0.5, "{plan:?}");
        assert!(distance(xy(plan.lines[1][0]), [300.0, 0.0]) < 0.1);
        // With a splice box where it leaves, it stays there.
        let held = &town().alternatives(&cables, &[], &[at(100.0, 3.0)], area())[0];
        assert_ne!(held.aim, Aim::Shortest);
    }

    #[test]
    fn the_shortest_is_never_longer_than_the_original() {
        // Networks at random: a main cable, branches, and branches of branches.
        let mut seed = 7u64;
        let mut next = |n: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        let town = town();
        let mut found = 0;
        for _ in 0..60 {
            let mut cables: Vec<Line> = Vec::new();
            for n in 0..5 {
                let mut p = if n == 0 {
                    [0.0, 0.0]
                } else {
                    let host = &cables[next(n) as usize];
                    let p = xy(host[next(host.len() as u64) as usize]);
                    [p[0].round(), p[1].round()]
                };
                let mut line = vec![at(p[0], p[1])];
                for _ in 0..2 + next(4) {
                    let to = 100.0 * next(6) as f64;
                    let axis = next(2) as usize;
                    if (p[axis] - to).abs() > 1.0 {
                        p[axis] = to;
                        line.push(at(p[0], p[1]));
                    }
                }
                if line.len() > 1 {
                    cables.push(line);
                } else {
                    cables.push(vec![at(p[0], p[1]), at(p[0] + 1.0, p[1])]);
                }
            }
            let before: f64 = cables.iter().map(length).sum();
            for plan in town.alternatives(&cables, &[], &[], area()) {
                if plan.aim == Aim::Shortest {
                    found += 1;
                    let after: f64 = plan.lines.iter().map(length).sum();
                    assert!(after < before - 4.0, "{before} {after}");
                    // What hung together still does, and each cable still gets to its own place.
                    let flat = |lines: &[Line]| -> Vec<Vec<Point>> {
                        lines
                            .iter()
                            .map(|l| l.iter().map(|&q| xy(q)).collect())
                            .collect()
                    };
                    assert_eq!(networks(&flat(&cables)), networks(&flat(&plan.lines)));
                } else {
                    let after: f64 = plan.lines.iter().map(length).sum();
                    assert!(plan.aim != Aim::Second || after > before - 5.1);
                }
            }
        }
        assert!(found > 30, "{found}");
    }

    #[test]
    fn a_single_road_has_no_other_way() {
        let road = vec![at(0.0, 0.0), at(300.0, 40.0), at(900.0, 0.0)];
        let streets = Streets::new(std::slice::from_ref(&road), 23, true);
        let (a, b) = (at(-50.0, -50.0), at(950.0, 90.0));
        for plan in streets.alternatives(&[road], &[], &[], [a.0, a.1, b.0, b.1]) {
            assert!(plan.alike && plan.shared > 0.99);
        }
    }
}
