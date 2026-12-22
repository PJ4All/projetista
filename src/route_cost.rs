// SPDX-License-Identifier: GPL-3.0-or-later
//! What a project costs to build and to keep for some months: cable with its slack, poles, splice
//! boxes and fusions. All the prices come from the page, where the user sees and changes them.

use crate::geo;
use crate::pole_project::{Issue, Solved};
use crate::poles::SPAN_M;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

type Point = (f64, f64);

/// New poles this close serve all the cables there, in metres.
const SAME_POLE_M: f64 = 20.0;
/// An end this close to another cable is joined to it, in metres.
const JOIN_M: f64 = 3.0;
/// Splices this close share a box, in metres.
const SAME_BOX_M: f64 = 30.0;
/// A box goes on a pole of its cable when there is one this close, in metres.
const BOX_POLE_M: f64 = 45.0;
/// No reel is shorter than this, in metres: it guards against a slip of the keyboard.
const LEAST_REEL_M: f64 = 100.0;

/// A cable with some number of fibres, and its price by metre.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct Kind {
    pub fibres: u32,
    pub price: f64,
}

/// Prices in money and quantities the page asks for.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Price {
    /// The cables there are. A cable takes the smallest kind with room for its fibres.
    pub kinds: Vec<Kind>,
    /// Fibres of a cable whose name does not say.
    pub fibres: u32,
    /// Fibres the user chose for each cable; 0 is for the name to say.
    pub own: Vec<u32>,
    /// The names of the cables, such as "Backbone 72FO".
    pub names: Vec<String>,
    /// Putting up a metre of cable.
    pub launch: f64,
    /// Cable to spare for sag and turns, in % of the way.
    pub slack: f64,
    /// Cable left at a splice, in metres. Where a branch leaves, each cable leaves half of it.
    pub reserve_m: f64,
    /// Cable in a reel, in metres; a longer one is spliced. 0 is for no limit.
    pub reel_m: f64,
    /// A splice box, closed on its pole.
    pub splice_box: f64,
    /// The fusion of one fibre.
    pub fusion: f64,
    /// The boxes the file already has.
    pub boxes: Vec<Point>,
    /// Fittings for each pole.
    pub fittings: f64,
    /// Rent of one place on a pole, a month.
    pub rent: f64,
    pub rent_rural: f64,
    pub months: f64,
    /// A new pole, standing.
    pub new_pole: f64,
}

/// Where a pole stands.
#[derive(Debug, Clone, Copy)]
pub struct Site {
    pub at: Point,
    pub rural: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SpliceBox {
    /// `file` (it was in the file), `branch` (a cable leaves or goes on there) or `reel` (a reel
    /// ends there).
    pub kind: &'static str,
    pub at: Point,
    pub cables: BTreeSet<usize>,
    pub fusions: u32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Cost {
    /// For each cable: its fibres, the price of a metre and the metres to buy.
    pub fibres: Vec<u32>,
    pub prices: Vec<f64>,
    pub metres: Vec<f64>,
    pub cable_m: f64,
    pub cable: f64,
    pub launch: f64,
    pub poles: usize,
    pub rural: usize,
    pub fittings: f64,
    pub new_poles: usize,
    pub new_poles_at: Vec<Point>,
    pub new_poles_cost: f64,
    pub boxes: Vec<SpliceBox>,
    pub boxes_cost: f64,
    pub fusions: u32,
    pub fusions_cost: f64,
    pub rent_month: f64,
    pub rent: f64,
    /// To build: everything but the rent.
    pub build: f64,
    /// To build and to rent the poles for the months asked for.
    pub total: f64,
}

/// The fibres a name speaks of, as in "72FO", "CFOA-SM-AS80-S 12F" or "24 fibras".
pub fn fibres_in(name: &str) -> Option<u32> {
    static FIBRES: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?:^|[^0-9.,])0*(\d{1,3})\s*[-_]?\s*(?:f\.?o\.?|fibras?|fib(?:er|re)s?|f)(?:$|[^\p{L}\p{N}])")
            .expect("a valid pattern")
    });
    let found = FIBRES.captures(name)?[1].parse().ok()?;
    (1..=864).contains(&found).then_some(found)
}

impl Price {
    /// The same prices, without anything that is not a price.
    pub fn sound(mut self) -> Self {
        for value in [
            &mut self.launch,
            &mut self.slack,
            &mut self.reserve_m,
            &mut self.reel_m,
            &mut self.splice_box,
            &mut self.fusion,
            &mut self.fittings,
            &mut self.rent,
            &mut self.rent_rural,
            &mut self.months,
            &mut self.new_pole,
        ]
        .into_iter()
        .chain(self.kinds.iter_mut().map(|kind| &mut kind.price))
        {
            *value = if value.is_finite() {
                value.max(0.0)
            } else {
                0.0
            };
        }
        self.slack = self.slack.min(100.0);
        self.kinds.sort_by_key(|kind| kind.fibres);
        self
    }

