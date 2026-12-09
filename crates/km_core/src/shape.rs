//! Shape layers (AE Shape Layer, Vault: 82 - Shape, Adjustment & Motion Paths): rectangles,
//! ellipses, stars, polygons and pen paths with a fill and a stroke, then the layer-wide
//! modifiers in AE's order: Wiggle Paths → Offset Paths → Trim Paths → Repeater. Turned into
//! flat polygons here; the renderer rasterizes them (`raster`).
use crate::anim::Prop;
use crate::path::Path;
use serde::{Deserialize, Serialize};

pub type P2 = [f64; 2];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Geom {
    Rect { size: [Prop; 2], round: Prop },
    Ellipse { size: [Prop; 2] },
    Star { points: Prop, outer: Prop, inner: Prop },
    Polygon { points: Prop, radius: Prop },
    Path { path: Path },
}

impl Geom {
    pub fn label(&self) -> &'static str {
        match self {
            Geom::Rect { .. } => "Rectangle",
            Geom::Ellipse { .. } => "Ellipse",
            Geom::Star { .. } => "Star",
            Geom::Polygon { .. } => "Polygon",
            Geom::Path { .. } => "Path",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cap {
    #[default]
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Join {
    #[default]
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fill {
    pub color: [u8; 3],
    pub opacity: Prop,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub color: [u8; 3],
    pub width: Prop,
    pub opacity: Prop,
    #[serde(default)]
    pub cap: Cap,
    #[serde(default)]
    pub join: Join,
}

/// One shape: its geometry, where it sits in the layer (px from the layer's center, degrees),
/// and how it is painted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub name: String,
    pub geom: Geom,
    pub offset: [Prop; 2],
    pub rotation: Prop,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<Fill>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke: Option<Stroke>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trim {
    /// percent of the length
    pub start: Prop,
    pub end: Prop,
    /// degrees: 360 = once around
    pub offset: Prop,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Wiggle {
    /// px
    pub size: Prop,
    /// points per 100 px of outline
    pub detail: Prop,
    /// wiggles per second
    pub speed: Prop,
    pub seed: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Repeater {
    pub copies: Prop,
    /// each copy moves this far (px) and turns (degrees) from the one before, scaled by `scale` %
    pub x: Prop,
    pub y: Prop,
    pub rotation: Prop,
    pub scale: Prop,
    /// opacity of the first and last copy (percent)
    pub start_opacity: Prop,
    pub end_opacity: Prop,
}

/// The shape layer's content.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vector {
    pub items: Vec<Item>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wiggle: Option<Wiggle>,
    /// AE Offset Paths: px, + grows
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<Prop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<Trim>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeater: Option<Repeater>,
}

fn p(v: f64) -> Prop {
    Prop::new(v)
}

impl Item {
    pub fn new(geom: Geom, color: [u8; 3]) -> Item {
        Item {
            name: geom.label().to_owned(),
            geom,
            offset: [p(0.0), p(0.0)],
            rotation: p(0.0),
            fill: Some(Fill { color, opacity: p(100.0) }),
            stroke: None,
        }
    }
    pub fn rect(w: f64, h: f64) -> Geom {
        Geom::Rect { size: [p(w), p(h)], round: p(0.0) }
    }
    pub fn ellipse(w: f64, h: f64) -> Geom {
        Geom::Ellipse { size: [p(w), p(h)] }
    }
    pub fn star(r: f64) -> Geom {
        Geom::Star { points: p(5.0), outer: p(r), inner: p(r * 0.45) }
    }
    pub fn polygon(r: f64) -> Geom {
        Geom::Polygon { points: p(6.0), radius: p(r) }
    }
}

impl Trim {
    pub fn new() -> Trim {
        Trim { start: p(0.0), end: p(100.0), offset: p(0.0) }
    }
}

impl Wiggle {
    pub fn new() -> Wiggle {
        Wiggle { size: p(10.0), detail: p(10.0), speed: p(2.0), seed: 1 }
    }
}

impl Repeater {
    pub fn new() -> Repeater {
        Repeater { copies: p(3.0), x: p(120.0), y: p(0.0), rotation: p(0.0), scale: p(100.0), start_opacity: p(100.0), end_opacity: p(100.0) }
    }
}

impl Default for Trim {
    fn default() -> Self {
        Self::new()
    }
}

impl Vector {
    /// Every keyframable number: (row name, unit, prop), in a fixed order shared with `props_mut`.
    pub fn props(&self) -> Vec<(String, &'static str, &Prop)> {
        let mut v: Vec<(String, &'static str, &Prop)> = Vec::new();
        for it in &self.items {
            let n = &it.name;
            match &it.geom {
                Geom::Rect { size, round } => {
                    v.push((format!("{n} › Width"), " px", &size[0]));
                    v.push((format!("{n} › Height"), " px", &size[1]));
                    v.push((format!("{n} › Roundness"), " px", round));
                }
                Geom::Ellipse { size } => {
                    v.push((format!("{n} › Width"), " px", &size[0]));
                    v.push((format!("{n} › Height"), " px", &size[1]));
                }
                Geom::Star { points, outer, inner } => {
                    v.push((format!("{n} › Points"), "", points));
                    v.push((format!("{n} › Outer radius"), " px", outer));
                    v.push((format!("{n} › Inner radius"), " px", inner));
                }
                Geom::Polygon { points, radius } => {
                    v.push((format!("{n} › Points"), "", points));
                    v.push((format!("{n} › Radius"), " px", radius));
                }
                Geom::Path { .. } => {}
            }
            v.push((format!("{n} › Position X"), " px", &it.offset[0]));
            v.push((format!("{n} › Position Y"), " px", &it.offset[1]));
            v.push((format!("{n} › Rotation"), "°", &it.rotation));
            if let Some(f) = &it.fill {
                v.push((format!("{n} › Fill opacity"), "%", &f.opacity));
            }
            if let Some(s) = &it.stroke {
                v.push((format!("{n} › Stroke width"), " px", &s.width));
                v.push((format!("{n} › Stroke opacity"), "%", &s.opacity));
            }
        }
        if let Some(w) = &self.wiggle {
            v.push(("Wiggle › Size".into(), " px", &w.size));
            v.push(("Wiggle › Detail".into(), "", &w.detail));
            v.push(("Wiggle › Speed".into(), " /s", &w.speed));
        }
        if let Some(o) = &self.offset {
            v.push(("Offset Paths › Amount".into(), " px", o));
        }
        if let Some(tr) = &self.trim {
            v.push(("Trim Paths › Start".into(), "%", &tr.start));
            v.push(("Trim Paths › End".into(), "%", &tr.end));
            v.push(("Trim Paths › Offset".into(), "°", &tr.offset));
        }
        if let Some(r) = &self.repeater {
            v.push(("Repeater › Copies".into(), "", &r.copies));
            v.push(("Repeater › Position X".into(), " px", &r.x));
            v.push(("Repeater › Position Y".into(), " px", &r.y));
            v.push(("Repeater › Rotation".into(), "°", &r.rotation));
            v.push(("Repeater › Scale".into(), "%", &r.scale));
            v.push(("Repeater › Start opacity".into(), "%", &r.start_opacity));
            v.push(("Repeater › End opacity".into(), "%", &r.end_opacity));
        }
        v
    }

    /// The same props as `props`, in the same order, to edit.
    pub fn props_mut(&mut self) -> Vec<&mut Prop> {
        let mut v: Vec<&mut Prop> = Vec::new();
        for it in &mut self.items {
            match &mut it.geom {
                Geom::Rect { size, round } => {
                    let [a, b] = size;
                    v.extend([a, b, round]);
                }
                Geom::Ellipse { size } => {
                    let [a, b] = size;
                    v.extend([a, b]);
                }
                Geom::Star { points, outer, inner } => v.extend([points, outer, inner]),
                Geom::Polygon { points, radius } => v.extend([points, radius]),
                Geom::Path { .. } => {}
            }
            let [ox, oy] = &mut it.offset;
            v.extend([ox, oy, &mut it.rotation]);
            if let Some(f) = &mut it.fill {
                v.push(&mut f.opacity);
            }
            if let Some(s) = &mut it.stroke {
                v.extend([&mut s.width, &mut s.opacity]);
            }
        }
        if let Some(w) = &mut self.wiggle {
            v.extend([&mut w.size, &mut w.detail, &mut w.speed]);
        }
        if let Some(o) = &mut self.offset {
            v.push(o);
        }
        if let Some(tr) = &mut self.trim {
            v.extend([&mut tr.start, &mut tr.end, &mut tr.offset]);
        }
        if let Some(r) = &mut self.repeater {
            v.extend([&mut r.copies, &mut r.x, &mut r.y, &mut r.rotation, &mut r.scale, &mut r.start_opacity, &mut r.end_opacity]);
        }
        v
    }

    /// Whether the picture changes over time by itself (keys, or wiggle that moves).
    pub fn animated(&self) -> bool {
        self.props().iter().any(|(_, _, p)| p.animated()) || self.wiggle.as_ref().is_some_and(|w| w.speed.value_at(0.0).abs() > 1e-9)
    }
}

/// One thing to paint: polygons (layer px) filled or stroked, with a straight-alpha color.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Fill { polys: Vec<Vec<P2>>, rgba: [f32; 4] },
    Stroke { lines: Vec<(Vec<P2>, bool)>, width: f64, rgba: [f32; 4], cap: Cap, join: Join },
}

fn ellipse(rx: f64, ry: f64, n: usize) -> Vec<P2> {
    (0..n).map(|k| {
        // start at the top, clockwise on screen (y down), like AE
        let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * k as f64 / n as f64;
        [rx * a.cos(), ry * a.sin()]
    }).collect()
}

fn rounded_rect(w: f64, h: f64, r: f64) -> Vec<P2> {
    let (hw, hh) = (w / 2.0, h / 2.0);
    let r = r.clamp(0.0, hw.min(hh));
    if r < 0.5 {
        return vec![[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]];
    }
    let mut out = Vec::new();
    // corners clockwise from top-right; each a quarter circle
    for (cx, cy, a0) in [(hw - r, -hh + r, -90.0f64), (hw - r, hh - r, 0.0), (-hw + r, hh - r, 90.0), (-hw + r, -hh + r, 180.0)] {
        for k in 0..=8 {
            let a = (a0 + 90.0 * k as f64 / 8.0).to_radians();
            out.push([cx + r * a.cos(), cy + r * a.sin()]);
        }
    }
    out
}

fn star(n: usize, outer: f64, inner: f64) -> Vec<P2> {
    (0..n * 2)
        .map(|k| {
            let r = if k % 2 == 0 { outer } else { inner };
            let a = -std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * k as f64 / n as f64;
            [r * a.cos(), r * a.sin()]
        })
        .collect()
}

/// An item's outline at `t` (layer px), and whether it is closed.
pub fn outline(it: &Item, t: f64) -> (Vec<P2>, bool) {
    let (pts, closed) = match &it.geom {
        Geom::Rect { size, round } => (rounded_rect(size[0].value_at(t), size[1].value_at(t), round.value_at(t)), true),
        Geom::Ellipse { size } => (ellipse(size[0].value_at(t) / 2.0, size[1].value_at(t) / 2.0, 72), true),
        Geom::Star { points, outer, inner } => (star(points.value_at(t).round().clamp(3.0, 100.0) as usize, outer.value_at(t), inner.value_at(t)), true),
        Geom::Polygon { points, radius } => {
            let n = points.value_at(t).round().clamp(3.0, 100.0) as usize;
            (ellipse(radius.value_at(t), radius.value_at(t), n), true)
        }
        Geom::Path { path } => {
            let mut f = path.flatten();
            if path.closed {
                f.pop(); // flatten repeats the first point to close
            }
            (f, path.closed)
        }
    };
    let (s, c) = it.rotation.value_at(t).to_radians().sin_cos();
    let (ox, oy) = (it.offset[0].value_at(t), it.offset[1].value_at(t));
    (pts.into_iter().map(|[x, y]| [ox + x * c - y * s, oy + x * s + y * c]).collect(), closed)
}

fn seglen(a: P2, b: P2) -> f64 {
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
}

/// The polyline as drawn, ends included (a closed one comes back to its start).
fn walk(pts: &[P2], closed: bool) -> Vec<P2> {
    let mut v = pts.to_vec();
    if closed && let Some(&f) = pts.first() {
        v.push(f);
    }
    v
}

/// Points every `step` px along the outline (Wiggle Paths needs even spacing).
fn resample(pts: &[P2], closed: bool, step: f64) -> Vec<P2> {
    let w = walk(pts, closed);
    let total: f64 = w.windows(2).map(|s| seglen(s[0], s[1])).sum();
    if total < 1e-9 || step <= 0.0 {
        return pts.to_vec();
    }
    let n = ((total / step).round() as usize).max(3);
    let count = if closed { n } else { n + 1 };
    (0..count).filter_map(|k| crate::path::point_at(&w, total * k as f64 / n as f64).map(|(p, _)| p)).collect()
}

fn hash(a: u32, b: i64) -> f64 {
    let mut x = (a as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (b as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    (x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// Smooth noise in -1..1 along `x` for point `i`.
fn noise(seed: u32, i: usize, x: f64) -> f64 {
    let (k, f) = (x.floor(), x - x.floor());
    let s = f * f * (3.0 - 2.0 * f);
    let key = |j: i64| hash(seed.wrapping_add(i as u32 * 7919), j);
    key(k as i64) * (1.0 - s) + key(k as i64 + 1) * s
}

fn wiggle(pts: &[P2], closed: bool, w: &Wiggle, t: f64) -> Vec<P2> {
    let size = w.size.value_at(t);
    let detail = w.detail.value_at(t).max(0.1);
    let pts = resample(pts, closed, 100.0 / detail);
    let n = pts.len();
    let phase = w.speed.value_at(t) * t;
    (0..n)
        .map(|k| {
            let (prev, next) = (pts[(k + n - 1) % n], pts[(k + 1) % n]);
            let (dx, dy) = (next[0] - prev[0], next[1] - prev[1]);
            let l = dx.hypot(dy).max(1e-9);
            let d = noise(w.seed, k, phase) * size;
            [pts[k][0] - dy / l * d, pts[k][1] + dx / l * d]
        })
        .collect()
}

/// The part of the outline between `a` and `b` (0..1 of its length, `a` may wrap past `b` on a
/// closed outline), as open polylines.
fn trim(pts: &[P2], closed: bool, a: f64, b: f64) -> Vec<Vec<P2>> {
    let w = walk(pts, closed);
    let mut acc = vec![0.0];
    for s in w.windows(2) {
        acc.push(acc.last().expect("acc") + seglen(s[0], s[1]));
    }
    let total = *acc.last().expect("acc");
    if total < 1e-9 {
        return Vec::new();
    }
    let piece = |from: f64, to: f64| -> Vec<P2> {
        let (from, to) = (from * total, to * total);
        let at = |d: f64| crate::path::point_at(&w, d).map(|(p, _)| p).unwrap_or(w[0]);
        let mut out = vec![at(from)];
        out.extend(w.iter().zip(&acc).filter(|(_, d)| **d > from && **d < to).map(|(p, _)| *p));
        out.push(at(to));
        out
    };
    if b - a >= 1.0 - 1e-9 {
        return vec![w];
    }
    if a < b {
        vec![piece(a, b)]
    } else if closed {
        // wrapped past the start: one piece through the seam
        let mut first = piece(a, 1.0);
        first.extend(piece(0.0, b).into_iter().skip(1));
        vec![first]
    } else {
        Vec::new()
    }
}

/// Everything the layer paints at `t`, bottom first, in layer px.
pub fn paints(v: &Vector, t: f64) -> Vec<Paint> {
    // each item's outlines after the modifiers (before Repeater)
    let mut per_item: Vec<(&Item, Vec<(Vec<P2>, bool)>)> = Vec::new();
    for it in &v.items {
        let (mut pts, closed) = outline(it, t);
        if let Some(w) = &v.wiggle
            && w.size.value_at(t).abs() > 1e-9
        {
            pts = wiggle(&pts, closed, w, t);
        }
        if let Some(o) = &v.offset
            && closed
        {
            pts = crate::path::offset(&pts, o.value_at(t));
        }
        let lines = match &v.trim {
            Some(tr) => {
                let (s, e) = ((tr.start.value_at(t) / 100.0).clamp(0.0, 1.0), (tr.end.value_at(t) / 100.0).clamp(0.0, 1.0));
                let (lo, hi) = (s.min(e), s.max(e));
                let off = tr.offset.value_at(t) / 360.0;
                if hi - lo < 1e-6 {
                    Vec::new()
                } else if hi - lo >= 1.0 - 1e-9 {
                    vec![(pts, closed)]
                } else {
                    let a = (lo + off).rem_euclid(1.0);
                    let b = (hi + off).rem_euclid(1.0);
                    let b = if b <= a && !closed { 1.0 } else { b };
                    trim(&pts, closed, a, b).into_iter().map(|l| (l, false)).collect()
                }
            }
            None => vec![(pts, closed)],
        };
        per_item.push((it, lines));
    }
    // Repeater: copies of everything, each moved, turned and scaled a step further
    let copies: Vec<(f64, f64, f64, f64, f64)> = match &v.repeater {
        Some(r) => {
            let n = r.copies.value_at(t).round().clamp(1.0, 200.0) as usize;
            let (so, eo) = (r.start_opacity.value_at(t) / 100.0, r.end_opacity.value_at(t) / 100.0);
            (0..n)
                .map(|k| {
                    let k_ = k as f64;
                    let op = if n > 1 { so + (eo - so) * k_ / (n - 1) as f64 } else { so };
                    (r.x.value_at(t) * k_, r.y.value_at(t) * k_, r.rotation.value_at(t) * k_, (r.scale.value_at(t) / 100.0).powf(k_), op.clamp(0.0, 1.0))
                })
                .collect()
        }
        None => vec![(0.0, 0.0, 0.0, 1.0, 1.0)],
    };
    let mut out = Vec::new();
    for (dx, dy, rot, sc, op) in copies {
        let (s, c) = rot.to_radians().sin_cos();
        let tf = |p: P2| [dx + (p[0] * c - p[1] * s) * sc, dy + (p[0] * s + p[1] * c) * sc];
        for (it, lines) in &per_item {
            if let Some(f) = &it.fill {
                let polys: Vec<Vec<P2>> = lines.iter().filter(|(l, _)| l.len() >= 3).map(|(l, _)| l.iter().map(|&p| tf(p)).collect()).collect();
                let a = (f.opacity.value_at(t) / 100.0).clamp(0.0, 1.0) as f32 * op as f32;
                if !polys.is_empty() && a > 0.0 {
                    out.push(Paint::Fill { polys, rgba: rgba(f.color, a) });
                }
            }
            if let Some(st) = &it.stroke {
                let width = st.width.value_at(t) * sc;
                let a = (st.opacity.value_at(t) / 100.0).clamp(0.0, 1.0) as f32 * op as f32;
                if width > 0.0 && a > 0.0 {
                    let lines = lines.iter().map(|(l, closed)| (l.iter().map(|&p| tf(p)).collect(), *closed)).collect();
                    out.push(Paint::Stroke { lines, width, rgba: rgba(st.color, a), cap: st.cap, join: st.join });
                }
            }
        }
    }
    out
}

fn rgba(c: [u8; 3], a: f32) -> [f32; 4] {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    [lin(c[0]), lin(c[1]), lin(c[2]), a]
}

/// Bounds of what the layer paints at `t` (layer px): for selection and hit tests.
pub fn bounds(v: &Vector, t: f64) -> Option<(P2, P2)> {
    let mut lo = [f64::MAX; 2];
    let mut hi = [f64::MIN; 2];
    for p in paints(v, t) {
        let (pts, pad): (Vec<P2>, f64) = match p {
            Paint::Fill { polys, .. } => (polys.concat(), 0.0),
            Paint::Stroke { lines, width, .. } => (lines.into_iter().flat_map(|(l, _)| l).collect(), width / 2.0),
        };
        for q in pts {
            lo = [lo[0].min(q[0] - pad), lo[1].min(q[1] - pad)];
            hi = [hi[0].max(q[0] + pad), hi[1].max(q[1] + pad)];
        }
    }
    (lo[0] <= hi[0]).then_some((lo, hi))
}

// ---------------------------------------------------------------- raster (premultiplied linear RGBA)

fn area(poly: &[P2]) -> f64 {
    let n = poly.len();
    (0..n).map(|k| poly[k][0] * poly[(k + 1) % n][1] - poly[(k + 1) % n][0] * poly[k][1]).sum::<f64>() / 2.0
}

/// Coverage of polygons by the nonzero rule (overlaps don't punch holes), 4 sub-rows.
pub fn fill_nonzero(polys: &[Vec<P2>], w: usize, h: usize) -> Vec<f32> {
    let mut cov = vec![0.0f32; w * h];
    let edges: Vec<(P2, P2)> = polys.iter().filter(|p| p.len() >= 3).flat_map(|p| (0..p.len()).map(move |k| (p[k], p[(k + 1) % p.len()]))).collect();
    if edges.is_empty() || w == 0 || h == 0 {
        return cov;
    }
    let (ymin, ymax) = edges.iter().fold((f64::MAX, f64::MIN), |(a, b), (p, q)| (a.min(p[1]).min(q[1]), b.max(p[1]).max(q[1])));
    let (y0, y1) = (ymin.floor().max(0.0) as usize, (ymax.ceil().max(0.0) as usize).min(h));
    let mut xs: Vec<(f64, i32)> = Vec::new();
    for y in y0..y1 {
        let row = &mut cov[y * w..(y + 1) * w];
        for sub in 0..4 {
            let sy = y as f64 + (sub as f64 + 0.5) / 4.0;
            xs.clear();
            for (a, b) in &edges {
                if (a[1] <= sy) != (b[1] <= sy) {
                    let x = a[0] + (sy - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                    xs.push((x, if b[1] > a[1] { 1 } else { -1 }));
                }
            }
            xs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut wind = 0;
            let mut enter = 0.0;
            for &(x, d) in &xs {
                let was = wind;
                wind += d;
                if was == 0 && wind != 0 {
                    enter = x;
                } else if was != 0 && wind == 0 {
                    let (l, r) = (enter.max(0.0), x.min(w as f64));
                    if r > l {
                        let (li, ri) = (l.floor() as usize, (r.ceil() as usize).min(w));
                        for (px, c) in row.iter_mut().enumerate().take(ri).skip(li) {
                            *c += (r.min(px as f64 + 1.0) - l.max(px as f64)).clamp(0.0, 1.0) as f32 * 0.25;
                        }
                    }
                }
            }
        }
    }
    cov
}

/// A stroke as polygons to fill (all the same winding, so `fill_nonzero` unites them).
pub fn stroke_polys(line: &[P2], closed: bool, width: f64, cap: Cap, join: Join) -> Vec<Vec<P2>> {
    let hw = width / 2.0;
    let pts = walk(line, closed);
    let mut out: Vec<Vec<P2>> = Vec::new();
    let disc = |c: P2| ellipse(hw, hw, ((hw * 1.5) as usize).clamp(8, 48)).into_iter().map(|q| [c[0] + q[0], c[1] + q[1]]).collect::<Vec<P2>>();
    let n = pts.len();
    if n < 2 {
        return out;
    }
    let dir = |a: P2, b: P2| {
        let l = seglen(a, b).max(1e-12);
        [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
    };
    for k in 0..n - 1 {
        let (mut a, mut b) = (pts[k], pts[k + 1]);
        let d = dir(a, b);
        if !closed && cap == Cap::Square {
            if k == 0 {
                a = [a[0] - d[0] * hw, a[1] - d[1] * hw];
            }
            if k == n - 2 {
                b = [b[0] + d[0] * hw, b[1] + d[1] * hw];
            }
        }
        let nrm = [-d[1] * hw, d[0] * hw];
        out.push(vec![[a[0] + nrm[0], a[1] + nrm[1]], [b[0] + nrm[0], b[1] + nrm[1]], [b[0] - nrm[0], b[1] - nrm[1]], [a[0] - nrm[0], a[1] - nrm[1]]]);
    }
    // joins between segments (all of them on a closed line)
    let joints: Vec<usize> = if closed { (0..n - 1).collect() } else { (1..n - 1).collect() };
    for k in joints {
        let c = pts[k];
        let prev = if k == 0 { pts[n - 2] } else { pts[k - 1] };
        let next = pts[k + 1];
        match join {
            Join::Round => out.push(disc(c)),
            Join::Bevel | Join::Miter => {
                let (d0, d1) = (dir(prev, c), dir(c, next));
                let turn = d0[0] * d1[1] - d0[1] * d1[0];
                if turn.abs() < 1e-9 {
                    continue;
                }
                // the outer side of the corner
                let s = if turn > 0.0 { -1.0 } else { 1.0 };
                let o0 = [c[0] - d0[1] * hw * s, c[1] + d0[0] * hw * s];
                let o1 = [c[0] - d1[1] * hw * s, c[1] + d1[0] * hw * s];
                let mut poly = vec![c, o0, o1];
                if join == Join::Miter {
                    let m = [d0[0] - d1[0], d0[1] - d1[1]];
                    let cos = (d0[0] * d1[0] + d0[1] * d1[1]).clamp(-1.0, 1.0);
                    let half = ((1.0 + cos) / 2.0).sqrt().max(1e-6);
                    let len = hw / half;
                    if len / hw <= 4.0 {
                        let ml = (m[0] * m[0] + m[1] * m[1]).sqrt().max(1e-12);
                        let tip = [c[0] + m[0] / ml * len, c[1] + m[1] / ml * len];
                        poly = vec![c, o0, tip, o1];
                    }
                }
                out.push(poly);
            }
        }
    }
    if !closed && cap == Cap::Round {
        out.push(disc(pts[0]));
        out.push(disc(pts[n - 1]));
    }
    for poly in &mut out {
        if area(poly) < 0.0 {
            poly.reverse();
        }
    }
    out
}

/// Paint everything into a `w`×`h` premultiplied linear RGBA buffer; `to_px` maps layer px to
/// buffer px and `scale` is how many buffer px one layer px is (for stroke widths).
pub fn raster(v: &Vector, t: f64, w: usize, h: usize, scale: f64, to_px: impl Fn(P2) -> P2) -> Vec<[f32; 4]> {
    let mut buf = vec![[0.0f32; 4]; w * h];
    for p in paints(v, t) {
        let (cov, c) = match p {
            Paint::Fill { polys, rgba } => {
                let polys: Vec<Vec<P2>> = polys.into_iter().map(|q| q.into_iter().map(&to_px).collect()).collect();
                (fill_nonzero(&polys, w, h), rgba)
            }
            Paint::Stroke { lines, width, rgba, cap, join } => {
                let polys: Vec<Vec<P2>> = lines
                    .into_iter()
                    .flat_map(|(l, closed)| {
                        let l: Vec<P2> = l.into_iter().map(&to_px).collect();
                        stroke_polys(&l, closed, width * scale, cap, join)
                    })
                    .collect();
                (fill_nonzero(&polys, w, h), rgba)
            }
        };
        for (d, &k) in buf.iter_mut().zip(&cov) {
            let a = k.clamp(0.0, 1.0) * c[3];
            if a > 0.0 {
                for i in 0..3 {
                    d[i] = c[i] * a + d[i] * (1.0 - a);
                }
                d[3] = a + d[3] * (1.0 - a);
            }
        }
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(items: Vec<Item>) -> Vector {
        Vector { items, ..Default::default() }
    }

    #[test]
    fn rect_fill_and_overlaps_stay_solid() {
        let v = layer(vec![Item::new(Item::rect(4.0, 4.0), [255, 255, 255])]);
        let buf = raster(&v, 0.0, 8, 8, 1.0, |p| [p[0] + 4.0, p[1] + 4.0]);
        assert!((buf[8 * 4 + 4][3] - 1.0).abs() < 1e-6 && buf[0][3] == 0.0);
        // two overlapping squares wound the same way: nonzero fills the overlap (even-odd would punch it out)
        let a = vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        let b = vec![[2.0, 2.0], [6.0, 2.0], [6.0, 6.0], [2.0, 6.0]];
        let cov = fill_nonzero(&[a, b], 8, 8);
        assert!((cov[3 * 8 + 3] - 1.0).abs() < 1e-6, "{}", cov[3 * 8 + 3]);
    }

    #[test]
    fn stroke_covers_the_line_not_the_inside() {
        let mut it = Item::new(Item::rect(20.0, 20.0), [0, 0, 0]);
        it.fill = None;
        it.stroke = Some(Stroke { color: [255, 255, 255], width: Prop::new(2.0), opacity: Prop::new(100.0), cap: Cap::Butt, join: Join::Miter });
        let v = layer(vec![it]);
        let buf = raster(&v, 0.0, 32, 32, 1.0, |p| [p[0] + 16.0, p[1] + 16.0]);
        assert!(buf[16 * 32 + 6][3] > 0.9, "on the left edge"); // x = 16 - 10
        assert!(buf[16 * 32 + 16][3] == 0.0, "the middle stays empty");
        assert!(buf[6 * 32 + 6][3] > 0.9, "the miter fills the corner");
    }

    #[test]
    fn trim_shortens_and_repeater_copies() {
        let mut it = Item::new(Geom::Path { path: Path { points: [[0.0, 0.0], [100.0, 0.0]].map(|p| crate::path::Vertex { p, ..Default::default() }).to_vec(), closed: false } }, [0, 0, 0]);
        it.fill = None;
        it.stroke = Some(Stroke { color: [255; 3], width: Prop::new(4.0), opacity: Prop::new(100.0), cap: Cap::Butt, join: Join::Miter });
        let mut v = layer(vec![it]);
        v.trim = Some(Trim { start: Prop::new(0.0), end: Prop::new(50.0), offset: Prop::new(0.0) });
        let Paint::Stroke { lines, .. } = &paints(&v, 0.0)[0] else { panic!() };
        let end = lines[0].0.last().unwrap();
        assert!((end[0] - 50.0).abs() < 1e-6, "{end:?}");
        v.trim = None;
        v.repeater = Some(Repeater { copies: Prop::new(3.0), x: Prop::new(0.0), y: Prop::new(10.0), rotation: Prop::new(0.0), scale: Prop::new(100.0), start_opacity: Prop::new(100.0), end_opacity: Prop::new(20.0) });
        let ps = paints(&v, 0.0);
        assert_eq!(ps.len(), 3);
        let Paint::Stroke { lines, rgba, .. } = &ps[2] else { panic!() };
        assert!((lines[0].0[0][1] - 20.0).abs() < 1e-9 && (rgba[3] - 0.2).abs() < 1e-6);
        // the props list lines up with props_mut
        v.wiggle = Some(Wiggle::new());
        let n = v.props().len();
        assert_eq!(n, v.props_mut().len());
    }
}
