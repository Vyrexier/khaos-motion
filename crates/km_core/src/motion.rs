//! Curved motion paths (Vault: 82 - Shape, Adjustment & Motion Paths). Position keeps its x, y
//! and z keyframes for timing; `Spatial` adds AE's spatial tangents at a key so the layer travels
//! a bezier between two keys instead of a straight line, at an even speed along the curve with
//! the keys' easing on top.
use crate::anim::{Prop, seg_ease};
use serde::{Deserialize, Serialize};

pub type V3 = [f64; 3];

/// Tangents of the position key at `t`, relative to the key's point (0 = a corner).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spatial {
    pub t: f64,
    #[serde(default)]
    pub i: V3,
    #[serde(default)]
    pub o: V3,
}

const SAME: f64 = 1e-4;

fn raw(p: [&Prop; 3], t: f64) -> V3 {
    [p[0].value_at(t), p[1].value_at(t), p[2].value_at(t)]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn len(a: V3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// Every time position has a key (x, y and z merged).
pub fn key_times(p: [&Prop; 3]) -> Vec<f64> {
    let mut ts: Vec<f64> = p.iter().flat_map(|q| q.keys.iter().map(|k| k.t)).collect();
    ts.sort_by(f64::total_cmp);
    ts.dedup_by(|a, b| (*a - *b).abs() < SAME);
    ts
}

/// The tangents stored for the key at `t`, if any.
pub fn at(spatial: &[Spatial], t: f64) -> Option<&Spatial> {
    spatial.iter().find(|s| (s.t - t).abs() < SAME)
}

pub fn cubic(p0: V3, p1: V3, p2: V3, p3: V3, s: f64) -> V3 {
    let u = 1.0 - s;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * s, 3.0 * u * s * s, s * s * s);
    [0, 1, 2].map(|k| a * p0[k] + b * p1[k] + c * p2[k] + d * p3[k])
}

/// A point `f` (0..1) of the way along a cubic by length, not by curve parameter.
fn along(p0: V3, p1: V3, p2: V3, p3: V3, f: f64) -> V3 {
    const N: usize = 48;
    let pts: Vec<V3> = (0..=N).map(|k| cubic(p0, p1, p2, p3, k as f64 / N as f64)).collect();
    let mut acc = vec![0.0; N + 1];
    for k in 1..=N {
        acc[k] = acc[k - 1] + len(sub(pts[k], pts[k - 1]));
    }
    let total = acc[N];
    if total < 1e-9 {
        return p0;
    }
    let target = f.clamp(0.0, 1.0) * total;
    let k = acc.partition_point(|&d| d < target).clamp(1, N);
    let seg = (acc[k] - acc[k - 1]).max(1e-12);
    let s = ((k - 1) as f64 + (target - acc[k - 1]) / seg) / N as f64;
    cubic(p0, p1, p2, p3, s)
}

/// Position at `t`: the x, y, z values, or the curve between two keys when they have tangents.
pub fn position(p: [&Prop; 3], spatial: &[Spatial], t: f64) -> V3 {
    let straight = raw(p, t);
    if spatial.iter().all(|s| s.i == [0.0; 3] && s.o == [0.0; 3]) {
        return straight;
    }
    let ts = key_times(p);
    let Some(j) = ts.iter().position(|&k| k > t) else { return straight };
    if j == 0 {
        return straight;
    }
    let (ta, tb) = (ts[j - 1], ts[j]);
    let o = at(spatial, ta).map(|s| s.o).unwrap_or_default();
    let i = at(spatial, tb).map(|s| s.i).unwrap_or_default();
    if o == [0.0; 3] && i == [0.0; 3] {
        return straight;
    }
    let (pa, pb) = (raw(p, ta), raw(p, tb));
    // the keys' easing: from a dimension keyed at both ends (they share one timing), else even
    let x = (t - ta) / (tb - ta);
    let f = p
        .iter()
        .find_map(|q| {
            let a = q.keys.iter().find(|k| (k.t - ta).abs() < SAME)?;
            let b = q.keys.iter().find(|k| (k.t - tb).abs() < SAME)?;
            Some(seg_ease(a, b, x))
        })
        .unwrap_or(x);
    along(pa, add(pa, o), add(pb, i), pb, f)
}

/// Which way the layer is travelling at `t` (for auto-orient); zero when it stands still.
pub fn heading(p: [&Prop; 3], spatial: &[Spatial], t: f64) -> V3 {
    let h = 1.0 / 240.0;
    sub(position(p, spatial, t + h), position(p, spatial, t - h))
}

/// AE "auto-bezier" for every key: a smooth curve through all of them (Catmull-Rom tangents).
pub fn smooth(p: [&Prop; 3]) -> Vec<Spatial> {
    let ts = key_times(p);
    let pts: Vec<V3> = ts.iter().map(|&t| raw(p, t)).collect();
    let n = pts.len();
    (0..n)
        .map(|k| {
            let prev = pts[k.saturating_sub(1)];
            let next = pts[(k + 1).min(n - 1)];
            // a sixth of the neighbours' span each way; the ends lean toward their only neighbour
            let d = sub(next, prev).map(|v| v / 6.0);
            let (i, o) = match (k == 0, k + 1 == n) {
                (true, true) => ([0.0; 3], [0.0; 3]),
                (true, false) => ([0.0; 3], d),
                (false, true) => (d.map(|v| -v), [0.0; 3]),
                _ => (d.map(|v| -v), d),
            };
            Spatial { t: ts[k], i, o }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::Key;

    fn keyed(v: &[(f64, f64)]) -> Prop {
        let mut p = Prop::new(0.0);
        p.keys = v.iter().map(|&(t, x)| Key::new(t, x)).collect();
        p
    }

    #[test]
    fn straight_without_tangents_and_curved_with_them() {
        let (x, y, z) = (keyed(&[(0.0, 0.0), (1.0, 100.0)]), keyed(&[(0.0, 0.0), (1.0, 0.0)]), Prop::new(5.0));
        let p = [&x, &y, &z];
        assert_eq!(position(p, &[], 0.5), [50.0, 0.0, 5.0]);
        // pull both ends down: the middle bows down, the ends stay put
        let sp = [Spatial { t: 0.0, i: [0.0; 3], o: [0.0, 60.0, 0.0] }, Spatial { t: 1.0, i: [0.0, 60.0, 0.0], o: [0.0; 3] }];
        let mid = position(p, &sp, 0.5);
        assert!((mid[0] - 50.0).abs() < 1.0 && mid[1] > 40.0, "{mid:?}");
        assert_eq!(position(p, &sp, 0.0), [0.0, 0.0, 5.0]);
        let end = position(p, &sp, 1.0);
        assert!((end[0] - 100.0).abs() < 1e-9 && end[1].abs() < 1e-9);
        // even speed along the curve: the first and second halves cover the same length
        let q = |t| position(p, &sp, t);
        let l1: f64 = (0..50).map(|k| len(sub(q((k + 1) as f64 / 100.0), q(k as f64 / 100.0)))).sum();
        let l2: f64 = (50..100).map(|k| len(sub(q((k + 1) as f64 / 100.0), q(k as f64 / 100.0)))).sum();
        assert!((l1 - l2).abs() / l1 < 0.03, "{l1} vs {l2}");
    }

    #[test]
    fn smooth_goes_through_every_key_and_bends() {
        let (x, y, z) = (keyed(&[(0.0, 0.0), (1.0, 100.0), (2.0, 200.0)]), keyed(&[(0.0, 0.0), (1.0, 100.0), (2.0, 0.0)]), Prop::new(0.0));
        let p = [&x, &y, &z];
        let sp = smooth(p);
        assert_eq!(sp.len(), 3);
        let at1 = position(p, &sp, 1.0);
        assert!((at1[0] - 100.0).abs() < 1e-9 && (at1[1] - 100.0).abs() < 1e-9);
        // the middle key is a smooth peak (flat tangent), so just before it the path is above the straight line
        let before = position(p, &sp, 0.9);
        let straight = position(p, &[], 0.9);
        assert!(before[1] > straight[1], "{before:?} vs {straight:?}");
        assert!(heading(p, &sp, 1.0)[1].abs() < 1.0);
    }
}