    pub fn fibres_of(&self, cable: usize) -> u32 {
        let chosen = self.own.get(cable).copied().filter(|&fibres| fibres > 0);
        chosen
            .or_else(|| self.names.get(cable).and_then(|name| fibres_in(name)))
            .unwrap_or(self.fibres)
    }

    /// The price of a metre of a cable, before it is put up.
    pub fn metre_of(&self, cable: usize) -> f64 {
        let fibres = self.fibres_of(cable);
        let fits = self.kinds.iter().find(|kind| kind.fibres >= fibres);
        fits.or(self.kinds.last()).map_or(0.0, |kind| kind.price)
    }

    /// What each metre of the way costs in cable that is up, slack and all.
    pub fn way_of(&self, cable: usize) -> f64 {
        (self.metre_of(cable) + self.launch) * (1.0 + self.slack / 100.0)
    }

    /// The cost of a project. A pole is paid for once, however many of the cables it holds: the
    /// distributor charges each company for one place on each pole.
    pub fn of(&self, cables: &[Solved], issues: &[Issue], poles: &HashMap<&str, Site>) -> Cost {
        let used: HashSet<&str> = cables
            .iter()
            .flat_map(|cable| cable.poles.iter().map(String::as_str))
            .collect();
        let rural = used
            .iter()
            .filter(|id| poles.get(*id).is_some_and(|pole| pole.rural))
            .count();
        let new_poles_at = missing(cables, issues);
        let new_poles = new_poles_at.len();
        let (boxes, metres) = self.splices(cables, poles);
        let fusions = boxes.iter().map(|at| at.fusions).sum();
        let cable_m: f64 = metres.iter().sum();
        let prices: Vec<f64> = (0..cables.len()).map(|at| self.metre_of(at)).collect();
        let rent_month = (used.len() - rural) as f64 * self.rent + rural as f64 * self.rent_rural;
        let mut cost = Cost {
            fibres: (0..cables.len()).map(|at| self.fibres_of(at)).collect(),
            cable: metres.iter().zip(&prices).map(|(m, price)| m * price).sum(),
            prices,
            metres,
            cable_m,
            launch: cable_m * self.launch,
            poles: used.len(),
            rural,
            fittings: (used.len() + new_poles) as f64 * self.fittings,
            new_poles,
            new_poles_at,
            new_poles_cost: new_poles as f64 * self.new_pole,
            boxes_cost: boxes.len() as f64 * self.splice_box,
            boxes,
            fusions,
            fusions_cost: f64::from(fusions) * self.fusion,
            rent_month,
            rent: rent_month * self.months,
            ..Default::default()
        };
        cost.build = cost.cable
            + cost.launch
            + cost.fittings
            + cost.new_poles_cost
            + cost.boxes_cost
            + cost.fusions_cost;
        cost.total = cost.build + cost.rent;
        cost
    }

