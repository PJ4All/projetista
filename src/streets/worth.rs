// SPDX-License-Identifier: GPL-3.0-or-later
//! The way that costs the least money. A metre costs its cable, and also what holds it: poles that
//! are there are rented, and where there are none they have to be put up. Poles are paid for once,
//! so a cable that goes along with another one costs only its cable.

use super::ways::{
    TRACE_M, Tee, Trace, around, fixed_places, freed_places, loose_branches, networks, span,
    square, still_together, stretch,
};
use super::*;
use std::collections::HashSet;

/// What a metre costs, in money.
#[derive(Debug, Clone)]
pub struct Worth {
    /// Each cable by itself.
    pub cables: Vec<f64>,
    /// Held by poles that are there.
    pub served: f64,
    /// Held by poles that have to be put up.
    pub bare: f64,
}

/// A pole this close serves a place of the street, in metres.
const SERVES_M: f64 = 25.0;
/// How finely lines and streets are looked at, in metres.
const STEP_M: f64 = 10.0;
/// Each cable is looked at again, now that it is known where the others go.
const PASSES: usize = 3;

struct Field<'a> {
    streets: &'a Streets,
    poles: HashMap<(i64, i64), Vec<Point>>,
    worth: Worth,
    /// What each street costs a metre besides the cable; infinite when it may not be used.
    held: Vec<f64>,
}

/// Where a cable goes: its squares, and the streets it takes.
struct Course {
    trace: Trace,
    edges: Vec<usize>,
}

/// Where all the cables but one go: how many are on each square and on each street.
struct Others {
    squares: HashMap<(i64, i64), u32>,
    edges: Vec<u32>,
}

impl Others {
    fn add(&mut self, course: &Course) {
        for &cell in &course.trace.0 {
            *self.squares.entry(cell).or_default() += 1;
        }
        for &edge in &course.edges {
            self.edges[edge] += 1;
        }
    }
    fn take(&mut self, course: &Course) {
        for cell in &course.trace.0 {
            if let Some(count) = self.squares.get_mut(cell) {
                *count -= 1;
                if *count == 0 {
                    self.squares.remove(cell);
                }
            }
        }
        for &edge in &course.edges {
            self.edges[edge] -= 1;
        }
    }
    fn near(&self, point: Point) -> bool {
        around(square(point, TRACE_M)).any(|cell| self.squares.contains_key(&cell))
    }
}

impl Field<'_> {
    fn hold(&self, point: Point) -> f64 {
        let served = around(square(point, SERVES_M))
            .filter_map(|cell| self.poles.get(&cell))
            .flatten()
            .any(|&pole| distance(pole, point) <= SERVES_M);
        if served {
            self.worth.served
        } else {
            self.worth.bare
        }
    }

    fn course(&self, line: &[Point]) -> Course {
        let trace = Trace::new(std::slice::from_ref(&line.to_vec()));
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for p in line {
            for k in 0..2 {
                low[k] = low[k].min(p[k] - STEP_M * 2.0);
                high[k] = high[k].max(p[k] + STEP_M * 2.0);
            }
        }
        let inside = |p: Point| (0..2).all(|k| p[k] >= low[k] && p[k] <= high[k]);
        let edges = (0..self.streets.edges.len())
            .filter(|&at| {
                let e = &self.streets.edges[at];
                let (a, b) = (self.streets.nodes[e.from], self.streets.nodes[e.to]);
                [0.2, 0.5, 0.8].iter().all(|&t| {
                    let point = mix(a, b, t);
                    inside(point) && trace.near(point)
                })
            })
            .collect();
        Course { trace, edges }
    }

    /// What a cable costs, when the poles along `others` are already paid for.
    fn cost(&self, cable: f64, line: &[Point], others: &Others) -> f64 {
        let length = span(line);
        let places = sampled(line, STEP_M);
        if places.is_empty() {
            return 0.0;
        }
        let holds: f64 = places
            .iter()
            .filter(|(point, _)| !others.near(*point))
            .map(|(point, _)| self.hold(*point))
            .sum();
        length * (cable + holds / places.len() as f64)
    }

    fn prices(&self, cable: f64, others: &Others) -> Vec<f64> {
        self.held
            .iter()
            .zip(&others.edges)
            .map(|(&held, &used)| {
                if used > 0 && held.is_finite() {
                    cable
                } else {
                    cable + held
                }
            })
            .collect()
    }
}

