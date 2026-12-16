// SPDX-License-Identifier: GPL-3.0-or-later
//! Decides which poles the cables really hang from.
//!
//! A pole is a candidate when a cable passes within the tolerance. Candidates
//! are taken from the closest to the cable, and a candidate is "without wire"
//! when an accepted pole already stands within the pairing distance of it, so
//! that a pole across the road does not count as used.

use crate::geo::{self, GRS80};
use rstar::{PointDistance, RTree, primitives::GeomWithData, primitives::Line};

/// Default distance from a pole to the closest cable, in metres. A wire is fixed to its own pole,
/// so a pole farther than this is not the one it hangs from: poles across the street are about
/// 10 m away, and the default must not reach them.
pub const TOLERANCE_M: f64 = 8.0;

/// Two poles of one cable this close along it are competing for the same wire. Poles on one side
/// of a street are usually 25 m or more apart, and those across the street stand about a road
/// width farther from the cable.
pub const SAME_SPOT_M: f64 = 12.0;
/// A pole this much farther from the cable than an accepted pole at the same spot is on the other
/// side of the street, so it is not used.
pub const SIDE_MARGIN_M: f64 = 4.0;
/// How far from an anchored cable its side still counts, in metres: the width of a wide avenue.
/// Poles farther away belong to other streets.
pub const ANCHOR_REACH_M: f64 = 25.0;

/// A pole in degrees (`lon`, `lat`), with its ID from the `name` tag.
#[derive(Debug, Clone, PartialEq)]
pub struct Pole {
    pub id: String,
    pub lon: f64,
    pub lat: f64,
}

/// Result for one pole: `used` is true when a cable hangs from it.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub id: String,
    pub used: bool,
    /// Distance to the closest cable, when it is within the tolerance.
    pub cable_distance_m: Option<f64>,
}

/// A wire tied to the pole it hangs from: `cable` indexes the cables, `pole` the poles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anchor {
    pub cable: usize,
    pub pole: usize,
}

/// Pairs poles with cables. `cables` are lines in degrees (`lon`, `lat`),
/// projected to UTM `zone` (`south` for the southern hemisphere) to measure
/// in metres. SIRGAS 2000 / UTM 23S (EPSG:31983) is `zone = 23, south = true`.
pub fn pair(
    poles: &[Pole],
    cables: &[Vec<(f64, f64)>],
    zone: u8,
    south: bool,
    tolerance_m: f64,
    pairing_m: f64,
) -> Vec<Verdict> {
    pair_anchored(poles, cables, zone, south, tolerance_m, pairing_m, &[])
}