    /// The splice boxes, and the metres to buy of each cable. There is a box where the file has
    /// one, where a cable leaves another or goes on from it, and where a reel ends.
    fn splices(
        &self,
        cables: &[Solved],
        poles: &HashMap<&str, Site>,
    ) -> (Vec<SpliceBox>, Vec<f64>) {
        let reach: Vec<[f64; 4]> = cables.iter().map(|cable| around(&cable.line)).collect();
        let beside = |point: Point, within: f64| -> Vec<(usize, f64)> {
            let room = within / 90_000.0; // more than enough, in degrees, down to 35 degrees south
            (0..cables.len())
                .filter(|&at| {
                    let [west, south, east, north] = reach[at];
                    (west - room..=east + room).contains(&point.0)
                        && (south - room..=north + room).contains(&point.1)
                })
                .filter_map(|at| {
                    let (off, along) = nearest(&cables[at].line, point, 0.0);
                    (off <= within).then_some((at, along))
                })
                .collect()
        };
        let mut boxes: Vec<SpliceBox> = Vec::new();
        for &at in &self.boxes {
            boxes.push(SpliceBox {
                kind: "file",
                at,
                cables: beside(at, SAME_BOX_M).into_iter().map(|c| c.0).collect(),
                fusions: 0,
            });
        }
        // Where the end of a cable meets another one. Ends that meet each other are one place.
        let mut meets: Vec<(Point, Vec<usize>, BTreeSet<usize>)> = Vec::new();
        for (at, cable) in cables.iter().enumerate() {
            let (Some(&first), Some(&last)) = (cable.line.first(), cable.line.last()) else {
                continue;
            };
            for end in [first, last] {
                let others: Vec<usize> = beside(end, JOIN_M)
                    .into_iter()
                    .map(|c| c.0)
                    .filter(|&other| other != at)
                    .collect();
                if others.is_empty() {
                    continue;
                }
                match meets.iter_mut().find(|meet| gap(meet.0, end) < JOIN_M) {
                    Some(meet) => {
                        meet.1.push(at);
                        meet.2.extend(others);
                    }
                    None => meets.push((end, vec![at], others.into_iter().collect())),
                }
            }
        }
        for (place, ends, mut all) in meets {
            let through = all.iter().any(|cable| !ends.contains(cable));
            let mut fibres: Vec<u32> = ends.iter().map(|&cable| self.fibres_of(cable)).collect();
            fibres.sort_unstable();
            if !through {
                fibres.pop(); // the others are fused to the one with most fibres
            }
            all.extend(ends);
            self.put(&mut boxes, "branch", place, all, fibres.iter().sum());
        }
        let mut metres: Vec<f64> = Vec::with_capacity(cables.len());
        for (at, cable) in cables.iter().enumerate() {
            let way = nearest_end(&cable.line);
            let factor =
                if way > 0.0 { cable.length_m / way } else { 1.0 } * (1.0 + self.slack / 100.0);
            // Every box the cable has takes cable: it is known where, so it can be a reel's end.
            let mut on: Vec<f64> = boxes
                .iter()
                .filter(|b| b.cables.contains(&at))
                .map(|b| nearest(&cable.line, b.at, 0.0).1)
                .collect();
            on.sort_by(f64::total_cmp);
            let left = |from: f64, to: f64, on: &[f64]| {
                let boxes = on.iter().filter(|&&b| b > from && b <= to).count();
                (to - from) * factor + boxes as f64 * self.reserve_m / 2.0
            };
            let mut total = left(-1.0, way, &on) - factor;
            if self.reel_m >= LEAST_REEL_M {
                let reel = self.reel_m;
                let mut from = 0.0;
                while left(from, way, &on) > reel {
                    let rest = left(from, way, &on);
                    let needs = (rest / reel).ceil();
                    // The furthest place the reel gets to.
                    let mut to = from + reel / factor;
                    while to > from + 1.0 && left(from, to, &on) > reel {
                        to -= ((left(from, to, &on) - reel) / factor).max(1.0);
                    }
                    if to <= from + 1.0 {
                        break; // the boxes alone take the whole reel
                    }
                    // Better at a box that is there, when it does not take one more reel.
                    let known = on.iter().rev().find(|&&b| {
                        b > from + 1.0 && b <= to && (left(b, way, &on) / reel).ceil() < needs
                    });
                    let cut = known.copied().unwrap_or(to);
                    let place = place_at(&cable.line, cut);
                    let place = self.on_pole(place, cable, poles);
                    self.put(
                        &mut boxes,
                        "reel",
                        place,
                        BTreeSet::from([at]),
                        self.fibres_of(at),
                    );
                    total += self.reserve_m;
                    from = cut;
                }
            }
            metres.push(total);
        }
        for b in &mut boxes {
            if b.kind == "branch" {
                let place = b.cables.iter().find_map(|&cable| {
                    let place = self.on_pole(b.at, &cables[cable], poles);
                    (place != b.at).then_some(place)
                });
                b.at = place.unwrap_or(b.at);
            }
        }
        (boxes, metres)
    }

    /// Adds a splice, to a box of these cables that is close when there is one.
    fn put(
        &self,
        boxes: &mut Vec<SpliceBox>,
        kind: &'static str,
        at: Point,
        cables: BTreeSet<usize>,
        fusions: u32,
    ) {
        let known = boxes
            .iter_mut()
            .filter(|b| !b.cables.is_disjoint(&cables))
            .map(|b| (gap(b.at, at), b))
            .filter(|(off, _)| *off < SAME_BOX_M)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, known)) = known {
            known.fusions += fusions;
            known.cables.extend(cables);
        } else {
            boxes.push(SpliceBox {
                kind,
                at,
                cables,
                fusions,
            });
        }
    }

    fn on_pole(&self, place: Point, cable: &Solved, poles: &HashMap<&str, Site>) -> Point {
        cable
            .poles
            .iter()
            .filter_map(|id| poles.get(id.as_str()))
            .map(|pole| (gap(pole.at, place), pole.at))
            .filter(|(off, _)| *off <= BOX_POLE_M)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(place, |(_, at)| at)
    }
}

