//! Bezier paths for masks, pen shapes, text on a path and motion along a path (Vault: 72 - Masks,
//! Pen & Shortcuts), plus the CPU rasterizer that turns masks into coverage.
//! Points are in the layer's own pixels with (0, 0) at the layer's center, so a path follows the
//! layer through `World::to_world` without knowing the layer's content size.
use crate::anim::Prop;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// One point of a path; `i` / `o` are the in and out handles, relative to `p` (0 = corner).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vertex {
    pub p: [f64; 2],
    #[serde(default)]
    pub i: [f64; 2],
    #[serde(default)]
    pub o: [f64; 2],
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Path {
    pub points: Vec<Vertex>,
    pub closed: bool,
}

fn add(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn cubic(p0: [f64; 2], p1: [f64; 2], p2: [f64; 2], p3: [f64; 2], t: f64) -> [f64; 2] {
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    [a * p0[0] + b * p1[0] + c * p2[0] + d * p3[0], a * p0[1] + b * p1[1] + c * p2[1] + d * p3[1]]
}

impl Path {
    /// The path as a polyline (closing back to the start when closed).
    pub fn flatten(&self) -> Vec<[f64; 2]> {
        let n = self.points.len();
        let mut out = Vec::new();
        if n == 0 {
            return out;
        }
        out.push(self.points[0].p);
        let segs = if self.closed { n } else { n - 1 };
        for s in 0..segs {
            let (a, b) = (self.points[s], self.points[(s + 1) % n]);
            let straight = a.o == [0.0; 2] && b.i == [0.0; 2];
            let steps = if straight { 1 } else { 24 };
            for k in 1..=steps {
                out.push(cubic(a.p, add(a.p, a.o), add(b.p, b.i), b.p, k as f64 / steps as f64));
            }
        }
        out
    }
}

/// Length of a polyline.
pub fn length(pts: &[[f64; 2]]) -> f64 {
    pts.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt()).sum()
}

/// Point `dist` along a polyline, and the direction there (radians). Clamped to the ends.
pub fn point_at(pts: &[[f64; 2]], dist: f64) -> Option<([f64; 2], f64)> {
    let mut left = dist.max(0.0);
    let mut last = None;
    for w in pts.windows(2) {
        let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
        let l = (dx * dx + dy * dy).sqrt();
        if l <= 1e-12 {
            continue;
        }
        let angle = dy.atan2(dx);
        if left <= l {
            let k = left / l;
            return Some(([w[0][0] + dx * k, w[0][1] + dy * k], angle));
        }
        left -= l;
        last = Some((w[1], angle));
    }
    last.or_else(|| pts.first().map(|p| (*p, 0.0)))
}

/// Grow (`d` > 0) or shrink a closed polygon by moving each corner along its bisector (AE Mask Expansion).
pub fn offset(poly: &[[f64; 2]], d: f64) -> Vec<[f64; 2]> {
    let n = poly.len();
    if n < 3 || d == 0.0 {
        return poly.to_vec();
    }
    let area: f64 = (0..n).map(|k| poly[k][0] * poly[(k + 1) % n][1] - poly[(k + 1) % n][0] * poly[k][1]).sum::<f64>() / 2.0;
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let normal = |a: [f64; 2], b: [f64; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = (dx * dx + dy * dy).sqrt().max(1e-12);
        // outward for the polygon's winding (y down)
        [dy / l * sign, -dx / l * sign]
    };
    (0..n)
        .map(|k| {
            let (prev, cur, next) = (poly[(k + n - 1) % n], poly[k], poly[(k + 1) % n]);
            let (n1, n2) = (normal(prev, cur), normal(cur, next));
            let m = [n1[0] + n2[0], n1[1] + n2[1]];
            let ml = (m[0] * m[0] + m[1] * m[1]).sqrt();
            if ml < 1e-9 {
                return [cur[0] + n1[0] * d, cur[1] + n1[1] * d];
            }
            let m = [m[0] / ml, m[1] / ml];
            let k = d / (m[0] * n1[0] + m[1] * n1[1]).max(0.25); // miter, capped on sharp corners
            [cur[0] + m[0] * k, cur[1] + m[1] * k]
        })
        .collect()
}

