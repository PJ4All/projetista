// SPDX-License-Identifier: GPL-3.0-or-later
//! The ground of the blocks and of the neighbourhoods, drawn from IBGE's street faces: each side of
//! each block as a line, with the sector and the numbers the addresses of the Census also have.

use super::Pt;
use std::collections::HashMap;

/// One side of a block, or a piece of one.
#[derive(Debug, Clone)]
pub struct Face {
    pub sector: u64,
    pub block: u32,
    pub face: u32,
    pub line: Vec<Pt>,
}

fn gap(a: Pt, b: Pt) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The outline of a block from its sides, in metres, in any order and direction. Where a side is
/// missing (a river, a railway, a wall without addresses) it goes straight across.
pub fn ring(sides: &[Vec<Pt>]) -> Vec<Pt> {
    const SAME: f64 = 0.5;
    let mut pieces: Vec<Vec<Pt>> = sides.iter().filter(|s| s.len() > 1).cloned().collect();
    let mut rings: Vec<Vec<Pt>> = Vec::new();
    // Sides that share a corner become one line, which may close by itself.
    let mut lines: Vec<Vec<Pt>> = Vec::new();
    while let Some(mut line) = pieces.pop() {
        loop {
            let (first, last) = (line[0], line[line.len() - 1]);
            if line.len() > 2 && gap(first, last) < SAME {
                break;
            }
            let next = pieces.iter().enumerate().find_map(|(i, p)| {
                let (a, b) = (p[0], p[p.len() - 1]);
                [
                    (gap(last, a), false, false),
                    (gap(last, b), true, false),
                    (gap(first, b), false, true),
                    (gap(first, a), true, true),
                ]
                .into_iter()
                .find(|t| t.0 < SAME)
                .map(|(_, turn, before)| (i, turn, before))
            });
            let Some((i, turn, before)) = next else { break };
            let mut piece = pieces.swap_remove(i);
            if turn {
                piece.reverse();
            }
            if before {
                piece.pop();
                piece.append(&mut line);
                line = piece;
            } else {
                line.extend(piece.into_iter().skip(1));
            }
        }
        if line.len() > 3 && gap(line[0], line[line.len() - 1]) < SAME {
            rings.push(line);
        } else {
            lines.push(line);
        }
    }
    // What is left is joined end to end, the nearest first.
    let length = |l: &Vec<Pt>| l.windows(2).map(|w| gap(w[0], w[1])).sum::<f64>();
    lines.sort_by(|a, b| length(b).total_cmp(&length(a)));
    if !lines.is_empty() {
        let mut open = lines.remove(0);
        while !lines.is_empty() {
            let end = open[open.len() - 1];
            let (i, turn, _) = lines
                .iter()
                .enumerate()
                .flat_map(|(i, l)| {
                    [
                        (i, false, gap(end, l[0])),
                        (i, true, gap(end, l[l.len() - 1])),
                    ]
                })
                .min_by(|a, b| a.2.total_cmp(&b.2))
                .expect("there are lines");
            let mut next = lines.swap_remove(i);
            if turn {
                next.reverse();
            }
            open.append(&mut next);
        }
        rings.push(open);
    }
    let mut best = rings
        .into_iter()
        .max_by(|a, b| crate::geo::area(a).total_cmp(&crate::geo::area(b)))
        .unwrap_or_default();
    if best.len() > 1 && gap(best[0], best[best.len() - 1]) < SAME {
        best.pop();
    }
    best
}

/// Metres from a point to an outline; 0 inside it.
pub fn distance(ring: &[Pt], p: Pt) -> f64 {
    if crate::cities::inside(&[ring.to_vec()], p) {
        return 0.0;
    }
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(&a, &b)| {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let along = ((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy).max(1e-9);
            let t = along.clamp(0.0, 1.0);
            gap(p, (a.0 + dx * t, a.1 + dy * t))
        })
        .fold(f64::INFINITY, f64::min)
}

