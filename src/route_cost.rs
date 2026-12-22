// SPDX-License-Identifier: GPL-3.0-or-later
//! What a project costs to build and to keep for some months. All the prices come from the page,
//! where the user sees and changes them.

use crate::geo;
use crate::pole_project::{InPole, Issue, Solved};
use crate::poles::SPAN_M;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

type Point = (f64, f64);

/// New poles this close serve all the cables there, in metres.
const SAME_POLE_M: f64 = 20.0;

/// Prices in money: by metre, by pole, or by pole and month.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(default)]
pub struct Price {
    pub cable: f64,
    /// Putting up a metre of cable.
    pub launch: f64,
    /// Fittings for each pole.
    pub fittings: f64,
    /// Rent of one place on a pole, a month.
    pub rent: f64,
    pub rent_rural: f64,
    pub months: f64,
    /// A new pole, standing.
    pub new_pole: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Cost {
    pub cable: f64,
    pub launch: f64,
    pub fittings: f64,
    pub new_poles: usize,
    pub new_poles_cost: f64,
    pub rent_month: f64,
    pub rent: f64,
    /// To build: everything but the rent.
    pub build: f64,
    /// To build and to rent the poles for the months asked for.
    pub total: f64,
}

impl Price {
    /// The same prices, without anything that is not a price.
    pub fn sound(self) -> Self {
        let price = |value: f64| {
            if value.is_finite() {
                value.max(0.0)
            } else {
                0.0
            }
        };
        Price {
            cable: price(self.cable),
            launch: price(self.launch),
            fittings: price(self.fittings),
            rent: price(self.rent),
            rent_rural: price(self.rent_rural),
            months: price(self.months),
            new_pole: price(self.new_pole),
        }
    }

    /// The cost of a project. A pole is paid for once, however many of the cables it holds: the
    /// distributor charges each company for one place on each pole.
    pub fn of(&self, cables: &[Solved], issues: &[Issue], poles: &HashMap<&str, &InPole>) -> Cost {
        let metres: f64 = cables.iter().map(|cable| cable.length_m).sum();
        let used: HashSet<&str> = cables
            .iter()
            .flat_map(|cable| cable.poles.iter().map(String::as_str))
            .collect();
        let rural = used
            .iter()
            .filter(|id| poles.get(*id).is_some_and(|pole| pole.rural))
            .count();
        let rent_month = (used.len() - rural) as f64 * self.rent + rural as f64 * self.rent_rural;
        let new_poles = missing(cables, issues).len();
        let mut cost = Cost {
            cable: metres * self.cable,
            launch: metres * self.launch,
            fittings: (used.len() + new_poles) as f64 * self.fittings,
            new_poles,
            new_poles_cost: new_poles as f64 * self.new_pole,
            rent_month,
            rent: rent_month * self.months,
            ..Default::default()
        };
        cost.build = cost.cable + cost.launch + cost.fittings + cost.new_poles_cost;
        cost.total = cost.build + cost.rent;
        cost
    }
}

/// Where poles have to be put up: along each stretch without them, no further apart than a span.
fn missing(cables: &[Solved], issues: &[Issue]) -> Vec<Point> {
    let mut squares: HashMap<(i64, i64), Vec<Point>> = HashMap::new();
    let mut out = Vec::new();
    // About 20 m; close enough to find the neighbours.
    let square = |p: Point| ((p.0 / 2e-4).floor() as i64, (p.1 / 2e-4).floor() as i64);
    for issue in issues.iter().filter(|issue| issue.kind == "bare") {
        let line = &cables[issue.cable].line;
        let from = along(line, issue.from, 0.0);
        let to = along(line, issue.to, from);
        let parts = ((to - from) / SPAN_M).ceil().max(1.0);
        for part in 1..parts as usize {
            let place = at(line, from + (to - from) * part as f64 / parts);
            let (x, y) = square(place);
            let known = (-1..=1)
                .flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy)))
                .filter_map(|cell| squares.get(&cell))
                .flatten()
                .any(|&other| gap(other, place) < SAME_POLE_M);
            if !known {
                squares.entry((x, y)).or_default().push(place);
                out.push(place);
            }
        }
    }
    out
}