/// Like `pair`, with wires tied to their poles. An anchored pole is used. A cable with an anchor
/// takes only the poles on the anchor's side of it, so the poles across the street are not used.
pub fn pair_anchored(
    poles: &[Pole],
    cables: &[Vec<(f64, f64)>],
    zone: u8,
    south: bool,
    tolerance_m: f64,
    pairing_m: f64,
    anchors: &[Anchor],
) -> Vec<Verdict> {
    let project = |lon: f64, lat: f64| geo::geo_to_utm_el(lat, lon, zone, south, GRS80);
    let pole_points: Vec<[f64; 2]> = poles
        .iter()
        .map(|pole| {
            let (east, north) = project(pole.lon, pole.lat);
            [east, north]
        })
        .collect();

    // Each segment knows its cable, how far along the cable it starts and its length, so a pole
    // can be placed along its cable.
    let mut segments: Vec<GeomWithData<Line<[f64; 2]>, Segment>> = Vec::new();
    for (cable, pts) in cables.iter().enumerate() {
        let mut along = 0.0;
        let projected: Vec<[f64; 2]> = pts
            .iter()
            .map(|&(lon, lat)| {
                let (east, north) = project(lon, lat);
                [east, north]
            })
            .collect();
        for pair in projected.windows(2) {
            let length = ((pair[1][0] - pair[0][0]).powi(2) + (pair[1][1] - pair[0][1]).powi(2)).sqrt();
            segments.push(GeomWithData::new(
                Line::new(pair[0], pair[1]),
                Segment { cable, start: along, length },
            ));
            along += length;
        }
    }
    let cable_tree = RTree::bulk_load(segments);

    let mut accepted: RTree<GeomWithData<[f64; 2], usize>> = RTree::new();
    let mut verdicts: Vec<Verdict> = poles
        .iter()
        .map(|pole| Verdict {
            id: pole.id.clone(),
            used: false,
            cable_distance_m: None,
        })
        .collect();
    // Accepted poles, by cable: their place along it and their distance from it.
    let mut taken: std::collections::HashMap<usize, Vec<(f64, f64)>> = std::collections::HashMap::new();
    // The side of each anchored cable that its anchor pole stands on.
    let mut anchor_side: std::collections::HashMap<usize, i8> = std::collections::HashMap::new();

    // The anchored poles come first: they are used whatever the tolerance, and they keep their
    // neighbours on the same side from competing with them.
    for anchor in anchors {
        let Some(&point) = pole_points.get(anchor.pole) else { continue };
        let nearest = cable_tree
            .iter()
            .filter(|segment| segment.data.cable == anchor.cable)
            .min_by(|first, second| first.geom().distance_2(&point).total_cmp(&second.geom().distance_2(&point)));
        let Some(nearest) = nearest else { continue };
        let (distance, fraction, side) = place(&point, nearest.geom());
        let along = nearest.data.start + nearest.data.length * fraction;
        if verdicts[anchor.pole].used {
            continue;
        }
        verdicts[anchor.pole].cable_distance_m = Some(distance);
        verdicts[anchor.pole].used = true;
        accepted.insert(GeomWithData::new(point, anchor.pole));
        taken.entry(anchor.cable).or_default().push((along, distance));
        if side != 0 {
            anchor_side.insert(anchor.cable, side);
        }
    }

    // Candidates: poles within the tolerance, closest to the cable first. Each one knows the
    // cable and the place along it that it stands at.
    let mut candidates: Vec<(f64, usize, usize, f64)> = pole_points
        .iter()
        .enumerate()
        .filter(|(index, _)| !verdicts[*index].used)
        .filter_map(|(index, point)| {
            let nearest = cable_tree.nearest_neighbor(*point)?;
            let (distance, fraction, _) = place(point, nearest.geom());
            let along = nearest.data.start + nearest.data.length * fraction;
            (distance <= tolerance_m).then_some((distance, index, nearest.data.cable, along))
        })
        .collect();
    candidates.sort_by(|first, second| first.0.total_cmp(&second.0).then(first.1.cmp(&second.1)));

    // The anchored cables, each with the side its anchor stands on and its own segments. A pole
    // within the reach of one of them, on the other side, is not used, whichever cable is
    // nearest to it: the wire is tied to the pole on its side of the street.
    let anchored: Vec<(i8, Vec<Line<[f64; 2]>>)> = anchor_side
        .iter()
        .map(|(&cable, &side)| {
            let segments = cable_tree
                .iter()
                .filter(|segment| segment.data.cable == cable)
                .map(|segment| segment.geom().clone())
                .collect();
            (side, segments)
        })
        .collect();

    for (distance, index, cable, along) in candidates {
        let point = pole_points[index];
        let beside_anchor = anchored.iter().any(|(wanted, segments)| {
            segments
                .iter()
                .map(|segment| place(&point, segment))
                .min_by(|first, second| first.0.total_cmp(&second.0))
                .is_some_and(|(near, _, on)| near <= ANCHOR_REACH_M && on != 0 && on != *wanted)
        });
        if beside_anchor {
            continue;
        }
        verdicts[index].cable_distance_m = Some(distance);
        let near_other = accepted
            .nearest_neighbor(point)
            .is_some_and(|other| other.geom().distance_2(&point) < pairing_m * pairing_m);
        let other_side = taken.get(&cable).is_some_and(|accepted_here| {
            accepted_here.iter().any(|&(place, near)| {
                (place - along).abs() < SAME_SPOT_M && distance - near > SIDE_MARGIN_M
            })
        });
        if !near_other && !other_side {
            verdicts[index].used = true;
            accepted.insert(GeomWithData::new(point, index));
            taken.entry(cable).or_default().push((along, distance));
        }
    }
    verdicts
}