/// One outline around blocks that are a street apart, in metres: the streets between them are
/// filled, and what stands on its own keeps its own outline. The largest comes first.
pub fn around(blocks: &[&[Pt]]) -> Vec<Vec<Pt>> {
    /// Metres filled on each side of a block: half of a wide street.
    const STREET: f64 = 14.0;
    let points = || blocks.iter().flat_map(|r| r.iter().copied());
    let Some(b) = super::bounds(points()) else {
        return Vec::new();
    };
    // Squares small enough for a street, in a number that fits any neighbourhood.
    let side = (b[2] - b[0]).max(b[3] - b[1]);
    let cell = (side / 700.0).max(4.0);
    let reach = (STREET / cell).ceil() as usize;
    let edge = reach + 2;
    let (w, h) = (
        ((b[2] - b[0]) / cell).ceil() as usize + 2 * edge,
        ((b[3] - b[1]) / cell).ceil() as usize + 2 * edge,
    );
    let mut grid = vec![false; w * h];
    let place = |p: Pt| {
        (
            (p.0 - b[0]) / cell + edge as f64,
            (p.1 - b[1]) / cell + edge as f64,
        )
    };
    for ring in blocks {
        let ring: Vec<Pt> = ring.iter().map(|&p| place(p)).collect();
        fill(&mut grid, w, h, &ring);
    }
    let mut grid = grow(&grid, w, h, reach);
    close_holes(&mut grid, w, h);
    // Back to the edge of the blocks, by growing what is outside.
    grid.iter_mut().for_each(|c| *c = !*c);
    let mut grid = grow(&grid, w, h, reach);
    grid.iter_mut().for_each(|c| *c = !*c);
    let mut rings: Vec<Vec<Pt>> = trace(&grid, w, h)
        .into_iter()
        .map(|ring| {
            let ring = ring
                .into_iter()
                .map(|(x, y)| {
                    (
                        (x as f64 - edge as f64) * cell + b[0],
                        (y as f64 - edge as f64) * cell + b[1],
                    )
                })
                .collect::<Vec<_>>();
            simpler(&ring, cell * 1.5)
        })
        .filter(|r| r.len() > 2)
        .collect();
    rings.sort_by(|a, b| crate::geo::area(b).total_cmp(&crate::geo::area(a)));
    rings
}

/// Marks the squares whose middle is inside an outline.
fn fill(grid: &mut [bool], w: usize, h: usize, ring: &[Pt]) {
    for y in 0..h {
        let level = y as f64 + 0.5;
        let mut cuts: Vec<f64> = ring
            .iter()
            .zip(ring.iter().cycle().skip(1))
            .filter(|(a, b)| (a.1 > level) != (b.1 > level))
            .map(|(a, b)| a.0 + (level - a.1) / (b.1 - a.1) * (b.0 - a.0))
            .collect();
        cuts.sort_by(f64::total_cmp);
        for pair in cuts.as_chunks::<2>().0 {
            let from = (pair[0] - 0.5).ceil().max(0.0) as usize;
            let to = ((pair[1] - 0.5).floor() + 1.0).clamp(0.0, w as f64) as usize;
            if from < to {
                grid[y * w + from..y * w + to].fill(true);
            }
        }
    }
}

/// Every square within `reach` squares, along and across, of a marked one.
fn grow(grid: &[bool], w: usize, h: usize, reach: usize) -> Vec<bool> {
    let pass = |from: &[bool], n: usize, lines: usize, step: usize, jump: usize| {
        let mut to = vec![false; from.len()];
        for line in 0..lines {
            let at = |i: usize| line * jump + i * step;
            let mut last: Option<usize> = None;
            for i in 0..n {
                if from[at(i)] {
                    last = Some(i);
                }
                to[at(i)] = last.is_some_and(|l| i - l <= reach);
            }
            last = None;
            for i in (0..n).rev() {
                if from[at(i)] {
                    last = Some(i);
                }
                to[at(i)] |= last.is_some_and(|l| l - i <= reach);
            }
        }
        to
    };
    let across = pass(grid, w, h, 1, w);
    pass(&across, h, w, w, 1)
}

/// Marks what the outside cannot reach.
fn close_holes(grid: &mut [bool], w: usize, h: usize) {
    let mut outside = vec![false; grid.len()];
    let mut todo = vec![0];
    outside[0] = true;
    while let Some(i) = todo.pop() {
        let (x, y) = (i % w, i / w);
        let next = [
            (x > 0).then(|| i - 1),
            (x + 1 < w).then_some(i + 1),
            (y > 0).then(|| i - w),
            (y + 1 < h).then_some(i + w),
        ];
        for n in next.into_iter().flatten() {
            if !outside[n] && !grid[n] {
                outside[n] = true;
                todo.push(n);
            }
        }
    }
    for (c, out) in grid.iter_mut().zip(outside) {
        *c = !out;
    }
}