fn around(line: &[Point]) -> [f64; 4] {
    line.iter().fold(
        [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ],
        |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)],
    )
}

fn nearest_end(line: &[Point]) -> f64 {
    line.windows(2).map(|pair| gap(pair[0], pair[1])).sum()
}

/// Where poles have to be put up: along each stretch without them, no further apart than a span.
fn missing(cables: &[Solved], issues: &[Issue]) -> Vec<Point> {
    let mut squares: HashMap<(i64, i64), Vec<Point>> = HashMap::new();
    let mut out = Vec::new();
    // About 20 m; close enough to find the neighbours.
    let square = |p: Point| ((p.0 / 2e-4).floor() as i64, (p.1 / 2e-4).floor() as i64);
    for issue in issues.iter().filter(|issue| issue.kind == "bare") {
        let line = &cables[issue.cable].line;
        let from = nearest(line, issue.from, 0.0).1;
        let to = nearest(line, issue.to, from).1;
        let parts = ((to - from) / SPAN_M).ceil().max(1.0);
        for part in 1..parts as usize {
            let place = place_at(line, from + (to - from) * part as f64 / parts);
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

/// How far `point` is from the line, and the metres along it to the closest place, looking from
/// `after` on.
fn nearest(line: &[Point], point: Point, after: f64) -> (f64, f64) {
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
    (best.0 * 111_195.0, best.1)
}

fn place_at(line: &[Point], along: f64) -> Point {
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

    fn price() -> Price {
        Price {
            kinds: vec![
                Kind {
                    fibres: 12,
                    price: 5.0,
                },
                Kind {
                    fibres: 72,
                    price: 15.0,
                },
            ],
            fibres: 12,
            launch: 2.0,
            splice_box: 500.0,
            fusion: 10.0,
            fittings: 60.0,
            rent: 10.0,
            rent_rural: 5.0,
            months: 12.0,
            new_pole: 1000.0,
            ..Default::default()
        }
    }
    /// Metres east and north of a place at 20 degrees south.
    fn at(x: f64, y: f64) -> Point {
        let one = gap((-45.0, -20.0), (-44.999, -20.0)) / 0.001;
        let north = gap((-45.0, -20.0), (-45.0, -19.999)) / 0.001;
        (-45.0 + x / one, -20.0 + y / north)
    }
    fn cable(poles: &[&str], line: Vec<Point>) -> Solved {
        Solved {
            length_m: nearest_end(&line),
            line,
            poles: poles.iter().map(|id| id.to_string()).collect(),
            ..Default::default()
        }
    }
    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.5
    }

    #[test]
    fn a_pole_with_two_cables_is_paid_for_once() {
        let cables = [
            cable(&["A", "B"], vec![at(0.0, 0.0), at(100.0, 0.0)]),
            cable(&["B", "C"], vec![at(0.0, 500.0), at(50.0, 500.0)]),
        ];
        let field = Site {
            at: at(0.0, 0.0),
            rural: true,
        };
        let cost = price().of(&cables, &[], &HashMap::from([("C", field)]));
        assert_eq!((cost.poles, cost.rural), (3, 1));
        assert_eq!(cost.rent_month, 10.0 + 10.0 + 5.0);
        assert_eq!((cost.rent, cost.fittings), (300.0, 180.0));
        assert!(close(cost.cable, 750.0) && close(cost.launch, 300.0));
        assert!(cost.boxes.is_empty());
        assert!(close(cost.build, 1230.0) && close(cost.total, 1530.0));
    }

    #[test]
    fn a_stretch_without_poles_gets_them_along_its_bends() {
        // 209 m east and 221 m north: straight across it would be only 304 m.
        let line = vec![at(0.0, 0.0), at(209.0, 0.0), at(209.0, 221.0)];
        let issue = |cable| Issue {
            kind: "bare",
            cable,
            metres: 304.0,
            from: line[0],
            to: line[2],
        };
        let one = cable(&[], line.clone());
        let cost = price().of(std::slice::from_ref(&one), &[issue(0)], &HashMap::new());
        assert_eq!(cost.new_poles, 9); // 430 m in ten spans
        assert_eq!(cost.new_poles_at.len(), 9);
        assert_eq!(cost.new_poles_cost, 9000.0);
        // Another cable beside it hangs from the same new poles.
        let both = price().of(&[one.clone(), one], &[issue(0), issue(1)], &HashMap::new());
        assert_eq!(both.new_poles, 9);
    }

    #[test]
    fn names_say_how_many_fibres_there_are() {
        for (name, fibres) in [
            ("BACKBONE 72FO", Some(72)),
            ("CFOA-SM-AS80-S 12F", Some(12)),
            ("ramal 24 fibras", Some(24)),
            ("CABO_036FO_NORTE", Some(36)),
            ("RAMAL 6 F.O.", Some(6)),
            ("DROP 112", None),
            ("RUA 7 FUNDOS", None),
            ("0FO", None),
        ] {
            assert_eq!(fibres_in(name), fibres, "{name}");
        }
        let price = Price {
            names: vec!["Backbone 72FO".into(), "Ramal".into(), "Ramal 48FO".into()],
            own: vec![0, 0, 12],
            ..price()
        };
        assert_eq!([0, 1, 2].map(|at| price.fibres_of(at)), [72, 12, 12]);
        assert_eq!([0, 1].map(|at| price.metre_of(at)), [15.0, 5.0]);
    }

    #[test]
    fn a_branch_takes_a_box_and_its_own_fibres() {
        let cables = [
            cable(&["P"], vec![at(0.0, 0.0), at(1000.0, 0.0)]),
            cable(&[], vec![at(400.0, 0.0), at(400.0, 300.0)]),
        ];
        let price = Price {
            names: vec!["Backbone 72FO".into(), "Ramal".into()],
            slack: 10.0,
            reserve_m: 20.0,
            ..price()
        };
        let pole = Site {
            at: at(410.0, 4.0),
            rural: false,
        };
        let cost = price.of(&cables, &[], &HashMap::from([("P", pole)]));
        assert_eq!(cost.boxes.len(), 1);
        let found = &cost.boxes[0];
        assert_eq!((found.kind, found.fusions), ("branch", 12));
        assert_eq!(found.at, pole.at, "the box goes on the pole");
        assert_eq!(found.cables, BTreeSet::from([0, 1]));
        // 10 % to spare and 10 m of each cable at the box.
        assert!(
            close(cost.metres[0], 1110.0) && close(cost.metres[1], 340.0),
            "{cost:?}"
        );
        assert!(close(cost.cable, 1110.0 * 15.0 + 340.0 * 5.0));
        assert_eq!((cost.boxes_cost, cost.fusions_cost), (500.0, 120.0));
    }

    #[test]
    fn cables_that_meet_end_to_end_are_fused_once() {
        let cables = [
            cable(&[], vec![at(0.0, 0.0), at(500.0, 0.0)]),
            cable(&[], vec![at(500.0, 0.0), at(900.0, 0.0)]),
        ];
        let cost = price().of(&cables, &[], &HashMap::new());
        assert_eq!((cost.boxes.len(), cost.fusions), (1, 12));
    }

    #[test]
    fn a_long_cable_is_spliced_where_the_reel_ends() {
        let long = [cable(&[], vec![at(0.0, 0.0), at(7000.0, 0.0)])];
        let price = Price {
            reel_m: 3000.0,
            reserve_m: 20.0,
            ..price()
        };
        let cost = price.of(&long, &[], &HashMap::new());
        assert_eq!((cost.boxes.len(), cost.fusions), (2, 24));
        assert!(cost.boxes.iter().all(|b| b.kind == "reel"));
        assert!(close(cost.cable_m, 7040.0), "{}", cost.cable_m);
        // A box of the file close enough takes the splice.
        let price = Price {
            boxes: vec![at(2500.0, 5.0)],
            ..price
        };
        let cost = price.of(&long, &[], &HashMap::new());
        let kinds: Vec<_> = cost.boxes.iter().map(|b| (b.kind, b.fusions)).collect();
        assert_eq!(kinds, [("file", 12), ("reel", 12)]);
    }

    #[test]
    fn a_reel_shorter_than_its_reserves_does_not_go_on_for_ever() {
        let line = [cable(&[], vec![at(0.0, 0.0), at(900.0, 0.0)])];
        let price = Price {
            reel_m: 100.0,
            reserve_m: 5000.0,
            boxes: (0..30).map(|k| at(f64::from(k) * 30.0, 0.0)).collect(),
            ..price()
        };
        assert!(price.of(&line, &[], &HashMap::new()).total.is_finite());
    }

    #[test]
    fn what_is_not_a_price_counts_as_nothing() {
        let price = Price {
            slack: f64::NAN,
            rent: -3.0,
            ..price()
        }
        .sound();
        assert_eq!((price.slack, price.rent, price.launch), (0.0, 0.0, 2.0));
    }
}
