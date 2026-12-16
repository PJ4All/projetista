// SPDX-License-Identifier: GPL-3.0-or-later
//! Snaps cable vertices onto the nearest street.

use crate::geo::{GRS80, geo_to_utm_el, utm_to_geo_el};

/// Vertices farther than this from every street are left where they are.
const MAX_SNAP_DISTANCE_M: f64 = 50.0;

/// Snaps each cable vertex onto the nearest street point within 50 m.
///
/// Points are `(lon, lat)` degrees; the work is done in UTM metres of `zone`.
/// The vertex keeps the side of the street it was on: `offset_m` of `None`
/// keeps its original distance, `Some(0.0)` centres it on the street and
/// `Some(x)` places it `x` metres from the street. Vertices with no street in
/// reach (or no streets at all) stay unchanged. Count and order are preserved.
pub fn snap_cable(
    cable: &[(f64, f64)],
    streets: &[Vec<(f64, f64)>],
    zone: u8,
    south: bool,
    offset_m: Option<f64>,
) -> Vec<(f64, f64)> {
    let street_lines: Vec<Vec<(f64, f64)>> = streets
        .iter()
        .map(|line| {
            line.iter()
                .map(|&(lon, lat)| geo_to_utm_el(lat, lon, zone, south, GRS80))
                .collect()
        })
        .collect();

    cable
        .iter()
        .map(|&(lon, lat)| {
            let vertex = geo_to_utm_el(lat, lon, zone, south, GRS80);
            let Some(hit) = nearest_street_point(vertex, &street_lines) else {
                return (lon, lat);
            };
            // Keep the original side: the sign of the signed distance.
            let offset = match offset_m {
                None => hit.signed_distance,
                Some(metres) => metres.copysign(hit.signed_distance),
            };
            let snapped_e = hit.foot.0 + hit.normal.0 * offset;
            let snapped_n = hit.foot.1 + hit.normal.1 * offset;
            let (snapped_lat, snapped_lon) =
                utm_to_geo_el(snapped_e, snapped_n, zone, south, GRS80);
            (snapped_lon, snapped_lat)
        })
        .collect()
}

/// The closest point on a street, in UTM metres.
struct Hit {
    /// Foot of the perpendicular on the street segment.
    foot: (f64, f64),
    /// Unit left normal of the street segment.
    normal: (f64, f64),
    /// Vertex offset from the street along `normal` (positive = left side).
    signed_distance: f64,
}

