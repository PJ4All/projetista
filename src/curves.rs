// SPDX-License-Identifier: GPL-3.0-or-later
//! Curved CAD geometry as vertices, shared by the DXF and DWG readers.

pub type Pt = (f64, f64);

/// Segments per full turn.
const TURN: f64 = 36.0;

/// Arc from `a0` to `a1` (radians, counter-clockwise), or a whole circle
/// without its closing vertex.
pub fn arc(c: Pt, r: f64, a0: f64, a1: f64, closed: bool) -> Vec<Pt> {
    ellipse(c, (r, 0.0), 1.0, a0, a1, closed)
}

/// Elliptical arc: `major` is the major axis from the centre, `ratio` the
/// minor axis relative to it.
pub fn ellipse(c: Pt, major: Pt, ratio: f64, a0: f64, a1: f64, closed: bool) -> Vec<Pt> {
    let tau = std::f64::consts::TAU;
    let (a0, mut sweep) = if closed { (a0, tau) } else { (a0, a1 - a0) };
    if !sweep.is_finite() || !a0.is_finite() {
        return vec![];
    }
    if !closed {
        sweep = sweep.rem_euclid(tau);
        if sweep < 1e-9 {
            sweep = tau;
        }
    }
    let n = TURN as usize;
    let last = if closed { n - 1 } else { n };
    (0..=last)
        .map(|k| {
            let (s, co) = (a0 + sweep * k as f64 / n as f64).sin_cos();
            (
                c.0 + major.0 * co - major.1 * ratio * s,
                c.1 + major.1 * co + major.0 * ratio * s,
            )
        })
        .collect()
}

/// Polyline vertices, with the arc of each bulge (tangent of a quarter of its
/// angle) replaced by short segments.
pub fn bulged(v: &[(Pt, f64)], closed: bool) -> Vec<Pt> {
    let mut out = Vec::with_capacity(v.len());
    for (i, &(p, bulge)) in v.iter().enumerate() {
        out.push(p);
        if bulge.abs() < 1e-6 || !bulge.is_finite() || (i + 1 == v.len() && !closed) {
            continue;
        }
        let q = v[(i + 1) % v.len()].0;
        let angle = 4.0 * bulge.atan();
        // Centre: on the perpendicular bisector of the chord.
        let k = (1.0 - bulge * bulge) / (4.0 * bulge);
        let (dx, dy) = (q.0 - p.0, q.1 - p.1);
        let c = ((p.0 + q.0) / 2.0 - dy * k, (p.1 + q.1) / 2.0 + dx * k);
        let n = (angle.abs() / std::f64::consts::TAU * TURN).ceil().max(2.0) as usize;
        for s in 1..n {
            let (sin, cos) = (angle * s as f64 / n as f64).sin_cos();
            let (x, y) = (p.0 - c.0, p.1 - c.1);
            out.push((c.0 + x * cos - y * sin, c.1 + x * sin + y * cos));
        }
    }
    out
}

/// Points along a (rational) B-spline. Falls back to the control points when
/// the knots do not fit them.
pub fn spline(degree: usize, knots: &[f64], ctrl: &[Pt], weights: &[f64]) -> Vec<Pt> {
    let n = ctrl.len();
    let sorted = knots.windows(2).all(|w| w[0] <= w[1]);
    if !(1..=25).contains(&degree) || n <= degree || knots.len() != n + degree + 1 || !sorted {
        return ctrl.to_vec();
    }
    let w = |i: usize| weights.get(i).copied().filter(|w| *w > 0.0).unwrap_or(1.0);
    let mut out = vec![];
    for k in degree..n {
        let (a, b) = (knots[k], knots[k + 1]);
        if b <= a {
            continue;
        }
        let steps = if degree == 1 { 1 } else { 8 };
        for s in (if out.is_empty() { 0 } else { 1 })..=steps {
            let t = a + (b - a) * s as f64 / steps as f64;
            // De Boor's algorithm in homogeneous coordinates.
            let mut d: Vec<[f64; 3]> = (k - degree..=k)
                .map(|i| [ctrl[i].0 * w(i), ctrl[i].1 * w(i), w(i)])
                .collect();
            for r in 1..=degree {
                for j in (r..=degree).rev() {
                    let i = j + k - degree;
                    let span = knots[i + degree + 1 - r] - knots[i];
                    let f = if span > 0.0 {
                        (t - knots[i]) / span
                    } else {
                        0.0
                    };
                    let before = d[j - 1];
                    for (value, prior) in d[j].iter_mut().zip(before) {
                        *value = (1.0 - f) * prior + f * *value;
                    }
                }
            }
            let p = d[degree];
            out.push((p[0] / p[2], p[1] / p[2]));
        }
    }
    out
}

