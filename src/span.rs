// SPDX-License-Identifier: GPL-3.0-or-later
//! Typical distance between neighbouring poles.

use crate::geo::{GRS80, geo_to_utm_el};
use rstar::{PointDistance, RTree};

/// Median distance (m) from each pole to its nearest neighbour.
///
/// Takes (lon, lat) pairs and projects them to UTM of the given zone. The
/// median is used rather than the mean so that a single isolated pole does
/// not pull the result. Exact duplicates count as zero distance. Returns
/// `None` when there are fewer than two poles.
pub fn average_span_m(poles: &[(f64, f64)], zone: u8, south: bool) -> Option<f64> {
    if poles.len() < 2 {
        return None;
    }
    let projected: Vec<[f64; 2]> = poles
        .iter()
        .map(|&(lon, lat)| {
            let (easting, northing) = geo_to_utm_el(lat, lon, zone, south, GRS80);
            [easting, northing]
        })
        .collect();
    let tree = RTree::bulk_load(projected.clone());

    let mut neighbour_distances: Vec<f64> = Vec::with_capacity(projected.len());
    for pole_point in &projected {
        // The first nearest neighbour is the pole itself; take the second.
        if let Some(neighbour_point) = tree.nearest_neighbor_iter(*pole_point).nth(1) {
            neighbour_distances.push(neighbour_point.distance_2(pole_point).sqrt());
        }
    }
    neighbour_distances
        .sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));

    let count = neighbour_distances.len();
    if count == 0 {
        return None;
    }
    let middle = count / 2;
    if count % 2 == 1 {
        Some(neighbour_distances[middle])
    } else {
        Some((neighbour_distances[middle - 1] + neighbour_distances[middle]) / 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::utm_to_geo_el;

    /// A pole at a UTM position in zone 23 south, returned as (lon, lat).
    fn pole_at(easting: f64, northing: f64) -> (f64, f64) {
        let (lat, lon) = utm_to_geo_el(easting, northing, 23, true, GRS80);
        (lon, lat)
    }

    #[test]
    fn row_of_poles_spaced_40_m() {
        let poles: Vec<(f64, f64)> = (0..6)
            .map(|index| pole_at(333_000.0 + 40.0 * index as f64, 7_394_000.0))
            .collect();
        let span = average_span_m(&poles, 23, true).unwrap();
        assert!((span - 40.0).abs() < 0.01, "span={span}");
    }

    #[test]
    fn two_poles_25_m_apart() {
        let poles = [
            pole_at(333_000.0, 7_394_000.0),
            pole_at(333_025.0, 7_394_000.0),
        ];
        let span = average_span_m(&poles, 23, true).unwrap();
        assert!((span - 25.0).abs() < 0.01, "span={span}");
    }

    #[test]
    fn fewer_than_two_poles_gives_none() {
        assert_eq!(average_span_m(&[], 23, true), None);
        assert_eq!(
            average_span_m(&[pole_at(333_000.0, 7_394_000.0)], 23, true),
            None
        );
    }

    #[test]
    fn outlier_does_not_shift_median() {
        let mut poles: Vec<(f64, f64)> = (0..5)
            .map(|index| pole_at(333_000.0 + 30.0 * index as f64, 7_394_000.0))
            .collect();
        poles.push(pole_at(338_000.0, 7_394_000.0));
        let span = average_span_m(&poles, 23, true).unwrap();
        assert!((span - 30.0).abs() < 0.01, "span={span}");
    }

    #[test]
    fn duplicate_poles_count_as_zero() {
        let poles = [
            pole_at(333_000.0, 7_394_000.0),
            pole_at(333_000.0, 7_394_000.0),
        ];
        let span = average_span_m(&poles, 23, true).unwrap();
        assert!(span.abs() < 0.01, "span={span}");
    }
}