impl Streets {
    /// Cables that link the same places for less money: a few answers, for the exact sum to choose
    /// from. `poles`, `stops` and `area` are as in `alternatives`.
    pub fn thrifty(
        &self,
        cables: &[Line],
        poles: &[(f64, f64)],
        stops: &[(f64, f64)],
        area: [f64; 4],
        worth: Worth,
    ) -> Vec<Vec<Line>> {
        let original: Vec<Vec<Point>> = cables.iter().map(|line| self.metres(line)).collect();
        let stops: Vec<Point> = stops.iter().map(|&(x, y)| self.project(x, y)).collect();
        let mut near: HashMap<(i64, i64), Vec<Point>> = HashMap::new();
        for &(x, y) in poles {
            let point = self.project(x, y);
            near.entry(square(point, SERVES_M)).or_default().push(point);
        }
        let mut field = Field {
            streets: self,
            poles: near,
            worth,
            held: Vec::new(),
        };
        let open = self.open(area);
        field.held = self
            .edges
            .iter()
            .zip(open)
            .map(|(e, open)| {
                if !open {
                    return f64::INFINITY;
                }
                let parts = (e.length / STEP_M).ceil().max(1.0) as usize;
                let (a, b) = (self.nodes[e.from], self.nodes[e.to]);
                (0..parts)
                    .map(|part| field.hold(mix(a, b, (part as f64 + 0.5) / parts as f64)))
                    .sum::<f64>()
                    / parts as f64
            })
            .collect();
        let tees = loose_branches(&original, &stops);
        let fixed = fixed_places(&original, &stops);
        let freed = freed_places(&original, &fixed, &tees);
        let groups = networks(&original);
        let (field, original, tees) = (&field, &original, &tees);
        std::thread::scope(|scope| {
            let runs = [&fixed, &freed]
                .map(|places| scope.spawn(move || self.thriftier(field, original, places, tees)));
            runs.into_iter()
                .flat_map(|run| run.join().expect("the ways were worked out"))
                .filter(|lines| still_together(&groups, lines))
                .map(|lines| self.all_degrees(&lines))
                .collect()
        })
    }

    fn thriftier(
        &self,
        field: &Field,
        original: &[Vec<Point>],
        places: &[Vec<f64>],
        tees: &[Tee],
    ) -> Vec<Vec<Vec<Point>>> {
        // The places each cable must go through, from where it starts.
        let through: Vec<Vec<Point>> = original
            .iter()
            .zip(places)
            .map(|(line, places)| places.iter().map(|&at| point_at(line, at)).collect())
            .collect();
        let tee_of: HashMap<usize, &Tee> = tees.iter().map(|tee| (tee.branch, tee)).collect();
        // The main cables first, the longest before the others, and then what hangs from them.
        let mut order: Vec<usize> = (0..original.len())
            .filter(|at| !tee_of.contains_key(at))
            .collect();
        order.sort_by(|&a, &b| span(&original[b]).total_cmp(&span(&original[a])));
        order.extend(tees.iter().map(|tee| tee.branch));

        let mut lines = original.to_vec();
        let mut courses: Vec<Option<Course>> = original.iter().map(|_| None).collect();
        let mut others = Others {
            squares: HashMap::new(),
            edges: vec![0; self.edges.len()],
        };
        let mut out = Vec::new();
        for _ in 0..PASSES {
            let mut changed = false;
            for &at in &order {
                if let Some(course) = courses[at].take() {
                    others.take(&course);
                }
                let cable = field.worth.cables.get(at).copied().unwrap_or(0.0);
                let prices = field.prices(cable, &others);
                let (mut points, tee) = (through[at].clone(), tee_of.get(&at));
                let mut way: Vec<Point> = Vec::new();
                let mut old = lines[at].clone();
                let mut holds = true;
                if let Some(tee) = tee {
                    if tee.at_end {
                        points.reverse();
                        old.reverse();
                    }
                    let host = &lines[tee.host];
                    holds = on_line(old[0], host).0 < JOIN_M;
                    points.remove(0);
                    let Some(&first) = points.first() else {
                        continue;
                    };
                    // From wherever on its cable costs the least.
                    way = self
                        .to_line(first, host, &prices)
                        .unwrap_or_else(|| head(&old, first));
                }
                for pair in points.windows(2) {
                    let new = self
                        .cheapest(pair[0], pair[1], &prices, 0.0)
                        .unwrap_or_else(|| part(&old, pair[0], pair[1]));
                    way.extend(new);
                }
                let way = tidy(way);
                if way.len() > 1
                    && (!holds
                        || field.cost(cable, &way, &others)
                            < field.cost(cable, &old, &others) - 0.01)
                {
                    old = way;
                    changed = true;
                }
                if tee.is_some_and(|tee| tee.at_end) {
                    old.reverse();
                }
                let course = field.course(&old);
                others.add(&course);
                courses[at] = Some(course);
                lines[at] = old;
            }
            if !changed {
                break;
            }
            out.push(lines.clone());
        }
        out
    }