/// Where a point stands against a segment: its distance, how far along the segment (0 to 1) the
/// nearest place is, and its side: 1 on the left of the segment's direction, -1 on the right, 0 on
/// the line.
fn place(point: &[f64; 2], segment: &Line<[f64; 2]>) -> (f64, f64, i8) {
    let distance = segment.distance_2(point).sqrt();
    let [ax, ay] = segment.from;
    let [bx, by] = segment.to;
    let (dx, dy) = (bx - ax, by - ay);
    let length = (dx * dx + dy * dy).sqrt();
    if length == 0.0 {
        return (distance, 0.0, 0);
    }
    let cross = dx * (point[1] - ay) - dy * (point[0] - ax);
    let side = if (cross / length).abs() < 0.5 {
        0
    } else if cross > 0.0 {
        1
    } else {
        -1
    };
    (distance, fraction_along(segment, point), side)
}

/// Where a segment is laid on: which cable, how far along that cable its start is, and its length.
#[derive(Debug, Clone, Copy)]
struct Segment {
    cable: usize,
    start: f64,
    length: f64,
}

/// How far along the segment the point nearest to `point` lies, from 0 (start) to 1 (end).
fn fraction_along(segment: &Line<[f64; 2]>, point: &[f64; 2]) -> f64 {
    let [ax, ay] = segment.from;
    let [bx, by] = segment.to;
    let (dx, dy) = (bx - ax, by - ay);
    let length_sq = dx * dx + dy * dy;
    if length_sq == 0.0 {
        return 0.0;
    }
    (((point[0] - ax) * dx + (point[1] - ay) * dy) / length_sq).clamp(0.0, 1.0)
}

