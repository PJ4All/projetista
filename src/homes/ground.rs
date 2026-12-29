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
/// missing (a river, a railway, a wall without addresses) it goes straight across, and the second
/// value is false.
pub fn ring(sides: &[Vec<Pt>]) -> (Vec<Pt>, bool) {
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
    let closed = lines.is_empty() && !rings.is_empty();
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
    (best, closed)
}

/// A piece of ground along one side of a street: the line, which side, and from where to where.
struct Strip<'a> {
    line: &'a [Pt],
    left: bool,
    from: f64,
    to: f64,
}

/// Where a point is along a line: metres to it, metres from its start, and whether it is on its
/// left. `None` past its ends.
fn beside(line: &[Pt], p: Pt) -> Option<(f64, f64, bool)> {
    let mut best: Option<(f64, f64, bool, bool)> = None;
    let mut start = 0.0;
    for (i, w) in line.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let long = dx.hypot(dy);
        if long < 1e-6 {
            continue;
        }
        let along = ((p.0 - a.0) * dx + (p.1 - a.1) * dy) / long;
        let t = along.clamp(0.0, long);
        let away = gap(p, (a.0 + dx * t / long, a.1 + dy * t / long));
        if best.is_none_or(|b| away < b.0) {
            let past = (i == 0 && along < -1.0) || (i + 2 == line.len() && along > long + 1.0);
            let left = dx * (p.1 - a.1) - dy * (p.0 - a.0) > 0.0;
            best = Some((away, start + t, left, past));
        }
        start += long;
    }
    best.filter(|b| !b.3).map(|b| (b.0, b.1, b.2))
}

/// The outline of a block with the lots its front doors open to, in metres. At the edge of a town
/// IBGE draws only the street of a block, and going straight across would leave its houses out.
/// `others` are the blocks around, which it does not enter.
pub fn lots(ring: &[Pt], sides: &[Vec<Pt>], doors: &[Pt], others: &[&[Pt]]) -> Option<Vec<Pt>> {
    /// Metres from the street to the back of a lot, and squares of the drawing.
    const DEEP: f64 = 28.0;
    const CELL: f64 = 2.5;
    let mut found: HashMap<(usize, bool), (f64, f64, usize)> = HashMap::new();
    for &door in doors {
        let near = sides
            .iter()
            .enumerate()
            .filter_map(|(i, line)| beside(line, door).map(|b| (i, b)))
            .min_by(|a, b| a.1.0.total_cmp(&b.1.0));
        if let Some((i, (away, along, left))) = near
            && (1.0..DEEP + 12.0).contains(&away)
        {
            let at = found.entry((i, left)).or_insert((along, along, 0));
            *at = (at.0.min(along), at.1.max(along), at.2 + 1);
        }
    }
    let strips: Vec<Strip> = found
        .iter()
        .filter(|((i, left), at)| {
            // A few doors noted on the wrong side of the street do not take that side.
            let across = found.get(&(*i, !left)).map_or(0, |a| a.2);
            let enough = at.2 >= 3 || doors.len() < 8;
            enough && (at.2 > across || (at.2 >= 4 && at.2 * 3 >= across * 2))
        })
        .map(|(&(i, left), at)| Strip {
            line: &sides[i],
            left,
            from: at.0 - 10.0,
            to: at.1 + 10.0,
        })
        .collect();
    let points = strips.iter().flat_map(|s| s.line).chain(ring).copied();
    let b = super::bounds(points)?;
    let edge = DEEP + 2.0 * CELL;
    let (x0, y0) = (b[0] - edge, b[1] - edge);
    let w = ((b[2] - x0 + edge) / CELL).ceil() as usize;
    let h = ((b[3] - y0 + edge) / CELL).ceil() as usize;
    if strips.is_empty() || w * h > 1_000_000 {
        return None;
    }
    let drawn = |rings: &[&[Pt]]| {
        let mut grid = vec![false; w * h];
        for ring in rings {
            let ring: Vec<Pt> = ring
                .iter()
                .map(|p| ((p.0 - x0) / CELL, (p.1 - y0) / CELL))
                .collect();
            fill(&mut grid, w, h, &ring);
        }
        grid
    };
    let mut grid = drawn(&[ring]);
    let taken = drawn(others);
    let mut added = 0;
    for s in &strips {
        let near = super::bounds(s.line.iter().copied())?;
        let cells = |low: f64, high: f64, start: f64, n: usize| {
            let from = ((low - DEEP - start) / CELL).max(0.0) as usize;
            from..(((high + DEEP - start) / CELL).ceil() as usize).min(n)
        };
        for y in cells(near[1], near[3], y0, h) {
            for x in cells(near[0], near[2], x0, w) {
                let i = y * w + x;
                if grid[i] || taken[i] {
                    continue;
                }
                let p = (x0 + (x as f64 + 0.5) * CELL, y0 + (y as f64 + 0.5) * CELL);
                if beside(s.line, p).is_some_and(|(away, along, left)| {
                    away <= DEEP && left == s.left && (s.from..=s.to).contains(&along)
                }) {
                    grid[i] = true;
                    added += 1;
                }
            }
        }
    }
    if f64::from(added) * CELL * CELL < 150.0 {
        return None;
    }
    // The line of the street is between two squares: this joins what it parts.
    let mut grid = grow(&grid, w, h, 1);
    close_holes(&mut grid, w, h);
    grid.iter_mut().for_each(|c| *c = !*c);
    let grid = grow(&grid, w, h, 1);
    // And this takes away what is too thin to be a lot.
    let mut grid = grow(&grid, w, h, 1);
    grid.iter_mut().for_each(|c| *c = !*c);
    let mut grid = grow(&grid, w, h, 1);
    for (c, first) in grid.iter_mut().zip(drawn(&[ring])) {
        *c |= first;
    }
    trace(&grid, w, h)
        .into_iter()
        .map(|r| {
            let back = |(x, y): (usize, usize)| (x0 + x as f64 * CELL, y0 + y as f64 * CELL);
            simpler(&r.into_iter().map(back).collect::<Vec<_>>(), CELL * 1.3)
        })
        .max_by(|a, b| crate::geo::area(a).total_cmp(&crate::geo::area(b)))
}