/// Finds the closest point on any street segment within `MAX_SNAP_DISTANCE_M`.
fn nearest_street_point(vertex: (f64, f64), streets: &[Vec<(f64, f64)>]) -> Option<Hit> {
    let mut best: Option<(f64, Hit)> = None;
    for line in streets {
        for segment in line.windows(2) {
            let (start, end) = (segment[0], segment[1]);
            let (dx, dy) = (end.0 - start.0, end.1 - start.1);
            let length_squared = dx * dx + dy * dy;
            if length_squared == 0.0 {
                continue;
            }
            let along = (((vertex.0 - start.0) * dx + (vertex.1 - start.1) * dy) / length_squared)
                .clamp(0.0, 1.0);
            let foot = (start.0 + along * dx, start.1 + along * dy);
            let distance = (vertex.0 - foot.0).hypot(vertex.1 - foot.1);
            if best
                .as_ref()
                .is_none_or(|(best_distance, _)| distance < *best_distance)
            {
                let length = length_squared.sqrt();
                let normal = (-dy / length, dx / length);
                let signed_distance =
                    normal.0 * (vertex.0 - foot.0) + normal.1 * (vertex.1 - foot.1);
                best = Some((
                    distance,
                    Hit {
                        foot,
                        normal,
                        signed_distance,
                    },
                ));
            }
        }
    }
    best.filter(|(distance, _)| *distance <= MAX_SNAP_DISTANCE_M)
        .map(|(_, hit)| hit)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ZONE: u8 = 23;
    const SOUTH: bool = true;

    /// Southern-hemisphere false northing added by UTM.
    const FALSE_NORTHING: f64 = 10_000_000.0;

    /// A (lon, lat) point from UTM metres (northing without false northing).
    fn from_utm(easting: f64, northing: f64) -> (f64, f64) {
        let (lat, lon) = utm_to_geo_el(easting, northing + FALSE_NORTHING, ZONE, SOUTH, GRS80);
        (lon, lat)
    }

    /// UTM metres (northing without false northing) of a (lon, lat) point.
    fn to_utm(point: (f64, f64)) -> (f64, f64) {
        let (easting, northing) = geo_to_utm_el(point.1, point.0, ZONE, SOUTH, GRS80);
        (easting, northing - FALSE_NORTHING)
    }

    /// One straight street along the easting axis, from E=0 to E=100.
    fn straight_street() -> Vec<Vec<(f64, f64)>> {
        vec![vec![from_utm(0.0, 0.0), from_utm(100.0, 0.0)]]
    }

    #[test]
    fn centred_cable_lands_on_street() {
        let cable = [from_utm(50.0, 6.0)];
        let snapped = snap_cable(&cable, &straight_street(), ZONE, SOUTH, Some(0.0));
        let (easting, northing) = to_utm(snapped[0]);
        assert!((easting - 50.0).abs() < 0.01);
        assert!(northing.abs() < 0.01, "northing {northing}");
    }

    #[test]
    fn offset_cable_keeps_its_side() {
        let cable = [from_utm(50.0, 6.0), from_utm(50.0, -6.0)];
        let snapped = snap_cable(&cable, &straight_street(), ZONE, SOUTH, Some(2.0));
        assert!((to_utm(snapped[0]).1 - 2.0).abs() < 0.01);
        assert!((to_utm(snapped[1]).1 + 2.0).abs() < 0.01);
    }

    #[test]
    fn none_keeps_original_distance_and_side() {
        let cable = [from_utm(50.0, 6.0), from_utm(50.0, -6.0)];
        let snapped = snap_cable(&cable, &straight_street(), ZONE, SOUTH, None);
        assert!((to_utm(snapped[0]).1 - 6.0).abs() < 0.01);
        assert!((to_utm(snapped[1]).1 + 6.0).abs() < 0.01);
    }

    #[test]
    fn far_vertex_is_unchanged() {
        let far = from_utm(50.0, 80.0);
        let snapped = snap_cable(&[far], &straight_street(), ZONE, SOUTH, Some(0.0));
        assert_eq!(snapped, vec![far]);
    }

    #[test]
    fn no_streets_returns_input_unchanged() {
        let cable = [from_utm(50.0, 6.0), from_utm(70.0, -3.0)];
        let snapped = snap_cable(&cable, &[], ZONE, SOUTH, Some(0.0));
        assert_eq!(snapped, cable.to_vec());
    }

    #[test]
    fn count_and_order_are_preserved() {
        let cable = [
            from_utm(10.0, 6.0),
            from_utm(80.0, 90.0),
            from_utm(90.0, -6.0),
        ];
        let snapped = snap_cable(&cable, &straight_street(), ZONE, SOUTH, Some(0.0));
        assert_eq!(snapped.len(), 3);
        assert_eq!(snapped[1], cable[1]);
        assert!((to_utm(snapped[0]).0 - 10.0).abs() < 0.01);
        assert!((to_utm(snapped[2]).0 - 90.0).abs() < 0.01);
    }

    #[test]
    fn nearer_of_two_parallel_streets_is_used() {
        // The far street (20 m north) is listed first, so a first-match bug would fail here.
        let far_street = vec![from_utm(0.0, 20.0), from_utm(100.0, 20.0)];
        let near_street = vec![from_utm(0.0, 0.0), from_utm(100.0, 0.0)];
        let streets = vec![far_street, near_street];
        let cable = [from_utm(50.0, 6.0)];
        let snapped = snap_cable(&cable, &streets, ZONE, SOUTH, Some(0.0));
        let (easting, northing) = to_utm(snapped[0]);
        assert!((easting - 50.0).abs() < 0.01, "easting {easting}");
        assert!(
            northing.abs() < 0.01,
            "northing {northing} should sit on the near street"
        );
    }

    #[test]
    fn vertex_projected_past_segment_end_clamps_to_end() {
        // A 20 m street; the vertex projects to E=30, beyond the end at E=20.
        let short_street = vec![vec![from_utm(0.0, 0.0), from_utm(20.0, 0.0)]];
        let cable = [from_utm(30.0, 5.0)];
        let snapped = snap_cable(&cable, &short_street, ZONE, SOUTH, Some(0.0));
        let (easting, northing) = to_utm(snapped[0]);
        assert!(
            (easting - 20.0).abs() < 0.01,
            "easting {easting} should clamp to segment end"
        );
        assert!(northing.abs() < 0.01, "northing {northing}");
    }
}