fn gap(a: Point, b: Point) -> f64 {
    geo::distance(a.1, a.0, b.1, b.0)
}

/// Metres along the line to the place of it closest to `point`, looking from `after` on.
fn along(line: &[Point], point: Point, after: f64) -> f64 {
    let wide = point.1.to_radians().cos();
    let (mut best, mut start) = ((f64::INFINITY, after), 0.0);
    for pair in line.windows(2) {
        let length = gap(pair[0], pair[1]);
        let (dx, dy) = ((pair[1].0 - pair[0].0) * wide, pair[1].1 - pair[0].1);
        let (px, py) = ((point.0 - pair[0].0) * wide, point.1 - pair[0].1);
        let square = dx * dx + dy * dy;
        let t = if square > 0.0 {
            ((px * dx + py * dy) / square).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let off = (px - dx * t).hypot(py - dy * t);
        let here = start + length * t;
        if here >= after && off < best.0 {
            best = (off, here);
        }
        start += length;
    }
    best.1
}

fn at(line: &[Point], along: f64) -> Point {
    let mut left = along;
    for pair in line.windows(2) {
        let length = gap(pair[0], pair[1]);
        if left <= length && length > 0.0 {
            let t = left / length;
            return (
                pair[0].0 + (pair[1].0 - pair[0].0) * t,
                pair[0].1 + (pair[1].1 - pair[0].1) * t,
            );
        }
        left -= length;
    }
    line.last().copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRICE: Price = Price {
        cable: 5.0,
        launch: 2.0,
        fittings: 60.0,
        rent: 10.0,
        rent_rural: 5.0,
        months: 12.0,
        new_pole: 1000.0,
    };
    fn cable(poles: &[&str], line: Vec<Point>, length_m: f64) -> Solved {
        Solved {
            line,
            poles: poles.iter().map(|id| id.to_string()).collect(),
            length_m,
            ..Default::default()
        }
    }

    #[test]
    fn a_pole_with_two_cables_is_paid_for_once() {
        let line = vec![(-45.0, -20.0), (-44.999, -20.0)];
        let cables = [
            cable(&["A", "B"], line.clone(), 100.0),
            cable(&["B", "C"], line, 50.0),
        ];
        let field = InPole {
            rural: true,
            ..Default::default()
        };
        let cost = PRICE.of(&cables, &[], &HashMap::from([("C", &field)]));
        assert_eq!(cost.rent_month, 10.0 + 10.0 + 5.0);
        assert_eq!(cost.rent, 300.0);
        assert_eq!(
            (cost.cable, cost.launch, cost.fittings),
            (750.0, 300.0, 180.0)
        );
        assert_eq!((cost.build, cost.total), (1230.0, 1530.0));
    }

    #[test]
    fn a_stretch_without_poles_gets_them_along_its_bends() {
        // About 209 m east and 221 m north: straight across it would be only 304 m.
        let line = vec![(-45.0, -20.0), (-44.998, -20.0), (-44.998, -19.998)];
        let issue = |cable| Issue {
            kind: "bare",
            cable,
            metres: 304.0,
            from: line[0],
            to: line[2],
        };
        let one = cable(&[], line.clone(), 430.0);
        let cost = PRICE.of(std::slice::from_ref(&one), &[issue(0)], &HashMap::new());
        assert_eq!(cost.new_poles, 9); // 430 m in ten spans
        assert_eq!(cost.new_poles_cost, 9000.0);
        // Another cable beside it hangs from the same new poles.
        let both = PRICE.of(&[one.clone(), one], &[issue(0), issue(1)], &HashMap::new());
        assert_eq!(both.new_poles, 9);
    }

    #[test]
    fn what_is_not_a_price_counts_as_nothing() {
        let price = Price {
            cable: f64::NAN,
            rent: -3.0,
            ..PRICE
        }
        .sound();
        assert_eq!((price.cable, price.rent, price.launch), (0.0, 0.0, 2.0));
    }
}