/// Fill a polygon (even-odd) into a `w`×`h` coverage buffer, 0..1, anti-aliased with 4 sub-rows.
pub fn rasterize(poly: &[[f64; 2]], w: usize, h: usize) -> Vec<f32> {
    let mut cov = vec![0.0f32; w * h];
    let n = poly.len();
    if n < 3 || w == 0 || h == 0 {
        return cov;
    }
    let (ymin, ymax) = poly.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p[1]), b.max(p[1])));
    let (y0, y1) = (ymin.floor().max(0.0) as usize, (ymax.ceil() as usize).min(h));
    let mut xs: Vec<f64> = Vec::new();
    for y in y0..y1 {
        let row = &mut cov[y * w..(y + 1) * w];
        for sub in 0..4 {
            let sy = y as f64 + (sub as f64 + 0.5) / 4.0;
            xs.clear();
            for k in 0..n {
                let (a, b) = (poly[k], poly[(k + 1) % n]);
                if (a[1] <= sy) != (b[1] <= sy) {
                    xs.push(a[0] + (sy - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
                }
            }
            xs.sort_by(f64::total_cmp);
            for span in xs.chunks_exact(2) {
                let (l, r) = (span[0].max(0.0), span[1].min(w as f64));
                if r <= l {
                    continue;
                }
                let (li, ri) = (l.floor() as usize, (r.ceil() as usize).min(w));
                for (x, c) in row.iter_mut().enumerate().take(ri).skip(li) {
                    let covered = (r.min(x as f64 + 1.0) - l.max(x as f64)).clamp(0.0, 1.0);
                    *c += covered as f32 * 0.25;
                }
            }
        }
    }
    cov
}

/// Soften coverage like a gaussian of about `radius` pixels (three box blurs each way).
pub fn feather(buf: &mut [f32], w: usize, h: usize, radius: f64) {
    let r = (radius / 2.0).round() as usize;
    if r == 0 || w == 0 || h == 0 {
        return;
    }
    let mut tmp = vec![0.0f32; w.max(h)];
    for _ in 0..3 {
        for y in 0..h {
            box_line(&mut buf[y * w..(y + 1) * w], &mut tmp[..w], r);
        }
        let mut col = vec![0.0f32; h];
        for x in 0..w {
            for y in 0..h {
                col[y] = buf[y * w + x];
            }
            box_line(&mut col, &mut tmp[..h], r);
            for y in 0..h {
                buf[y * w + x] = col[y];
            }
        }
    }
}

fn box_line(line: &mut [f32], tmp: &mut [f32], r: usize) {
    let n = line.len();
    let get = |i: isize| line[i.clamp(0, n as isize - 1) as usize];
    let mut sum: f32 = (-(r as isize)..=r as isize).map(get).sum();
    let k = 1.0 / (2 * r + 1) as f32;
    for i in 0..n {
        tmp[i] = sum * k;
        sum += get(i as isize + r as isize + 1) - get(i as isize - r as isize);
    }
    line.copy_from_slice(tmp);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaskMode {
    Add,
    Subtract,
    Intersect,
    /// drawn, but doesn't cut (an open path for text or motion)
    None,
}

impl MaskMode {
    pub const ALL: [MaskMode; 4] = [MaskMode::Add, MaskMode::Subtract, MaskMode::Intersect, MaskMode::None];

    pub fn label(self) -> &'static str {
        match self {
            MaskMode::Add => "Add",
            MaskMode::Subtract => "Subtract",
            MaskMode::Intersect => "Intersect",
            MaskMode::None => "None",
        }
    }
}

/// AE mask: a path on a layer with feather, opacity and expansion (all keyframable).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    pub id: Uuid,
    pub name: String,
    pub path: Path,
    pub mode: MaskMode,
    #[serde(default)]
    pub inverted: bool,
    /// pixels
    pub feather: Prop,
    /// percent
    pub opacity: Prop,
    /// pixels, + grows
    pub expansion: Prop,
    /// the path's keyframes (AE Mask Path stopwatch); empty = `path` all the time
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path_keys: Vec<PathKey>,
}

/// The whole shape at a time; between two keys every point moves to its match (a morph).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PathKey {
    pub t: f64,
    pub path: Path,
    /// how the segment that leaves this key eases
    #[serde(default = "linear")]
    pub ease: crate::anim::Ease,
}

fn linear() -> crate::anim::Ease {
    crate::anim::Ease::Linear
}

impl Path {
    /// `n` corner points spread evenly along the path (for morphing paths with different point counts).
    pub fn resample(&self, n: usize) -> Path {
        let poly = self.flatten();
        let len = length(&poly);
        let count = if self.closed { n } else { n.max(2) };
        let step = if self.closed { len / n as f64 } else { len / (count - 1) as f64 };
        let points = (0..count)
            .map(|k| Vertex { p: point_at(&poly, (k as f64 * step).min(len)).map(|(p, _)| p).unwrap_or_default(), ..Default::default() })
            .collect();
        Path { points, closed: self.closed }
    }