    /// The cheapest way from a crossing on `line` to a place, along the streets.
    fn to_line(&self, place: Point, line: &[Point], prices: &[f64]) -> Option<Vec<Point>> {
        let spot = *self.spots(place, REACH_M).first()?;
        let trace = Trace::new(std::slice::from_ref(&line.to_vec()));
        let targets: HashSet<usize> = (0..self.nodes.len())
            .filter(|&node| trace.near(self.nodes[node]) && on_line(self.nodes[node], line).0 < 0.5)
            .collect();
        let e = &self.edges[spot.edge];
        let price = |edge: usize| {
            if prices[edge].is_finite() {
                prices[edge]
            } else {
                1e6
            }
        };
        let mut best: HashMap<usize, (f64, Option<usize>)> = HashMap::new();
        let mut queue = BinaryHeap::new();
        let key = |cost: f64| Reverse((cost * 1000.0) as u64);
        for (node, along) in [(e.from, spot.along), (e.to, e.length - spot.along)] {
            let cost = along * price(spot.edge);
            best.insert(node, (cost, None));
            queue.push((key(cost), node));
        }
        while let Some((at, node)) = queue.pop() {
            let here = best[&node].0;
            if key(here).0 < at.0 {
                continue;
            }
            if targets.contains(&node) {
                let mut way = vec![self.nodes[node]];
                let mut at = node;
                while let Some(before) = best[&at].1 {
                    way.push(self.nodes[before]);
                    at = before;
                }
                way.push(spot.point);
                way.push(place);
                return Some(way);
            }
            for &edge in &self.near[node] {
                if !prices[edge].is_finite() {
                    continue;
                }
                let e = &self.edges[edge];
                let next = if e.from == node { e.to } else { e.from };
                let cost = here + e.length * prices[edge];
                if best.get(&next).is_none_or(|known| cost < known.0) {
                    best.insert(next, (cost, Some(node)));
                    queue.push((key(cost), next));
                }
            }
        }
        None
    }
}

/// The part of a line between two places on it.
fn part(line: &[Point], from: Point, to: Point) -> Vec<Point> {
    let (a, b) = (along_line(from, line).1, along_line(to, line).1);
    let mut out = stretch(line, a.min(b), a.max(b));
    if b < a {
        out.reverse();
    }
    out
}
fn head(line: &[Point], to: Point) -> Vec<Point> {
    part(line, line[0], to)
}

#[cfg(test)]
mod tests {
    use super::super::ways::tests::{area, at, town, xy};
    use super::*;

    fn worth() -> Worth {
        Worth {
            cables: vec![5.0],
            served: 15.0,
            bare: 45.0,
        }
    }
    fn metres(line: &Line) -> Vec<Point> {
        line.iter().map(|&p| xy(p)).collect()
    }
    fn on(line: &Line, place: Point) -> bool {
        on_line(place, &metres(line)).0 < 0.5
    }

    #[test]
    fn it_goes_round_by_the_street_with_poles() {
        // 300 m straight without poles, or 500 m round by a street that has them.
        let cable = vec![at(0.0, 0.0), at(300.0, 0.0)];
        let mut poles: Vec<_> = (0..11).map(|k| at(f64::from(k) * 30.0, 104.0)).collect();
        for k in 0..4 {
            poles.push(at(4.0, f64::from(k) * 30.0));
            poles.push(at(296.0, f64::from(k) * 30.0));
        }
        let found = town().thrifty(std::slice::from_ref(&cable), &poles, &[], area(), worth());
        let line = &found.last().expect("a way")[0];
        assert!(on(line, [150.0, 100.0]), "{line:?}");
        // When the poles cost nothing to put up, the straight one is the cheapest.
        let level = Worth {
            bare: 15.0,
            ..worth()
        };
        let found = town().thrifty(std::slice::from_ref(&cable), &poles, &[], area(), level);
        assert!(found.iter().all(|lines| on(&lines[0], [150.0, 0.0])));
    }

    #[test]
    fn a_second_cable_goes_along_with_the_first() {
        // Both go east; the second is drawn one street up, and its poles would be paid for twice.
        let cables = [
            vec![at(0.0, 0.0), at(500.0, 0.0)],
            vec![at(0.0, 100.0), at(400.0, 100.0)],
        ];
        let poles: Vec<_> = (0..6)
            .flat_map(|i| {
                (0..18).flat_map(move |k| {
                    let (along, street) = (f64::from(k) * 30.0, f64::from(i) * 100.0 + 4.0);
                    [at(along, street), at(street, along)]
                })
            })
            .collect();
        let worth = Worth {
            cables: vec![2.0, 2.0],
            served: 40.0,
            bare: 60.0,
        };
        let found = town().thrifty(&cables, &poles, &[], area(), worth);
        let lines = found.last().expect("a way");
        assert!(on(&lines[1], [200.0, 0.0]), "{lines:?}");
        assert!(on(&lines[1], [0.0, 100.0]) && on(&lines[1], [400.0, 100.0]));
    }
}