/// The corners around each patch of marked squares.
fn trace(grid: &[bool], w: usize, h: usize) -> Vec<Vec<(usize, usize)>> {
    let marked = |x: usize, y: usize| x < w && y < h && grid[y * w + x];
    // Each edge between a marked square and another, with the marked one on its left.
    let mut edges: HashMap<(usize, usize), Vec<(usize, usize)>> = HashMap::new();
    let mut starts = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if !marked(x, y) {
                continue;
            }
            let sides = [
                (y == 0 || !marked(x, y - 1), (x, y), (x + 1, y)),
                (!marked(x + 1, y), (x + 1, y), (x + 1, y + 1)),
                (!marked(x, y + 1), (x + 1, y + 1), (x, y + 1)),
                (x == 0 || !marked(x - 1, y), (x, y + 1), (x, y)),
            ];
            for (_, from, to) in sides.into_iter().filter(|s| s.0) {
                edges.entry(from).or_default().push(to);
                starts.push(from);
            }
        }
    }
    let mut rings = Vec::new();
    for start in starts {
        let mut ring = Vec::new();
        let mut at = start;
        while let Some(next) = edges.get_mut(&at).and_then(Vec::pop) {
            ring.push(at);
            at = next;
            if at == start {
                break;
            }
        }
        if ring.len() > 3 {
            rings.push(ring);
        }
    }
    rings
}

/// A closed outline with fewer corners, none farther than `by` from where it was.
fn simpler(ring: &[Pt], by: f64) -> Vec<Pt> {
    fn keep(line: &[Pt], by: f64, out: &mut Vec<Pt>) {
        let (a, b) = (line[0], line[line.len() - 1]);
        let far = line
            .iter()
            .enumerate()
            .map(|(i, &p)| (i, distance(&[a, b], p)))
            .max_by(|x, y| x.1.total_cmp(&y.1));
        match far {
            Some((i, d)) if d > by && i > 0 && i + 1 < line.len() => {
                keep(&line[..=i], by, out);
                keep(&line[i..], by, out);
            }
            _ => out.push(a),
        }
    }
    if ring.len() < 4 {
        return ring.to_vec();
    }
    // Cut where it is farthest from its start, so that each half has two real ends.
    let far = (0..ring.len())
        .max_by(|&i, &j| gap(ring[0], ring[i]).total_cmp(&gap(ring[0], ring[j])))
        .unwrap_or(0);
    let mut out = Vec::new();
    keep(&ring[..=far], by, &mut out);
    let back: Vec<Pt> = ring[far..].iter().chain(&ring[..1]).copied().collect();
    keep(&back, by, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f64, y: f64, side: f64) -> Vec<Pt> {
        vec![(x, y), (x + side, y), (x + side, y + side), (x, y + side)]
    }

    #[test]
    fn the_sides_of_a_block_close_in_any_order() {
        let sides = [
            vec![(0.0, 0.0), (100.0, 0.0)],
            vec![(0.0, 80.0), (0.0, 0.0)],
            vec![(100.0, 0.0), (100.0, 80.0)],
            vec![(0.0, 80.0), (100.0, 80.0)],
        ];
        let whole = ring(&sides);
        assert_eq!(whole.len(), 4);
        assert!((crate::geo::area(&whole) - 8000.0).abs() < 1e-6);
        // Without one side it goes straight across.
        assert!((crate::geo::area(&ring(&sides[..3])) - 8000.0).abs() < 1e-6);
        assert!(ring(&[]).is_empty());
    }

    #[test]
    fn a_neighbourhood_has_one_outline_over_its_streets() {
        let near: Vec<Vec<Pt>> = [(0.0, 0.0), (110.0, 0.0), (0.0, 110.0), (110.0, 110.0)]
            .iter()
            .map(|&(x, y)| square(x, y, 100.0))
            .collect();
        let far = square(1000.0, 1000.0, 50.0);
        let mut all: Vec<&[Pt]> = near.iter().map(Vec::as_slice).collect();
        let one = around(&all);
        assert_eq!(one.len(), 1);
        let area = crate::geo::area(&one[0]);
        assert!((area - 210.0 * 210.0).abs() < 2500.0, "{area}");
        assert!(one[0].len() < 10, "{:?}", one[0]);
        all.push(&far);
        assert_eq!(around(&all).len(), 2);
    }

    #[test]
    fn the_distance_to_a_block_is_none_inside() {
        let block = square(0.0, 0.0, 100.0);
        assert_eq!(distance(&block, (50.0, 50.0)), 0.0);
        assert!((distance(&block, (50.0, -7.0)) - 7.0).abs() < 1e-9);
    }
}