/// A smooth curve through points (Catmull-Rom), for splines stored only as
/// the points they pass through.
pub fn through(p: &[Pt]) -> Vec<Pt> {
    if p.len() < 3 {
        return p.to_vec();
    }
    let mut out = vec![p[0]];
    for i in 0..p.len() - 1 {
        let (a, b) = (p[i], p[i + 1]);
        let (before, after) = (p[i.saturating_sub(1)], p[(i + 2).min(p.len() - 1)]);
        for s in 1..=8 {
            let t = s as f64 / 8.0;
            let f = |o: f64, a: f64, b: f64, n: f64| {
                let (ma, mb) = ((b - o) / 2.0, (n - a) / 2.0);
                let (t2, t3) = (t * t, t * t * t);
                a * (2.0 * t3 - 3.0 * t2 + 1.0)
                    + ma * (t3 - 2.0 * t2 + t)
                    + b * (3.0 * t2 - 2.0 * t3)
                    + mb * (t3 - t2)
            };
            out.push((
                f(before.0, a.0, b.0, after.0),
                f(before.1, a.1, b.1, after.1),
            ));
        }
    }
    out
}

/// Object coordinates -> world coordinates (AutoCAD's arbitrary axis
/// algorithm). Most drawings have the default extrusion, where they are equal;
/// mirrored objects have (0, 0, -1).
pub fn ocs(ext: [f64; 3], (x, y): Pt, z: f64) -> Pt {
    let len = ext.iter().map(|v| v * v).sum::<f64>().sqrt();
    if len < 1e-9 || !len.is_finite() || (ext[0] == 0.0 && ext[1] == 0.0 && ext[2] > 0.0) {
        return (x, y);
    }
    let n = ext.map(|v| v / len);
    let cross = |a: [f64; 3], b: [f64; 3]| {
        let c = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        let l = c.iter().map(|v| v * v).sum::<f64>().sqrt();
        c.map(|v| v / l)
    };
    let near_z = n[0].abs() < 1.0 / 64.0 && n[1].abs() < 1.0 / 64.0;
    let up = if near_z {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let ax = cross(up, n);
    let ay = cross(n, ax);
    (
        ax[0] * x + ay[0] * y + n[0] * z,
        ax[1] * x + ay[1] * y + n[1] * z,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Pt, b: Pt) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn half_circle_from_a_bulge() {
        // Bulge 1 = half a turn counter-clockwise: from (0,0) to (2,0) it goes below.
        let p = bulged(&[((0.0, 0.0), 1.0), ((2.0, 0.0), 0.0)], false);
        assert!(near(p[p.len() / 2], (1.0, -1.0)), "{p:?}");
        assert!(near(p[p.len() - 1], (2.0, 0.0)));
        // The bulge of the last vertex counts only when the polyline is closed.
        let v = [((0.0, 0.0), 0.0), ((2.0, 0.0), 1.0)];
        assert_eq!(bulged(&v, false).len(), 2);
        assert!(bulged(&v, true).len() > 2);
    }

    #[test]
    fn spline_passes_through_its_ends() {
        let ctrl = [(0.0, 0.0), (1.0, 2.0), (3.0, 2.0), (4.0, 0.0)];
        let p = spline(3, &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0], &ctrl, &[]);
        assert!(near(p[0], ctrl[0]) && near(p[p.len() - 1], ctrl[3]));
        assert!(near(p[p.len() / 2], (2.0, 1.5)), "{p:?}");
        assert_eq!(spline(3, &[], &ctrl, &[]), ctrl);
    }

    #[test]
    fn mirrored_objects() {
        assert_eq!(ocs([0.0, 0.0, 1.0], (5.0, 7.0), 0.0), (5.0, 7.0));
        assert!(near(ocs([0.0, 0.0, -1.0], (5.0, 7.0), 0.0), (-5.0, 7.0)));
    }
}
