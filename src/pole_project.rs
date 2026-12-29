// SPDX-License-Identifier: GPL-3.0-or-later
//! Works out a whole Poles project at once: cables on their streets, poles at the kerb, and which
//! poles each cable hangs from. The interface sends what the user decided and gets everything
//! else back, so undoing a decision is only sending the earlier ones again.

use crate::geo;
use crate::poles::{self, Anchor, Options, Pole};
use crate::route_cost::{Cost, Price, Site};
use crate::streets::Streets;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

type Line = Vec<(f64, f64)>;

/// Cable farther than this from every street runs away from them, in metres.
const AWAY_M: f64 = 30.0;
/// Shorter stretches away from the streets are not worth a warning, in metres.
const AWAY_LEAST_M: f64 = 60.0;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Cable {
    pub coords: Line,
    /// Stays exactly as it was drawn.
    pub as_drawn: bool,
    /// Poles it was pulled through, by ID, in the order they were chosen.
    pub pulls: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct InPole {
    pub id: String,
    pub lon: f64,
    pub lat: f64,
    #[serde(rename = "mun")]
    pub municipality: u32,
    pub rural: bool,
    /// Placed by the user: it stays there.
    pub fixed: bool,
    /// The user said no cable hangs from it.
    pub banned: bool,
    /// The user saw it holding a cable: it counts, whatever the chain of poles says.
    pub seen: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Request {
    pub cables: Vec<Cable>,
    pub poles: Vec<InPole>,
    /// Put the poles registered on the road or inside a block at the kerb.
    pub kerb: bool,
    pub reach_m: f64,
    pub span_m: f64,
    pub share: f64,
    /// With prices, the project gets its cost.
    pub price: Option<Price>,
}

impl Default for Request {
    fn default() -> Self {
        let options = Options::default();
        Request {
            cables: Vec::new(),
            poles: Vec::new(),
            kerb: true,
            reach_m: options.reach_m,
            span_m: options.span_m,
            share: options.share,
            price: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Moved {
    pub id: String,
    pub lon: f64,
    pub lat: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Solved {
    /// Along the streets.
    pub line: Line,
    /// From pole to pole.
    pub strung: Line,
    /// The poles it hangs from, in order.
    pub poles: Vec<String>,
    pub length_m: f64,
    pub longest_m: f64,
}

/// Something to look at: `span` (longer than wanted), `bare` (cable without poles) or `away`
/// (cable far from every street).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Issue {
    pub kind: &'static str,
    pub cable: usize,
    pub metres: f64,
    pub from: (f64, f64),
    pub to: (f64, f64),
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Answer {
    pub cables: Vec<Solved>,
    /// Only the poles that are not where they were registered.
    pub moved: Vec<Moved>,
    pub issues: Vec<Issue>,
    pub bare_m: f64,
    pub cost: Option<Cost>,
}

pub fn solve(request: &Request, streets: &Streets, zone: u8, south: bool) -> Answer {
    let mut moved = Vec::new();
    let mut standing: Vec<Pole> = Vec::with_capacity(request.poles.len());
    for pole in &request.poles {
        let (mut lon, mut lat) = (pole.lon, pole.lat);
        // Out of town a pole away from the road is where it should be.
        if request.kerb
            && !pole.fixed
            && !pole.rural
            && let Some(place) = streets.kerb(lon, lat)
        {
            (lon, lat) = place;
            moved.push(Moved {
                id: pole.id.clone(),
                lon,
                lat,
            });
        }
        standing.push(Pole {
            id: pole.id.clone(),
            lon,
            lat,
            municipality: pole.municipality,
            rural: pole.rural,
        });
    }
    let by_id: HashMap<&str, usize> = standing
        .iter()
        .enumerate()
        .map(|(at, pole)| (pole.id.as_str(), at))
        .collect();

    let drawn: Vec<Line> = request.cables.iter().map(|c| c.coords.clone()).collect();
    let kept: Vec<bool> = request.cables.iter().map(|c| c.as_drawn).collect();
    let mut lines = streets.align(&drawn, &kept);
    let mut ties: Vec<(usize, usize)> = Vec::new(); // cable, pole
    for (cable, line) in lines.iter_mut().enumerate() {
        let through: Vec<usize> = request.cables[cable]
            .pulls
            .iter()
            .filter_map(|id| by_id.get(id.as_str()).copied())
            .collect();
        let places: Vec<(f64, f64)> = through
            .iter()
            .map(|&at| (standing[at].lon, standing[at].lat))
            .collect();
        if !places.is_empty() {
            *line = streets.pull(line, &places);
        }
        ties.extend(through.iter().map(|&pole| (cable, pole)));
    }

    // Banned poles take no part, unless a cable was pulled through them.
    let tied: HashSet<usize> = ties.iter().map(|tie| tie.1).collect();
    let mut free: Vec<Pole> = Vec::with_capacity(standing.len());
    let mut place = vec![usize::MAX; standing.len()];
    for (at, pole) in standing.iter().enumerate() {
        if !request.poles[at].banned || tied.contains(&at) {
            place[at] = free.len();
            free.push(pole.clone());
        }
    }
    let anchors: Vec<Anchor> = ties
        .iter()
        .map(|&(cable, pole)| Anchor {
            cable,
            pole: place[pole],
        })
        .collect();
    let options = Options {
        reach_m: request.reach_m.clamp(1.0, 200.0),
        span_m: request.span_m.clamp(10.0, 300.0),
        share: request.share.clamp(0.0, 10.0),
    };
    let mut link = poles::link(&free, &lines, zone, south, options, &anchors);
    let seen: Vec<usize> = (0..standing.len())
        .filter(|&at| request.poles[at].seen && place[at] != usize::MAX)
        .map(|at| place[at])
        .collect();
    poles::hang(&mut link.chains, &free, &lines, zone, south, &seen);

    let mut answer = Answer {
        moved,
        bare_m: link.bare_m,
        ..Default::default()
    };
    for (at, line) in lines.into_iter().enumerate() {
        let chain = &link.chains[at];
        let mut longest_m: f64 = 0.0;
        let mut stops: Vec<(f64, f64)> = chain
            .iter()
            .map(|&(pole, _)| (free[pole].lon, free[pole].lat))
            .collect();
        for pair in stops.windows(2) {
            longest_m = longest_m.max(metres(pair[0], pair[1]));
        }
        if let (Some(&first), Some(&last)) = (line.first(), line.last()) {
            stops.insert(0, first);
            stops.push(last);
        }
        let last = stops.len().saturating_sub(2);
        for (part, pair) in stops.windows(2).enumerate() {
            let gap = metres(pair[0], pair[1]);
            let end = part == 0 || part == last;
            let kind = if gap > options.bare_m() || chain.is_empty() {
                "bare"
            } else if gap > options.span_m + 2.0 && !end {
                "span"
            } else {
                continue;
            };
            answer.issues.push(Issue {
                kind,
                cable: at,
                metres: gap,
                from: pair[0],
                to: pair[1],
            });
        }
        if !streets.is_empty() {
            away(&line, at, streets, &mut answer.issues);
        }
        answer.cables.push(Solved {
            strung: poles::strung(&line, chain, &free, zone, south, options),
            poles: chain.iter().map(|&(p, _)| free[p].id.clone()).collect(),
            length_m: geo::ground_length(&line),
            longest_m,
            line,
        });
    }
    answer
        .issues
        .sort_by(|a, b| a.kind.cmp(b.kind).then(b.metres.total_cmp(&a.metres)));
    if let Some(price) = request.price.clone() {
        let sites: HashMap<&str, Site> = standing
            .iter()
            .map(|pole| {
                let site = Site {
                    at: (pole.lon, pole.lat),
                    rural: pole.rural,
                };
                (pole.id.as_str(), site)
            })
            .collect();
        answer.cost = Some(price.sound().of(&answer.cables, &answer.issues, &sites));
    }
    answer
}

fn metres(a: (f64, f64), b: (f64, f64)) -> f64 {
    geo::distance(a.1, a.0, b.1, b.0)
}

/// Reports the stretches of a cable that are far from every street.
fn away(line: &[(f64, f64)], cable: usize, streets: &Streets, issues: &mut Vec<Issue>) {
    let mut run: Option<Issue> = None;
    let mut close = |run: &mut Option<Issue>| {
        if let Some(issue) = run.take().filter(|issue| issue.metres > AWAY_LEAST_M) {
            issues.push(issue);
        }
    };
    for pair in line.windows(2) {
        let length = metres(pair[0], pair[1]);
        let parts = (length / 20.0).ceil().max(1.0) as usize;
        let at = |part: usize| {
            let t = part as f64 / parts as f64;
            (
                pair[0].0 + (pair[1].0 - pair[0].0) * t,
                pair[0].1 + (pair[1].1 - pair[0].1) * t,
            )
        };
        for part in 0..parts {
            let (from, to) = (at(part), at(part + 1));
            let middle = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
            if streets.distance_m(middle.0, middle.1, AWAY_M).is_some() {
                close(&mut run);
                continue;
            }
            let issue = run.get_or_insert(Issue {
                kind: "away",
                cable,
                metres: 0.0,
                from,
                to,
            });
            issue.metres += length / parts as f64;
            issue.to = to;
        }
    }
    close(&mut run);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::GRS80;

    fn at(x: f64, y: f64) -> (f64, f64) {
        let (lat, lon) = geo::utm_to_geo_el(500_000.0 + x, 7_700_000.0 + y, 23, true, GRS80);
        (lon, lat)
    }
    fn xy(p: (f64, f64)) -> (f64, f64) {
        let (e, n) = geo::geo_to_utm_el(p.1, p.0, 23, true, GRS80);
        (e - 500_000.0, n - 7_700_000.0)
    }
    /// Streets y = 0 and y = 100 from x = 0 to 400, joined at x = 0, 200 and 400.
    fn streets() -> Streets {
        let row = |y| vec![at(0.0, y), at(200.0, y), at(400.0, y)];
        let mut lines = vec![row(0.0), row(100.0)];
        lines.extend([0.0, 200.0, 400.0].map(|x| vec![at(x, 0.0), at(x, 100.0)]));
        Streets::new(&lines, 23, true)
    }
    /// Poles every 35 m on both streets, registered 9 m into the block; `a` below, `b` above.
    fn request() -> Request {
        let mut poles = Vec::new();
        for i in 0..12 {
            for (name, y) in [("a", 9.0), ("b", 109.0)] {
                let (lon, lat) = at(5.0 + 35.0 * i as f64, y);
                poles.push(InPole {
                    id: format!("{name}{i}"),
                    lon,
                    lat,
                    ..Default::default()
                });
            }
        }
        Request {
            cables: vec![Cable {
                coords: vec![at(0.0, 6.0), at(400.0, 6.0)],
                ..Default::default()
            }],
            poles,
            ..Default::default()
        }
    }

    #[test]
    fn cable_on_the_street_and_poles_at_the_kerb() {
        let found = solve(&request(), &streets(), 23, true);
        assert!(found.cables[0].line.iter().all(|&p| xy(p).1.abs() < 0.2));
        // `a0` is already at the kerb of the street it is on the corner of.
        assert_eq!(found.moved.len(), 23);
        let first = found.moved.iter().find(|m| m.id == "a3").unwrap();
        assert!((xy((first.lon, first.lat)).1 - 6.5).abs() < 0.1);
        let wanted: Vec<String> = (0..12).map(|i| format!("a{i}")).collect();
        assert_eq!(found.cables[0].poles, wanted);
        assert!(found.issues.is_empty(), "{:?}", found.issues);
    }

    #[test]
    fn a_pole_someone_saw_counts_and_takes_no_other_away() {
        let mut request = request();
        let before = solve(&request, &streets(), 23, true).cables[0]
            .poles
            .clone();
        // One the register does not have, across the street, and one too far to be of this cable.
        for (id, x, y) in [("n1", 120.0, -8.0), ("n2", 120.0, -60.0)] {
            let (lon, lat) = at(x, y);
            request.poles.push(InPole {
                id: id.into(),
                lon,
                lat,
                fixed: true,
                seen: true,
                ..Default::default()
            });
        }
        let after = solve(&request, &streets(), 23, true).cables[0]
            .poles
            .clone();
        assert_eq!(after.len(), before.len() + 1);
        assert!(before.iter().all(|id| after.contains(id)));
        assert_eq!(after.iter().position(|id| id == "n1"), Some(4));
    }

    #[test]
    fn country_and_placed_poles_do_not_move() {
        let mut request = request();
        request.poles[0].rural = true;
        request.poles[1].fixed = true;
        let found = solve(&request, &streets(), 23, true);
        assert!(found.moved.iter().all(|m| m.id != "a0" && m.id != "b0"));
        assert_eq!(found.moved.len(), 22);
    }

    #[test]
    fn a_cable_pulled_through_a_pole_still_reaches_its_end() {
        let mut request = request();
        request.cables[0].pulls = vec!["b8".into()];
        let found = solve(&request, &streets(), 23, true);
        let cable = &found.cables[0];
        assert!(cable.poles.contains(&"b8".to_string()), "{:?}", cable.poles);
        assert!((xy(*cable.line.last().unwrap()).0 - 400.0).abs() < 0.2);
        assert!((xy(*cable.strung.last().unwrap()).0 - 400.0).abs() < 0.2);
        // Through the pole itself, not only beside it.
        let pole = found.moved.iter().find(|m| m.id == "b8").unwrap();
        assert!(cable.strung.contains(&(pole.lon, pole.lat)));
        // The neighbours on the new street are used too.
        assert!(cable.poles.contains(&"b7".to_string()));
    }

    #[test]
    fn a_banned_pole_is_skipped_and_the_long_span_reported() {
        let mut request = request();
        request.poles[10].banned = true; // a5
        let found = solve(&request, &streets(), 23, true);
        assert!(!found.cables[0].poles.contains(&"a5".to_string()));
        let issue = found.issues.first().expect("a long span");
        assert_eq!(issue.kind, "bare");
        assert!((issue.metres - 70.0).abs() < 1.0);
    }

    #[test]
    fn cable_through_the_woods_is_reported() {
        let mut request = request();
        request.cables[0].coords.push(at(700.0, 300.0));
        let found = solve(&request, &streets(), 23, true);
        assert!(found.issues.iter().any(|issue| issue.kind == "away"));
    }
}