/// Parts an outline among the neighbourhoods of its front doors: each spot goes to the nearest door.
pub fn parted(ring: &[Pt], doors: &[(Pt, u32)]) -> Vec<(u32, Vec<Pt>)> {
    let Some(b) = super::bounds(ring.iter().copied()) else {
        return Vec::new();
    };
    let cell = ((b[2] - b[0]).max(b[3] - b[1]) / 150.0).max(3.0);
    let w = ((b[2] - b[0]) / cell).ceil() as usize + 2;
    let h = ((b[3] - b[1]) / cell).ceil() as usize + 2;
    let place = |p: &Pt| ((p.0 - b[0]) / cell + 1.0, (p.1 - b[1]) / cell + 1.0);
    let mut whole = vec![false; w * h];
    fill(
        &mut whole,
        w,
        h,
        &ring.iter().map(place).collect::<Vec<_>>(),
    );
    let near = rstar::RTree::bulk_load(
        doors
            .iter()
            .map(|d| rstar::primitives::GeomWithData::new([d.0.0, d.0.1], d.1))
            .collect(),
    );
    let mut grids: HashMap<u32, Vec<bool>> = HashMap::new();
    for i in (0..w * h).filter(|&i| whole[i]) {
        let at = [
            b[0] + ((i % w) as f64 - 0.5) * cell,
            b[1] + ((i / w) as f64 - 0.5) * cell,
        ];
        if let Some(door) = near.nearest_neighbor(at) {
            grids.entry(door.data).or_insert_with(|| vec![false; w * h])[i] = true;
        }
    }
    let back = |(x, y): (usize, usize)| {
        (
            b[0] + (x as f64 - 1.0) * cell,
            b[1] + (y as f64 - 1.0) * cell,
        )
    };
    let mut out: Vec<(u32, Vec<Pt>)> = grids
        .into_iter()
        .flat_map(|(hood, grid)| trace(&grid, w, h).into_iter().map(move |r| (hood, r)))
        .map(|(hood, r)| {
            let ring: Vec<Pt> = r.into_iter().map(back).collect();
            (hood, simpler(&ring, cell * 1.3))
        })
        .filter(|(_, r)| r.len() > 2 && crate::geo::area(r) > 60.0)
        .collect();
    out.sort_by_key(|o| o.0);
    out
}

/// Metres from a point to an outline; 0 inside it.
pub fn distance(ring: &[Pt], p: Pt) -> f64 {
    if ring.is_empty() {
        return f64::INFINITY;
    }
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
        let (whole, closed) = ring(&sides);
        assert!(closed);
        assert_eq!(whole.len(), 4);
        assert!((crate::geo::area(&whole) - 8000.0).abs() < 1e-6);
        // Without one side it goes straight across.
        assert!((crate::geo::area(&ring(&sides[..3]).0) - 8000.0).abs() < 1e-6);
        assert!(!ring(&sides[..3]).1 && ring(&[]).0.is_empty());
    }

    #[test]
    fn a_street_at_the_edge_of_town_has_the_lots_behind_its_doors() {
        // One street, with doors only to its south, and a block of others at one end.
        let sides = [vec![(0.0, 0.0), (100.0, 0.0)]];
        let mut doors: Vec<Pt> = (0..10).map(|i| (5.0 + 10.0 * f64::from(i), -6.0)).collect();
        doors.push((50.0, 6.0));
        let (street, closed) = ring(&sides);
        assert!(!closed);
        let whole = lots(&street, &sides, &doors, &[]).expect("there are lots");
        let area = crate::geo::area(&whole);
        assert!((area - 2800.0).abs() < 350.0, "{area}");
        assert!(doors[..10].iter().all(|&d| distance(&whole, d) == 0.0));
        assert!(distance(&whole, doors[10]) > 3.0);
        let other = square(60.0, -50.0, 50.0);
        let less = lots(&street, &sides, &doors, &[&other]).expect("there are lots");
        assert!(crate::geo::area(&less) < area - 900.0);
        // A block already whole stays as IBGE drew it.
        assert!(lots(&square(0.0, -100.0, 100.0), &sides, &doors[..10], &[]).is_none());
    }

    #[test]
    fn a_block_in_two_neighbourhoods_is_parted_between_them() {
        let door = |i: i32, hood| ((f64::from(i) * 10.0 + 5.0, 5.0), hood);
        let doors: Vec<(Pt, u32)> = (0..10).map(|i| door(i, u32::from(i > 5))).collect();
        let parts = parted(&square(0.0, 0.0, 100.0), &doors);
        assert_eq!(parts.iter().map(|p| p.0).collect::<Vec<_>>(), [0, 1]);
        assert!((crate::geo::area(&parts[0].1) - 6000.0).abs() < 500.0);
        assert!((crate::geo::area(&parts[1].1) - 4000.0).abs() < 500.0);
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