/// Typical distance between consecutive poles along the cables, in metres.
///
/// Each pole snaps to its nearest cable segment and is placed at its distance
/// along that cable. Gaps under 2 m are dropped (poles across the road share
/// one along position). Returns the median of the remaining gaps.
pub fn cable_span_m(
    poles: &[Pole],
    cables: &[Vec<(f64, f64)>],
    zone: u8,
    south: bool,
    tolerance_m: f64,
) -> Option<f64> {
    let project = |lon: f64, lat: f64| geo::geo_to_utm_el(lat, lon, zone, south, GRS80);

    // Each segment remembers its cable, the cumulative length at its start and its own length.
    let mut segments: Vec<GeomWithData<Line<[f64; 2]>, (usize, f64, f64)>> = Vec::new();
    for (cable, pts) in cables.iter().enumerate() {
        let projected: Vec<[f64; 2]> = pts
            .iter()
            .map(|&(lon, lat)| {
                let (east, north) = project(lon, lat);
                [east, north]
            })
            .collect();
        let mut along = 0.0;
        for window in projected.windows(2) {
            let (from, to) = (window[0], window[1]);
            let length = (to[0] - from[0]).hypot(to[1] - from[1]);
            segments.push(GeomWithData::new(Line::new(from, to), (cable, along, length)));
            along += length;
        }
    }
    let cable_tree = RTree::bulk_load(segments);

    let mut positions: Vec<Vec<f64>> = vec![Vec::new(); cables.len()];
    for pole in poles {
        let (east, north) = project(pole.lon, pole.lat);
        let point = [east, north];
        let Some(nearest) = cable_tree.nearest_neighbor(point) else {
            continue;
        };
        if nearest.geom().distance_2(&point).sqrt() > tolerance_m {
            continue;
        }
        let (cable, start, length) = nearest.data;
        let from = nearest.geom().from;
        let to = nearest.geom().to;
        let (dir_east, dir_north) = (to[0] - from[0], to[1] - from[1]);
        let length_sq = dir_east * dir_east + dir_north * dir_north;
        let t = if length_sq == 0.0 {
            0.0
        } else {
            (((east - from[0]) * dir_east + (north - from[1]) * dir_north) / length_sq).clamp(0.0, 1.0)
        };
        positions[cable].push(start + t * length);
    }

    let mut gaps: Vec<f64> = Vec::new();
    for mut cable_positions in positions {
        cable_positions.sort_by(f64::total_cmp);
        gaps.extend(
            cable_positions
                .windows(2)
                .map(|pair| pair[1] - pair[0])
                .filter(|gap| *gap >= 2.0),
        );
    }
    if gaps.is_empty() {
        return None;
    }
    gaps.sort_by(f64::total_cmp);
    let mid = gaps.len() / 2;
    Some(if gaps.len() % 2 == 0 {
        (gaps[mid - 1] + gaps[mid]) / 2.0
    } else {
        gaps[mid]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZONE: u8 = 23;

    /// UTM (east, north) metres in the test zone, as KML `(lon, lat)`.
    fn lonlat(east: f64, north: f64) -> (f64, f64) {
        let (lat, lon) = geo::utm_to_geo_el(east, north, ZONE, true, GRS80);
        (lon, lat)
    }

    fn pole(id: &str, east: f64, north: f64) -> Pole {
        let (lon, lat) = lonlat(east, north);
        Pole { id: id.into(), lon, lat }
    }

    /// Straight cable from `east_a` to `east_b` at `north`, sampled every 10 m.
    fn cable(east_a: f64, east_b: f64, north: f64) -> Vec<(f64, f64)> {
        (0..=((east_b - east_a) / 10.0) as usize)
            .map(|step| lonlat(east_a + step as f64 * 10.0, north))
            .collect()
    }

    fn used_ids(verdicts: &[Verdict]) -> Vec<&str> {
        verdicts.iter().filter(|verdict| verdict.used).map(|verdict| verdict.id.as_str()).collect()
    }

    #[test]
    fn keeps_the_pole_on_the_cable_and_drops_the_one_across_the_road() {
        let poles = [
            pole("colado", 300_100.0, 7_000_003.0),
            // 7.5 m from the cable (inside the tolerance, across the street) and 5.5 m from `colado`.
            pole("distante", 300_100.0, 7_000_007.5),
            // 40 m from the cable: outside the tolerance.
            pole("fora", 300_100.0, 7_000_040.0),
            // 40 m along the cable from `colado`: a legitimate next pole.
            pole("proximo", 300_140.0, 7_000_002.0),
        ];
        let cables = [cable(300_000.0, 300_400.0, 7_000_000.0)];

        let verdicts = pair(&poles, &cables, ZONE, true, TOLERANCE_M, 20.0);

        assert_eq!(used_ids(&verdicts), vec!["colado", "proximo"]);
        let distante = verdicts.iter().find(|v| v.id == "distante").unwrap();
        assert!(!distante.used);
        assert!((distante.cable_distance_m.unwrap() - 7.5).abs() < 0.5);
        let fora = verdicts.iter().find(|v| v.id == "fora").unwrap();
        assert_eq!(fora.cable_distance_m, None);
    }

    #[test]
    fn tolerance_decides_candidates() {
        let poles = [pole("perto", 300_100.0, 7_000_010.0)];
        let cables = [cable(300_000.0, 300_400.0, 7_000_000.0)];

        assert!(pair(&poles, &cables, ZONE, true, 19.0, 20.0)[0].used);
        assert!(!pair(&poles, &cables, ZONE, true, 5.0, 20.0)[0].used);
    }

    #[test]
    fn closest_pole_wins_even_when_listed_last() {
        let poles = [
            pole("longe", 300_100.0, 7_000_015.0),
            pole("colado", 300_100.0, 7_000_002.0),
        ];
        let cables = [cable(300_000.0, 300_400.0, 7_000_000.0)];

        let verdicts = pair(&poles, &cables, ZONE, true, TOLERANCE_M, 20.0);

        assert_eq!(used_ids(&verdicts), vec!["colado"]);
    }
    #[test]
    fn cable_span_ignores_poles_on_the_other_side_of_the_street() {
        let mut poles = Vec::new();
        for step in 1..=9 {
            let east = 300_000.0 + step as f64 * 30.0;
            poles.push(pole(&format!("norte{step}"), east, 7_000_003.0));
            poles.push(pole(&format!("sul{step}"), east, 6_999_994.0));
        }
        let cables = [cable(300_000.0, 300_300.0, 7_000_000.0)];

        let span = cable_span_m(&poles, &cables, ZONE, true, TOLERANCE_M).unwrap();

        assert!((span - 30.0).abs() < 0.5, "span was {span}");
    }

    #[test]
    fn cable_span_needs_two_poles_on_a_cable() {
        let poles = [pole("solo", 300_100.0, 7_000_003.0)];
        let cables = [cable(300_000.0, 300_300.0, 7_000_000.0)];

        assert_eq!(cable_span_m(&poles, &cables, ZONE, true, TOLERANCE_M), None);
    }

    #[test]
    fn a_pole_across_the_street_at_the_same_spot_is_not_used() {
        // A cable along the north axis at east 0; a street 10 m wide with poles on both sides.
        let east = 500_000.0;
        let cable = vec![lonlat(east, 0.0), lonlat(east, 200.0)];
        let poles = vec![
            pole("near", east + 2.0, 100.0),
            pole("across", east + 7.0, 101.0),
            pole("far_along", east + 5.0, 150.0),
        ];
        let verdicts = pair(&poles, &[cable], ZONE, true, TOLERANCE_M, 0.0);
        let used = |id: &str| verdicts.iter().find(|v| v.id == id).unwrap().used;
        assert!(used("near"));
        assert!(!used("across"), "the pole across the street is the same spot");
        assert!(used("far_along"), "a pole 50 m along is another pole");
    }

    #[test]
    fn an_anchored_pole_sets_the_side_of_its_cable() {
        // The wire is anchored to the pole 7 m east of it. The poles 2 m west, nearer, are on the
        // other side of the street and must not be used.
        let east = 500_000.0;
        let cable = vec![lonlat(east, 0.0), lonlat(east, 200.0)];
        let poles = vec![
            pole("west_near", east - 2.0, 100.0),
            pole("east_anchor", east + 7.0, 100.0),
            pole("west_far", east - 2.0, 150.0),
            pole("east_far", east + 5.0, 150.0),
        ];
        let anchors = [Anchor { cable: 0, pole: 1 }];
        let verdicts = pair_anchored(&poles, &[cable], ZONE, true, TOLERANCE_M, 0.0, &anchors);
        let used = |id: &str| verdicts.iter().find(|v| v.id == id).unwrap().used;
        assert!(used("east_anchor"));
        assert!(used("east_far"));
        assert!(!used("west_near"));
        assert!(!used("west_far"));
    }

    #[test]
    fn an_anchor_drops_the_poles_on_the_other_side_even_if_another_cable_is_nearer() {
        // Cable A (anchored, the pole east of it) and cable B, 3 m west of A, with its own pole
        // 1 m from B: that pole is nearer to B, but it is across the street from the anchor.
        let east = 500_000.0;
        let cable_a = vec![lonlat(east, 0.0), lonlat(east, 200.0)];
        let cable_b = vec![lonlat(east - 3.0, 0.0), lonlat(east - 3.0, 200.0)];
        let poles = vec![
            pole("anchor", east + 7.0, 100.0),
            pole("across_near_b", east - 4.0, 100.0),
            pole("same_side", east + 5.0, 150.0),
        ];
        let anchors = [Anchor { cable: 0, pole: 0 }];
        let verdicts = pair_anchored(&poles, &[cable_a, cable_b], ZONE, true, TOLERANCE_M, 0.0, &anchors);
        let used = |id: &str| verdicts.iter().find(|v| v.id == id).unwrap().used;
        assert!(used("anchor"));
        assert!(used("same_side"));
        assert!(!used("across_near_b"));
    }
}