    /// The shape `k` (0..1) of the way from `self` to `to`.
    pub fn lerp(&self, to: &Path, k: f64) -> Path {
        let (a, b) = if self.points.len() == to.points.len() && self.closed == to.closed {
            (self.clone(), to.clone())
        } else {
            let n = self.points.len().max(to.points.len()).max(24);
            (self.resample(n), to.resample(n))
        };
        let mix = |x: [f64; 2], y: [f64; 2]| [x[0] + (y[0] - x[0]) * k, x[1] + (y[1] - x[1]) * k];
        let points = a.points.iter().zip(&b.points).map(|(u, v)| Vertex { p: mix(u.p, v.p), i: mix(u.i, v.i), o: mix(u.o, v.o) }).collect();
        Path { points, closed: if k < 0.5 { a.closed } else { b.closed } }
    }
}

impl Mask {
    /// The path at time `t` (morphing between its keyframes).
    pub fn path_at(&self, t: f64) -> Path {
        let k = &self.path_keys;
        let (Some(first), Some(last)) = (k.first(), k.last()) else { return self.path.clone() };
        if t <= first.t {
            return first.path.clone();
        }
        if t >= last.t {
            return last.path.clone();
        }
        let j = k.iter().position(|key| key.t >= t).unwrap_or(k.len() - 1);
        let (a, b) = (&k[j - 1], &k[j]);
        let (mut ka, mut kb) = (crate::anim::Key::new(a.t, 0.0), crate::anim::Key::new(b.t, 1.0));
        a.ease.apply(&mut ka);
        b.ease.apply(&mut kb);
        a.path.lerp(&b.path, crate::anim::seg_ease(&ka, &kb, (t - a.t) / (b.t - a.t)))
    }

    /// The path to edit at `t`: once it has keys, the key at `t` (made from the shape there if
    /// there is none yet), like editing an animated value in AE.
    pub fn path_mut_at(&mut self, t: f64) -> &mut Path {
        if self.path_keys.is_empty() {
            return &mut self.path;
        }
        let i = match self.path_keys.iter().position(|k| (k.t - t).abs() < 1e-4) {
            Some(i) => i,
            None => {
                let path = self.path_at(t);
                self.path_keys.push(PathKey { t, path, ease: crate::anim::Ease::Linear });
                self.path_keys.sort_by(|a, b| a.t.total_cmp(&b.t));
                self.path_keys.iter().position(|k| (k.t - t).abs() < 1e-4).expect("just added")
            }
        };
        &mut self.path_keys[i].path
    }

    /// Stopwatch: start animating (a key at `t`), or add / remove the key at `t`.
    pub fn toggle_path_key(&mut self, t: f64) {
        if let Some(i) = self.path_keys.iter().position(|k| (k.t - t).abs() < 1e-4) {
            let p = self.path_keys.remove(i).path;
            if self.path_keys.is_empty() {
                self.path = p; // the last key's shape stays
            }
        } else {
            let path = self.path_at(t);
            self.path_keys.push(PathKey { t, path, ease: crate::anim::Ease::Linear });
            self.path_keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        }
    }

    /// A key at `t` with another shape (e.g. the lower eyelid, so the upper one closes onto it).
    pub fn key_shape(&mut self, t: f64, shape: Path) {
        if self.path_keys.is_empty() {
            let now = self.path.clone();
            self.path_keys.push(PathKey { t: if t > 0.0 { 0.0 } else { t - 0.5 }, path: now, ease: crate::anim::Ease::Easy });
        }
        *self.path_mut_at(t) = shape;
        if let Some(k) = self.path_keys.iter_mut().find(|k| (k.t - t).abs() < 1e-4) {
            k.ease = crate::anim::Ease::Easy;
        }
    }
}

impl Mask {
    pub fn new(name: String, path: Path) -> Self {
        let mode = if path.closed { MaskMode::Add } else { MaskMode::None };
        Mask { id: Uuid::new_v4(), name, path, mode, inverted: false, feather: Prop::new(0.0), opacity: Prop::new(100.0), expansion: Prop::new(0.0), path_keys: Vec::new() }
    }

    /// Does this mask cut the layer? (closed and not mode None)
    pub fn cuts(&self) -> bool {
        let p = self.path_keys.first().map(|k| &k.path).unwrap_or(&self.path);
        p.closed && self.mode != MaskMode::None && p.points.len() >= 3
    }
}

