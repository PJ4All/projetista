// SPDX-License-Identifier: GPL-3.0-or-later
//! Project mode: from the cables of one file, the original project and three others that link the
//! same places by other streets, each with its poles, so they can be compared.

use crate::geo;
use crate::pole_project::{self, Cable, InPole, Issue, Moved, Request, Solved};
use crate::poles::SPAN_M;
use crate::route_cost::{Cost, Price, Site};
use crate::streets::{Aim, Streets, Worth};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

type Line = Vec<(f64, f64)>;

/// Room around the cables where other ways are looked for, in degrees (about 500 m).
pub const ROOM: f64 = 0.0045;

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Wish {
    pub lines: Vec<Line>,
    pub names: Vec<String>,
    pub poles: Vec<InPole>,
    /// Places every project must go through, such as splice boxes.
    pub stops: Vec<(f64, f64)>,
    /// With prices, each project gets its cost and the cheapest way is looked for too.
    pub price: Option<Price>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Project {
    /// `original`, `shortest` (or `second`, when the original is the shortest), `poles`,
    /// `elsewhere` or `cheapest`.
    pub kind: &'static str,
    pub cables: Vec<Solved>,
    pub issues: Vec<Issue>,
    pub length_m: f64,
    /// Poles used, each counted once.
    pub poles: usize,
    pub bare_m: f64,
    /// Share of the cable on the streets of the original.
    pub shared: f64,
    pub next_best: bool,
    pub alike: bool,
    pub cost: Option<Cost>,
    /// The one that costs the least of all.
    pub cheapest: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Answer {
    /// The names of the cables, the same in every project.
    pub names: Vec<String>,
    /// The cables as drawn, with the pieces of each one put together.
    pub drawn: Vec<Line>,
    pub projects: Vec<Project>,
    /// Poles that are not where they were registered.
    pub moved: Vec<Moved>,
}

/// The box around the lines, with room for other ways.
pub fn area(lines: &[Line]) -> [f64; 4] {
    let mut all = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for &(lon, lat) in lines.iter().flatten() {
        all = [
            all[0].min(lon),
            all[1].min(lat),
            all[2].max(lon),
            all[3].max(lat),
        ];
    }
    [all[0] - ROOM, all[1] - ROOM, all[2] + ROOM, all[3] + ROOM]
}

/// The lines and their copies on every side, so that the streets around them are fetched too.
pub fn widened(lines: &[Line]) -> Vec<Line> {
    [
        (0.0, 0.0),
        (ROOM, 0.0),
        (-ROOM, 0.0),
        (0.0, ROOM),
        (0.0, -ROOM),
    ]
    .iter()
    .flat_map(|&(x, y)| {
        lines
            .iter()
            .map(move |line| line.iter().map(|&(a, b)| (a + x, b + y)).collect())
    })
    .collect()
}

pub fn solve(wish: &Wish, streets: &Streets, zone: u8, south: bool) -> Answer {
    let (drawn, names) = joined(&wish.lines, &wish.names);
    let request = |lines: &[Line], as_drawn: bool| Request {
        cables: lines
            .iter()
            .map(|line| Cable {
                coords: line.clone(),
                as_drawn,
                ..Default::default()
            })
            .collect(),
        poles: wish.poles.clone(),
        ..Default::default()
    };
    let first = pole_project::solve(&request(&drawn, false), streets, zone, south);
    let moved: HashMap<&str, (f64, f64)> = first
        .moved
        .iter()
        .map(|pole| (pole.id.as_str(), (pole.lon, pole.lat)))
        .collect();
    let places: Vec<(f64, f64)> = wish
        .poles
        .iter()
        .map(|pole| {
            let known = moved.get(pole.id.as_str()).copied();
            known.unwrap_or((pole.lon, pole.lat))
        })
        .collect();
    let lines: Vec<Line> = first.cables.iter().map(|c| c.line.clone()).collect();
    let plans = streets.alternatives(&lines, &places, &wish.stops, area(&wish.lines));
    // Each project is worked out by itself, so they run at the same time.
    let others: Vec<Project> = std::thread::scope(|scope| {
        let runs: Vec<_> = plans
            .iter()
            .map(|plan| {
                scope.spawn(|| {
                    let found =
                        pole_project::solve(&request(&plan.lines, true), streets, zone, south);
                    let kind = match plan.aim {
                        Aim::Shortest => "shortest",
                        Aim::Second => "second",
                        Aim::Poles => "poles",
                        Aim::Elsewhere => "elsewhere",
                    };
                    Project {
                        shared: plan.shared,
                        next_best: plan.next_best,
                        alike: plan.alike,
                        ..project(kind, found)
                    }
                })
            })
            .collect();
        runs.into_iter()
            .map(|run| run.join().expect("a project was worked out"))
            .collect()
    });
    let moved = first.moved.clone();
    let mut projects = vec![project("original", first)];
    projects.extend(others);
    if let Some(price) = wish.price.clone() {
        let price = Price {
            names: names.clone(),
            ..price
        }
        .sound();
        let known: HashMap<&str, Site> = wish
            .poles
            .iter()
            .zip(&places)
            .map(|(pole, &at)| {
                let site = Site {
                    at,
                    rural: pole.rural,
                };
                (pole.id.as_str(), site)
            })
            .collect();
        for project in &mut projects {
            project.cost = Some(price.of(&project.cables, &project.issues, &known));
        }
        let worth = worth(&price, &projects[0]);
        let ways = streets.thrifty(&lines, &places, &wish.stops, area(&wish.lines), worth);
        let tried: Vec<Project> = std::thread::scope(|scope| {
            let runs: Vec<_> = ways
                .iter()
                .map(|lines| {
                    scope.spawn(|| {
                        let found =
                            pole_project::solve(&request(lines, true), streets, zone, south);
                        let mut project = project("cheapest", found);
                        project.cost = Some(price.of(&project.cables, &project.issues, &known));
                        project.shared = streets.share(&projects[0].lines(), lines);
                        project
                    })
                })
                .collect();
            runs.into_iter()
                .map(|run| run.join().expect("a project was worked out"))
                .collect()
        });
        // The search goes by the metre; what counts is the exact sum. It gets a place of its own
        // only when it is really cheaper than the others.
        let total = |project: &Project| project.cost.as_ref().map_or(f64::INFINITY, |c| c.total);
        let least = projects.iter().map(total).fold(f64::INFINITY, f64::min);
        let best = tried
            .into_iter()
            .min_by(|a, b| total(a).total_cmp(&total(b)))
            .filter(|project| total(project) < least - (least * 0.001).max(1.0));
        if let Some(best) = best {
            projects.insert(1, best);
        }
        let cheapest = (0..projects.len())
            .min_by(|&a, &b| total(&projects[a]).total_cmp(&total(&projects[b])));
        if let Some(at) = cheapest {
            projects[at].cheapest = true;
        }
    }
    Answer {
        names,
        drawn,
        projects,
        moved,
    }
}

impl Project {
    fn lines(&self) -> Vec<Line> {
        self.cables.iter().map(|cable| cable.line.clone()).collect()
    }
}

/// What a metre costs on each kind of street, by how far apart the poles of the original are.
fn worth(price: &Price, original: &Project) -> Worth {
    let apart = (original.length_m - original.bare_m) / original.poles.max(1) as f64;
    let apart = if original.poles > 0 {
        apart.clamp(15.0, SPAN_M)
    } else {
        30.0
    };
    Worth {
        cables: (0..original.cables.len())
            .map(|at| price.way_of(at))
            .collect(),
        served: (price.fittings + price.rent * price.months) / apart,
        bare: (price.fittings + price.new_pole) / SPAN_M,
    }
}

fn project(kind: &'static str, found: pole_project::Answer) -> Project {
    let used: std::collections::HashSet<&String> =
        found.cables.iter().flat_map(|cable| &cable.poles).collect();
    Project {
        kind,
        length_m: found.cables.iter().map(|cable| cable.length_m).sum(),
        poles: used.len(),
        bare_m: found.bare_m,
        shared: 1.0,
        next_best: false,
        alike: false,
        cost: None,
        cheapest: false,
        issues: found.issues,
        cables: found.cables,
    }
}

/// Drawings often have a cable in many pieces. Pieces with the same name that meet end to end, with
/// nothing else there, are one cable: otherwise every joint would be a place it must go through.
fn joined(lines: &[Line], names: &[String]) -> (Vec<Line>, Vec<String>) {
    let name = |at: usize| names.get(at).map_or("", |name| name.trim());
    // Ends less than a metre or so apart are one place.
    let cell = |p: (f64, f64)| ((p.0 * 1e5).round() as i64, (p.1 * 1e5).round() as i64);
    let mut pieces: Vec<Option<Line>> = lines
        .iter()
        .map(|line| (line.len() > 1).then(|| line.clone()))
        .collect();
    let mut meets: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (at, piece) in pieces.iter().enumerate() {
        if let Some(line) = piece {
            meets.entry(cell(line[0])).or_default().push(at);
            let end = cell(line[line.len() - 1]);
            meets.entry(end).or_default().push(at);
        }
    }
    let mut owner: Vec<usize> = (0..lines.len()).collect();
    let mut spots: Vec<_> = meets.into_iter().collect();
    spots.sort();
    for (place, ends) in spots {
        let [a, b] = ends[..] else { continue };
        let find = |mut at: usize| {
            while owner[at] != at {
                at = owner[at];
            }
            at
        };
        let (a, b) = (find(a), find(b));
        if a == b || name(a) != name(b) {
            continue;
        }
        let (a, b) = (a.min(b), a.max(b));
        let (Some(mut first), Some(mut second)) = (pieces[a].take(), pieces[b].take()) else {
            continue;
        };
        if cell(first[first.len() - 1]) != place {
            first.reverse();
        }
        if cell(second[0]) != place {
            second.reverse();
        }
        first.extend(second.into_iter().skip(1));
        pieces[a] = Some(first);
        owner[b] = a;
    }
    pieces
        .into_iter()
        .enumerate()
        .filter_map(|(at, piece)| piece.map(|line| (line, name(at).to_string())))
        .filter(|(line, _)| geo::ground_length(line) > 0.5)
        .unzip()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_of_a_cable_become_one() {
        let p = |x: i32, y: i32| (-45.0 + f64::from(x) * 1e-3, -20.0 + f64::from(y) * 1e-3);
        let lines = vec![
            vec![p(0, 0), p(1, 0)],
            vec![p(2, 0), p(1, 0)], // drawn backwards
            vec![p(2, 0), p(3, 0)],
            vec![p(3, 0), p(4, 0)], // another cable goes on
            vec![p(9, 9), p(9, 9)], // nothing
        ];
        let names = ["A", "A", "A", "B", "A"].map(String::from);
        let (found, called) = joined(&lines, &names);
        assert_eq!(called, ["A", "B"]);
        let mut whole = found[0].clone();
        if whole[0] != p(0, 0) {
            whole.reverse();
        }
        assert_eq!(whole, [p(0, 0), p(1, 0), p(2, 0), p(3, 0)]);
    }

    #[test]
    fn pieces_that_branch_stay_apart() {
        let p = |x: i32, y: i32| (-45.0 + f64::from(x) * 1e-3, -20.0 + f64::from(y) * 1e-3);
        let lines = vec![
            vec![p(0, 0), p(1, 0)],
            vec![p(1, 0), p(2, 0)],
            vec![p(1, 0), p(1, 1)],
        ];
        assert_eq!(joined(&lines, &[]).0.len(), 3);
    }
}