/// Combined coverage of a layer's masks in a `w`×`h` buffer. `to_px` maps a layer point to a
/// buffer pixel; `scale` turns layer pixels into buffer pixels (for feather and expansion).
/// None when no mask cuts (the layer shows whole).
pub fn mask_coverage(masks: &[Mask], t: f64, w: usize, h: usize, scale: f64, to_px: impl Fn([f64; 2]) -> [f64; 2]) -> Option<Vec<f32>> {
    let active: Vec<&Mask> = masks.iter().filter(|m| m.cuts()).collect();
    let first = active.first()?;
    // a first mask that removes starts from the whole layer, like AE
    let start: f32 = if first.mode == MaskMode::Add { 0.0 } else { 1.0 };
    let mut c = vec![start; w * h];
    for m in active {
        let poly: Vec<[f64; 2]> = m.path_at(t).flatten().into_iter().map(&to_px).collect();
        let poly = offset(&poly, m.expansion.value_at(t) * scale);
        let mut cov = rasterize(&poly, w, h);
        feather(&mut cov, w, h, m.feather.value_at(t).max(0.0) * scale);
        let op = (m.opacity.value_at(t) / 100.0).clamp(0.0, 1.0) as f32;
        for (dst, &v) in c.iter_mut().zip(&cov) {
            let v = v.clamp(0.0, 1.0);
            let v = if m.inverted { 1.0 - v } else { v } * op;
            *dst = match m.mode {
                MaskMode::Add => dst.max(v),
                MaskMode::Subtract => *dst * (1.0 - v),
                MaskMode::Intersect => dst.min(v),
                MaskMode::None => *dst,
            };
        }
    }
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(s: f64) -> Path {
        Path { points: [[0.0, 0.0], [s, 0.0], [s, s], [0.0, s]].map(|p| Vertex { p, ..Default::default() }).to_vec(), closed: true }
    }

    #[test]
    fn flatten_length_and_points() {
        let sq = square(10.0);
        let poly = sq.flatten();
        assert_eq!(poly.len(), 5); // back to the start
        assert!((length(&poly) - 40.0).abs() < 1e-9);
        let (p, a) = point_at(&poly, 15.0).unwrap();
        assert_eq!(p, [10.0, 5.0]);
        assert!((a - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        let curve = Path { points: vec![Vertex { p: [0.0, 0.0], o: [0.0, 10.0], ..Default::default() }, Vertex { p: [10.0, 0.0], i: [0.0, 10.0], ..Default::default() }], closed: false };
        assert!(length(&curve.flatten()) > 10.0); // bulges, so longer than the chord
    }

    #[test]
    fn rasterize_expand_and_masks() {
        let poly = square(4.0).flatten();
        let cov = rasterize(&poly, 8, 8);
        assert_eq!(cov[0], 1.0);
        assert_eq!(cov[5], 0.0);
        let grown = offset(&poly[..4], 1.0);
        assert!(grown.iter().any(|p| p[0] < -0.9) && grown.iter().any(|p| p[0] > 4.9));
        let mut add = Mask::new("a".into(), square(4.0));
        let mut cut = Mask::new("b".into(), square(2.0));
        cut.mode = MaskMode::Subtract;
        let c = mask_coverage(&[add.clone(), cut.clone()], 0.0, 8, 8, 1.0, |p| p).unwrap();
        assert_eq!((c[0], c[3], c[8 * 3 + 3]), (0.0, 1.0, 1.0)); // the small square is cut out of the big one
        add.inverted = true;
        let c = mask_coverage(&[add], 0.0, 8, 8, 1.0, |p| p).unwrap();
        assert_eq!((c[0], c[7]), (0.0, 1.0));
        // a keyed path morphs: halfway between a 4 px and an 8 px square covers the 6 px one
        let mut grow = Mask::new("g".into(), square(4.0));
        grow.toggle_path_key(0.0);
        *grow.path_mut_at(2.0) = square(8.0);
        let mid = grow.path_at(1.0);
        assert_eq!(mid.points[2].p, [6.0, 6.0]);
        // different point counts morph too (resampled)
        let tri = Path { points: [[0.0, 0.0], [8.0, 0.0], [0.0, 8.0]].map(|p| Vertex { p, ..Default::default() }).to_vec(), closed: true };
        assert_eq!(square(4.0).lerp(&tri, 0.5).points.len(), 24);
        grow.toggle_path_key(0.0);
        grow.toggle_path_key(2.0);
        assert!(grow.path_keys.is_empty() && grow.path == square(8.0));
        let open = Mask::new("o".into(), Path { closed: false, ..square(4.0) });
        assert!(mask_coverage(&[open], 0.0, 8, 8, 1.0, |p| p).is_none());
    }
}
